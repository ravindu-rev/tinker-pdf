//! The `jbig2_encode` target's input and its run (ED-27.7): a page of letters
//! and loose pixels, coded every way the JBIG2 encoder has and read back
//! (`docs/design/jbig2-symbol-text.md`, "The symbol encoder").
//!
//! Any raster is a page, so there is nothing for an input to get wrong; but one
//! of arbitrary bytes all but never holds a shape twice, and a shape held twice
//! is what a symbol encoder looks for. So the page is drawn with letters first
//! and the raster laid over them:
//!
//! - byte 0: the page's width less one; byte 1: its height less one;
//! - byte 2: the generic region template in bits 0 and 1, [`TYPICAL`],
//!   [`ADAPTIVE`], and in bits 4 and 5 which of 1, 2, 4 and 8 rows a strip has;
//! - byte 3: SBDSOFFSET in its low five bits, two's complement as 7.4.3.1.1
//!   has it;
//! - byte 4: how many strips above the text region its coordinate starts;
//! - byte 5: the bytes a second stream is said to cost;
//! - bytes 6 to 13: the four adaptive pixels [`ADAPTIVE`] codes with, each an x
//!   and a y as an int8;
//! - byte 14: how many letters there are in its low four bits, so at most
//!   [`MAX_LETTERS`]; then each of them, a byte each for its width and its
//!   height less one in their low four bits, so at most [`MAX_SIDE`], and its
//!   rows, padded to a byte, a set bit black;
//! - how many places they stand in, a big-endian uint16, at most
//!   [`MAX_PLACES`]; then each place, a byte for the letter and its x and y as
//!   big-endian int16;
//! - the rest of the input, as far as the page goes: its rows, padded to a byte,
//!   each bit turning the pixel under it over.
//!
//! An input that runs out reads as zeros.
//!
//! The file reads `std` and `tinker_pdf_filters` alone, so the filters crate's
//! `tests/jbig2_encode_seeds.rs` includes it by path to write the corpus with
//! [`Input::encode`] and replay it on stable, as the target runs it.

use tinker_pdf_filters::{
    jbig2_decode, jbig2_generic_region_segment, jbig2_page, jbig2_symbol_dictionary_segment,
    jbig2_text_region_segment, Jbig2EncodeError, Jbig2GenericSource, Jbig2Instance,
    Jbig2PageCoding, Jbig2Params, Jbig2Raster, Jbig2SymbolDictionarySource, Jbig2TextRegionSource,
};

/// The most letters an input has.
pub const MAX_LETTERS: usize = 15;
/// The most rows and columns a letter has.
pub const MAX_SIDE: u32 = 16;
/// The most places an input's letters stand in.
pub const MAX_PLACES: usize = 1 << 10;
/// The most bytes a page has: 256 rows of 256 pixels.
pub const MAX_PAGE: usize = 1 << 13;

/// Byte 2, bit 2: the generic region uses 6.2.5.7's typical prediction.
pub const TYPICAL: u8 = 4;
/// Byte 2, bit 3: the adaptive pixels are the input's and not the template's
/// nominal ones.
pub const ADAPTIVE: u8 = 8;

/// A one-bit picture: rows from the top, each padded to a byte, a set bit
/// black.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Pixels across.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// The rows.
    pub data: Vec<u8>,
}

impl Picture {
    /// A white one.
    #[must_use]
    pub fn white(width: u32, height: u32) -> Picture {
        let data = vec![0; width.div_ceil(8) as usize * height as usize];
        Picture {
            width,
            height,
            data,
        }
    }

    fn stride(&self) -> usize {
        self.width.div_ceil(8) as usize
    }

    /// Whether a pixel is black.
    #[must_use]
    pub fn black(&self, x: u32, y: u32) -> bool {
        self.data[y as usize * self.stride() + x as usize / 8] & (0x80 >> (x % 8)) != 0
    }

    /// Blackens a pixel, where the picture has it.
    pub fn blacken(&mut self, x: i32, y: i32) {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return;
        };
        if x < self.width && y < self.height {
            let stride = self.stride();
            self.data[y as usize * stride + x as usize / 8] |= 0x80 >> (x % 8);
        }
    }

    /// The rows with the bits past the width clear, as a decoder leaves them.
    #[must_use]
    pub fn trimmed(&self) -> Vec<u8> {
        let mut data = self.data.clone();
        if self.width % 8 != 0 {
            for row in data.chunks_mut(self.stride()) {
                if let Some(last) = row.last_mut() {
                    *last &= !(0xFF >> (self.width % 8));
                }
            }
        }
        data
    }

    fn raster(&self) -> Jbig2Raster<'_> {
        Jbig2Raster {
            width: self.width,
            height: self.height,
            stride: self.stride(),
            data: &self.data,
        }
    }
}

/// What one input describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// The page's width and height, 1 to 256.
    pub page: (u32, u32),
    /// Byte 2.
    pub options: u8,
    /// SBDSOFFSET, −16 to 15.
    pub offset: i8,
    /// How many strips above the text region its coordinate starts.
    pub strips_above: u8,
    /// The bytes a second stream is said to cost.
    pub overhead: u8,
    /// The adaptive pixels under [`ADAPTIVE`].
    pub at: [(i8, i8); 4],
    /// The letters.
    pub letters: Vec<Picture>,
    /// Where they stand: which, taken around their count, and its upper left
    /// corner.
    pub places: Vec<(u8, i16, i16)>,
    /// The raster laid over them.
    pub loose: Vec<u8>,
}

impl Default for Input {
    /// The empty input's: a page of one white pixel.
    fn default() -> Input {
        Input::decode(&[])
    }
}

/// A reader over the input that answers zeros once it runs out.
struct Fields<'a> {
    data: &'a [u8],
}

impl Fields<'_> {
    fn byte(&mut self) -> u8 {
        let Some((&byte, rest)) = self.data.split_first() else {
            return 0;
        };
        self.data = rest;
        byte
    }

    fn i16(&mut self) -> i16 {
        i16::from_be_bytes([self.byte(), self.byte()])
    }
}

impl Input {
    /// The input `data` describes.
    #[must_use]
    pub fn decode(data: &[u8]) -> Input {
        let mut fields = Fields { data };
        let page = (u32::from(fields.byte()) + 1, u32::from(fields.byte()) + 1);
        let options = fields.byte();
        // The low five bits, the highest of them the sign.
        let offset = (fields.byte() << 3) as i8 >> 3;
        let strips_above = fields.byte();
        let overhead = fields.byte();
        let at = [(); 4].map(|()| (fields.byte() as i8, fields.byte() as i8));
        let letters = (0..usize::from(fields.byte()) % (MAX_LETTERS + 1))
            .map(|_| {
                let side = |byte: u8| u32::from(byte) % MAX_SIDE + 1;
                let mut letter = Picture::white(side(fields.byte()), side(fields.byte()));
                letter.data.fill_with(|| fields.byte());
                letter
            })
            .collect();
        let places = usize::from(fields.i16() as u16).min(MAX_PLACES);
        let places = (0..places)
            .map(|_| (fields.byte(), fields.i16(), fields.i16()))
            .collect();
        let rows = page.0.div_ceil(8) as usize * page.1 as usize;
        Input {
            page,
            options,
            offset,
            strips_above,
            overhead,
            at,
            letters,
            places,
            loose: fields.data.iter().take(rows).copied().collect(),
        }
    }

    /// The bytes [`Input::decode`] reads this input back from.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![
            (self.page.0 - 1) as u8,
            (self.page.1 - 1) as u8,
            self.options,
            self.offset as u8 & 0x1F,
            self.strips_above,
            self.overhead,
        ];
        out.extend(self.at.iter().flat_map(|&(x, y)| [x as u8, y as u8]));
        out.push(self.letters.len() as u8);
        for letter in &self.letters {
            out.extend([(letter.width - 1) as u8, (letter.height - 1) as u8]);
            out.extend_from_slice(&letter.data);
        }
        out.extend((self.places.len() as u16).to_be_bytes());
        for &(letter, x, y) in &self.places {
            out.push(letter);
            out.extend(x.to_be_bytes());
            out.extend(y.to_be_bytes());
        }
        out.extend_from_slice(&self.loose);
        out
    }

    /// The letters where they stand, on a page of `width` by `height`.
    fn print(&self, width: u32, height: u32) -> Picture {
        let mut page = Picture::white(width, height);
        for (letter, x, y) in self.instances() {
            let letter = &self.letters[letter];
            for (row, column) in (0..letter.height)
                .flat_map(|row| (0..letter.width).map(move |column| (row, column)))
                .filter(|&(row, column)| letter.black(column, row))
            {
                page.blacken(x + column as i32, y + row as i32);
            }
        }
        page
    }

    /// Every place that has a letter, and which.
    fn instances(&self) -> impl Iterator<Item = (usize, i32, i32)> + '_ {
        let letters = self.letters.len();
        self.places
            .iter()
            .filter(move |_| letters > 0)
            .map(move |&(letter, x, y)| (usize::from(letter) % letters, x.into(), y.into()))
    }

    /// The generic region template the segments of its own parameters are at.
    fn template(&self) -> u8 {
        self.options & 3
    }

    /// The adaptive pixels they are at: the input's, or the template's nominal
    /// ones (6.2.5.3, 6.2.5.4).
    fn adaptive_pixels(&self) -> [(i8, i8); 4] {
        match self.template() {
            _ if self.options & ADAPTIVE != 0 => self.at,
            0 => [(3, -1), (-3, -1), (2, -2), (-2, -2)],
            1 => [(3, -1); 4],
            _ => [(2, -1); 4],
        }
    }

    /// Whether every adaptive pixel the template has is one 6.2.5.4's Figure 7
    /// allows: up to 128 rows above, and before the pixel in its own row.
    fn in_the_field(&self) -> bool {
        let used = if self.template() == 0 { 4 } else { 1 };
        self.adaptive_pixels()[..used]
            .iter()
            .all(|&(x, y)| y < 0 || (y == 0 && x < 0))
    }
}

/// What an input came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ran {
    /// The page was shorter as symbols than as one region.
    pub symbols: bool,
    /// The segments of the input's own parameters were coded, rather than
    /// refused for an adaptive pixel outside its field.
    pub coded: bool,
}

/// Codes what `data` describes and reads it back, every way there is.
///
/// # Panics
/// Where the encoder refuses a page, or its decoder reads another one.
pub fn exercise(data: &[u8]) -> Ran {
    let input = Input::decode(data);
    let (width, height) = input.page;
    let mut page = input.print(width, height);
    for (byte, loose) in page.data.iter_mut().zip(&input.loose) {
        *byte ^= loose;
    }

    let symbols = as_a_page(&page, usize::from(input.overhead));
    let region = as_a_region(&input, &page);
    let text = as_letters(&input);
    assert_eq!(
        [region, text],
        [input.in_the_field(); 2],
        "an adaptive pixel is refused where it is outside its field and nowhere else"
    );
    Ran {
        symbols,
        coded: region,
    }
}

/// `page` whole, by both codings: whether symbols shorten it.
fn as_a_page(page: &Picture, overhead: usize) -> bool {
    let [region, symbols] = [
        Jbig2PageCoding::Generic,
        Jbig2PageCoding::Symbols { overhead },
    ]
    .map(|coding| {
        let coded = jbig2_page(&page.raster(), coding).expect("a page is coded");
        // The least work the page's reader may allow it: its own pixels'.
        let pixels = u64::from(page.width) * u64::from(page.height);
        reads_as(page, &coded.globals, &coded.stream, Some(pixels));
        coded
    });
    assert!(region.globals.is_empty(), "one region has no globals");
    if symbols.globals.is_empty() {
        assert_eq!(symbols, region, "a page of no symbols is the one region");
        return false;
    }
    assert!(
        symbols.globals.len() + symbols.stream.len() + overhead < region.stream.len(),
        "symbols that shorten nothing"
    );
    true
}

/// `page` as one generic region of the input's own template, prediction and
/// adaptive pixels: whether they were coded.
fn as_a_region(input: &Input, page: &Picture) -> bool {
    let source = Jbig2GenericSource {
        width: page.width,
        height: page.height,
        template: input.template(),
        tpgdon: input.options & TYPICAL != 0,
        at: input.adaptive_pixels(),
        stride: page.stride(),
        data: &page.data,
    };
    let Some(region) = coded(jbig2_generic_region_segment(&source, 0, 0, 0)) else {
        return false;
    };
    // T.88 7.3: 39 is an immediate lossless generic region.
    let stream = [
        page_information(page.width, page.height),
        segment(1, 39, &[], 1, &region),
    ]
    .concat();
    reads_as(page, &[], &stream, None);
    true
}

/// The letters as a dictionary of the input's own template and adaptive pixels,
/// and a text region of its own strips, offset and start that draws them:
/// whether they were coded.
fn as_letters(input: &Input) -> bool {
    let letters: Vec<Jbig2Raster<'_>> = input.letters.iter().map(Picture::raster).collect();
    let Some(dictionary) = coded(jbig2_symbol_dictionary_segment(
        &Jbig2SymbolDictionarySource {
            template: input.template(),
            at: input.adaptive_pixels(),
            symbols: &letters,
        },
    )) else {
        return false;
    };
    // A decoder refuses a symbol more than four times its page's width or
    // height, which is a bound on hostile files and no part of T.88.
    let (width, height) = (input.page.0.max(4), input.page.1.max(4));
    let sizes: Vec<(u32, u32)> = letters.iter().map(|l| (l.width, l.height)).collect();
    let instances: Vec<Jbig2Instance> = input
        .instances()
        .map(|(letter, x, y)| Jbig2Instance {
            symbol: letter as u32,
            x,
            y,
        })
        .collect();
    let region = jbig2_text_region_segment(
        &Jbig2TextRegionSource {
            width,
            height,
            symbols: &sizes,
            instances: &instances,
            strip_rows: 1 << (input.options >> 4 & 3),
            offset: input.offset,
            strips_above: input.strips_above.into(),
        },
        0,
        0,
        0,
    )
    .expect("a text region is coded");
    // 0 is a symbol dictionary, of no page, and 7 an immediate lossless text
    // region.
    let globals = segment(0, 0, &[], 0, &dictionary);
    let stream = [
        page_information(width, height),
        segment(2, 7, &[0], 1, &region),
    ]
    .concat();
    reads_as(&input.print(width, height), &globals, &stream, None);
    true
}

/// A segment's data, or `None` for an adaptive pixel outside its field: the one
/// refusal a template from 0 to 3 and a picture that is one leave.
#[track_caller]
fn coded(segment: Result<Vec<u8>, Jbig2EncodeError>) -> Option<Vec<u8>> {
    match segment {
        Ok(data) => Some(data),
        Err(Jbig2EncodeError::BadAdaptivePixel { .. }) => None,
        Err(why) => panic!("refused: {why}"),
    }
}

/// Holds what a decoder reads `globals` and `stream` as to `picture`, with
/// nothing stepped over to do it.
#[track_caller]
fn reads_as(picture: &Picture, globals: &[u8], stream: &[u8], work_ceiling: Option<u64>) {
    let params = Jbig2Params {
        globals,
        width: picture.width,
        height: picture.height,
        work_ceiling,
    };
    let mut warnings = Vec::new();
    let read = jbig2_decode(stream, &params, MAX_PAGE, &mut warnings);
    assert!(warnings.is_empty(), "the decoder warned: {warnings:?}");
    assert!(
        read.is_ok_and(|read| read == picture.trimmed()),
        "the decoder reads another picture"
    );
}

/// The page information segment (T.88 7.4.8) of a page: no resolution, white
/// and with no stripes.
fn page_information(width: u32, height: u32) -> Vec<u8> {
    let mut data = [width.to_be_bytes(), height.to_be_bytes()].concat();
    data.extend_from_slice(&[0; 11]);
    segment(0, 48, &[], 1, &data)
}

/// A segment (T.88 7.2): its number, its type, the segments it refers to, the
/// page it is of, and its data.
fn segment(number: u8, kind: u8, refers_to: &[u8], page: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 0, 0, number, kind, (refers_to.len() as u8) << 5];
    out.extend_from_slice(refers_to);
    out.push(page);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    out
}

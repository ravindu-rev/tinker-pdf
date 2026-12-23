//! Images in another device space: the samples of each, or the colours that those of one
//! component choose among.

use std::collections::HashSet;
use std::sync::Arc;

use tinker_pdf_color::icc;
use tinker_pdf_content::interpret::skip_inline_image;
use tinker_pdf_content::RenderingIntent;
use tinker_pdf_cos::{
    limits, write, CosDocument, Dict, Name, ObjRef, Object, PdfString, StreamData,
};
use tinker_pdf_filters::zlib_compress;

use super::colour::{self, DeviceSpace};
use super::{ColourLeft, Tally, WhyLeft};
use crate::content_filter::{Another, Part, MAX_DRAWN_BYTES};
use crate::recode::{self, Found};
use crate::resources::{Channels, Light, Operation as Reading, PageResources, Picture, Stored};
use crate::{DocumentEditor, SampleCodec};

/// The most samples that are read of one image, three of each pixel's: as many as a JPEG is
/// decoded to.
const MOST_LIGHT: u64 = 1 << 28;

/// How much light may be read for each byte that an image is stored in, beside
/// [`MAX_DRAWN_BYTES`] for all of them: four times the most that Flate makes of a byte.
const LIGHT_A_BYTE: u64 = 4_096;

/// What the space of an image is to be where its colours are of the one asked for.
#[derive(Clone, Debug)]
pub(super) enum Kept {
    /// What it is.
    Itself,
    /// This, for what it was read through goes.
    As(Object),
    /// None that can be named: they are to be stated anew.
    Not,
}

/// An image in another space.
pub(super) struct Converted {
    pub(super) dict: Dict,
    /// Its data, where that is another.
    pub(super) data: Option<Vec<u8>>,
    /// What masks it that nothing did.
    pub(super) mask: Option<Part>,
}

impl Converted {
    fn another(self) -> Another {
        let Converted { dict, data, mask } = self;
        match data {
            Some(data) => Another::Stream(StreamData { dict, data }, mask),
            None => Another::Dict(dict),
        }
    }
}

/// The images of a document that is recoloured.
pub(super) struct Images {
    to: DeviceSpace,
    /// The document as it was.
    view: Arc<CosDocument>,
    every: Vec<Found>,
    /// Those that are a mask of another or that show a page (12.3.4), which are no less that
    /// where something draws them.
    others: HashSet<u32>,
    thumbnails: HashSet<u32>,
    /// Those that something draws.
    drawn: HashSet<u32>,
    /// How much light was read, how much may be, and for what.
    read: u64,
    most: u64,
    counted: HashSet<(u64, usize)>,
}

impl Images {
    pub(super) fn of(editor: &DocumentEditor, view: Arc<CosDocument>, to: DeviceSpace) -> Images {
        let mut every = recode::sweep(editor, &view);
        let masks = recode::mask_targets(editor, &every);
        let thumb = editor.intern(b"Thumb");
        let found: HashSet<u32> = every.iter().map(|image| image.reference.num).collect();
        let mut thumbnails = HashSet::new();
        for page in editor.page_refs() {
            let page = editor.get(page);
            let Some(reference) = page.and_then(|page| page.as_dict()?.get_ref(thumb)) else {
                continue;
            };
            // It need not say that it is an image.
            let is_found = !thumbnails.insert(reference.num) || found.contains(&reference.num);
            let object = editor.get(reference).filter(|_| !is_found);
            if let Some(dict) = object.and_then(|object| object.as_dict().cloned()) {
                every.push(Found { reference, dict });
            }
        }
        Images {
            to,
            view,
            others: masks.targets().chain(thumbnails.iter().copied()).collect(),
            every,
            thumbnails,
            drawn: HashSet::new(),
            read: 0,
            most: MAX_DRAWN_BYTES as u64,
            counted: HashSet::new(),
        }
    }

    /// Hears that something draws `image`. Whether that may be what it comes to there: what
    /// it is to something else it has to stay.
    pub(super) fn is_drawn(&mut self, image: ObjRef) -> bool {
        self.drawn.insert(image.num);
        !self.others.contains(&image.num)
    }

    /// Converts each image that nothing draws and that is no mask, a thumbnail among them
    /// where the space is one that it may be in.
    pub(super) fn sweep(
        mut self,
        editor: &mut DocumentEditor,
        tally: &mut Tally,
        written: &mut Vec<ObjRef>,
    ) {
        let view = Arc::clone(&self.view);
        let names = PageResources::unscoped(&view, Reading::new(editor.work().cloned()));
        for Found { reference, dict } in std::mem::take(&mut self.every) {
            let is_let = match self.thumbnails.contains(&reference.num) {
                true => self.to != DeviceSpace::Cmyk,
                false => !self.others.contains(&reference.num),
            };
            if !is_let || self.drawn.contains(&reference.num) || names.is_stencil(&dict) {
                continue;
            }
            let (conversion, _) = names.drawn_in(&dict, RenderingIntent::default());
            let image = Picture::Object(&dict, reference);
            let at = Some((u64::from(reference.num), 0));
            match self.converted(editor, &names, image, at, conversion, Kept::Itself) {
                Ok(None) => {}
                Ok(Some(converted)) => {
                    let part = converted.another().put(editor, &view, reference, reference);
                    written.push(reference);
                    written.extend(part);
                    tally.images.insert(reference);
                }
                Err(why) => {
                    tally.left.insert(ColourLeft {
                        within: reference,
                        why,
                    });
                }
            }
        }
    }

    /// What the image XObject `reference` comes to where it is drawn, or nothing where it stays
    /// what it is.
    pub(super) fn another(
        &mut self,
        editor: &DocumentEditor,
        names: &PageResources,
        (dict, reference): (&Dict, ObjRef),
        conversion: icc::Conversion,
        kept: Kept,
    ) -> Result<Option<Another>, WhyLeft> {
        let image = Picture::Object(dict, reference);
        let at = Some((u64::from(reference.num), 0));
        let converted = self.converted(editor, names, image, at, conversion, kept)?;
        Ok(converted.map(Converted::another))
    }

    /// `image` in the space asked for, or nothing where its colours are of that and stay as they
    /// are: of one component, the colours that its samples choose among; of more, or deeper
    /// than any can choose, each sample. `at` is what tells it from the others.
    pub(super) fn converted(
        &mut self,
        editor: &DocumentEditor,
        names: &PageResources,
        image: Picture<'_>,
        at: Option<(u64, usize)>,
        conversion: icc::Conversion,
        kept: Kept,
    ) -> Result<Option<Converted>, WhyLeft> {
        let dict = image.dict();
        let stored = names.stored(image).ok_or(WhyLeft::Unread)?;
        let space = editor.intern(b"ColorSpace");
        let is_of_it = DeviceSpace::of(&stored.space) == Some(self.to) && !stored.is_recoded;
        if colour::is_spot(&stored.space) || is_of_it {
            match kept {
                Kept::Itself => return Ok(None),
                Kept::As(kept) => {
                    let mut dict = dict.clone();
                    dict.insert(space, kept);
                    return Ok(Some(Converted {
                        dict,
                        data: None,
                        mask: None,
                    }));
                }
                Kept::Not => {}
            }
        }
        let bits = editor.intern(b"BitsPerComponent");
        let mut chooses = matches!(stored.bits, 1 | 2 | 4 | 8) && stored.blended.is_none();
        chooses &= stored.space.components() == 1 && stored.codec != SampleCodec::Jpx;
        if chooses {
            let mut dict = but_for(dict, &[editor.intern(b"Decode")]);
            let colours = names.palette(&stored, conversion);
            dict.insert(bits, Object::Int(i64::from(stored.bits)));
            dict.insert(space, choice(editor, self.to, &colours));
            return Ok(Some(Converted {
                dict,
                data: None,
                mask: None,
            }));
        }
        if names.is_masked_otherwise(image, &stored) {
            return Err(WhyLeft::Masked);
        }
        if !self.is_let(image, at, &stored) {
            return Err(WhyLeft::TooLarge);
        }
        let light = names.light(image, &stored, conversion);
        let light = light.ok_or(WhyLeft::Unread)?;
        Ok(Some(self.stated(editor, dict, light)))
    }

    /// The inline image `data` under `dict`, as a stream draws it whose operator that is
    /// (8.9.7), in the space asked for; nothing where it stays what it is.
    pub(super) fn inline(
        &mut self,
        editor: &DocumentEditor,
        names: &PageResources,
        (dict, data): (&Dict, &[u8]),
        at: Option<(u64, usize)>,
        conversion: icc::Conversion,
        kept: Kept,
    ) -> Result<Option<Vec<u8>>, WhyLeft> {
        let image = Picture::Inline(dict, data);
        let converted = self.converted(editor, names, image, at, conversion, kept)?;
        let Some(Converted {
            mut dict,
            data: samples,
            ..
        }) = converted
        else {
            return Ok(None);
        };
        let Some(samples) = samples else {
            return Ok(spelled(editor, &dict, data));
        };
        let states_length = image.dict().contains_key(Name::LENGTH);
        let state = |dict: &mut Dict, data: &[u8]| {
            if states_length {
                let length = i64::try_from(data.len()).unwrap_or(i64::MAX);
                dict.insert(Name::LENGTH, Object::Int(length));
            }
            spelled(editor, dict, data)
        };
        let written = state(&mut dict, &samples).or_else(|| {
            // In digits it holds nothing that ends it.
            let filters = [&b"ASCIIHexDecode"[..], b"FlateDecode"];
            let filters = filters.map(|filter| Object::Name(editor.intern(filter)));
            dict.insert(Name::FILTER, Object::Array(filters.to_vec()));
            state(&mut dict, &digits(&samples))
        });
        Ok(written)
    }

    /// `light` in samples of the space asked for, under `dict` for the rest of what that says of
    /// the image.
    fn stated(&self, editor: &DocumentEditor, dict: &Dict, light: Light) -> Converted {
        let Light {
            size,
            rgb,
            alpha,
            is_shape,
        } = light;
        // What says how the samples were stored, and what no more is so of them.
        let mut stale = vec![Name::FILTER, Name::DECODE_PARMS, Name::LENGTH];
        let stated: [&[u8]; 4] = [b"DP", b"DL", b"Decode", b"SMaskInData"];
        stale.extend(stated.map(|key| editor.intern(key)));
        let [soft, mask] = [&b"SMask"[..], b"Mask"].map(|key| editor.intern(key));
        if self.view.resolve_key(dict, mask).as_array().is_some() {
            stale.push(mask);
        }
        let mut dict = but_for(dict, &stale);
        let (samples, bits) = match rgb {
            Channels::Eight(rgb) => (samples(self.to, &rgb, 1), 8),
            Channels::Sixteen(rgb) => (samples(self.to, &rgb, 2), 16),
        };
        let own = match (alpha.is_empty(), is_shape) {
            (true, _) => self
                .unblended(editor, dict.get_ref(soft))
                .map(|mask| (soft, mask)),
            (false, true) => Some((mask, shape(editor, size, &alpha))),
            (false, false) => Some((soft, opacity(editor, size, &alpha))),
        };
        let of = own.as_ref().and_then(|_| dict.get_ref(soft));
        describe(editor, &mut dict, size, (self.to.name(), bits));
        Converted {
            dict,
            data: Some(zlib_compress(&samples)),
            mask: own.map(|(key, stream)| Part { key, stream, of }),
        }
    }

    /// The soft mask `mask` without the matte that its image was blended with, where it states
    /// one (11.6.5.3).
    fn unblended(&self, editor: &DocumentEditor, mask: Option<ObjRef>) -> Option<StreamData> {
        let matte = editor.intern(b"Matte");
        let object = self.view.get(mask?).ok()?;
        let dict = object.as_dict().filter(|dict| dict.contains_key(matte))?;
        Some(StreamData {
            dict: but_for(dict, &[matte, Name::LENGTH]),
            data: self.view.stream_raw(mask?).ok()?,
        })
    }

    /// Whether the light of `image` may be read, and counts it.
    fn is_let(&mut self, image: Picture<'_>, at: Option<(u64, usize)>, stored: &Stored) -> bool {
        let pixels = u64::from(stored.size.0) * u64::from(stored.size.1);
        let depth = if stored.bits > 8 { 2 } else { 1 };
        // A soft mask is read as light too.
        let light = pixels.saturating_add(stored.blended.unwrap_or(0));
        let light = light.saturating_mul(3 * depth);
        let samples = pixels.saturating_mul(self.to.components() as u64 * depth);
        if light > MOST_LIGHT || samples > limits::MAX_DECODED_STREAM as u64 {
            return false;
        }
        if at.is_none_or(|at| self.counted.insert(at)) {
            let length = match image {
                Picture::Object(_, reference) => {
                    let data = self.view.stream_raw(reference);
                    data.map_or(0, |data| data.len())
                }
                Picture::Inline(_, data) => data.len(),
            };
            let more = (length as u64).saturating_mul(LIGHT_A_BYTE);
            self.most = self.most.saturating_add(more);
        }
        let read = self.read.saturating_add(light);
        let is_let = read <= self.most;
        if is_let {
            self.read = read;
        }
        is_let
    }
}

/// What light `rgb` is in the space `to`, in samples of as many bytes each as the light has.
fn samples<T: Copy + Into<u32>>(to: DeviceSpace, rgb: &[T], bytes: usize) -> Vec<u8> {
    let most = if bytes > 1 { 65_535 } else { 255 };
    let count = to.components();
    let mut out = Vec::with_capacity(rgb.len() / 3 * count * bytes);
    for light in rgb.chunks_exact(3) {
        let light = [0, 1, 2].map(|at| light.get(at).map_or(0, |channel| (*channel).into()));
        for sample in to.samples(light, most).iter().take(count) {
            let sample = sample.to_be_bytes();
            out.extend_from_slice(sample.get(sample.len() - bytes..).unwrap_or_default());
        }
    }
    out
}

/// The space `to` as an image of one component chooses `colours` in it (8.6.6.3).
pub(super) fn choice(editor: &DocumentEditor, to: DeviceSpace, colours: &[[u8; 3]]) -> Object {
    let bytes = samples(to, colours.as_flattened(), 1);
    let last = colours.len().saturating_sub(1);
    Object::Array(vec![
        Object::Name(editor.intern(b"Indexed")),
        Object::Name(editor.intern(to.name())),
        Object::Int(i64::try_from(last).unwrap_or(255)),
        // Never read for the end of an inline image, whatever the colours are.
        Object::String(PdfString { bytes, hex: true }),
    ])
}

/// The operator that draws the inline image `data` under `dict`, through its `EI`; `None`
/// where that would be read to end before.
fn spelled(editor: &DocumentEditor, dict: &Dict, data: &[u8]) -> Option<Vec<u8>> {
    let names = editor.document().names_table();
    let mut out = b"BI".to_vec();
    for (key, value) in dict.iter() {
        for object in [&Object::Name(*key), value] {
            out.push(b' ');
            write::write_object(&mut out, object, names);
        }
    }
    out.extend_from_slice(b"\nID ");
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nEI");
    let image = out.get(2..)?;
    (skip_inline_image(image) == image.len()).then_some(out)
}

/// `data` as ASCIIHexDecode reads it (7.4.2).
fn digits(data: &[u8]) -> Vec<u8> {
    let digit = |value: u8| b"0123456789ABCDEF".get(usize::from(value & 15)).copied();
    let digits = data.iter().flat_map(|byte| [byte >> 4, *byte]);
    digits.filter_map(digit).chain(*b">").collect()
}

/// `dict` but for `keys`.
pub(super) fn but_for(dict: &Dict, keys: &[Name]) -> Dict {
    let kept = dict.iter().filter(|(key, _)| !keys.contains(key));
    kept.cloned().collect()
}

/// Has `dict` be that of an image of `size` in `space` whose samples are compressed.
fn describe(
    editor: &DocumentEditor,
    dict: &mut Dict,
    size: (u32, u32),
    (space, bits): (&[u8], i64),
) {
    let mut state = |key: &[u8], value| dict.insert(editor.intern(key), value);
    state(b"Width", Object::Int(i64::from(size.0)));
    state(b"Height", Object::Int(i64::from(size.1)));
    state(b"BitsPerComponent", Object::Int(bits));
    state(b"ColorSpace", Object::Name(editor.intern(space)));
    state(b"Filter", Object::Name(editor.intern(b"FlateDecode")));
}

/// A mask of `size` in DeviceGray, `samples` of `bits` each.
fn mask(editor: &DocumentEditor, size: (u32, u32), bits: i64, samples: &[u8]) -> StreamData {
    let mut dict = Dict::new();
    for (key, name) in [(Name::TYPE, &b"XObject"[..]), (Name::SUBTYPE, b"Image")] {
        dict.insert(key, Object::Name(editor.intern(name)));
    }
    describe(editor, &mut dict, size, (b"DeviceGray", bits));
    StreamData {
        dict,
        data: zlib_compress(samples),
    }
}

/// The soft mask of an image each of whose samples is as opaque as `alpha` has it.
fn opacity(editor: &DocumentEditor, size: (u32, u32), alpha: &[u8]) -> StreamData {
    mask(editor, size, 8, alpha)
}

/// The stencil that paints an image where `alpha` has something of it (8.9.6.3).
fn shape(editor: &DocumentEditor, size: (u32, u32), alpha: &[u8]) -> StreamData {
    let width = (size.0 as usize).max(1);
    let byte = |samples: &[u8]| {
        let bits = samples.iter().zip([128u8, 64, 32, 16, 8, 4, 2, 1]);
        // A one masks its sample out.
        bits.fold(0, |byte, (alpha, bit)| match alpha {
            0 => byte | bit,
            _ => byte,
        })
    };
    let rows = alpha.chunks(width);
    let samples: Vec<u8> = rows.flat_map(|row| row.chunks(8).map(byte)).collect();
    let mut stencil = mask(editor, size, 1, &samples);
    stencil.dict = but_for(&stencil.dict, &[editor.intern(b"ColorSpace")]);
    stencil
        .dict
        .insert(editor.intern(b"ImageMask"), Object::Bool(true));
    stencil
}

//! An image drawn through the mask its dictionary names, an explicit mask
//! (8.9.6.3) or a soft-mask image (11.6.5.3), beside what `images.rs` holds
//! of it: what one hides and shows at any size, and what is drawn, and said,
//! where a mask cannot be read or another applies in its place (11.6.4.3).
//!
//! What is expected is read from the masks written here, a sample a pixel or
//! a whole number of pixels a sample, so that every pixel's answer is its
//! mask's sample: the image's colour where the mask shows it and the page's
//! white where it does not.

use tinker_pdf::{Bitmap, Document, ImageMask, PixelRegion, RenderOptions, RenderWarning};
use tinker_pdf_filters::{
    jpeg_decode, jpeg_encode, jpx_encode, JpegOptions, JpegSource, JpegSourceColour, JpxColour,
    JpxOptions, JpxSource,
};

mod render_support;
use render_support::twelve_bit_jpeg;

/// One image XObject: its dictionary's keys and its samples.
type Image<'a> = (&'a str, &'a [u8]);

/// A `side` by `side` page that `content` draws `images` on, `/Im0` the
/// first; the others are objects 6, 7 and on, for its keys to name.
fn page(side: u32, content: &str, images: &[Image]) -> Vec<u8> {
    let mut bytes = format!(
        "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {side} {side}]\n\
         /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
         4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
        content.len()
    )
    .into_bytes();
    for (number, (keys, samples)) in (5..).zip(images) {
        bytes.extend_from_slice(
            format!(
                "{number} 0 obj\n<< /Type /XObject /Subtype /Image {keys} /Length {} >>\nstream\n",
                samples.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(samples);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
    }
    let size = 5 + images.len();
    bytes.extend_from_slice(format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n").as_bytes());
    bytes
}

/// `images`' first drawn over the whole of a `side` by `side` page.
fn whole(side: u32, images: &[Image]) -> Vec<u8> {
    page(
        side,
        &format!("q {side} 0 0 {side} 0 0 cm /Im0 Do Q"),
        images,
    )
}

fn render(bytes: &[u8]) -> Bitmap {
    render_with(bytes, &RenderOptions::default())
}

fn render_with(bytes: &[u8], options: &RenderOptions) -> Bitmap {
    Document::open(bytes.to_vec())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(options)
}

/// The colour of pixel `(x, y)`.
fn pixel(bitmap: &Bitmap, x: u32, y: u32) -> [u8; 3] {
    let at = y as usize * bitmap.stride + x as usize * bitmap.components();
    let p = &bitmap.data[at..at + 3];
    [p[0], p[1], p[2]]
}

const RED: [u8; 3] = [255, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
/// One red sample.
const ONE_RED: &str = "/Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8";

/// `bits`, a `side` by `side` picture, a byte's highest bit first and each row
/// on a byte.
fn packed(side: u32, bit: impl Fn(u32, u32) -> bool) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..side {
        for byte in 0..side.div_ceil(8) {
            out.push((0..8).fold(0, |bits, at| {
                let x = byte * 8 + at;
                bits << 1 | u8::from(x < side && bit(x, y))
            }));
        }
    }
    out
}

/// The keys of a `side` by `side` image mask, and `more`.
fn stencil(side: u32, more: &str) -> String {
    format!("/Width {side} /Height {side} /ImageMask true /BitsPerComponent 1 {more}")
}

/// **An image of one colour under a mask is the mask painted in that colour**
/// (8.9.6.2, 8.9.6.3), drawn at its size, larger, and smaller, where each
/// pixel's share of the mask is its area.
#[test]
fn an_image_of_one_colour_under_a_mask_is_the_mask_in_that_colour() {
    let bits = packed(40, |x, y| (x * x + y * 3) % 7 < 3);
    let mask = stencil(40, "");
    let keys = format!("{ONE_RED} /Mask 6 0 R");
    for side in [16, 40, 80, 100] {
        let masked = render(&whole(side, &[(&keys, &RED), (&mask, &bits)]));
        let painted = format!("q 1 0 0 rg {side} 0 0 {side} 0 0 cm /Im0 Do Q");
        let painted = render(&page(side, &painted, &[(&mask, &bits)]));
        for y in 0..side {
            for x in 0..side {
                let (one, other) = (pixel(&masked, x, y), pixel(&painted, x, y));
                let apart = (0..3).any(|c| one[c].abs_diff(other[c]) > 1);
                assert!(!apart, "{side}: ({x}, {y}) is {one:?} and {other:?}");
            }
        }
    }
}

/// **A mask that hides nothing leaves its image as it draws without one**,
/// each sample over its own part of the page: the sides dividing, and an
/// image of three samples a side under a mask of four, whose edges then stand
/// within half a sample of the mask's.
#[test]
fn a_mask_that_hides_nothing_leaves_the_image_as_it_is() {
    let samples = |side: u32| -> Vec<u8> {
        (0..side * side)
            .flat_map(|at| [at * 20, 255 - at * 13, at * at].map(|v| v as u8))
            .collect()
    };
    for (own, over) in [(2u32, 4u32), (4, 4), (4, 2), (3, 12), (3, 4)] {
        let data = samples(own);
        let keys = format!("/Width {own} /Height {own} /ColorSpace /DeviceRGB /BitsPerComponent 8");
        let mask = stencil(over, "");
        let nothing = packed(over, |_, _| false);
        let bare = render(&whole(24, &[(&keys, &data)]));
        let under = format!("{keys} /Mask 6 0 R");
        let masked = render(&whole(24, &[(&under, &data), (&mask, &nothing)]));
        // Half a sample of the finer grid, where the sides do not divide.
        let slack = if over % own == 0 || own % over == 0 {
            0
        } else {
            24 / over / 2
        };
        for y in 0..24u32 {
            for x in 0..24u32 {
                let near = (y.saturating_sub(slack)..=(y + slack).min(23)).any(|y| {
                    (x.saturating_sub(slack)..=(x + slack).min(23))
                        .any(|x| pixel(&bare, x, y) == pixel(&masked, x, y))
                });
                assert!(near, "{own} under {over}: pixel ({x}, {y})");
            }
        }
    }
}

/// **The two meet on the finer of them along each side**: a column of eight
/// colours under a mask of one row of eight shows its own colour in every row
/// that a column of the mask lets through.
#[test]
fn a_tall_image_and_a_wide_mask_are_each_as_fine_as_they_are() {
    let rows: Vec<u8> = (0..8u8)
        .flat_map(|at| [at * 30, 0, 255 - at * 30])
        .collect();
    let tall = "/Width 1 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Mask 6 0 R";
    let wide = "/Width 8 /Height 1 /ImageMask true /BitsPerComponent 1";
    let bitmap = render(&whole(8, &[(tall, &rows), (wide, &[0b0110_1001])]));
    assert_eq!(bitmap.warnings, []);
    for y in 0..8 {
        for x in 0..8 {
            let want = match 0b0110_1001 & (0x80 >> x) {
                0 => [y as u8 * 30, 0, 255 - y as u8 * 30],
                _ => WHITE,
            };
            assert_eq!(pixel(&bitmap, x, y), want, "({x}, {y})");
        }
    }
}

/// A JP2 file of `side` by `side` pixels whose `samples` are red, green, blue
/// and how opaque each is (T.800 I.5.3.6).
fn translucent(side: u32, samples: &[u8]) -> Vec<u8> {
    let codestream = jpx_encode(
        &JpxSource {
            width: side,
            height: side,
            components: 4,
            precision: 8,
            signed: false,
            colour: JpxColour::Unstated,
            stride: side as usize * 4,
            data: samples,
        },
        &JpxOptions::default(),
    )
    .expect("a codestream");
    let boxed = |kind: &[u8; 4], body: &[u8]| {
        let length = (body.len() as u32 + 8).to_be_bytes();
        [&length[..], kind, body].concat()
    };
    let sides = [side.to_be_bytes(), side.to_be_bytes()].concat();
    let channels = [4u16, 0, 0, 1, 1, 0, 2, 2, 0, 3, 3, 1, 0].map(u16::to_be_bytes);
    let header = [
        boxed(b"ihdr", &[&sides[..], &[0, 4, 7, 7, 0, 0]].concat()),
        boxed(b"colr", &[1, 0, 0, 0, 0, 0, 16]),
        boxed(b"cdef", &channels.concat()),
    ];
    [
        boxed(b"jP  ", &[0x0D, 0x0A, 0x87, 0x0A]),
        boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
        boxed(b"jp2h", &header.concat()),
        boxed(b"jp2c", &codestream),
    ]
    .concat()
}

/// **The opacity a codestream brings is a soft mask** (Table 89,
/// `/SMaskInData`), which overrides a `/Mask` as one of its own does
/// (11.6.4.3): of red pixels whose left half is opaque, that half is drawn
/// under a stencil that hides all of it. Where it is not used the stencil is
/// the image's mask.
#[test]
fn a_codestream_s_own_opacity_overrides_the_mask() {
    let samples: Vec<u8> = (0..64)
        .flat_map(|at| [255, 0, 0, if at % 8 < 4 { 255 } else { 0 }])
        .collect();
    let coded = translucent(8, &samples);
    let hides = (stencil(8, ""), packed(8, |_, _| true));
    for (used, left) in [(1, RED), (0, WHITE)] {
        let keys = format!("/Width 8 /Height 8 /Filter /JPXDecode /SMaskInData {used} /Mask 6 0 R");
        let bitmap = render(&whole(8, &[(&keys, &coded), (&hides.0, &hides.1)]));
        assert_eq!(bitmap.warnings, []);
        for y in 0..8 {
            assert_eq!(pixel(&bitmap, 1, y), left, "used {used}, row {y}");
            assert_eq!(pixel(&bitmap, 6, y), WHITE, "used {used}, row {y}");
        }
    }
}

/// `count` values of `bits` bits, spread over all that so many hold.
fn spread(count: usize, bits: u32) -> Vec<u32> {
    let value = |at: usize| (at as u32 * 40_503) >> 3 & ((1 << bits) - 1);
    (0..count).map(value).collect()
}

/// `values` of `components` a pixel and of `bits` bits each, sixteen pixels a
/// row, as a lossless codestream.
fn codestream(values: &[u32], components: u16, bits: u8) -> Vec<u8> {
    let wide = bits > 8;
    let bytes = |value: &u32| match wide {
        true => (*value as u16).to_be_bytes().to_vec(),
        false => vec![*value as u8],
    };
    let data: Vec<u8> = values.iter().flat_map(bytes).collect();
    let source = JpxSource {
        width: 16,
        height: 16,
        components,
        precision: bits,
        signed: false,
        colour: JpxColour::Unstated,
        stride: 16 * usize::from(components) * if wide { 2 } else { 1 },
        data: &data,
    };
    jpx_encode(&source, &JpxOptions::default()).expect("a codestream")
}

/// `values` of a component or three a pixel, sixteen pixels a row, as a JPEG;
/// and what its filter delivers of them.
fn jpeg(values: &[u32], colour: JpegSourceColour) -> (Vec<u8>, Vec<u32>) {
    let data: Vec<u8> = values.iter().map(|value| *value as u8).collect();
    let source = JpegSource {
        width: 16,
        height: 16,
        colour,
        stride: 16 * usize::from(colour.components()),
        data: &data,
    };
    let coded = jpeg_encode(&source, &JpegOptions::default()).expect("a JPEG");
    let read = jpeg_decode(&coded, 1 << 20).expect("it decodes");
    (coded, read.data.into_iter().map(u32::from).collect())
}

/// **A colour key masks what a codec holds** (8.9.6.4): a pixel each of whose
/// samples is in the range of its component shows the page, and every other is
/// drawn as without a key. A sample is what a JPEG's filter delivers, of eight
/// bits whatever its frame has (Table 89), and what a codestream was coded
/// with, at its own depth; and it is that before `/Decode`, and an index where
/// it chooses a colour. The listing gives the ranges over the samples it lists.
#[test]
fn a_colour_key_masks_what_a_codec_holds() {
    let grey = spread(256, 8);
    let (tones, tones_read) = jpeg(&grey, JpegSourceColour::Gray);
    let (photo, photo_read) = jpeg(&spread(768, 8), JpegSourceColour::Rgb);
    let of_depth = |components: u16, bits: u8| {
        let values = spread(256 * usize::from(components), u32::from(bits));
        (codestream(&values, components, bits), values)
    };
    let (rgb, rgb_read) = of_depth(3, 8);
    let (four, four_read) = of_depth(1, 4);
    let (six, six_read) = of_depth(3, 6);
    let (twelve, twelve_read) = of_depth(3, 12);
    let (sixteen, sixteen_read) = of_depth(1, 16);
    let (inks, inks_read) = of_depth(4, 8);
    let palette = |entries: u32| {
        let colour = |at: u32| format!("{:06X}", (at * 0x0F_35_71) & 0xFF_FF_FF);
        let colours: String = (0..entries).map(colour).collect();
        format!("[/Indexed /DeviceRGB {} <{colours}>]", entries - 1)
    };
    let (many, few) = (palette(256), palette(16));
    let lab = "[/Lab << /WhitePoint [0.9505 1 1.089] /Range [-90 90 -90 90] >>]";
    let (dct, jpx) = ("/DCTDecode", "/JPXDecode");
    type Case<'a> = (
        &'a str,
        &'a str,
        String,
        &'a [u8],
        &'a [u32],
        &'a [(u32, u32)],
    );
    let space = |name: &str| format!("/ColorSpace {name}");
    let cases: [Case<'_>; 12] = [
        (
            "a grey JPEG",
            dct,
            space("/DeviceGray"),
            &tones,
            &tones_read,
            &[(60, 170)],
        ),
        (
            "a grey JPEG turned over",
            dct,
            space("/DeviceGray /Decode [1 0]"),
            &tones,
            &tones_read,
            &[(0, 90)],
        ),
        (
            "a JPEG of indices",
            dct,
            space(&many),
            &tones,
            &tones_read,
            &[(100, 255)],
        ),
        (
            "a colour JPEG",
            dct,
            space("/DeviceRGB"),
            &photo,
            &photo_read,
            &[(30, 200), (0, 255), (90, 255)],
        ),
        (
            "a codestream",
            jpx,
            space("/DeviceRGB"),
            &rgb,
            &rgb_read,
            &[(30, 200), (0, 255), (90, 255)],
        ),
        (
            "a codestream that names no space",
            jpx,
            String::new(),
            &rgb,
            &rgb_read,
            &[(0, 128), (0, 128), (0, 255)],
        ),
        (
            "a codestream of four bits",
            jpx,
            space("/DeviceGray"),
            &four,
            &four_read,
            &[(3, 9)],
        ),
        (
            "a codestream of four-bit indices",
            jpx,
            space(&few),
            &four,
            &four_read,
            &[(5, 15)],
        ),
        (
            "a codestream of six bits",
            jpx,
            space("/DeviceRGB"),
            &six,
            &six_read,
            &[(7, 50), (0, 40), (11, 63)],
        ),
        (
            "a codestream of twelve bits",
            jpx,
            space(lab),
            &twelve,
            &twelve_read,
            &[(300, 3_000), (0, 4_095), (1, 4_000)],
        ),
        (
            "a codestream of sixteen bits",
            jpx,
            space("/DeviceGray"),
            &sixteen,
            &sixteen_read,
            &[(257, 40_000)],
        ),
        (
            "a codestream of inks",
            jpx,
            space("/DeviceCMYK"),
            &inks,
            &inks_read,
            &[(0, 200), (30, 255), (0, 255), (20, 220)],
        ),
    ];
    for (what, filter, entries, data, samples, ranges) in cases {
        let keys = format!("/Width 16 /Height 16 /BitsPerComponent 8 /Filter {filter} {entries}");
        let stated: Vec<String> = ranges
            .iter()
            .map(|at| format!("{} {}", at.0, at.1))
            .collect();
        let keyed = format!("{keys} /Mask [{}]", stated.join(" "));
        let bare = render(&whole(16, &[(&keys, data)]));
        let is_masked: Vec<bool> = samples
            .chunks(ranges.len())
            .map(|pixel| {
                let mut values = pixel.iter().zip(ranges);
                values.all(|(value, (first, last))| first <= value && value <= last)
            })
            .collect();
        let count = is_masked.iter().filter(|is_masked| **is_masked).count();
        assert!((40..216).contains(&count), "{what}: {count} of 256");
        let bytes = whole(16, &[(&keyed, data)]);
        let bitmap = render(&bytes);
        assert_eq!(bitmap.warnings, [], "{what}");
        for (at, is_masked) in (0u32..).zip(&is_masked) {
            let (x, y) = (at % 16, at / 16);
            let want = if *is_masked {
                WHITE
            } else {
                pixel(&bare, x, y)
            };
            assert_eq!(pixel(&bitmap, x, y), want, "{what}: ({x}, {y})");
        }

        let document = Document::open(bytes).expect("it opens");
        let listed = document.page(0).expect("a page").images();
        let image = listed.first().expect("an image");
        let Some(ImageMask::ColorKey(listed)) = &image.mask else {
            panic!("{what}: {:?}", image.mask);
        };
        let bytes = usize::from(image.bits_per_component / 8);
        let of_listing = image.samples.chunks(bytes * ranges.len()).map(|pixel| {
            let mut values = pixel.chunks(bytes).zip(listed);
            values.all(|(value, (first, last))| {
                let value = value
                    .iter()
                    .fold(0, |sum, byte| sum << 8 | u32::from(*byte));
                (*first..=*last).contains(&value)
            })
        });
        assert_eq!(
            of_listing.collect::<Vec<_>>(),
            is_masked,
            "{what}: as listed"
        );
    }

    // The byte that a frame of twelve bits comes to is 128 at every sample.
    let deep = twelve_bit_jpeg();
    for (key, want) in [
        ("128 128", WHITE),
        ("129 255", [128; 3]),
        ("0 127", [128; 3]),
    ] {
        let keys = format!(
            "/Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode \
             /Mask [{key}]"
        );
        let bitmap = render(&whole(8, &[(&keys, &deep)]));
        assert_eq!(pixel(&bitmap, 3, 3), want, "{key}");
    }
}

/// **A colour key that is not the image's masks nothing** (8.9.6.4), whatever
/// coded it: of another number of components, of values that its depth has not,
/// or run backwards; nor does one that another mask overrides (11.6.4.3), be it
/// a soft mask or the opacity that a codestream brings.
#[test]
fn a_colour_key_that_does_not_apply_masks_nothing() {
    let red: Vec<u32> = [255, 0, 0].repeat(256);
    let (photo, _) = jpeg(&red, JpegSourceColour::Rgb);
    let whole_range = "/Mask [0 255 0 255 0 255]";
    let of_four = codestream(&[15, 0, 0].repeat(256), 3, 4);
    let own = translucent(16, &[255, 0, 0, 255].repeat(256));
    let shows = "/Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8";
    let sides = "/Width 16 /Height 16 /ColorSpace /DeviceRGB /BitsPerComponent 8";
    let (dct, jpx) = ("/Filter /DCTDecode", "/Filter /JPXDecode");
    for (what, entries, data, is_masked) in [
        ("a JPEG", format!("{dct} {whole_range}"), &photo, true),
        (
            "one component's",
            format!("{dct} /Mask [0 255]"),
            &photo,
            false,
        ),
        (
            "past a JPEG's eight bits",
            format!("{dct} /Mask [0 256 0 255 0 255]"),
            &photo,
            false,
        ),
        (
            "run backwards",
            format!("{dct} /Mask [255 0 0 255 0 255]"),
            &photo,
            false,
        ),
        (
            "under a soft mask",
            format!("{dct} {whole_range} /SMask 6 0 R"),
            &photo,
            false,
        ),
        (
            "of four bits",
            format!("{jpx} /Mask [0 15 0 15 0 15]"),
            &of_four,
            true,
        ),
        (
            "past the four bits a codestream has",
            format!("{jpx} {whole_range}"),
            &of_four,
            false,
        ),
        (
            "a codestream's under a soft mask",
            format!("{jpx} /Mask [0 15 0 15 0 15] /SMask 6 0 R"),
            &of_four,
            false,
        ),
        (
            "under an opacity of its own",
            format!("{jpx} /SMaskInData 1 {whole_range}"),
            &own,
            false,
        ),
        (
            "beside one that is not used",
            format!("{jpx} {whole_range}"),
            &own,
            true,
        ),
    ] {
        let keys = format!("{sides} {entries}");
        let bitmap = render(&whole(16, &[(&keys, data), (shows, &[255])]));
        assert_eq!(bitmap.warnings, [], "{what}");
        let [red, green, blue] = pixel(&bitmap, 7, 9);
        let is_red = red >= 253 && green <= 2 && blue <= 2;
        let want = if is_masked {
            WHITE == [red, green, blue]
        } else {
            is_red
        };
        assert!(want, "{what}: {:?}", [red, green, blue]);
    }
}

/// **A soft mask finer than its image keeps every value it has**: one black
/// sample under sixty-four opacities is their inverse on the white page, to
/// the rounding of the composite.
#[test]
fn a_soft_mask_finer_than_its_image_keeps_every_value() {
    let opacity: Vec<u8> = (0..64u32).map(|at| (at * 4 + 1) as u8).collect();
    let black = "/Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R";
    let mask = "/Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8";
    let bitmap = render(&whole(16, &[(black, &[0]), (mask, &opacity)]));
    for y in 0..16 {
        for x in 0..16 {
            let want = 255 - opacity[(y / 2 * 8 + x / 2) as usize];
            let got = pixel(&bitmap, x, y)[0];
            assert!(got.abs_diff(want) <= 1, "({x}, {y}): {got} for {want}");
        }
    }
}

/// **An image drawn without the mask it names says so** (ruling 10), at every
/// render, the ones the cache serves included: a mask that will not decode, a
/// `/Mask` that is no image mask, and a soft mask that will not decode, whose
/// image is drawn through its `/Mask` of either kind instead. A reference to
/// no object names no mask (7.3.10).
#[test]
fn an_image_drawn_without_its_mask_says_so() {
    let named = |bitmap: &Bitmap| -> Vec<String> {
        let reason = |warning: &RenderWarning| match warning {
            RenderWarning::DamagedImage { name, reason } => format!("{name}: {reason}"),
            other => format!("{other:?}"),
        };
        bitmap.warnings.iter().map(reason).collect()
    };
    let hides = packed(8, |_, _| true);
    let whole_mask = stencil(8, "");
    let coded = stencil(8, "/Filter /JPXDecode");
    let grey = "/Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1";
    let empty = "/Width 0 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8";
    for (own, second, want, said, what) in [
        (
            "/Mask 6 0 R",
            coded.as_str(),
            RED,
            true,
            "a mask that will not decode",
        ),
        (
            "/Mask 6 0 R",
            grey,
            RED,
            true,
            "an image that is no image mask",
        ),
        (
            "/SMask 6 0 R",
            empty,
            RED,
            true,
            "a soft mask of no samples",
        ),
        (
            "/SMask 6 0 R /Mask 7 0 R",
            empty,
            WHITE,
            true,
            "with a mask beside it",
        ),
        (
            "/SMask 6 0 R /Mask [255 255 0 0 0 0]",
            empty,
            WHITE,
            true,
            "with a colour key beside it",
        ),
        ("/Mask 9 0 R", grey, RED, false, "a reference to no object"),
        (
            "/SMask 9 0 R",
            grey,
            RED,
            false,
            "a soft mask that is no object",
        ),
    ] {
        let keys = format!("{ONE_RED} {own}");
        let bytes = whole(8, &[(&keys, &RED), (second, &hides), (&whole_mask, &hides)]);
        let document = Document::open(bytes).expect("it opens");
        let page = document.page(0).expect("a page");
        let expected: Vec<String> = said
            .then(|| "Im0: mask-not-applied".to_string())
            .into_iter()
            .collect();
        for time in ["first", "second"] {
            let bitmap = page.render(&RenderOptions::default());
            assert_eq!(pixel(&bitmap, 4, 4), want, "{what}, {time}");
            assert_eq!(named(&bitmap), expected, "{what}, {time}");
        }
    }
}

/// **Part of a page is that part of the page** (ruling 5), an image under a
/// finer mask in it drawn turned and at a size its samples do not divide.
#[test]
fn a_region_over_a_masked_image_is_the_page_s() {
    let bits = packed(37, |x, y| (x * 5 + y * y) % 11 < 5);
    let mask = stencil(37, "");
    let samples: Vec<u8> = (0..5 * 5 * 3u32).map(|at| (at * 53) as u8).collect();
    let keys = "/Width 5 /Height 5 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Mask 6 0 R";
    let bytes = page(
        60,
        "q 41 12 -9 44 12 3 cm /Im0 Do Q",
        &[(keys, &samples), (&mask, &bits)],
    );
    let all = render(&bytes);
    for (left, top, width, height) in [(0, 0, 30, 30), (17, 9, 25, 40), (31, 31, 1, 1)] {
        let part = render_with(
            &bytes,
            &RenderOptions {
                region: Some(PixelRegion::new(left, top, width, height)),
                ..RenderOptions::default()
            },
        );
        for y in 0..height {
            for x in 0..width {
                assert_eq!(
                    pixel(&part, x, y),
                    pixel(&all, left + x, top + y),
                    "({x}, {y}) of {width} by {height} at ({left}, {top})"
                );
            }
        }
    }
}

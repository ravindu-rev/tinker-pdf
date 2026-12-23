//! The colours of a JPEG 2000 image whose dictionary names no space (ISO 32000-1, 7.4.9): what
//! its file states of them (T.800 I.5.3.3, T.801 M.11.7), the best of it that is drawn in.
//!
//! Each is held to samples worked out here from the equations of the documents that define the
//! space, or to the same samples written as a plain image in a space that a PDF names.

mod icc_support;

use icc_support::{gamma_tag, icc_profile, rgb_profile, xyz_tag};
use tinker_pdf::{Bitmap, Document, RenderOptions, RenderWarning};
use tinker_pdf_filters::{jpx_encode, JpxColour, JpxOptions, JpxSource};

/// The sides of every image here.
const SIDE: u32 = 4;

/// The samples of an image that is `pixel` all over.
fn flat(pixel: &[u8]) -> Vec<u8> {
    pixel.repeat((SIDE * SIDE) as usize)
}

/// An image of `components` values a pixel, no two of its pixels alike.
fn mixed(components: usize) -> Vec<u8> {
    let count = components * (SIDE * SIDE) as usize;
    (0..count).map(|at| (at * 37 % 251) as u8).collect()
}

/// `samples` of `components` values of `depth` bits a pixel, coded without loss.
fn coded(samples: &[u8], components: u16, depth: u8) -> Vec<u8> {
    let bytes = usize::from(depth.div_ceil(8));
    let source = JpxSource {
        width: SIDE,
        height: SIDE,
        components,
        precision: depth,
        signed: false,
        colour: JpxColour::Unstated,
        stride: SIDE as usize * usize::from(components) * bytes,
        data: samples,
    };
    jpx_encode(&source, &JpxOptions::default()).expect("a codestream")
}

/// A box of a JP2 file (T.800 I.4).
fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len() + 8).expect("a small box");
    [&length.to_be_bytes()[..], kind, body].concat()
}

/// What one `colr` box holds: `method`, its precedence and its approximation, and then what the
/// method has.
fn colr((method, precedence, approximation): (u8, i8, u8), rest: &[u8]) -> Vec<u8> {
    let mut body = vec![method, precedence as u8, approximation];
    body.extend_from_slice(rest);
    boxed(b"colr", &body)
}

/// The enumerated space `number` (method 1), as the only one of its file is written.
fn enumerated(number: u32) -> Vec<u8> {
    colr((1, 0, 0), &number.to_be_bytes())
}

/// `samples`, as [`coded`], in a file that states `colours`.
fn file(samples: &[u8], components: u16, depth: u8, colours: &[Vec<u8>]) -> Vec<u8> {
    let mut ihdr = [SIDE.to_be_bytes(), SIDE.to_be_bytes()].concat();
    ihdr.extend_from_slice(&components.to_be_bytes());
    ihdr.extend_from_slice(&[depth - 1, 7, 0, 0]);
    let header = [boxed(b"ihdr", &ihdr), colours.concat()].concat();
    let mut file = boxed(b"jP  ", &[0x0D, 0x0A, 0x87, 0x0A]);
    file.extend(boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "));
    file.extend(boxed(b"jp2h", &header));
    file.extend(boxed(b"jp2c", &coded(samples, components, depth)));
    file
}

/// A document of one page that `content` draws, and that has the image XObject `/Im0` of `keys`
/// over `data`, and `profile` as its object 6.
fn document(content: &str, keys: &str, data: &[u8], profile: &[u8]) -> Vec<u8> {
    let stream = |number: u32, keys: &str, data: &[u8]| {
        let head = format!(
            "{number} 0 obj\n<< {keys} /Length {} >>\nstream\n",
            data.len()
        );
        [head.as_bytes(), data, b"\nendstream\nendobj\n"].concat()
    };
    let image = format!("/Type /XObject /Subtype /Image /Width {SIDE} /Height {SIDE} {keys}");
    [
        &b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 8 8]\n\
   /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n"[..],
        &stream(4, "", content.as_bytes()),
        &stream(5, &image, data),
        &stream(6, "/N 3", profile),
        b"trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
    ]
    .concat()
}

fn rendered(document: Vec<u8>) -> Bitmap {
    let document = Document::open(document).expect("it opens");
    let page = document.page(0).expect("a page");
    page.render(&RenderOptions::default())
}

/// The page that an image of `keys` over `data` covers.
fn drawn(keys: &str, data: &[u8]) -> Bitmap {
    rendered(document(
        "8 0 0 8 0 0 cm /Im0 Do",
        keys,
        data,
        &rgb_profile(),
    ))
}

/// The page that a JPEG 2000 `file` covers whose dictionary names no space.
fn drawn_file(file: &[u8]) -> Bitmap {
    drawn("/Filter /JPXDecode", file)
}

/// The page that plain `samples` of eight bits cover, in `space`.
fn drawn_in(space: &str, samples: &[u8]) -> Bitmap {
    drawn(&format!("/BitsPerComponent 8 /ColorSpace {space}"), samples)
}

/// That `file` is drawn as `twin` is, which is not blank, with nothing said.
#[track_caller]
fn same(what: &str, file: &Bitmap, twin: &Bitmap) {
    assert!(file.warnings.is_empty(), "{what}: {:?}", file.warnings);
    assert!(file.data == twin.data, "{what}");
    assert!(twin.data.iter().any(|byte| *byte != 255), "{what}");
}

/// A luminance and two differences of colour are drawn as the red, green and blue that they were
/// made of: (200, 100, 50) in each, but that the green of a narrow range rounds to 101.
///
/// By BT.601-5, 3.5.1, of the whole range: Y = 0.299 x 200 + 0.587 x 100 + 0.114 x 50 = 124.2,
/// Cb = 0.5 / 0.886 x (50 - 124.2) + 128 = 86.1, Cr = 0.5 / 0.701 x (200 - 124.2) + 128 = 182.1.
/// Of the narrow one (3.5.3), of the same Y / 255 = 0.4871: 219 x 0.4871 + 16 = 122.7,
/// 224 x 0.5643 x -0.2910 + 128 = 91.2 and 224 x 0.7133 x 0.2973 + 128 = 175.5. By BT.709-3, 4.2:
/// Y = 0.2126 x 0.7843 + 0.7152 x 0.3922 + 0.0722 x 0.1961 = 0.4614, whose sample is 117.0, and
/// with 0.5389 and 0.6350 the others are 96.0 and 173.9.
#[test]
fn a_luminance_and_two_differences_are_drawn_as_the_colours_they_give() {
    let (whole, narrow) = ([124, 86, 182], [123, 91, 175]);
    for (number, coded, light) in [
        (18, whole, [200, 100, 50]),
        (3, whole, [200, 100, 50]),
        (1, narrow, [200, 101, 50]),
        (4, narrow, [200, 101, 50]),
        (23, narrow, [200, 101, 50]),
        (22, [117, 96, 174], [200, 100, 50]),
    ] {
        let own = file(&flat(&coded), 3, 8, &[enumerated(number)]);
        let twin = drawn_in("/DeviceRGB", &flat(&light));
        same(&format!("EnumCS {number}"), &drawn_file(&own), &twin);
    }
    // Of twelve bits, for the same colour: 4095 x 0.4871 = 1994.5, 4095 x 0.5643 x -0.2910
    // + 2048 = 1375.5 and 4095 x 0.7133 x 0.2973 + 2048 = 2916.2.
    let deep = [1995u16, 1376, 2916].map(u16::to_be_bytes).concat();
    let own = file(&flat(&deep), 3, 12, &[enumerated(18)]);
    let twin = drawn_in("/DeviceRGB", &flat(&[200, 100, 50]));
    same("twelve bits", &drawn_file(&own), &twin);
}

/// Inks are drawn as DeviceCMYK draws them: with no black where there is none, and as what a
/// luminance leaves of them where they are coded by one (T.801, Table M.25). What is left of the
/// light of [`a_luminance_and_two_differences_are_drawn_as_the_colours_they_give`]'s samples is
/// 199.7, 99.9 and 49.6, so the inks are 55, 155 and 205.
#[test]
fn inks_are_drawn_as_a_pdfs_are() {
    let twin = |pixel: [u8; 4]| drawn_in("/DeviceCMYK", &flat(&pixel));
    let inks = file(&flat(&[55, 155, 205]), 3, 8, &[enumerated(11)]);
    same("CMY", &drawn_file(&inks), &twin([55, 155, 205, 0]));
    let coded = file(&flat(&[124, 86, 182, 30]), 4, 8, &[enumerated(13)]);
    same("YCCK", &drawn_file(&coded), &twin([55, 155, 205, 30]));
    let samples = mixed(4);
    let plain = file(&samples, 4, 8, &[enumerated(12)]);
    let twin = drawn_in("/DeviceCMYK", &samples);
    same("CMYK", &drawn_file(&plain), &twin);
}

/// One channel is grey, or of two levels, either of which may be the white one.
#[test]
fn one_channel_is_grey_or_of_two_levels() {
    let samples = mixed(1);
    let grey = file(&samples, 1, 8, &[enumerated(17)]);
    let twin = drawn_in("/DeviceGray", &samples);
    same("greyscale", &drawn_file(&grey), &twin);

    let levels: Vec<u8> = mixed(1).iter().map(|value| value % 2).collect();
    for (number, light) in [(0, [255, 0]), (15, [0, 255])] {
        let own = file(&levels, 1, 1, &[enumerated(number)]);
        let shown = levels.iter().map(|level| light[usize::from(*level)]);
        let twin = drawn_in("/DeviceGray", &shown.collect::<Vec<u8>>());
        same(&format!("EnumCS {number}"), &drawn_file(&own), &twin);
    }
}

/// CIELab reads its samples through the ranges and offsets that stand behind its number, or
/// through T.801's own where none do (M.11.7.4.1): of eight bits 100 and 0, 170 and 128, and 200
/// and 96, by which the least and the most of a* are -128 x 170 / 255 and 127 x 170 / 255, and
/// those of b* are -96 x 200 / 255 and 159 x 200 / 255.
#[test]
fn cielab_is_read_through_its_ranges_and_offsets() {
    let parameters = |numbers: [u32; 6]| {
        let mut colour = 14u32.to_be_bytes().to_vec();
        colour.extend(numbers.iter().flat_map(|number| number.to_be_bytes()));
        // The illuminant, D50.
        colour.extend_from_slice(&0x0044_3530u32.to_be_bytes());
        colr((1, 0, 0), &colour)
    };
    let space =
        |range: &str| format!("[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [{range}] >>]");
    let samples = mixed(3);
    let twin = drawn_in(
        &space("-85.33333333 84.66666667 -75.29411765 124.70588235"),
        &samples,
    );
    for (what, colour) in [
        ("by itself", enumerated(14)),
        (
            "with those written",
            parameters([100, 0, 170, 128, 200, 96]),
        ),
    ] {
        let own = file(&samples, 3, 8, &[colour]);
        same(what, &drawn_file(&own), &twin);
    }
    let own = file(&samples, 3, 8, &[parameters([100, 0, 255, 128, 255, 100])]);
    let twin = drawn_in(&space("-128 127 -100 155"), &samples);
    same("with others", &drawn_file(&own), &twin);
}

/// A profile that a file holds is what an ICCBased space of it is, in the intent of each draw.
#[test]
fn a_files_profile_is_what_an_icc_based_space_of_it_is() {
    let samples = mixed(3);
    // Under a white of its own, whose colours an absolute intent keeps apart.
    let profile = icc_profile(
        b"mntr",
        b"RGB ",
        &[
            (*b"rXYZ", xyz_tag(0.436_065, 0.222_488, 0.013_916)),
            (*b"gXYZ", xyz_tag(0.385_147, 0.716_873, 0.097_076)),
            (*b"bXYZ", xyz_tag(0.143_066, 0.060_607, 0.714_096)),
            (*b"rTRC", gamma_tag(1.8)),
            (*b"gTRC", gamma_tag(1.8)),
            (*b"bTRC", gamma_tag(1.8)),
            (*b"wtpt", xyz_tag(0.85, 0.9, 0.6)),
        ],
    );
    let content = "/RelativeColorimetric ri q 8 0 0 4 0 4 cm /Im0 Do Q\n\
                   /AbsoluteColorimetric ri q 8 0 0 4 0 0 cm /Im0 Do Q";
    let named = "/BitsPerComponent 8 /ColorSpace [/ICCBased 6 0 R]";
    let twin = rendered(document(content, named, &samples, &profile));
    let row = 8 * 4;
    assert_ne!(
        twin.data[..row],
        twin.data[4 * row..5 * row],
        "the intents differ"
    );
    for method in [2, 3] {
        let own = file(&samples, 3, 8, &[colr((method, 0, 1), &profile)]);
        let own = rendered(document(content, "/Filter /JPXDecode", &own, &[]));
        same(&format!("method {method}"), &own, &twin);
    }
}

/// Of several specifications the one of the highest precedence is used, of those the best
/// approximation, and of those the first; and one that is not drawn in gives way to the next.
#[test]
fn the_best_specification_that_is_drawn_in_is_used() {
    let coded = [124, 86, 182];
    let as_they_are = drawn_in("/DeviceRGB", &flat(&coded));
    let by_luminance = drawn_in("/DeviceRGB", &flat(&[200, 100, 50]));
    let (rgb, ycc) = (16u32.to_be_bytes(), 18u32.to_be_bytes());
    // The space of ROMM RGB, which is not drawn in.
    let romm = 21u32.to_be_bytes();
    let vendor = [7; 16];
    for (what, colours, twin) in [
        (
            "the first of two alike",
            vec![colr((1, 0, 0), &ycc), colr((1, 0, 0), &rgb)],
            &by_luminance,
        ),
        (
            "the higher precedence",
            vec![colr((1, -1, 1), &rgb), colr((1, 1, 4), &ycc)],
            &by_luminance,
        ),
        (
            "the better approximation",
            vec![colr((1, 0, 3), &ycc), colr((1, 0, 2), &rgb)],
            &as_they_are,
        ),
        (
            "one that says how good it is before one that does not",
            vec![colr((1, 0, 0), &rgb), colr((1, 0, 4), &ycc)],
            &by_luminance,
        ),
        (
            "the next below a space that is not drawn in, a vendor's and a broken profile",
            vec![
                colr((1, 3, 1), &romm),
                colr((4, 2, 1), &vendor),
                colr((2, 1, 1), b"no profile"),
                colr((1, 0, 1), &ycc),
            ],
            &by_luminance,
        ),
        (
            "none of three components for a grey profile",
            vec![
                colr((2, 1, 1), &icc_support::grey_profile()),
                colr((1, 0, 1), &ycc),
            ],
            &by_luminance,
        ),
    ] {
        let own = file(&flat(&coded), 3, 8, &colours);
        same(what, &drawn_file(&own), twin);
    }
}

/// Where a file states no colours that are drawn in, the device space of as many components is
/// used, and it is said; where it states none at all, nothing is.
#[test]
fn colours_that_are_not_drawn_in_are_said() {
    let samples = mixed(3);
    let twin = drawn_in("/DeviceRGB", &samples);
    for (what, colours) in [
        ("ROMM RGB", enumerated(21)),
        ("a method of its own", colr((9, 0, 1), &[1, 2, 3])),
        ("a box cut short", colr((1, 0, 0), &[0, 0])),
        ("inks for three components", enumerated(12)),
    ] {
        let page = drawn_file(&file(&samples, 3, 8, &[colours]));
        assert!(page.data == twin.data, "{what}");
        let said = [RenderWarning::DamagedImage {
            name: "Im0".to_string(),
            reason: "colour-not-read".to_string(),
        }];
        assert_eq!(page.warnings, said, "{what}");
    }
    same("no box", &drawn_file(&file(&samples, 3, 8, &[])), &twin);
    let bare = coded(&samples, 3, 8);
    same("no file", &drawn_file(&bare), &twin);
}

/// The file's colours are read for nothing where the dictionary names a space (7.4.9).
#[test]
fn a_named_space_leaves_the_files_colours_unread() {
    let samples = mixed(3);
    let twin = drawn_in("/DeviceRGB", &samples);
    for number in [18, 21, 99] {
        let own = file(&samples, 3, 8, &[enumerated(number)]);
        let page = drawn("/Filter /JPXDecode /ColorSpace /DeviceRGB", &own);
        same(&format!("EnumCS {number}"), &page, &twin);
    }
}

/// One channel of one bit is an image mask's (7.4.9), to which `/Decode` applies as it does to a
/// stream's samples; more of either is none, and is said.
#[test]
fn one_channel_of_one_bit_is_a_mask() {
    let levels: Vec<u8> = mixed(1).iter().map(|value| value % 2).collect();
    let mut packed = vec![0u8; SIDE as usize];
    for (at, level) in levels.iter().enumerate() {
        packed[at / 4] |= level << (7 - at % 4);
    }
    let content = "1 0 0 rg 8 0 0 8 0 0 cm /Im0 Do";
    for decode in ["", "/Decode [0 1]", "/Decode [1 0]"] {
        let keys = format!("/ImageMask true {decode}");
        let twin = rendered(document(content, &keys, &packed, &[]));
        let own = file(&levels, 1, 1, &[enumerated(15)]);
        let keys = format!("{keys} /Filter /JPXDecode");
        let own = rendered(document(content, &keys, &own, &[]));
        same(decode, &own, &twin);
    }
    for (samples, components, depth) in [(mixed(1), 1, 8), (vec![1; 3 * 16], 3, 1)] {
        let own = file(&samples, components, depth, &[]);
        let keys = "/ImageMask true /Filter /JPXDecode";
        let page = rendered(document(content, keys, &own, &[]));
        let is_said = |warning: &RenderWarning| {
            matches!(warning, RenderWarning::UnsupportedImage { codec, .. }
                if codec == "JPXDecode with /ImageMask")
        };
        assert!(page.warnings.iter().any(is_said), "{:?}", page.warnings);
    }
}

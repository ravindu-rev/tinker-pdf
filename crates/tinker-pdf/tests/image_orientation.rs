//! **Which way up a picture is shown, and at what resolution**: what a
//! photograph's Exif, a TIFF's tags and a JPEG XR's container say of where its
//! first row and column go, on the page the picture is drawn on, and what each
//! format says of its samples to an inch, as it is reported.
//!
//! The answer to every test here is the tag's own words (TIFF 6.0 p.36): the
//! side of the picture that row 0 is, and the side that column 0 is. [`upright`]
//! puts each sample where those words put it, and what is drawn is held to that
//! pixel for pixel, so nothing here asks the engine which way it turns.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod render_support;
mod written_support;
mod xps_support;

use tinker_pdf::{
    picture_shown, Bitmap, Document, ImageResolution, LengthUnit, OpenOptions, RenderOptions,
};
use tinker_pdf_filters::{
    crc32, jpeg_encode, jxr_decode, JpegOptions, JpegSource, JpegSourceColour, JxrChannels, Limits,
};
use written_support::synthesised;
use xps_support::{
    archive, before_content_types, binary_part, distinct_pixels, one_page_package, rgb_png, with,
    zip, Damage, ZipFile, XPS_NS,
};

// ---- pictures ------------------------------------------------------------------

/// The sides that row 0 and column 0 are, by the tag's value.
const SIDES: [(u16, &str, &str); 8] = [
    (1, "top", "left"),
    (2, "top", "right"),
    (3, "bottom", "right"),
    (4, "bottom", "left"),
    (5, "left", "top"),
    (6, "right", "top"),
    (7, "right", "bottom"),
    (8, "left", "bottom"),
];

/// A size, and three bytes a pixel in rows from the top.
#[derive(Clone, PartialEq)]
struct Pixels {
    size: (u32, u32),
    rgb: Vec<u8>,
}

impl Pixels {
    /// A picture no two pixels of which are alike.
    fn distinct(width: u32, height: u32) -> Pixels {
        Pixels {
            size: (width, height),
            rgb: distinct_pixels(width, height),
        }
    }

    /// What of a drawing is `size` from its pixel `(left, top)`.
    fn within(bitmap: &Bitmap, (left, top): (u32, u32), size: (u32, u32)) -> Pixels {
        let mut rgb = Vec::new();
        for y in top..top + size.1 {
            for x in left..left + size.0 {
                let (r, g, b) = render_support::pixel(bitmap, x, y);
                rgb.extend_from_slice(&[r, g, b]);
            }
        }
        Pixels { size, rgb }
    }

    fn of(bitmap: &Bitmap) -> Pixels {
        Pixels::within(bitmap, (0, 0), (bitmap.width, bitmap.height))
    }

    fn png(&self) -> Vec<u8> {
        rgb_png(self.size.0, self.size.1, &self.rgb)
    }

    /// Holds this to be `other`, and says where it is not.
    fn is(&self, other: &Pixels, what: &str) {
        assert_eq!(self.size, other.size, "{what}");
        let pairs = self.rgb.chunks_exact(3).zip(other.rgb.chunks_exact(3));
        let apart = pairs.enumerate().filter(|(_, (one, other))| one != other);
        let count = apart.clone().count();
        if let Some((at, (one, other))) = apart.take(1).next() {
            let at = (at % self.size.0 as usize, at / self.size.0 as usize);
            panic!("{what}: {count} pixels apart, {one:?} at {at:?} where {other:?} is");
        }
    }
}

/// `stored` as it is shown where row 0 is its side `row` and column 0 its side
/// `column`.
fn upright(stored: &Pixels, row: &str, column: &str) -> Pixels {
    let (across, down) = stored.size;
    let size = if matches!(row, "left" | "right") {
        (down, across)
    } else {
        (across, down)
    };
    let mut rgb = Vec::with_capacity(stored.rgb.len());
    for y in 0..size.1 {
        for x in 0..size.0 {
            // How far a pixel is from the side row 0 is, is the row it is of.
            let from = |side: &str| match side {
                "top" => y,
                "bottom" => size.1 - 1 - y,
                "left" => x,
                _ => size.0 - 1 - x,
            };
            let at = ((from(row) * across + from(column)) * 3) as usize;
            rgb.extend_from_slice(&stored.rgb[at..at + 3]);
        }
    }
    Pixels { size, rgb }
}

/// A TIFF file of one field and no picture, which is what an Exif profile that
/// says an orientation and nothing else is.
fn exif(tag: u16) -> Vec<u8> {
    let mut out = b"MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    out.extend_from_slice(&tag.to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out
}

/// The format's own way of saying `tag` of `pixels`, or of saying nothing.
type Writer = fn(&Pixels, Option<u16>) -> Vec<u8>;

const FORMATS: [(&str, Writer); 4] = [
    ("a.jpg", jpeg),
    ("a.png", png),
    ("a.webp", webp),
    ("a.tif", |pixels, tag| tiff(&[(pixels, tag)])),
];

/// An `APP1` segment, ahead of all the others (Exif 4.5.4).
fn jpeg(pixels: &Pixels, tag: Option<u16>) -> Vec<u8> {
    let (width, height) = pixels.size;
    let source = JpegSource {
        width,
        height,
        colour: JpegSourceColour::Rgb,
        stride: width as usize * 3,
        data: &pixels.rgb,
    };
    let mut file = jpeg_encode(&source, &JpegOptions::default()).expect("a JPEG");
    if let Some(tag) = tag {
        let profile = [&b"Exif\0\0"[..], &exif(tag)].concat();
        let length = (2 + profile.len()) as u16;
        let segment = [&[0xFF, 0xE1][..], &length.to_be_bytes(), &profile].concat();
        file.splice(2..2, segment);
    }
    file
}

/// An `eXIf` chunk after the header.
fn png(pixels: &Pixels, tag: Option<u16>) -> Vec<u8> {
    let mut file = pixels.png();
    if let Some(tag) = tag {
        let named = [&b"eXIf"[..], &exif(tag)].concat();
        let length = (named.len() - 4) as u32;
        let check = crc32(&named).to_be_bytes();
        let chunk = [&length.to_be_bytes()[..], &named, &check].concat();
        file.splice(33..33, chunk);
    }
    file
}

/// An `EXIF` chunk in the extended format (RFC 9649 2.7). The picture is a
/// committed one, since nothing here writes the format; `pixels` is only its
/// size.
fn webp(pixels: &Pixels, tag: Option<u16>) -> Vec<u8> {
    let file = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tinker-pdf-filters/tests/images/webp/pillow-lossless-rgb-13x7.webp"),
    )
    .expect("the committed WebP");
    assert_eq!(pixels.size, (13, 7), "the size of the committed one");
    let Some(tag) = tag else {
        return file;
    };
    let chunk = |kind: &[u8; 4], data: &[u8]| {
        let mut out = [&kind[..], &(data.len() as u32).to_le_bytes(), data].concat();
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    // The flag of an Exif chunk, and the canvas less one on either side.
    let head = [0x08, 0, 0, 0, 12, 0, 0, 6, 0, 0];
    let body = [
        b"WEBP".to_vec(),
        chunk(b"VP8X", &head),
        file[12..].to_vec(),
        chunk(b"EXIF", &exif(tag)),
    ]
    .concat();
    [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
}

/// A TIFF of uncompressed RGB pictures, a directory each, with `Orientation`
/// where a tag is given for it.
fn tiff(pictures: &[(&Pixels, Option<u16>)]) -> Vec<u8> {
    let pages: Vec<_> = pictures.iter().map(|&(p, tag)| (p, tag, None)).collect();
    tiff_of(&pages)
}

/// The same, with each directory's resolution too.
fn tiff_of(pictures: &[(&Pixels, Option<u16>, Option<Stated>)]) -> Vec<u8> {
    let mut out = b"II\x2A\0".to_vec();
    let mut next = out.len();
    out.extend_from_slice(&[0; 4]);
    for (pixels, tag, resolution) in pictures {
        let strip = out.len() as u32;
        out.extend_from_slice(&pixels.rgb);
        out.resize(out.len().next_multiple_of(2), 0);
        let depths = out.len() as u32;
        out.extend_from_slice(&[8, 0, 8, 0, 8, 0]);
        let rationals = out.len() as u32;
        if let Some((x, y, _)) = resolution {
            for number in [x.0, x.1, y.0, y.1] {
                out.extend_from_slice(&number.to_le_bytes());
            }
        }
        let directory = out.len() as u32;
        out[next..next + 4].copy_from_slice(&directory.to_le_bytes());
        let mut fields: Vec<(u16, u16, u32, u32)> = vec![
            (256, 4, 1, pixels.size.0),
            (257, 4, 1, pixels.size.1),
            (258, 3, 3, depths),
            (259, 3, 1, 1),
            (262, 3, 1, 2),
            (273, 4, 1, strip),
        ];
        fields.extend(tag.map(|tag| (274, 3, 1, u32::from(tag))));
        fields.extend([
            (277, 3, 1, 3),
            (278, 4, 1, pixels.size.1),
            (279, 4, 1, pixels.rgb.len() as u32),
        ]);
        if let Some((_, _, unit)) = resolution {
            fields.extend([
                (282, 5, 1, rationals),
                (283, 5, 1, rationals + 8),
                (296, 3, 1, u32::from(*unit)),
            ]);
        }
        out.extend_from_slice(&(fields.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in fields {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        }
        next = out.len();
        out.extend_from_slice(&[0; 4]);
    }
    out
}

// ---- pages ---------------------------------------------------------------------

fn open(label: &str, bytes: Vec<u8>) -> Document {
    synthesised(label, Document::open(bytes).expect("it opens"))
}

/// The page `at`, a pixel to a point.
fn drawn(document: &Document, at: u32) -> Pixels {
    let page = document.page(at).expect("a page");
    Pixels::of(&page.render(&RenderOptions::default()))
}

/// What the page `at` is drawn by.
fn content(document: &Document, at: usize) -> String {
    let cos = document.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let page = pages.get(at).expect("that page");
    String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(cos, page)).into_owned()
}

/// What the file of the page `at` says of which way up it is.
fn said(document: &Document, at: usize) -> Option<u16> {
    let pages = document.archive().expect("a report").pages();
    pages[at].orientation.map(|orientation| orientation.tag())
}

/// **A picture that says which side its first row is draws upright, on a page of
/// its size as it is shown**: a photograph and a scan opened alone and as a page
/// of an archive, in each of the eight orientations and each format that states
/// one.
#[cfg(feature = "comics")]
#[test]
fn a_picture_is_drawn_the_way_up_its_file_says() {
    let picture = Pixels::distinct(13, 7);
    let mut files = Vec::new();
    let mut expected = Vec::new();
    for (name, write) in FORMATS {
        let stored = drawn(&open(name, write(&picture, None)), 0);
        assert_eq!(stored.size, picture.size, "{name}");
        for (tag, row, column) in SIDES {
            let file = write(&picture, Some(tag));
            let shown = upright(&stored, row, column);
            let label = format!("{name} of orientation {tag}");
            let document = open(&label, file.clone());
            drawn(&document, 0).is(&shown, &label);
            assert_eq!(said(&document, 0), Some(tag), "{label}");
            files.push(ZipFile::stored(
                &format!("{:02}-{name}", files.len()),
                &file,
            ));
            expected.push((label, tag, shown));
        }
    }
    // What was drawn is a picture, and turned it is another.
    assert!(expected[0].2 != expected[1].2 && expected[0].2.size != expected[4].2.size);

    let document = open("an archive of them", zip(&files, Damage::None));
    assert_eq!(document.page_count(), 32);
    for (at, (label, tag, shown)) in (0u32..).zip(&expected) {
        drawn(&document, at).is(shown, &format!("{label}, in an archive"));
        assert_eq!(said(&document, at as usize), Some(*tag), "{label}");
    }
}

/// **One that says it is upright, or says nothing, or says what is no
/// orientation, is placed as it is stored**, by the operators that place any
/// image.
#[cfg(feature = "images")]
#[test]
fn a_picture_that_is_upright_is_placed_as_it_is_stored() {
    let picture = Pixels::distinct(13, 7);
    for (name, write) in FORMATS {
        for (tag, says) in [
            (None, None),
            (Some(1), Some(1)),
            (Some(0), None),
            (Some(9), None),
        ] {
            let document = open(name, write(&picture, tag));
            assert_eq!(content(&document, 0).trim(), "q 13 0 0 7 0 0 cm /Im Do Q");
            assert_eq!(said(&document, 0), says, "{name}: {tag:?}");
        }
    }
}

/// **Every page of a TIFF is of its own directory's orientation**, which says
/// nothing of the next one's.
#[cfg(feature = "images")]
#[test]
fn each_directory_of_a_tiff_is_its_own_way_up() {
    let (wide, high) = (Pixels::distinct(9, 4), Pixels::distinct(5, 8));
    let file = tiff(&[
        (&wide, Some(6)),
        (&high, None),
        (&high, Some(3)),
        (&wide, Some(5)),
    ]);
    let document = open("a TIFF of four pages", file);
    let shown = [
        upright(&wide, "right", "top"),
        high.clone(),
        upright(&high, "bottom", "right"),
        upright(&wide, "left", "top"),
    ];
    assert_eq!(document.page_count(), 4);
    for (at, shown) in (0u32..).zip(&shown) {
        drawn(&document, at).is(shown, &format!("page {at}"));
    }
    let said: Vec<Option<u16>> = (0..4).map(|at| said(&document, at)).collect();
    assert_eq!(said, [Some(6), None, Some(3), Some(5)]);
}

// ---- pictures in documents -------------------------------------------------------

/// `bytes` in a `data:` URL.
fn url(bytes: &[u8]) -> String {
    let coded: String = bytes.iter().map(|b| format!("%{b:02X}")).collect();
    format!("data:image/png,{coded}")
}

/// An HTML document of `body` under the sheet `style`.
fn page_of(style: &str, body: &str) -> Vec<u8> {
    format!(
        "<html xmlns='http://www.w3.org/1999/xhtml'><head><title>A picture</title>\
         <style>{style}</style></head><body>{body}</body></html>"
    )
    .into_bytes()
}

/// A page's pixels, a pixel to a CSS pixel: 96 of them to an inch.
fn on_a_screen(label: &str, source: Vec<u8>) -> Pixels {
    let document = Document::open_with(source, &OpenOptions::default()).expect("it opens");
    let document = synthesised(label, document);
    assert_eq!(document.archive().expect("a report").warnings(), []);
    let page = document.page(0).expect("a page");
    let options = RenderOptions {
        scale: 96.0 / 72.0,
        ..RenderOptions::default()
    };
    Pixels::of(&page.render(&options))
}

/// **A picture in a document is shown the way up its file says too** (CSS Images
/// 3, `image-orientation`, whose initial value is `from-image`): as an `<img>`,
/// which is as large as the picture is shown, as a background, once and repeated,
/// and as an SVG's `<image>`. The page is that of the same picture with its
/// samples stored upright.
#[cfg(feature = "svg")]
#[test]
fn a_picture_in_a_document_is_the_way_up_its_file_says() {
    let picture = Pixels::distinct(24, 16);
    let html = |url: &str| {
        page_of(
            &format!(
                "p {{ margin: 0 }} div {{ width: 80px; height: 64px }}\
                 .all {{ background: url({url}) }}\
                 .one {{ background: url({url}) no-repeat 8px 12px }}"
            ),
            &format!(
                "<p>Before</p><p><img src='{url}'/></p><p>After</p>\
                 <div class='all'></div><div class='one'></div>"
            ),
        )
    };
    let svg = |url: &str, (width, height): (u32, u32)| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
             width='64' height='48'><image x='4' y='8' width='{width}' height='{height}' \
             xlink:href='{url}'/></svg>"
        )
        .into_bytes()
    };
    for (tag, row, column) in SIDES {
        let shown = upright(&picture, row, column);
        let (turned, twin) = (url(&png(&picture, Some(tag))), url(&shown.png()));
        for (what, one, other) in [
            ("HTML", html(&turned), html(&twin)),
            ("SVG", svg(&turned, shown.size), svg(&twin, shown.size)),
        ] {
            let label = format!("{what} with a picture of orientation {tag}");
            on_a_screen(&label, one).is(&on_a_screen(&label, other), &label);
        }
    }
}

/// **`image-orientation: none` shows a picture as its samples are stored**, on
/// the elements it is set for and those inside them, and a picture shown both
/// ways up in one document is each where it is asked for.
#[cfg(feature = "svg")]
#[test]
fn a_document_can_ask_for_a_picture_as_it_is_stored() {
    let picture = Pixels::distinct(24, 16);
    let turned = url(&png(&picture, Some(6)));
    let stored = url(&picture.png());
    let shown = url(&upright(&picture, "right", "top").png());
    let html = |none: &str, first: [&str; 2], second: [&str; 2]| {
        page_of(
            &format!(
                ".a, .b {{ width: 80px; height: 64px }} {none}\
                 .a {{ background: url({}) }} .b {{ background: url({}) }}",
                first[0], second[0],
            ),
            &format!(
                "<div class='none'><p><img src='{}'/></p><div class='a'></div></div>\
                 <p><img src='{}'/></p><div class='b'></div>",
                first[1], second[1],
            ),
        )
    };
    let asked = html(
        ".none { image-orientation: none }",
        [turned.as_str(); 2],
        [turned.as_str(); 2],
    );
    let twin = html("", [stored.as_str(); 2], [shown.as_str(); 2]);
    let label = "HTML with a picture both ways up";
    on_a_screen(label, asked).is(&on_a_screen(label, twin), label);

    let svg = |style: &str, url: &str| {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
             width='64' height='48'><g style='{style}'><image x='4' y='8' width='24' height='16' \
             xlink:href='{url}'/></g></svg>"
        )
        .into_bytes()
    };
    let label = "SVG with a picture as it is stored";
    let asked = on_a_screen(label, svg("image-orientation: none", &turned));
    asked.is(&on_a_screen(label, svg("", &stored)), label);
    assert!(asked != on_a_screen(label, svg("", &turned)));
}

// ---- resolution --------------------------------------------------------------------

/// A resolution as a directory states it: `XResolution`, `YResolution` and
/// `ResolutionUnit`.
type Stated = ((u32, u32), (u32, u32), u16);

/// An Exif profile of a resolution and nothing else: three fields and, after
/// them, the two rationals.
fn exif_resolution((x, y, unit): Stated) -> Vec<u8> {
    let mut out = b"MM\0\x2A\0\0\0\x08\0\x03".to_vec();
    let after = 8 + 2 + 3 * 12 + 4u32;
    for (tag, kind, value) in [
        (282u16, 5u16, after),
        (283, 5, after + 8),
        (296, 3, u32::from(unit) << 16),
    ] {
        out.extend_from_slice(&tag.to_be_bytes());
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(&value.to_be_bytes());
    }
    out.extend_from_slice(&[0; 4]);
    for number in [x.0, x.1, y.0, y.1] {
        out.extend_from_slice(&number.to_be_bytes());
    }
    out
}

/// A JPEG with its JFIF segment's density (T.871 10.1) as given, and an Exif
/// profile after it where there is one.
fn jpeg_of(jfif: Option<(u8, u16, u16)>, exif: Option<Stated>) -> Vec<u8> {
    let mut file = jpeg(&Pixels::distinct(13, 7), None);
    assert_eq!(&file[2..11], b"\xFF\xE0\0\x10JFIF\0", "the encoder's own");
    match jfif {
        Some((units, x, y)) => {
            let [x, y] = [x.to_be_bytes(), y.to_be_bytes()];
            file[13..18].copy_from_slice(&[units, x[0], x[1], y[0], y[1]]);
        }
        None => drop(file.drain(2..20)),
    }
    if let Some(stated) = exif {
        let profile = [&b"Exif\0\0"[..], &exif_resolution(stated)].concat();
        let length = (2 + profile.len()) as u16;
        let segment = [&[0xFF, 0xE1][..], &length.to_be_bytes(), &profile].concat();
        let at = if jfif.is_some() { 20 } else { 2 };
        file.splice(at..at, segment);
    }
    file
}

/// A PNG with a `pHYs` chunk (11.3.4.3), its unit last, and an `eXIf` chunk.
fn png_of(physical: Option<(u32, u32, u8)>, exif: Option<Stated>) -> Vec<u8> {
    let mut file = Pixels::distinct(13, 7).png();
    let mut chunk = |kind: &[u8; 4], data: Vec<u8>| {
        let named = [&kind[..], &data].concat();
        let length = (data.len() as u32).to_be_bytes();
        let chunk = [&length[..], &named, &crc32(&named).to_be_bytes()].concat();
        file.splice(33..33, chunk);
    };
    if let Some((x, y, unit)) = physical {
        chunk(
            b"pHYs",
            [&x.to_be_bytes()[..], &y.to_be_bytes(), &[unit]].concat(),
        );
    }
    if let Some(stated) = exif {
        chunk(b"eXIf", exif_resolution(stated));
    }
    file
}

/// **The resolution reported is the one the file's tags state**, as they state
/// it: a JPEG's Exif before its JFIF density, a PNG's `pHYs` before its `eXIf`,
/// and a TIFF's own; and none for a file that states the shape of a sample, a
/// resolution of nothing, or none at all.
#[cfg(feature = "images")]
#[test]
fn a_pictures_resolution_is_the_one_its_tags_state() {
    let of = |x: (u32, u32), y: (u32, u32), per: LengthUnit| Some(ImageResolution { x, y, per });
    let whole = |x: u32, y: u32, per| of((x, 1), (y, 1), per);
    use LengthUnit::{Centimetre, Inch, Metre};
    let odd: Stated = ((1500, 7), (2999, 10), 2);
    for (what, file, stated) in [
        (
            "JFIF, to an inch",
            jpeg_of(Some((1, 300, 150)), None),
            whole(300, 150, Inch),
        ),
        (
            "JFIF, to a centimetre",
            jpeg_of(Some((2, 118, 59)), None),
            whole(118, 59, Centimetre),
        ),
        ("JFIF of a shape", jpeg_of(Some((0, 2, 1)), None), None),
        ("JFIF of nothing", jpeg_of(Some((1, 0, 300)), None), None),
        ("a JPEG with neither", jpeg_of(None, None), None),
        (
            "Exif alone",
            jpeg_of(None, Some(odd)),
            of((1500, 7), (2999, 10), Inch),
        ),
        (
            "Exif and JFIF",
            jpeg_of(Some((1, 300, 150)), Some(((72, 1), (36, 1), 3))),
            whole(72, 36, Centimetre),
        ),
        (
            "Exif of no unit, and JFIF",
            jpeg_of(Some((1, 300, 150)), Some(((72, 1), (36, 1), 1))),
            whole(300, 150, Inch),
        ),
        (
            "pHYs",
            png_of(Some((11811, 5906, 1)), None),
            whole(11811, 5906, Metre),
        ),
        ("pHYs of a shape", png_of(Some((4, 3, 0)), None), None),
        (
            "eXIf alone",
            png_of(None, Some(odd)),
            of((1500, 7), (2999, 10), Inch),
        ),
        (
            "pHYs and eXIf",
            png_of(Some((11811, 5906, 1)), Some(odd)),
            whole(11811, 5906, Metre),
        ),
        ("a PNG with neither", png_of(None, None), None),
    ] {
        assert_eq!(picture_shown(&file).resolution, stated, "{what}");
        let document = open(what, file.clone());
        let origin = &document.archive().expect("a report").pages()[0];
        assert_eq!(origin.resolution, stated, "{what}, opened");
        // It is reported, and the page is a point to a pixel whatever it is.
        assert_eq!(drawn(&document, 0).size, (13, 7), "{what}");
        // The page's image keeps what a JPEG says, being the JPEG.
        let page = document.page(0).expect("a page");
        let kept = page.images()[0].stated.resolution;
        let jpeg = file.starts_with(&[0xFF, 0xD8]);
        assert_eq!(kept, stated.filter(|_| jpeg), "{what}, on its page");
    }
}

/// **Each page of a TIFF reports its own directory's resolution**, in the unit
/// the directory names.
#[cfg(feature = "images")]
#[test]
fn each_directory_of_a_tiff_reports_its_own_resolution() {
    let picture = Pixels::distinct(9, 4);
    let resolutions: [Option<Stated>; 5] = [
        Some(((600, 1), (300, 1), 2)),
        None,
        Some(((1181, 10), (591, 10), 3)),
        // No unit of length, and a resolution divided by nothing.
        Some(((2, 1), (1, 1), 1)),
        Some(((300, 0), (300, 1), 2)),
    ];
    let pages = resolutions.map(|resolution| (&picture, None, resolution));
    let document = open("a TIFF of five pages", tiff_of(&pages));
    let report = document.archive().expect("a report");
    let reported: Vec<_> = report.pages().iter().map(|page| page.resolution).collect();
    let of = |x, y, per| Some(ImageResolution { x, y, per });
    assert_eq!(
        reported,
        [
            of((600, 1), (300, 1), LengthUnit::Inch),
            None,
            of((1181, 10), (591, 10), LengthUnit::Centimetre),
            None,
            None,
        ]
    );
    let dots = reported[2].and_then(|resolution| resolution.dpi());
    let (x, y) = dots.expect("a resolution");
    assert!((x - 299.974).abs() < 1e-9 && (y - 150.114).abs() < 1e-9);
}

// ---- JPEG XR ----------------------------------------------------------------------

/// The committed JPEG XR of 24-bit RGB, of 48 pixels by 32, with its container's
/// `SPATIAL_XFRM_PRIMARY` (T.832 A.7.19) and its codestream's
/// `SPATIAL_XFRM_SUBORDINATE` (8.3.8) as given.
fn jpeg_xr(primary: u8, subordinate: u8) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tinker-pdf-filters/tests/jxr/rgb24.jxr");
    let mut file = std::fs::read(path).expect("the committed JPEG XR");
    let find = |file: &[u8], bytes: &[u8]| {
        let mut found = file.windows(bytes.len()).enumerate();
        let first = found.find(|(_, window)| *window == bytes);
        first.expect("it is there").0
    };
    // The field's tag, its type of one LONG, and its value.
    let field = find(&file, &[0x02, 0xBC, 4, 0, 1, 0, 0, 0]);
    file[field + 8] = primary;
    // Three bits after the codestream's signature, its version and three more.
    let codestream = find(&file, b"WMPHOTO\0");
    file[codestream + 9] = (file[codestream + 9] & 0b1100_0111) | (subordinate << 3);
    file
}

/// A page with a picture in it, its corner at (24, 16) and a unit to a pixel.
fn xps(picture: Vec<u8>, (width, height): (u32, u32)) -> Vec<u8> {
    let markup = format!(
        r#"<FixedPage xmlns="{XPS_NS}" Width="96" Height="96">
             <Path Data="M24,16L{right},16 {right},{bottom} 24,{bottom}Z"><Path.Fill>
               <ImageBrush ImageSource="/Resources/i.png" Viewbox="0,0,1,1"
                 ViewboxUnits="RelativeToBoundingBox" Viewport="24,16,{width},{height}"
                 ViewportUnits="Absolute"/>
             </Path.Fill></Path></FixedPage>"#,
        right = 24 + width,
        bottom = 16 + height,
    );
    let parts = with(one_page_package(), "Documents/1/Pages/1.fpage", &markup);
    archive(before_content_types(
        parts,
        binary_part("Resources/i.png", picture),
    ))
}

/// **A JPEG XR is written into the converted document as it is shown**, by the
/// container's word for it and not by the codestream's, which A.7.19 has a reader
/// of a file pass over. The values are the orientations T.832's Table 21 gives.
#[cfg(feature = "xps")]
#[test]
fn a_jpeg_xr_is_converted_the_way_up_its_container_says() {
    let stored = jxr_decode(&jpeg_xr(0, 0), &Limits::new(1 << 20)).expect("it decodes");
    assert_eq!(stored.format.channels, JxrChannels::Rgb);
    let stored = Pixels {
        size: (stored.width, stored.height),
        rgb: stored.data,
    };
    for (value, tag) in (0u8..).zip([1u16, 4, 2, 3, 6, 7, 5, 8]) {
        let (_, row, column) = SIDES[usize::from(tag) - 1];
        let shown = upright(&stored, row, column);
        let label = format!("a JPEG XR of transformation {value}");
        let page = |picture: Vec<u8>| {
            let document = Document::open(xps(picture, shown.size)).expect("it opens");
            let document = synthesised(&label, document);
            let page = document.page(0).expect("a page");
            let options = RenderOptions {
                scale: 96.0 / 72.0,
                ..RenderOptions::default()
            };
            Pixels::within(&page.render(&options), (24, 16), shown.size)
        };
        page(shown.png()).is(&shown, "its twin");
        page(jpeg_xr(value, 0)).is(&shown, &label);
        page(jpeg_xr(value, 7 - value)).is(&shown, &label);
    }
}

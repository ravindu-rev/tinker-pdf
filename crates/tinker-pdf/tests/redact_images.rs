//! ED-36a: what becomes of an image under a rectangle.

use tinker_pdf::redact::{
    self, ImageMode, LineArtMode, Redaction, RedactionOptions, RedactionReport, RedactionWarning,
};
use tinker_pdf::{Document, ImageSamples, PageImage};
use tinker_pdf_cos::ObjRef;

mod codec_support;
mod redact_support;
mod render_support;
mod written_support;
use codec_support::{jp2, Last};
use redact_support::{differing, form, rect, redacted, sheet, streams, FIRST, SIZE};
use render_support::{raw_pdf, raw_stream};

/// Images lose what is under the rectangles, and no more.
const BLANK: RedactionOptions = RedactionOptions {
    text: redact::TextMode::Remove,
    images: ImageMode::Blank,
    line_art: LineArtMode::Covered,
    leave: redact::Residue::NONE,
};

/// The matrix an image is drawn with, as `cm` takes it.
type Placed = [f64; 6];

/// As many bytes as `count`, in no order (SplitMix64): the samples of a picture.
fn noise(count: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let next = |_| {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        (mixed ^ (mixed >> 27)) as u8
    };
    (0..count).map(next).collect()
}

/// The bytes of a picture of `width` by `height` whose pixels take `bits`.
fn bytes_of((width, height): (usize, usize), bits: usize) -> usize {
    (width * bits).div_ceil(8) * height
}

/// The pixels of an image, row by row from the top, each its samples.
fn pixels(image: &ImageSamples) -> Vec<Vec<u16>> {
    pixels_in(
        &image.samples,
        (image.width as usize, image.height as usize),
        (image.components.into(), image.bits_per_component.into()),
    )
}

fn pixels_in(
    samples: &[u8],
    (width, height): (usize, usize),
    (components, bits): (usize, usize),
) -> Vec<Vec<u16>> {
    let stride = (width * components * bits).div_ceil(8);
    let sample = |row: usize, index: usize| {
        let read = |value: u16, bit: usize| {
            let byte = samples[row * stride + bit / 8];
            value << 1 | u16::from(byte >> (7 - bit % 8) & 1)
        };
        (index * bits..(index + 1) * bits).fold(0, read)
    };
    let at = (0..height).flat_map(|row| (0..width).map(move |column| (row, column)));
    let pixel = |(row, column): (usize, usize)| {
        let of_pixel = column * components..(column + 1) * components;
        of_pixel.map(|index| sample(row, index)).collect()
    };
    at.map(pixel).collect()
}

/// Whether the four corners of two shapes, each with no dent, are on the two sides of a
/// line along a side of either: they have nothing in common then, or no more than an edge.
fn are_apart(one: &[(f64, f64); 4], other: &[(f64, f64); 4]) -> bool {
    let along = |shape: &[(f64, f64); 4]| {
        let sides = [(0, 1), (1, 2)];
        sides.map(|(from, to)| (shape[to].0 - shape[from].0, shape[to].1 - shape[from].1))
    };
    let across = |shape: &[(f64, f64); 4], side: (f64, f64)| {
        let long = side.0.hypot(side.1);
        let at = shape.map(|(x, y)| (x * side.1 - y * side.0) / long);
        let least = at.iter().copied().fold(f64::INFINITY, f64::min);
        (least, at.iter().copied().fold(f64::NEG_INFINITY, f64::max))
    };
    let (one_along, other_along) = (along(one), along(other));
    let sides = one_along.iter().chain(&other_along);
    sides.filter(|side| **side != (0.0, 0.0)).any(|side| {
        let (one, other) = (across(one, *side), across(other, *side));
        one.1 <= other.0 + 1e-7 || other.1 <= one.0 + 1e-7
    })
}

/// Which pixels of a picture of `size` that is drawn as `placed` are under any of `areas`,
/// row by row from the top.
fn covered(placed: Placed, size: (usize, usize), areas: &[[f64; 4]]) -> Vec<bool> {
    let [a, b, c, d, e, f] = placed;
    let corners = |x0: f64, y0: f64, x1: f64, y1: f64| [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let at = (0..size.1).flat_map(|row| (0..size.0).map(move |column| (row, column)));
    let is_covered = |(row, column): (usize, usize)| {
        let across = |column: usize| column as f64 / size.0 as f64;
        let up = |row: usize| 1.0 - row as f64 / size.1 as f64;
        let pixel = corners(across(column), up(row + 1), across(column + 1), up(row));
        let pixel = pixel.map(|(u, v)| (a * u + c * v + e, b * u + d * v + f));
        let area = |area: &[f64; 4]| corners(area[0], area[1], area[2], area[3]);
        areas.iter().any(|of| !are_apart(&pixel, &area(of)))
    };
    at.map(is_covered).collect()
}

/// A page that draws the first of `objects` as `/Im0` at each of `placed`.
fn page_of(placed: &[Placed], objects: &[Vec<u8>]) -> Vec<u8> {
    let draws = placed
        .iter()
        .map(|[a, b, c, d, e, f]| format!("q {a} {b} {c} {d} {e} {f} cm /Im0 Do Q\n"));
    let content: String = draws.collect();
    let entries = format!("/Resources << /XObject << /Im0 {FIRST} 0 R >> >>");
    sheet(&content, &entries, objects)
}

/// The images that the first page of `document` draws, in order.
fn images(document: &Document) -> Vec<PageImage> {
    document.page(0).expect("a page").images()
}

/// The one image that `document` draws, and its samples as they are coded.
#[track_caller]
fn the_image(document: &Document) -> (ObjRef, ImageSamples) {
    let images = images(document);
    let [image] = images.as_slice() else {
        panic!("{} images", images.len());
    };
    let image = image.reference.expect("it is an object");
    (image, document.image_samples(image).expect("it reads"))
}

/// Whether a stream of `document` holds `data`, as it is stored or decoded.
fn holds(document: &Document, data: &[u8]) -> bool {
    let cos = document.cos();
    (1..=cos.max_object_number()).any(|number| {
        let stream = cos.stream_decoded(ObjRef::new(number, 0));
        stream.is_ok_and(|stream| stream.windows(data.len()).any(|held| held == data))
    })
}

/// That `after`, which was `before`, has `fill` for each of the pixels that `gone` has, and
/// every other as it was.
#[track_caller]
fn blanked(before: &ImageSamples, after: &ImageSamples, gone: &[bool], fill: &[u16], what: &str) {
    let said = |image: &ImageSamples| {
        let size = (image.width, image.height, image.components);
        let decode = image.decode.clone();
        (
            size,
            image.bits_per_component,
            image.color_space.clone(),
            decode,
            image.stencil,
        )
    };
    assert_eq!(said(before), said(after), "{what}");
    let (before, after) = (pixels(before), pixels(after));
    assert_eq!(
        (before.len(), after.len()),
        (gone.len(), gone.len()),
        "{what}"
    );
    for (at, gone) in gone.iter().enumerate() {
        let expected = if *gone { fill } else { &before[at] };
        assert_eq!(
            after[at], expected,
            "{what}, pixel {at}, under a rectangle: {gone}"
        );
    }
}

/// An image of `keys` over `data`.
fn image(keys: &str, data: &[u8]) -> Vec<u8> {
    raw_stream(&format!("/Type /XObject /Subtype /Image {keys}"), data)
}

/// `samples` as a JPEG of one component or three.
fn jpeg(samples: &[u8], (width, height): (usize, usize), components: usize) -> Vec<u8> {
    use tinker_pdf_filters::{jpeg_encode, JpegOptions, JpegSource, JpegSourceColour};
    let source = JpegSource {
        width: width as u32,
        height: height as u32,
        colour: match components {
            1 => JpegSourceColour::Gray,
            _ => JpegSourceColour::Rgb,
        },
        stride: width * components,
        data: samples,
    };
    jpeg_encode(&source, &JpegOptions::default()).expect("a JPEG")
}

/// `samples` as a codestream that loses nothing and says nothing of what they mean.
fn codestream(samples: &[u8], (width, height): (usize, usize), components: usize) -> Vec<u8> {
    use tinker_pdf_filters::{jpx_encode, JpxColour, JpxOptions, JpxSource};
    let source = JpxSource {
        width: width as u32,
        height: height as u32,
        components: components as u16,
        precision: 8,
        signed: false,
        colour: JpxColour::Unstated,
        stride: width * components,
        data: samples,
    };
    jpx_encode(&source, &JpxOptions::default()).expect("a codestream")
}

/// `raster`, of one bit a pixel, as a fax codes it.
fn fax(raster: &[u8], (width, height): (usize, usize)) -> Vec<u8> {
    let source = tinker_pdf_filters::CcittSource {
        columns: width as u32,
        rows: height as u32,
        black_is_1: false,
        stride: width.div_ceil(8),
        end_of_block: true,
        data: raster,
    };
    tinker_pdf_filters::ccitt_g4_encode(&source).expect("a fax")
}

/// **Under the rectangle every sample is the fill and every other sample equals the
/// original's**: in every space and depth, whatever `/Decode` makes of the samples, coded
/// by every codec, and wherever the image stands, turned, skewed and flipped.
#[test]
fn blanked_samples_are_the_fill_and_the_rest_unchanged() {
    let size = (13, 7);
    let sized = format!("/Width {} /Height {}", size.0, size.1);
    let raw = |bits: usize, keys: &str| {
        let data = noise(bytes_of(size, bits), bits as u64);
        image(&format!("{sized} {keys}"), &data)
    };
    let gray = noise(size.0 * size.1, 8);
    let colours = noise(size.0 * size.1 * 3, 9);
    let raster = noise(bytes_of(size, 1), 10);
    let white = "FFFFFF";
    let palette = format!(
        "[/Indexed /DeviceRGB 7 <{}{white}{}>]",
        "10".repeat(15),
        "20".repeat(6)
    );
    let coded = |keys: &str, data: &[u8]| image(&format!("{sized} {keys}"), data);
    let cases: Vec<(&str, Vec<u8>, Vec<u16>)> = vec![
        (
            "one bit",
            raw(1, "/BitsPerComponent 1 /ColorSpace /DeviceGray"),
            vec![1],
        ),
        (
            "two bits",
            raw(2, "/BitsPerComponent 2 /ColorSpace /DeviceGray"),
            vec![3],
        ),
        (
            "four bits",
            raw(4, "/BitsPerComponent 4 /ColorSpace /DeviceGray"),
            vec![15],
        ),
        (
            "eight bits",
            raw(8, "/BitsPerComponent 8 /ColorSpace /DeviceGray"),
            vec![255],
        ),
        (
            "sixteen bits",
            raw(16, "/BitsPerComponent 16 /ColorSpace /DeviceGray"),
            vec![0xffff],
        ),
        (
            "inverted",
            raw(
                8,
                "/BitsPerComponent 8 /ColorSpace /DeviceGray /Decode [1 0]",
            ),
            vec![0],
        ),
        (
            "colours",
            raw(24, "/BitsPerComponent 8 /ColorSpace /DeviceRGB"),
            vec![255; 3],
        ),
        (
            "few colours",
            raw(12, "/BitsPerComponent 4 /ColorSpace /DeviceRGB"),
            vec![15; 3],
        ),
        (
            "inks",
            raw(32, "/BitsPerComponent 8 /ColorSpace /DeviceCMYK"),
            vec![0; 4],
        ),
        (
            "inverted inks",
            raw(
                32,
                "/BitsPerComponent 8 /ColorSpace /DeviceCMYK /Decode [1 0 1 0 1 0 1 0]",
            ),
            vec![255; 4],
        ),
        (
            "a palette",
            raw(4, &format!("/BitsPerComponent 4 /ColorSpace {palette}")),
            vec![5],
        ),
        (
            "a spot colour",
            raw(
                8,
                "/BitsPerComponent 8 /ColorSpace [/Separation /Spot /DeviceGray 6 0 R]",
            ),
            vec![0],
        ),
        (
            "a measured gray",
            raw(
                8,
                "/BitsPerComponent 8 /ColorSpace [/CalGray << /WhitePoint [0.9 1 1.1] >>]",
            ),
            vec![255],
        ),
        (
            "a measured colour",
            raw(
                24,
                "/BitsPerComponent 8 /ColorSpace [/Lab << /WhitePoint [0.9 1 1.1] \
                 /Range [-128 127 -100 100] >>]",
            ),
            vec![255, 128, 128],
        ),
        ("a stencil", raw(1, "/ImageMask true"), vec![1]),
        (
            "an inverted stencil",
            raw(1, "/ImageMask true /Decode [1 0]"),
            vec![0],
        ),
        (
            "a JPEG",
            coded(
                "/BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /DCTDecode",
                &jpeg(&gray, size, 1),
            ),
            vec![255],
        ),
        (
            "a JPEG of colours",
            coded(
                "/BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /DCTDecode",
                &jpeg(&colours, size, 3),
            ),
            vec![255; 3],
        ),
        (
            "a JPEG 2000 image",
            coded(
                "/ColorSpace /DeviceRGB /Filter /JPXDecode",
                &codestream(&colours, size, 3),
            ),
            vec![255; 3],
        ),
        (
            "a fax",
            coded(
                "/BitsPerComponent 1 /ColorSpace /DeviceGray /Filter /CCITTFaxDecode \
                 /DecodeParms << /K -1 /Columns 13 /Rows 7 >>",
                &fax(&raster, size),
            ),
            vec![1],
        ),
        (
            "a fax that is a stencil",
            coded(
                "/ImageMask true /Filter /CCITTFaxDecode \
                 /DecodeParms << /K -1 /Columns 13 /Rows 7 >>",
                &fax(&raster, size),
            ),
            vec![1],
        ),
    ];
    let tint = "/FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1";
    let tint = format!("<< {tint} >>").into_bytes();
    let (upright, areas) = (
        [52.0, 0.0, 0.0, 28.0, 20.0, 40.0],
        [[29.0, 45.0, 44.0, 55.0]],
    );
    for (name, object, fill) in &cases {
        for placed in [
            upright,
            [-52.0, 0.0, 0.0, -28.0, 72.0, 68.0],
            [0.0, 40.0, -30.0, 0.0, 60.0, 30.0],
            [40.0, 20.0, -10.0, 25.0, 15.0, 30.0],
            // Of no more than a line, all of which is somewhere under it.
            [30.0, 0.0, 0.0, 0.0, 20.0, 50.0],
        ] {
            let what = format!("{name} at {placed:?}");
            let file = page_of(&[placed], &[object.clone(), tint.clone()]);
            let opened = Document::open(file.clone()).expect("the fixture opens");
            let (_, before) = the_image(&opened);
            let gone = covered(placed, size, &areas);
            let count = gone.iter().filter(|gone| **gone).count();
            assert!(count > 5 && count < 80, "{what}: {count}");
            let (after, report) = redacted(&what, &file, &areas, &BLANK);
            assert_eq!((report.images, report.warnings), (1, vec![]), "{what}");
            let (image, after_samples) = the_image(&after);
            assert_eq!(image, ObjRef::new(FIRST, 0), "nothing else draws it");
            blanked(&before, &after_samples, &gone, fill, &what);
        }
        // On the page, where each sample is four pixels wide and high, none changes but
        // those under the rectangle.
        let aligned = [28.0, 44.0, 44.0, 56.0];
        let file = page_of(&[upright], &[object.clone(), tint.clone()]);
        let before = Document::open(file.clone()).expect("the fixture opens");
        let (after, _) = redacted(name, &file, &[aligned], &BLANK);
        let (within, beside) = differing(&before, &after, aligned);
        assert!(within > 0 && beside == 0, "{name}: {within} {beside}");
        // Under two rectangles, nothing of it stays.
        let both = [[20.0, 40.0, 72.0, 44.0], [0.0, 44.0, 90.0, 90.0]];
        let (after, report) = redacted(name, &file, &both, &BLANK);
        assert_eq!((report.images, report.warnings), (1, vec![]), "{name}");
        let (_, after) = the_image(&after);
        assert!(pixels(&after).iter().all(|pixel| pixel == fill), "{name}");
    }
}

/// What a sheet draws `/Im0` with in the tests below: an image of `size` gray samples.
fn gray_of(size: (usize, usize), entries: &str) -> (Vec<u8>, Vec<u8>) {
    let samples = noise(size.0 * size.1, 21);
    let keys = format!(
        "/Width {} /Height {} /BitsPerComponent 8 /ColorSpace /DeviceGray {entries}",
        size.0, size.1
    );
    (image(&keys, &samples), samples)
}

/// The samples of `size` gray pixels with 255 for each that `gone` has.
fn whitened(samples: &[u8], gone: &[bool]) -> Vec<u8> {
    let of = |(sample, gone): (&u8, &bool)| if *gone { 255 } else { *sample };
    samples.iter().zip(gone).map(of).collect()
}

/// Where an image stands in the test of the modes, the box it is clipped to, whether it stays
/// where every image goes that is touched, and whether it does where one goes that is seen
/// under a rectangle.
type Stands = (Placed, [f64; 4], bool, bool);

/// **Fixtures with known clips keep exactly the images each mode should**: images that the
/// page draws, that are written into its content, that a form draws under the clip and one
/// whose `/BBox` is the clip, and that an appearance, a mask's group and a cell clip
/// themselves.
#[test]
fn each_image_mode_keeps_its_survivors() {
    const AREA: [f64; 4] = [40.0, 40.0, 100.0, 100.0];
    let size = (8, 8);
    let upright = |x: f64, y: f64, side: f64| [side, 0.0, 0.0, side, x, y];
    // On its corner, about the point (120, 120): it reaches the corner of the rectangle
    // where that is 40 or more.
    let on_corner = |half: f64| [half, half, -half, half, 120.0, 120.0 - half];
    let page = [0.0, 0.0, 200.0, 200.0];
    let cases: [Stands; 11] = [
        // Beside it, as near as can be.
        (upright(120.0, 120.0, 30.0), page, true, true),
        (upright(100.0, 40.0, 30.0), page, true, true),
        // Under it, all of it and a corner.
        (upright(50.0, 50.0, 20.0), page, false, false),
        (upright(90.0, 90.0, 40.0), page, false, false),
        // Clipped away, all of it and all that is under it, but for the last point.
        (
            upright(50.0, 50.0, 20.0),
            [0.0, 0.0, 30.0, 30.0],
            false,
            true,
        ),
        (
            upright(80.0, 50.0, 40.0),
            [100.0, 0.0, 200.0, 200.0],
            false,
            true,
        ),
        (
            upright(80.0, 50.0, 40.0),
            [99.0, 0.0, 200.0, 200.0],
            false,
            false,
        ),
        // A box that touches it, and not what is under it.
        (
            upright(20.0, 20.0, 40.0),
            [0.0, 0.0, 200.0, 45.0],
            false,
            false,
        ),
        // Turned: beside it, a corner under it, and that corner clipped away, by a box that
        // the rectangle and the image both reach.
        (on_corner(30.0), page, false, true),
        (on_corner(45.0), page, false, false),
        (on_corner(45.0), [90.0, 40.0, 200.0, 94.0], false, true),
    ];
    let said = |index: usize| 100 + index as u8;
    let of = |index: usize| {
        let keys = "/Width 8 /Height 8 /BitsPerComponent 8 /ColorSpace /DeviceGray";
        image(keys, &[said(index); 64])
    };
    let numbers = |values: &[f64]| -> String {
        let values = values.iter().map(|value| format!("{value} "));
        values.collect()
    };
    let clip = |[x0, y0, x1, y1]: [f64; 4]| numbers(&[x0, y0, x1 - x0, y1 - y0]) + "re W n ";
    let draw = |placed: &Placed| numbers(placed) + "cm /Im0 Do ";
    // The entries of the page and its content, the objects that draw the images, and the
    // number of the first of those: one a case in each, and as many images after them.
    let count = cases.len() as u32;
    let own = |index: usize| {
        let number = FIRST + count + index as u32;
        format!("/Resources << /XObject << /Im0 {number} 0 R >> >>")
    };
    let each = |of: &dyn Fn(usize, &Stands) -> String| -> String {
        cases
            .iter()
            .enumerate()
            .map(|(index, case)| of(index, case))
            .collect()
    };
    let named = |key: &str, first: u32| {
        let names = (0..count).map(|index| format!("/N{index} {} 0 R ", first + index));
        format!("/{key} << {} >>", names.collect::<String>())
    };
    let hex = |index: usize| format!("{:02x}", said(index)).repeat(64);
    let forms = |of: &dyn Fn(usize, &Stands) -> Vec<u8>| -> Vec<Vec<u8>> {
        cases
            .iter()
            .enumerate()
            .map(|(index, case)| of(index, case))
            .collect()
    };
    let within = |index: usize, (placed, seen, ..): &Stands| {
        form(&(clip(*seen) + &draw(placed)), &own(index))
    };
    let ways: [(&str, String, String, Vec<Vec<u8>>); 7] = [
        (
            "on the page",
            each(&|index, (placed, seen, ..)| {
                format!("q {}{}cm /N{index} Do Q\n", clip(*seen), numbers(placed))
            }),
            format!("/Resources << {} >>", named("XObject", FIRST + count)),
            forms(&|_, _| b"null".to_vec()),
        ),
        (
            "written into it",
            each(&|index, (placed, seen, ..)| {
                format!(
                    "q {}{}cm BI /W 8 /H 8 /BPC 8 /CS /G /F /AHx ID {}> EI Q\n",
                    clip(*seen),
                    numbers(placed),
                    hex(index)
                )
            }),
            String::new(),
            forms(&|_, _| b"null".to_vec()),
        ),
        (
            "in a form",
            each(&|index, (_, seen, ..)| format!("q {}/N{index} Do Q\n", clip(*seen))),
            format!("/Resources << {} >>", named("XObject", FIRST)),
            forms(&|index, (placed, ..)| form(&draw(placed), &own(index))),
        ),
        (
            "in the box of a form",
            each(&|index, _| format!("/N{index} Do\n")),
            format!("/Resources << {} >>", named("XObject", FIRST)),
            forms(&|index, ([a, b, c, d, e, f], [x0, y0, x1, y1], ..)| {
                let moved = draw(&[*a, *b, *c, *d, e - 10.0, *f]);
                let seen = numbers(&[x0 - 10.0, *y0, x1 - 10.0, *y1]);
                let keys = format!(
                    "/Type /XObject /Subtype /Form /BBox [{seen}] /Matrix [1 0 0 1 10 0] {}",
                    own(index)
                );
                raw_stream(&keys, moved.as_bytes())
            }),
        ),
        (
            "in an appearance",
            String::new(),
            {
                let annotation = |index: u32| {
                    format!(
                        "<< /Type /Annot /Subtype /Stamp /Rect [0 0 200 200] /F 4 \
                         /AP << /N {} 0 R >> >> ",
                        FIRST + index
                    )
                };
                format!(
                    "/Annots [{}]",
                    (0..count).map(annotation).collect::<String>()
                )
            },
            forms(&within),
        ),
        (
            "in the group of a mask",
            each(&|index, _| format!("q /G{index} gs 0 0 200 200 re f Q\n")),
            {
                let state = |index: u32| {
                    let mask = format!("<< /S /Luminosity /G {} 0 R >>", FIRST + index);
                    format!("/G{index} << /SMask {mask} >> ")
                };
                let states = (0..count).map(state).collect::<String>();
                format!("/Resources << /ExtGState << {states} >> >>")
            },
            forms(&within),
        ),
        (
            "in a cell",
            "/Pattern cs ".to_string()
                + &each(&|index, _| format!("/N{index} scn 0 0 200 200 re f\n")),
            format!("/Resources << {} >>", named("Pattern", FIRST)),
            forms(&|index, (placed, seen, ..)| {
                let keys = format!(
                    "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
                     /BBox [0 0 200 200] /XStep 200 /YStep 200 {}",
                    own(index)
                );
                raw_stream(&keys, (clip(*seen) + &draw(placed)).as_bytes())
            }),
        ),
    ];
    for (way, content, entries, drawers) in ways {
        let objects = drawers.into_iter().chain((0..cases.len()).map(of));
        let file = sheet(&content, &entries, &objects.collect::<Vec<_>>());
        for mode in [
            ImageMode::Keep,
            ImageMode::Blank,
            ImageMode::Remove,
            ImageMode::RemoveUnlessInvisible,
        ] {
            let what = format!("{way}, {mode:?}");
            let options = RedactionOptions {
                images: mode,
                line_art: LineArtMode::Keep,
                ..RedactionOptions::default()
            };
            let (after, report) = redacted(&what, &file, &[AREA], &options);
            let images = images(&after);
            assert_eq!(images.len(), cases.len(), "{what}");
            let mut taken = 0;
            for (index, (placed, _, stays, stays_unseen)) in cases.iter().enumerate() {
                let gone = covered(*placed, size, &[AREA]);
                let in_part = gone.iter().filter(|gone| !**gone).count();
                let expected = match mode {
                    ImageMode::Blank => in_part,
                    ImageMode::Remove if !stays => 0,
                    ImageMode::RemoveUnlessInvisible if !stays_unseen => 0,
                    _ => 64,
                };
                let samples = images.iter().flat_map(|image| &image.samples);
                let left = samples.filter(|sample| **sample == said(index)).count();
                assert_eq!(left, expected, "{what}: {index}");
                taken += usize::from(expected < 64);
            }
            assert_eq!(report.images, taken, "{what}");
            let is_named = way == "in a cell" && mode == ImageMode::Blank;
            assert_eq!(
                report.warnings.is_empty(),
                !is_named,
                "{what}: {:?}",
                report.warnings
            );
        }
    }
}

/// A form that is drawn twice at one place, under a clip that hides what it draws and under
/// none, draws it once where it can be seen: the second is no place it was measured at.
#[test]
fn an_image_is_seen_where_any_place_shows_it() {
    let own = "/Resources << /XObject << /Im0 6 0 R >> >>";
    let entries = "/Resources << /XObject << /Fm0 5 0 R >> >>";
    let options = RedactionOptions {
        images: ImageMode::RemoveUnlessInvisible,
        ..RedactionOptions::default()
    };
    let inline = "BI /W 1 /H 1 /BPC 8 /CS /G ID a EI";
    let (hidden, shown) = ("q 0 0 9 9 re W n /Fm0 Do Q", "/Fm0 Do");
    for (draws, content, goes) in [
        ("/Im0 Do", [hidden, hidden].join(" "), false),
        ("/Im0 Do", [hidden, shown].join(" "), true),
        ("/Im0 Do", [shown, hidden].join(" "), true),
        (inline, [hidden, hidden].join(" "), false),
        (inline, [hidden, shown].join(" "), true),
        (inline, [shown, hidden].join(" "), true),
    ] {
        let of_form = form(&format!("q 50 0 0 50 100 100 cm {draws} Q"), own);
        let file = sheet(&content, entries, &[of_form, gray_of((4, 4), "").0]);
        let area = [110.0, 110.0, 120.0, 120.0];
        let what = format!("{content}: {draws}");
        let (after, report) = redacted(&what, &file, &[area], &options);
        assert_eq!(
            (report.images, report.warnings.len()),
            (usize::from(goes), 0),
            "{what}"
        );
        let blank = images(&after)
            .iter()
            .filter(|image| image.samples == [255])
            .count();
        assert_eq!(blank > 0, goes, "{what}");
    }
}

/// **Each place that draws an image loses what is under the rectangles there**, and no more:
/// two places that lose something else draw two images, one that loses nothing the image as
/// it was, and so does another page.
#[test]
fn an_image_is_blanked_at_each_place_alone() {
    let size = (10, 10);
    let (object, samples) = gray_of(size, "");
    let at = |x: f64, y: f64| [50.0, 0.0, 0.0, 50.0, x, y];
    let areas = [[10.0, 10.0, 30.0, 30.0], [110.0, 40.0, 120.0, 55.0]];
    let gone = |placed: Placed| whitened(&samples, &covered(placed, size, &areas));
    let drawn = |document: &Document| -> Vec<(u32, Vec<u8>)> {
        let number = |image: &PageImage| image.reference.expect("an object").num;
        let images = images(document);
        images
            .iter()
            .map(|image| (number(image), image.samples.clone()))
            .collect()
    };

    // At two of three places, and at one of them twice.
    let placed = [
        at(0.0, 0.0),
        at(100.0, 10.0),
        at(100.0, 100.0),
        at(0.0, 0.0),
    ];
    let file = page_of(&placed, std::slice::from_ref(&object));
    let (after, report) = redacted("an image drawn thrice", &file, &areas, &BLANK);
    assert_eq!((report.images, report.warnings), (2, vec![]));
    let images = drawn(&after);
    let expected = [gone(placed[0]), gone(placed[1]), samples.clone()];
    assert_eq!(images.len(), 3);
    for image in &expected {
        let count = images
            .iter()
            .filter(|(_, samples)| samples == image)
            .count();
        assert_eq!(count, 1);
    }
    let kept = images.iter().find(|(number, _)| *number == FIRST);
    assert_eq!(kept.map(|(_, samples)| samples), Some(&samples), "it stays");

    // Under a rectangle wherever it is drawn: what it was is in no stream.
    let file = page_of(&placed[..2], std::slice::from_ref(&object));
    let (after, report) = redacted("an image drawn twice", &file, &areas, &BLANK);
    assert_eq!((report.images, report.warnings), (2, vec![]));
    let first = (FIRST, expected[0].clone());
    assert!(
        drawn(&after).contains(&first),
        "the first is written where it was"
    );
    assert!(!holds(&after, &samples));
    let second = drawn(&after).into_iter().find(|image| *image != first);
    assert_eq!(
        second.map(|(_, samples)| samples),
        Some(expected[1].clone())
    );

    // In a form that is drawn at two places, which are two forms then.
    let inner = "q 50 0 0 50 0 0 cm /Im0 Do Q";
    let own = "/Resources << /XObject << /Im0 6 0 R >> >>";
    let content = "/Fm0 Do q 1 0 0 1 100 10 cm /Fm0 Do Q";
    let entries = "/Resources << /XObject << /Fm0 5 0 R >> >>";
    let file = sheet(content, entries, &[form(inner, own), object.clone()]);
    let (after, report) = redacted("an image in a form", &file, &areas, &BLANK);
    assert_eq!((report.images, report.warnings), (2, vec![]));
    let images: Vec<Vec<u8>> = drawn(&after)
        .into_iter()
        .map(|(_, samples)| samples)
        .collect();
    assert_eq!(images.len(), 2);
    assert!(images.contains(&expected[0]) && images.contains(&expected[1]));
    assert!(!holds(&after, &samples));

    // On two pages, of which one is redacted.
    let page = |content: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIZE} {SIZE}] /Contents {content} 0 R \
             /Resources << /XObject << /Im0 6 0 R >> >> >>"
        )
    };
    let file = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        page(5).into_bytes(),
        page(5).into_bytes(),
        raw_stream("", b"q 50 0 0 50 0 0 cm /Im0 Do Q"),
        object,
    ]);
    let (after, report) = redacted("an image of two pages", &file, &areas, &BLANK);
    assert_eq!((report.images, report.warnings), (1, vec![]));
    let of_page = |page: u32| {
        let images = after.page(page).expect("a page").images();
        (
            images[0].reference.map(|image| image.num),
            images[0].samples.clone(),
        )
    };
    assert_eq!(of_page(1), (Some(6), samples));
    assert_eq!(of_page(0).1, expected[0]);
}

/// An image in the cell of a tiling pattern is the one image of every tile: what is under a
/// rectangle at any goes at each, which is said. So it is of a form there.
#[test]
fn an_image_in_a_cell_is_blanked_for_every_tile() {
    let size = (10, 10);
    let (object, samples) = gray_of(size, "");
    let cell = |content: &str, own: &str| {
        let entries = format!(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 50 50] \
             /XStep 50 /YStep 50 /Resources << /XObject << {own} >> >>"
        );
        raw_stream(&entries, content.as_bytes())
    };
    let draws = "q 50 0 0 50 0 0 cm /Im0 Do Q";
    let content = "/Pattern cs /P0 scn 0 0 200 200 re f";
    let entries = "/Resources << /Pattern << /P0 5 0 R >> >>";
    let areas = [[5.0, 5.0, 15.0, 15.0], [135.0, 110.0, 145.0, 120.0]];
    let in_cell = [[5.0, 5.0, 15.0, 15.0], [35.0, 10.0, 45.0, 20.0]];
    let gone = covered([50.0, 0.0, 0.0, 50.0, 0.0, 0.0], size, &in_cell);
    let own = "/Resources << /XObject << /Im0 6 0 R >> >>";
    for (name, objects) in [
        ("Im0", vec![cell(draws, "/Im0 6 0 R"), object.clone()]),
        (
            "Im0",
            vec![
                cell("/Fm0 Do", "/Fm0 7 0 R"),
                object.clone(),
                form(draws, own),
            ],
        ),
    ] {
        let file = sheet(content, entries, &objects);
        let (after, report) = redacted("an image in a cell", &file, &areas, &BLANK);
        let (form, placements) = (name.as_bytes().to_vec(), 2);
        let named = RedactionWarning::RepeatedForm { form, placements };
        assert_eq!((report.images, report.warnings), (1, vec![named]));
        let image = after.image_samples(ObjRef::new(6, 0)).expect("it reads");
        assert_eq!(image.samples, whitened(&samples, &gone));
    }
}

/// **What masks an image loses what is under the rectangles too**, each mask in a size of
/// its own: a signature is nothing but the outline that its mask has. One that lets the
/// same be seen everywhere has none, and stays; and another image draws the mask as it was.
#[test]
fn what_masks_an_image_is_blanked_with_it() {
    let size = (10, 10);
    let placed = [50.0, 0.0, 0.0, 50.0, 20.0, 20.0];
    let areas = [[10.0, 10.0, 41.0, 33.0]];
    let of_mask =
        |keys: &str, samples: &[u8]| image(&format!("/Width 7 /Height 5 {keys}"), samples);
    let gray = "/BitsPerComponent 8 /ColorSpace /DeviceGray";
    let gone = covered(placed, (7, 5), &areas);
    let (soft, bits) = (noise(7 * 5, 31), noise(bytes_of((7, 5), 1), 32));
    for (key, mask, fill) in [
        ("SMask", of_mask(gray, &soft), 0),
        (
            "SMask",
            of_mask(&format!("{gray} /Decode [1 0]"), &soft),
            255,
        ),
        ("Mask", of_mask("/ImageMask true", &bits), 1),
        ("Mask", of_mask("/ImageMask true /Decode [1 0]", &bits), 0),
    ] {
        let (object, samples) = gray_of(size, &format!("/{key} 6 0 R"));
        let mut file = page_of(&[placed], &[object.clone(), mask.clone()]);
        let before = Document::open(file.clone()).expect("the fixture opens");
        let mask_before = before.image_samples(ObjRef::new(6, 0)).expect("it reads");
        let (after, report) = redacted(key, &file, &areas, &BLANK);
        assert_eq!((report.images, report.warnings), (1, vec![]));
        let (_, left) = the_image(&after);
        assert_eq!(
            left.samples,
            whitened(&samples, &covered(placed, size, &areas))
        );
        let mask_of = |document: &Document| {
            let cos = document.cos();
            let object = cos.get(ObjRef::new(FIRST, 0)).expect("the image");
            let mask = object
                .as_dict()
                .and_then(|dict| dict.get_ref(cos.intern(key.as_bytes())));
            let mask = mask.expect("it is masked");
            (mask.num, document.image_samples(mask).expect("it reads"))
        };
        let (number, mask_after) = mask_of(&after);
        assert_ne!(number, 6);
        blanked(&mask_before, &mask_after, &gone, &[fill], key);
        assert!(
            after.image_samples(ObjRef::new(6, 0)).is_err(),
            "nothing draws it now"
        );

        // The page draws the mask itself as well, where no rectangle is.
        let beside = [30.0, 0.0, 0.0, 30.0, 150.0, 150.0];
        let content = [("Im0", placed), ("Im1", beside)].map(|(name, [a, b, c, d, e, f])| {
            format!("q {a} {b} {c} {d} {e} {f} cm /{name} Do Q\n")
        });
        let entries = "/Resources << /XObject << /Im0 5 0 R /Im1 6 0 R >> >>";
        file = sheet(&content.concat(), entries, &[object, mask]);
        let (after, _) = redacted(key, &file, &areas, &BLANK);
        blanked(&mask_before, &mask_of(&after).1, &gone, &[fill], key);
        assert_eq!(
            after.image_samples(ObjRef::new(6, 0)).ok(),
            Some(mask_before),
            "{key}"
        );
    }

    let (object, _) = gray_of(size, "/SMask 6 0 R");
    let even = of_mask(gray, &[128; 35]);
    let file = page_of(&[placed], &[object, even]);
    let (after, _) = redacted("an even mask", &file, &areas, &BLANK);
    assert_eq!(
        after
            .image_samples(ObjRef::new(6, 0))
            .expect("it stays")
            .samples,
        [128; 35]
    );

    // The opacity a codestream has of its own, which the page reads.
    let (width, height) = (10u32, 10u32);
    let channels = noise(200, 33);
    let boxed = jp2(
        &codestream(&channels, size, 2),
        (width, height),
        (2, 8),
        17,
        Last::Opacity,
    );
    let keys = format!("/Width {width} /Height {height} /Filter /JPXDecode /SMaskInData 1");
    let file = page_of(&[placed], &[image(&keys, &boxed)]);
    let (after, report) = redacted("an image with an opacity", &file, &areas, &BLANK);
    assert_eq!((report.images, report.warnings), (1, vec![]));
    let gone = covered(placed, size, &areas);
    let channel = |at: usize| {
        channels
            .iter()
            .skip(at)
            .step_by(2)
            .copied()
            .collect::<Vec<u8>>()
    };
    let left = images(&after).remove(0);
    assert_eq!(left.samples, whitened(&channel(0), &gone));
    let unseen = channel(1);
    let unseen = unseen
        .iter()
        .zip(&gone)
        .map(|(sample, gone)| if *gone { 0 } else { *sample });
    let mask = left.soft_mask.expect("it is masked still");
    assert_eq!(mask.samples, unseen.collect::<Vec<u8>>());
}

/// An image that cannot be blanked in part goes whole, and is named: one that nothing
/// reads, that is shorter than it says, that has a mask nobody can read, or whose codec
/// says of it what no samples can.
#[test]
fn an_image_that_cannot_be_read_goes_whole_and_is_named() {
    let size = (10, 10);
    let placed = [50.0, 0.0, 0.0, 50.0, 20.0, 20.0];
    let areas = [[10.0, 10.0, 41.0, 33.0]];
    let gray = "/Width 10 /Height 10 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let samples = noise(100, 41);
    let channels = codestream(&noise(200, 33), size, 2);
    let premultiplied = jp2(&channels, (10, 10), (2, 8), 17, Last::Premultiplied);
    let coded = "/Width 10 /Height 10 /Filter /JPXDecode /SMaskInData 2";
    let broken = image(&format!("{gray} /Filter /DCTDecode"), &samples);
    for (what, object, mask) in [
        ("no JPEG", broken.clone(), None),
        ("short", image(gray, &samples[..90]), None),
        (
            "of no known coding",
            image(&format!("{gray} /Filter /Other"), &samples),
            None,
        ),
        (
            "a broken mask",
            image(&format!("{gray} /SMask 6 0 R"), &samples),
            Some(broken),
        ),
        ("premultiplied", image(coded, &premultiplied), None),
        (
            "of no size",
            image("/BitsPerComponent 8 /ColorSpace /DeviceGray", &samples),
            None,
        ),
    ] {
        let objects: Vec<Vec<u8>> = std::iter::once(object).chain(mask).collect();
        let file = page_of(&[placed], &objects);
        let (after, report) = redacted(what, &file, &areas, &BLANK);
        let whole = RedactionWarning::WholeImage {
            image: b"Im0".to_vec(),
            images: 1,
        };
        assert_eq!((report.images, report.warnings), (1, vec![whole]), "{what}");
        let left = after.image_samples(ObjRef::new(FIRST, 0)).expect("a blank");
        assert_eq!((left.width, left.height), (1, 1), "{what}");
        assert!(!holds(&after, &samples[..90]), "{what}");

        let beside = [[100.0, 100.0, 120.0, 120.0]];
        let (_, report) = redacted(what, &file, &beside, &BLANK);
        assert_eq!((report.images, report.warnings), (0, vec![]), "{what}");
    }
}

/// An inline image loses what is under the rectangles as one that is an object does, and is
/// written whole where that is nothing; one that is not read goes whole, and is named.
#[test]
fn an_inline_image_is_blanked_where_it_is_covered() {
    let samples = noise(100, 51);
    let hex = |data: &[u8]| -> String {
        data.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            + ">"
    };
    let entries = "/Resources << /ColorSpace << /Cs0 [/Indexed /DeviceGray 255 5 0 R] >> >>";
    let lookup: Vec<u8> = (0..=255).rev().collect();
    let draws = |keys: &str, data: &str, x: f64| {
        format!("q 50 0 0 50 {x} 20 cm BI {keys} ID {data} EI Q\n")
    };
    let areas = [[10.0, 10.0, 41.0, 33.0]];
    let gone = covered([50.0, 0.0, 0.0, 50.0, 20.0, 20.0], (10, 10), &areas);
    for (keys, fill, components) in [
        ("/W 10 /H 10 /BPC 8 /CS /G /F /AHx", 255, 1),
        (
            "/Width 10 /Height 10 /BitsPerComponent 8 /ColorSpace /Cs0 /Filter /AHx",
            0,
            1,
        ),
        ("/W 10 /H 10 /BPC 8 /CS /G /D [1 0] /F [/AHx] /I true", 0, 1),
        ("/W 5 /H 10 /BPC 4 /CS /CMYK /F /AHx", 0, 4),
    ] {
        let data = hex(&samples);
        let content = draws(keys, &data, 20.0) + &draws(keys, &data, 100.0);
        let file = sheet(&content, entries, &[raw_stream("", &lookup)]);
        let (after, report) = redacted(keys, &file, &areas, &BLANK);
        assert_eq!((report.images, report.warnings), (1, vec![]), "{keys}");
        let as_it_was = format!("BI {keys} ID {data} EI");
        let left = streams(&after).matches(&as_it_was).count();
        assert_eq!(left, 1, "{keys}: the one beside the rectangle");
        let images = images(&after);
        let shapes = images
            .iter()
            .map(|image| (image.width, image.height, image.components));
        let width = if components == 4 { 5 } else { 10 };
        assert_eq!(
            shapes.collect::<Vec<_>>(),
            vec![(width, 10, components); 2],
            "{keys}"
        );
        assert_eq!(images[1].samples, samples, "{keys}");
        assert_eq!(images[0].decode, images[1].decode, "{keys}");
        assert_eq!(images[0].color_space, images[1].color_space, "{keys}");
        if components == 1 {
            let expected = samples.iter().zip(&gone);
            let expected = expected.map(|(sample, gone)| if *gone { fill } else { *sample });
            assert_eq!(images[0].samples, expected.collect::<Vec<u8>>(), "{keys}");
        } else {
            let gone = covered([50.0, 0.0, 0.0, 50.0, 20.0, 20.0], (5, 10), &areas);
            let pixels = |samples: &[u8]| pixels_in(samples, (5, 10), (4, 4));
            let (before, after) = (pixels(&samples), pixels(&images[0].samples));
            for (at, gone) in gone.iter().enumerate() {
                let expected = if *gone { &vec![0; 4] } else { &before[at] };
                assert_eq!(&after[at], expected, "{keys}, {at}");
            }
        }
    }

    for keys in [
        "/W 10 /H 10 /BPC 8 /CS /G /F [/AHx /DCT]",
        "/W 10 /H 11 /BPC 8 /CS /G /F /AHx",
    ] {
        let draw = draws(keys, &hex(&samples), 20.0);
        let file = sheet(&(draw.clone() + &draw), entries, &[raw_stream("", &lookup)]);
        let (after, report) = redacted(keys, &file, &areas, &BLANK);
        let whole = RedactionWarning::WholeImage {
            image: Vec::new(),
            images: 2,
        };
        assert_eq!((report.images, report.warnings), (2, vec![whole]), "{keys}");
        let sizes = images(&after);
        let sizes = sizes.iter().map(|image| (image.width, image.height));
        assert_eq!(sizes.collect::<Vec<_>>(), [(1, 1); 2], "{keys}");
        assert!(
            !streams(&after).contains(&hex(&samples[..20])[..40]),
            "{keys}"
        );
    }
}

/// Rectangles that are taken one after another leave what they do when they are taken at
/// once: an image that was written is read as it is now.
#[test]
fn an_image_is_blanked_again_as_it_stands() {
    let placed = [50.0, 0.0, 0.0, 50.0, 20.0, 20.0];
    let areas = [[10.0, 10.0, 41.0, 33.0], [50.0, 30.0, 59.0, 90.0]];
    let (object, _) = gray_of((10, 10), "/SMask 6 0 R");
    let mask = gray_of((7, 5), "").0;
    let file = page_of(&[placed], &[object, mask]);
    let (at_once, _) = redacted("two rectangles", &file, &areas, &BLANK);
    let mut editor = Document::open(file.clone()).expect("it opens").editor();
    for area in areas {
        let area = rect(area);
        let report = redact::apply_with(&mut editor, 0, &[Redaction { area, mark: false }], &BLANK);
        let RedactionReport {
            images, warnings, ..
        } = report.expect("a page");
        assert_eq!((images, warnings), (1, vec![]));
    }
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let saved = written_support::Handed::from(saved).with_copies(editor.copies());
    let one_by_one = written_support::rewritten("one after the other", &file, saved);
    let drawn = |document: &Document| {
        let mut image = images(document).remove(0);
        let mask = image.soft_mask.take().expect("it is masked");
        (image.samples, mask.samples)
    };
    assert_eq!(drawn(&at_once), drawn(&one_by_one));
    assert_eq!(differing(&at_once, &one_by_one, areas[0]), (0, 0));
}

/// One object that is an image where one thing draws it, and the content of a soft mask's
/// group where another does: it goes whole where a rectangle covers anything of the image,
/// whichever is met first, in every mode that removes images.
#[test]
fn an_image_that_is_content_as_well_goes_whole() {
    let words = "BT /F0 20 Tf 10 50 Td (SECRET) Tj ET ";
    let samples = words.repeat(3);
    let object = raw_stream(
        &format!(
            "/Type /XObject /Subtype /Image /BBox [0 0 200 200] /Width {} /Height 3 \
             /BitsPerComponent 8 /ColorSpace /DeviceGray /Resources << /Font << /F0 6 0 R >> >>",
            words.len()
        ),
        samples.as_bytes(),
    );
    let face = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec();
    let entries = "/Resources << /XObject << /Im0 5 0 R >> \
                   /ExtGState << /G0 << /SMask << /S /Luminosity /G 5 0 R >> >> >> >>";
    let (image, group) = ("q 90 0 0 90 0 0 cm /Im0 Do Q ", "q /G0 gs 0 0 9 9 re f Q ");
    for content in [format!("{image}{group}"), format!("{group}{image}")] {
        let file = sheet(&content, entries, &[object.clone(), face.clone()]);
        for options in [BLANK, RedactionOptions::default()] {
            let areas = [[0.0, 45.0, 60.0, 70.0]];
            let (after, report) = redacted("an image and content", &file, &areas, &options);
            assert_eq!(report.images, 1, "{content}: {options:?}");
            assert!(
                !streams(&after).contains("SECRET"),
                "{content}: {options:?}"
            );
        }
    }
}

/// A picture of four by four gray samples, which spell `text`.
fn picture(text: &str, entries: &str) -> Vec<u8> {
    assert_eq!(text.len(), 16);
    let entries =
        format!("/Type /XObject /Subtype /Image /Width 4 /Height 4 /BitsPerComponent 8 {entries}");
    raw_stream(&entries, text.as_bytes())
}

/// An image that goes takes with it what it was drawn with: the mask that has its outline,
/// its other sizes, the shapes that its coder kept apart and what a writer said of it. What
/// something else draws or names of that stays.
#[test]
fn what_a_scrubbed_image_was_drawn_with_goes_too() {
    let gray = "/ColorSpace /DeviceGray";
    let colours = "/ColorSpace [/Indexed /DeviceGray 9 11 0 R]";
    let image = format!(
        "{colours} /SMask 6 0 R /Alternates [<< /Image 7 0 R >> << /Image 8 0 R >>] \
         /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals 9 0 R >> /Metadata 10 0 R"
    );
    let objects = [
        picture("the image itself", &image),
        picture("its very outline", gray),
        picture("its smaller size", gray),
        picture("one also visible", colours),
        raw_stream("", b"the shapes of it"),
        raw_stream("/Type /Metadata /Subtype /XML", b"what is said of it"),
        raw_stream("", b"every gray"),
    ];
    let content = "q 80 0 0 80 60 60 cm /Im0 Do Q q 40 0 0 40 0 0 cm /Im1 Do Q";
    let entries = "/Resources << /XObject << /Im0 5 0 R /Im1 8 0 R >> >>";
    let file = sheet(content, entries, &objects);
    let area = [70.0, 70.0, 90.0, 90.0];
    let options = RedactionOptions::default();
    let (after, report) = redacted("an image with a mask", &file, &[area], &options);
    assert_eq!((report.images, report.warnings.len()), (1, 0));
    let left = streams(&after);
    for gone in ["itself", "outline", "smaller", "shapes", "said"] {
        assert!(!left.contains(gone), "{gone}: {left}");
    }
    for kept in ["one also visible", "every gray"] {
        assert!(left.contains(kept), "{kept}: {left}");
    }

    let beside = [0.0, 100.0, 50.0, 150.0];
    let (after, report) = redacted("an image beside", &file, &[beside], &options);
    assert_eq!((report.images, report.warnings.len()), (0, 0));
    assert!(
        streams(&after).contains("its very outline"),
        "nothing was cut"
    );
}

/// An image that was masked, by another or by a colour of its own, hides nothing once it is
/// scrubbed: what stands behind it is seen where the mask let it be, and everywhere. One
/// that hid what is behind it still does.
#[test]
fn a_scrubbed_image_that_was_masked_hides_nothing() {
    let gray = "/ColorSpace /DeviceGray";
    let square = "0 0 1 rg 60 60 80 80 re f";
    let content = format!("{square} q 80 0 0 80 60 60 cm /Im0 Do Q");
    let entries = "/Resources << /XObject << /Im0 5 0 R >> >>";
    let area = [130.0, 130.0, 150.0, 150.0];
    let bare = sheet(square, "", &[]);
    let bare = Document::open(bare).expect("the fixture opens");
    let options = RedactionOptions {
        line_art: LineArtMode::Keep,
        ..RedactionOptions::default()
    };
    let decode = "/ImageMask true /BitsPerComponent 1 /Decode [1 0]";
    let stencil = format!("/Type /XObject /Subtype /Image /Width 4 /Height 4 {decode}");
    for (masked, hides) in [
        ("/SMask 6 0 R", false),
        ("/Mask 7 0 R", false),
        ("/Mask [97 120]", false),
        ("/Mask /None", true),
        ("", true),
    ] {
        let objects = [
            picture("the image itself", &format!("{gray} {masked}")),
            picture("its very outline", gray),
            raw_stream(&stencil, b"mask"),
        ];
        let file = sheet(&content, entries, &objects);
        let (after, report) = redacted("a masked image", &file, &[area], &options);
        assert_eq!((report.images, report.warnings.len()), (1, 0), "{masked}");
        let (hidden, _) = differing(&bare, &after, [60.0, 60.0, 140.0, 140.0]);
        assert_eq!(hidden, if hides { 80 * 80 } else { 0 }, "{masked}");
    }
}

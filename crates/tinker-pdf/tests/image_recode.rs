//! **Image recompression and downsampling on save** — `SaveOptions::images`.
//!
//! Every expected answer here is either the generator's input (a lossless
//! coding must give back exactly the samples the test wrote) or arithmetic
//! done in this file from the standards' own formulas: a box filter's block
//! means by hand, and a JPEG's error bound from T.81 A.3.3's DCT and the
//! caller's quantisation table. No decoder's output is the answer to anything
//! a save writes (ruling 13); the repository's decoders are only how those
//! bytes are read back, as any reader would. Where an image starts as a JPEG
//! its samples are what the filters crate decodes, which that crate's own
//! tests hold to T.81.

// The bound below is T.81's sums written as T.81 writes them, over `x`, `y`,
// `u` and `v`; an iterator chain would hide which index is which.
#![allow(clippy::needless_range_loop)]

use tinker_pdf::{
    write::save, BilevelCodec, ContinuousCodec, Document, ImageCoding, ImageOutcome, ImagePolicy,
    ImageRecoding, ImageReport, ImageSamples, ImageSpace, JpegHuffman, JpegPreset, JpegProcess,
    JpegTables, MeasuredAt, RenderOptions, Resampling, SampleCodec, SampleRefusal, SaveOptions,
    UntouchedImageReason,
};
use tinker_pdf_cos::{CosDocument, Encryption, Name, ObjRef, Object, WriteMode, WriteOptions};

// Every save here rewrites a document the test assembled by hand, with no
// cross-reference table, so each is held to the validate-on-save helper as a
// rewrite of it (`docs/design/validate-on-save.md`).
mod written_support;
use written_support::rewritten;

mod codec_support;
use codec_support::{flat_jpeg, jp2, Last};

// ---------------------------------------------------------------------------
// Fixtures.
// ---------------------------------------------------------------------------

/// A one-page document of `width` x `height` points around `content`, with
/// `resources` and `objects` numbered from 5.
fn pdf(content: &str, width: u32, height: u32, resources: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}]\n\
   /Resources {resources} /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
        content.len()
    )
    .into_bytes();
    for (index, object) in objects.iter().enumerate() {
        out.extend_from_slice(format!("{} 0 obj\n", index + 5).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
            objects.len() + 5
        )
        .as_bytes(),
    );
    out
}

/// A stream object: `dict` and raw `data`.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// An image XObject whose samples are stored as hex, so the stored stream is
/// twice their size and any real coding is smaller.
fn hex_image(dict: &str, samples: &[u8]) -> Vec<u8> {
    let mut hex: Vec<u8> = samples
        .iter()
        .flat_map(|b| format!("{b:02x}").into_bytes())
        .collect();
    hex.push(b'>');
    stream(
        &format!("/Type /XObject /Subtype /Image {dict} /Filter /ASCIIHexDecode"),
        &hex,
    )
}

/// Grey 8-bit samples: a ramp with a few spikes, compressible and not flat.
fn grey(width: usize, height: usize) -> Vec<u8> {
    (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            if (x * 7 + y * 3) % 23 == 0 {
                250
            } else {
                ((x * 10 + y * 3) % 200) as u8
            }
        })
        .collect()
}

/// RGB 8-bit samples.
fn rgb(width: usize, height: usize) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            [
                (x * 20 % 256) as u8,
                (y * 25 % 256) as u8,
                ((x + y) * 7 % 256) as u8,
            ]
        })
        .collect()
}

/// A one-bit raster `width` wide: a frame and a diagonal band, rows padded
/// to whole bytes with zero bits. 1 is white in a one-bit DeviceGray image.
fn bilevel(width: usize, height: usize) -> Vec<u8> {
    let stride = width.div_ceil(8);
    let mut out = vec![0u8; stride * height];
    for y in 0..height {
        for x in 0..width {
            let ink = x == 0 || y == 0 || x == width - 1 || y == height - 1 || (x + 2 * y) % 11 < 3;
            if !ink {
                out[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

/// A scan of print, 1 for white and rows padded with zero bits: ten letters in
/// no order over lines, two of them struck through, and dust.
fn scan(width: usize, height: usize) -> Vec<u8> {
    // Five dots across by seven down, each dot two pixels square.
    const LETTERS: [[u8; 7]; 10] = [
        [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    ];
    let mut state = 0x2545_F491u32;
    let mut below = |n: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 16) as usize % n
    };
    let mut ink = vec![false; width * height];
    for y in (4..height.saturating_sub(14)).step_by(20) {
        let mut x = 4;
        while x + 10 < width {
            let letter = &LETTERS[below(10)];
            for (dy, dx) in (0..14).flat_map(|dy| (0..10).map(move |dx| (dy, dx))) {
                ink[(y + dy) * width + x + dx] = letter[dy / 2] & (0b10000 >> (dx / 2)) != 0;
            }
            x += 13 + below(4);
        }
    }
    for row in [11, 51].into_iter().filter(|&row| row < height) {
        ink[row * width..][..width / 2].fill(true);
    }
    for _ in 0..40 {
        ink[below(height) * width + below(width)] = true;
    }
    let stride = width.div_ceil(8);
    let mut out = vec![0; stride * height];
    for (at, _) in ink.iter().enumerate().filter(|(_, ink)| !**ink) {
        out[at / width * stride + at % width / 8] |= 0x80 >> (at % width % 8);
    }
    out
}

/// The significant bits of a one-bit raster, padding dropped.
fn bits(raster: &[u8], width: usize, height: usize) -> Vec<bool> {
    let stride = width.div_ceil(8);
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (y, x)))
        .map(|(y, x)| {
            raster
                .get(y * stride + x / 8)
                .is_some_and(|b| b & (0x80 >> (x % 8)) != 0)
        })
        .collect()
}

fn recode(continuous: ContinuousCodec, bilevel: BilevelCodec) -> SaveOptions {
    SaveOptions {
        images: ImagePolicy::Recode(ImageRecoding::new(continuous, bilevel)),
        ..SaveOptions::default()
    }
}

/// Saves `bytes` with `options` and hands back the saved document, held to the
/// validate-on-save helper as a rewrite of `bytes`, and the pass's report.
#[track_caller]
fn saved(bytes: Vec<u8>, options: &SaveOptions) -> (Document, ImageReport) {
    let document = Document::open(bytes.clone()).expect("it opens");
    let mut editor = document.editor();
    let out = save(&mut editor, options);
    let report = match out.images {
        ImageOutcome::Recoded(report) => report,
        other => panic!("a rewrite reports `Recoded`, not {other:?}"),
    };
    (
        rewritten("a page of images, recoded", &bytes, out.bytes),
        report,
    )
}

/// `bytes` saved with the filters of its streams undone, held as [`saved`]
/// holds a save.
#[track_caller]
fn undone(bytes: Vec<u8>) -> Document {
    let options = SaveOptions {
        write: WriteOptions {
            undo_filters: true,
            ..WriteOptions::default()
        },
        ..SaveOptions::default()
    };
    let document = Document::open(bytes.clone()).expect("it opens");
    let out = save(&mut document.editor(), &options);
    rewritten("a page of images, undone", &bytes, out.bytes)
}

/// The names of the filters object `number` is behind, in their order.
fn filters_of(doc: &CosDocument, number: u32) -> Vec<String> {
    let filter = dict_of(doc, number).get(Name::FILTER).cloned();
    let filters = match filter {
        None => Vec::new(),
        Some(Object::Array(filters)) => filters,
        Some(filter) => vec![filter],
    };
    let named = |filter: &Object| doc.name_bytes(filter.as_name()?);
    let names = filters.iter().filter_map(named);
    names
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .collect()
}

fn dict_of(doc: &CosDocument, number: u32) -> tinker_pdf_cos::Dict {
    doc.get(ObjRef::new(number, 0))
        .expect("the object")
        .as_dict()
        .cloned()
        .expect("a stream")
}

fn name_of(doc: &CosDocument, dict: &tinker_pdf_cos::Dict, key: &[u8]) -> Option<String> {
    dict.get_name(doc.intern(key))
        .and_then(|n| doc.name_bytes(n))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

fn int_of(doc: &CosDocument, dict: &tinker_pdf_cos::Dict, key: &[u8]) -> Option<i64> {
    dict.get_int(doc.intern(key))
}

fn render(document: &Document) -> Vec<u8> {
    document
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
        .data
}

// ---------------------------------------------------------------------------
// Samples in an image's own colour space.
// ---------------------------------------------------------------------------

/// Object 5 of a document that draws it, read as a writer reads an image.
fn samples_of(object: Vec<u8>) -> Result<ImageSamples, SampleRefusal> {
    let bytes = pdf(
        "q 72 0 0 72 0 0 cm /Im Do Q",
        72,
        72,
        "<< /XObject << /Im 5 0 R >> >>",
        &[object],
    );
    let document = Document::open(bytes).expect("it opens");
    document.image_samples(ObjRef::new(5, 0))
}

/// An image XObject of `keys` over `data`.
fn image(keys: &str, data: &[u8]) -> Vec<u8> {
    stream(&format!("/Type /XObject /Subtype /Image {keys}"), data)
}

/// `samples` as a baseline JPEG of one component or three.
fn jpeg(samples: &[u8], width: usize, height: usize, components: usize) -> Vec<u8> {
    use tinker_pdf_filters::{jpeg_encode, JpegOptions, JpegSource, JpegSourceColour};
    jpeg_encode(
        &JpegSource {
            width: width as u32,
            height: height as u32,
            colour: if components == 1 {
                JpegSourceColour::Gray
            } else {
                JpegSourceColour::Rgb
            },
            stride: width * components,
            data: samples,
        },
        &JpegOptions::default(),
    )
    .expect("a JPEG")
}

/// `samples` as a lossless bare codestream, `components` values a pixel of
/// `precision` bits, which says nothing of what they mean.
fn codestream(
    samples: &[u8],
    (width, height): (usize, usize),
    components: usize,
    precision: u8,
) -> Vec<u8> {
    use tinker_pdf_filters::{jpx_encode, JpxColour, JpxOptions, JpxSource};
    jpx_encode(
        &JpxSource {
            width: width as u32,
            height: height as u32,
            components: components as u16,
            precision,
            signed: false,
            colour: JpxColour::Unstated,
            stride: width * components * usize::from(precision.div_ceil(8)),
            data: samples,
        },
        &JpxOptions::default(),
    )
    .expect("a codestream")
}

/// A one-bit raster as T.6 codes it, its bits the page's own polarity.
fn fax(raster: &[u8], width: usize, height: usize) -> Vec<u8> {
    tinker_pdf_filters::ccitt_g4_encode(&tinker_pdf_filters::CcittSource {
        columns: width as u32,
        rows: height as u32,
        black_is_1: false,
        stride: width.div_ceil(8),
        end_of_block: true,
        data: raster,
    })
    .expect("a fax")
}

/// A one-bit raster as one T.88 generic region on a page of its own, in the
/// embedded organisation `/JBIG2Decode` reads: a set bit is black there, and a
/// clear one on the page (7.4.7).
fn jbig2(raster: &[u8], width: usize, height: usize) -> Vec<u8> {
    let inverted: Vec<u8> = raster.iter().map(|b| !b).collect();
    let region = tinker_pdf_filters::jbig2_generic_region_segment(
        &tinker_pdf_filters::Jbig2GenericSource {
            width: width as u32,
            height: height as u32,
            template: 0,
            tpgdon: false,
            at: [(3, -1), (-3, -1), (2, -2), (-2, -2)],
            stride: width.div_ceil(8),
            data: &inverted,
        },
        0,
        0,
        0,
    )
    .expect("a region");
    // T.88 7.2: the number, the type, no segment referred to, page 1 and the
    // length; and 7.4.8's page information, white and unstriped.
    let segment = |number: u8, kind: u8, data: &[u8]| {
        let mut out = vec![0, 0, 0, number, kind, 0, 1];
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    };
    let mut page = [(width as u32).to_be_bytes(), (height as u32).to_be_bytes()].concat();
    page.extend_from_slice(&[0; 11]);
    [segment(0, 48, &page), segment(1, 39, &region)].concat()
}

/// **An image is read in its own colour space, whichever codec coded it**: the
/// values the codec holds, at the precision it holds them in, under the space
/// the dictionary names — its own device space where it names none — with
/// `/Decode` stated and not applied and nothing converted for a screen. A
/// JPEG's are what the frame decodes to under the transform its marker or
/// `/ColorTransform` states; a JPEG 2000 image's, a fax's and a JBIG2 page's
/// are the values this file coded.
#[test]
fn codec_images_read_in_their_own_space() {
    use tinker_pdf_filters::{jpeg_decode_as, jpeg_decode_wide, JpegTransform};
    let size = "/Width 12 /Height 10 /BitsPerComponent 8";
    let (colours, tones, ink) = (rgb(12, 10), grey(12, 10), bilevel(37, 20));
    let photo = jpeg(&colours, 12, 10, 3);
    let decoded = |data: &[u8], transform| {
        let frame = jpeg_decode_as(data, 1 << 20, transform);
        frame.expect("it decodes").data
    };
    let shades = jpeg(&tones, 12, 10, 1);
    let ycck = flat_jpeg(&[40, -30, 20, -50], 8, Some(2));
    let twelve = flat_jpeg(&[300], 12, None);
    let deep: Vec<u8> = (0..120u32)
        .flat_map(|i| ((i * 40_503 % 65_536) as u16).to_be_bytes())
        .collect();
    let indices: Vec<u8> = (0..120).map(|i| (i % 16) as u8).collect();
    let palette: String = (0..16).map(|i| format!("{:06x}", i * 0x10_20_0F)).collect();
    let lab = "[/Lab << /WhitePoint [0.9505 1 1.089] /Range [-90 90 -80 80] >>]";
    let spot = "[/Separation /Gold /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
                /C0 [0 0 0 0] /C1 [0 0.2 0.7 0.1] /N 1 >>]";

    /// What an image reads as.
    struct Want<'a> {
        what: &'a str,
        object: Vec<u8>,
        codec: SampleCodec,
        size: (u32, u32),
        /// Components, bits a value and bits of precision.
        layout: (u8, u8, u8),
        space: &'a str,
        stated: bool,
        decode: &'a [(f64, f64)],
        samples: Vec<u8>,
    }
    let cases = [
        Want {
            what: "a JPEG under a space that is not its codec's",
            object: image(
                &format!(
                    "{size} /ColorSpace {lab} /Decode [0 100 -90 90 -80 80] /Filter /DCTDecode"
                ),
                &photo,
            ),
            codec: SampleCodec::Dct,
            size: (12, 10),
            layout: (3, 8, 8),
            space: "Lab",
            stated: true,
            decode: &[(0.0, 100.0), (-90.0, 90.0), (-80.0, 80.0)],
            samples: decoded(&photo, JpegTransform::Unstated),
        },
        Want {
            what: "a JPEG whose dictionary states no transform and no space",
            object: image(
                &format!("{size} /Filter /DCTDecode /DecodeParms << /ColorTransform 0 >>"),
                &photo,
            ),
            codec: SampleCodec::Dct,
            size: (12, 10),
            layout: (3, 8, 8),
            space: "DeviceRGB",
            stated: false,
            decode: &[],
            samples: decoded(&photo, JpegTransform::None),
        },
        Want {
            what: "a grey JPEG of a spot colour",
            object: image(
                &format!("{size} /ColorSpace {spot} /Filter /DCTDecode"),
                &shades,
            ),
            codec: SampleCodec::Dct,
            size: (12, 10),
            layout: (1, 8, 8),
            space: "Separation",
            stated: true,
            decode: &[],
            samples: decoded(&shades, JpegTransform::Unstated),
        },
        Want {
            what: "a YCCK JPEG that is its frame's size and not its dictionary's",
            object: image(
                &format!(
                    "{size} /ColorSpace /DeviceCMYK /Decode [1 0 1 0 1 0 1 0] /Filter /DCTDecode"
                ),
                &ycck,
            ),
            codec: SampleCodec::Dct,
            size: (8, 8),
            layout: (4, 8, 8),
            space: "DeviceCMYK",
            stated: true,
            decode: &[(1.0, 0.0); 4],
            samples: decoded(&ycck, JpegTransform::Unstated),
        },
        Want {
            what: "a JPEG of twelve bits",
            object: image(
                &format!("{size} /ColorSpace /DeviceGray /Filter /DCTDecode"),
                &twelve,
            ),
            codec: SampleCodec::Dct,
            size: (8, 8),
            layout: (1, 16, 12),
            space: "DeviceGray",
            stated: true,
            decode: &[],
            samples: jpeg_decode_wide(&twelve, 1 << 20, JpegTransform::Unstated)
                .expect("it decodes")
                .samples
                .iter()
                .flat_map(|v| v.to_be_bytes())
                .collect(),
        },
        Want {
            what: "a codestream, whose /Decode is ignored",
            object: image(
                "/Width 12 /Height 10 /ColorSpace /DeviceRGB /Decode [1 0 1 0 1 0] \
                 /Filter /JPXDecode",
                &codestream(&colours, (12, 10), 3, 8),
            ),
            codec: SampleCodec::Jpx,
            size: (12, 10),
            layout: (3, 8, 8),
            space: "DeviceRGB",
            stated: true,
            decode: &[],
            samples: colours.clone(),
        },
        Want {
            what: "a codestream of sixteen bits in its own colour",
            object: image(
                "/Width 12 /Height 10 /Filter /JPXDecode",
                &codestream(&deep, (12, 10), 1, 16),
            ),
            codec: SampleCodec::Jpx,
            size: (12, 10),
            layout: (1, 16, 16),
            space: "DeviceGray",
            stated: false,
            decode: &[],
            samples: deep.clone(),
        },
        Want {
            what: "a codestream of four-bit indices",
            object: image(
                &format!(
                    "/Width 12 /Height 10 /ColorSpace [/Indexed /DeviceRGB 15 <{palette}>] \
                     /Filter /JPXDecode"
                ),
                &codestream(&indices, (12, 10), 1, 4),
            ),
            codec: SampleCodec::Jpx,
            size: (12, 10),
            layout: (1, 8, 4),
            space: "Indexed",
            stated: true,
            decode: &[],
            samples: indices,
        },
        Want {
            what: "a fax, one bit a pixel whatever its dictionary says",
            object: image(
                &format!(
                    "/Width 37 /Height 20 /BitsPerComponent 8 /ColorSpace {spot} /Decode [1 0] \
                     /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 37 /Rows 20 >>"
                ),
                &fax(&ink, 37, 20),
            ),
            codec: SampleCodec::CcittFax,
            size: (37, 20),
            layout: (1, 1, 1),
            space: "Separation",
            stated: true,
            decode: &[(1.0, 0.0)],
            samples: ink.clone(),
        },
        Want {
            what: "a JBIG2 page, a set bit of it black",
            object: image(
                "/Width 37 /Height 20 /ColorSpace /DeviceGray /BitsPerComponent 1 \
                 /Filter /JBIG2Decode",
                &jbig2(&ink, 37, 20),
            ),
            codec: SampleCodec::Jbig2,
            size: (37, 20),
            layout: (1, 1, 1),
            space: "DeviceGray",
            stated: true,
            decode: &[],
            samples: ink.clone(),
        },
        Want {
            what: "a stream no codec coded",
            object: hex_image(
                "/Width 12 /Height 10 /ColorSpace /DeviceRGB /BitsPerComponent 8",
                &colours,
            ),
            codec: SampleCodec::Stream,
            size: (12, 10),
            layout: (3, 8, 8),
            space: "DeviceRGB",
            stated: true,
            decode: &[],
            samples: colours.clone(),
        },
    ];
    for want in cases {
        let what = want.what;
        let read = samples_of(want.object).unwrap_or_else(|why| panic!("{what}: {why}"));
        assert_eq!(read.codec, want.codec, "{what}");
        assert_eq!((read.width, read.height), want.size, "{what}");
        assert_eq!(
            (read.components, read.bits_per_component, read.precision),
            want.layout,
            "{what}: components, bits and precision"
        );
        let space = match read.color_space.as_ref().expect("a space") {
            ImageSpace::DeviceGray => "DeviceGray",
            ImageSpace::DeviceRgb => "DeviceRGB",
            ImageSpace::DeviceCmyk => "DeviceCMYK",
            ImageSpace::Lab { .. } => "Lab",
            ImageSpace::Indexed { .. } => "Indexed",
            ImageSpace::Separation { .. } => "Separation",
            other => panic!("{what}: {other:?}"),
        };
        assert_eq!(
            (space, read.space_stated),
            (want.space, want.stated),
            "{what}"
        );
        assert_eq!(read.decode, want.decode, "{what}");
        assert_eq!(read.warnings, Vec::<String>::new(), "{what}");
        assert!(!read.stencil && read.opacity.is_none(), "{what}");
        if read.bits_per_component == 1 {
            assert_eq!(
                bits(&read.samples, 37, 20),
                bits(&want.samples, 37, 20),
                "{what}"
            );
        } else {
            assert!(read.samples == want.samples, "{what}: the samples");
        }
    }

    // A stencil's bits are where to paint, in no space at all.
    let stencil = samples_of(image(
        "/Width 37 /Height 20 /ImageMask true /Decode [1 0] /Filter /CCITTFaxDecode \
         /DecodeParms << /K -1 /Columns 37 /Rows 20 >>",
        &fax(&ink, 37, 20),
    ))
    .expect("a stencil reads");
    assert!(stencil.stencil && stencil.color_space.is_none() && !stencil.space_stated);
    assert_eq!(stencil.decode, [(1.0, 0.0)]);
    assert_eq!(bits(&stencil.samples, 37, 20), bits(&ink, 37, 20));

    // A JP2 file's opacity stands beside its colour, whatever the dictionary
    // makes of it.
    let paired: Vec<u8> = tones.iter().flat_map(|&v| [v, 255 - v / 2]).collect();
    for (last, keys, smask_in_data) in [
        (Last::Opacity, "/SMaskInData 1", Some(1)),
        (Last::Premultiplied, "", None),
    ] {
        let file = jp2(
            &codestream(&paired, (12, 10), 2, 8),
            (12, 10),
            (2, 8),
            17,
            last,
        );
        let read = samples_of(image(
            &format!("/Width 12 /Height 10 {keys} /Filter /JPXDecode"),
            &file,
        ))
        .expect("it reads");
        assert_eq!((read.components, &read.samples), (1, &tones));
        let opacity = read.opacity.expect("the channel");
        assert_eq!(opacity.premultiplied, last == Last::Premultiplied);
        assert_eq!(opacity.smask_in_data, smask_in_data);
        assert!(opacity
            .samples
            .iter()
            .zip(&tones)
            .all(|(o, v)| *o == 255 - v / 2));
    }
}

/// **What a writer would have to guess at is refused by reason**, and what a
/// decoder tolerated on its way to every sample is named beside them.
#[test]
fn an_image_with_no_samples_to_give_is_refused_by_reason() {
    let size = "/Width 12 /Height 10 /BitsPerComponent 8";
    let photo = jpeg(&rgb(12, 10), 12, 10, 3);
    let filter = |name: &str| SampleRefusal::Filter {
        name: name.to_string(),
    };
    let coded = |keys: &str| image(&format!("{size} {keys}"), &photo);
    let sycc = jp2(
        &codestream(&rgb(12, 10), (12, 10), 3, 8),
        (12, 10),
        (3, 8),
        18, // EnumCS 18, sYCC (T.800 Table I.10)
        Last::Colour,
    );
    for (what, object, want) in [
        (
            "a form",
            stream("/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b""),
            SampleRefusal::NotAnImage,
        ),
        (
            "a dictionary with no stream",
            b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 >>".to_vec(),
            SampleRefusal::NotAnImage,
        ),
        (
            "no width",
            image(
                "/Width 0 /Height 10 /ColorSpace /DeviceRGB /Filter /DCTDecode",
                &photo,
            ),
            SampleRefusal::Geometry,
        ),
        (
            "three bits a component",
            image(
                "/Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 3",
                &[0],
            ),
            SampleRefusal::Geometry,
        ),
        (
            "a fax past the size one is read to",
            image(
                "/Width 65537 /Height 1 /ColorSpace /DeviceGray /Filter /CCITTFaxDecode",
                &[0],
            ),
            SampleRefusal::Geometry,
        ),
        (
            "a filter after the codec",
            coded("/ColorSpace /DeviceRGB /Filter [/DCTDecode /ASCIIHexDecode]"),
            filter("DCTDecode"),
        ),
        (
            "a filter of no name this build knows",
            coded("/ColorSpace /DeviceRGB /Filter /Nonesuch"),
            filter("Nonesuch"),
        ),
        (
            "a filter of a longer name than is told",
            coded(&format!(
                "/ColorSpace /DeviceRGB /Filter /{}",
                "N".repeat(4_000)
            )),
            filter(&"N".repeat(127)),
        ),
        (
            "a codec past the filters that are read",
            coded(&format!(
                "/ColorSpace /DeviceRGB /Filter [{} /DCTDecode]",
                "/ASCIIHexDecode ".repeat(32)
            )),
            filter("DCTDecode"),
        ),
        (
            "samples in another file",
            coded("/ColorSpace /DeviceRGB /F (elsewhere) /FFilter /DCTDecode"),
            SampleRefusal::External,
        ),
        (
            "fewer samples than the size asks for",
            image(&format!("{size} /ColorSpace /DeviceGray"), &grey(12, 9)),
            SampleRefusal::Samples,
        ),
        (
            "a stream that says no space",
            image(size, &grey(12, 10)),
            SampleRefusal::ColorSpace,
        ),
        (
            "a space with no components of its own",
            coded("/ColorSpace /Pattern /Filter /DCTDecode"),
            SampleRefusal::ColorSpace,
        ),
        (
            "a space of another count",
            coded("/ColorSpace /DeviceGray /Filter /DCTDecode"),
            SampleRefusal::Components {
                space: 1,
                samples: 3,
            },
        ),
        (
            "a stencil that is a JPEG",
            coded("/ImageMask true /Filter /DCTDecode"),
            SampleRefusal::Stencil,
        ),
        (
            "a codestream in a colour of its own",
            image("/Width 12 /Height 10 /Filter /JPXDecode", &sycc),
            SampleRefusal::CodestreamColour,
        ),
    ] {
        assert_eq!(samples_of(object).err(), Some(want), "{what}");
    }
    let document = Document::open(pdf("", 72, 72, "<< >>", &[])).expect("it opens");
    assert_eq!(
        document.image_samples(ObjRef::new(9, 0)).err(),
        Some(SampleRefusal::NotAnImage),
        "an object that is not there"
    );
    assert!(
        samples_of(image(
            "/Width 12 /Height 10 /ColorSpace /DeviceRGB /Filter /JPXDecode",
            &sycc
        ))
        .is_ok(),
        "the dictionary's space is the one that counts (7.4.9)"
    );

    for (codec, filter) in [
        (SampleCodec::Dct, "/DCTDecode"),
        (SampleCodec::Jpx, "/JPXDecode"),
        (SampleCodec::Jbig2, "/JBIG2Decode"),
    ] {
        let object = image(
            &format!("{size} /ColorSpace /DeviceGray /Filter {filter}"),
            b"no such thing",
        );
        match samples_of(object) {
            Err(SampleRefusal::Codec { codec: named, why }) => {
                assert_eq!(named, codec);
                assert!(!why.is_empty(), "{codec:?} says why");
            }
            other => panic!("{codec:?}: {other:?}"),
        }
    }

    let cut = image(
        &format!("{size} /ColorSpace /DeviceRGB /Filter /DCTDecode"),
        &photo[..photo.len() - 40],
    );
    let read = samples_of(cut).expect("every sample is given");
    assert_eq!(read.samples.len(), 12 * 10 * 3);
    assert!(!read.warnings.is_empty(), "and the damage named");
}

// ---------------------------------------------------------------------------
// Off by default.
// ---------------------------------------------------------------------------

/// **A default save is byte-identical to what a save was before this pass
/// existed**: the same bytes as the font pass and the serializer alone, every
/// image stream exactly as stored, and `Kept`.
#[test]
fn the_default_save_leaves_every_image_as_stored() {
    let jpeg = tinker_pdf_filters::jpeg_encode(
        &tinker_pdf_filters::JpegSource {
            width: 16,
            height: 8,
            colour: tinker_pdf_filters::JpegSourceColour::Gray,
            stride: 16,
            data: &grey(16, 8),
        },
        &tinker_pdf_filters::JpegOptions::default(),
    )
    .expect("a JPEG");
    let bytes = pdf(
        "q 72 0 0 36 0 0 cm /A Do Q q 72 0 0 36 0 50 cm /B Do Q q 72 0 0 36 100 0 cm /C Do Q",
        200,
        100,
        "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R >> >>",
        &[
            hex_image(
                "/Width 24 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &grey(24, 16),
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter /DCTDecode",
                &jpeg,
            ),
            hex_image("/Width 37 /Height 20 /ImageMask true", &bilevel(37, 20)),
        ],
    );
    let document = Document::open(bytes.clone()).expect("opens");

    let mut editor = document.editor();
    let out = save(&mut editor, &SaveOptions::default());
    assert_eq!(out.images, ImageOutcome::Kept, "the pass did not run");

    // What a save was before: the font pass, then the serializer.
    let mut before = document.editor();
    let _ = tinker_pdf::subset::apply(&mut before);
    assert_eq!(
        out.bytes,
        before.save(&WriteOptions::default()),
        "byte for byte the save this door made before images were a pass"
    );
    assert_eq!(
        out.bytes,
        save(
            &mut document.editor(),
            &SaveOptions {
                images: ImagePolicy::Keep,
                ..SaveOptions::default()
            }
        )
        .bytes,
        "and `Keep` named is the default"
    );

    let reopened = rewritten("a page of images, saved by default", &bytes, out.bytes);
    for number in 5..=7 {
        assert_eq!(
            reopened
                .cos()
                .stream_raw(ObjRef::new(number, 0))
                .expect("a stream"),
            document
                .cos()
                .stream_raw(ObjRef::new(number, 0))
                .expect("a stream"),
            "image {number}'s stored bytes are untouched"
        );
    }
}

// ---------------------------------------------------------------------------
// Lossless.
// ---------------------------------------------------------------------------

/// **Every lossless coding gives back exactly the samples the test wrote**,
/// and the page draws the same pixels: deflate over eight-bit grey and RGB,
/// four-bit grey and an indexed image; and deflate, G4 and a JBIG2 generic
/// region over a one-bit grey image and a stencil mask, whose bits come back
/// in their own polarity (the render is the check that a stencil still
/// paints where it painted).
#[test]
fn lossless_codings_give_back_exactly_the_samples_written() {
    let four_bit: Vec<u8> = (0..6)
        .flat_map(|y| (0..5).map(move |x| (((x * 2 + y) % 16) << 4 | ((x * 2 + 1 + y) % 16)) as u8))
        .collect();
    let indices: Vec<u8> = (0..48).map(|i| (i % 4) as u8).collect();
    let samples: Vec<Vec<u8>> = vec![
        grey(24, 16),
        rgb(12, 10),
        four_bit,
        indices,
        bilevel(37, 20),
        bilevel(37, 20),
    ];
    let objects = vec![
        hex_image(
            "/Width 24 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &samples[0],
        ),
        hex_image(
            "/Width 12 /Height 10 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &samples[1],
        ),
        hex_image(
            "/Width 10 /Height 6 /ColorSpace /DeviceGray /BitsPerComponent 4",
            &samples[2],
        ),
        hex_image(
            "/Width 12 /Height 4 /ColorSpace [/Indexed /DeviceRGB 3 <ff000000ff000000ffffff00>] \
             /BitsPerComponent 8",
            &samples[3],
        ),
        hex_image(
            "/Width 37 /Height 20 /ColorSpace /DeviceGray /BitsPerComponent 1",
            &samples[4],
        ),
        hex_image("/Width 37 /Height 20 /ImageMask true", &samples[5]),
    ];
    let content = "q 48 0 0 32 4 4 cm /A Do Q q 36 0 0 30 60 4 cm /B Do Q \
                   q 30 0 0 18 100 4 cm /C Do Q q 36 0 0 12 140 4 cm /D Do Q \
                   q 74 0 0 40 4 50 cm /E Do Q 1 0 0 rg q 74 0 0 40 100 50 cm /F Do Q";
    let resources = "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R /D 8 0 R /E 9 0 R /F 10 0 R >> >>";
    let bytes = pdf(content, 200, 100, resources, &objects);
    let original = Document::open(bytes.clone()).expect("opens");
    let pixels = render(&original);

    for codec in [
        BilevelCodec::Flate,
        BilevelCodec::CcittG4,
        BilevelCodec::Jbig2Generic,
        // As the one above codes them: nothing in them repeats.
        BilevelCodec::Jbig2Symbols,
    ] {
        let (document, report) = saved(bytes.clone(), &recode(ContinuousCodec::Flate, codec));
        assert!(
            report.untouched.is_empty(),
            "{codec:?}: {:?}",
            report.untouched
        );
        assert_eq!(report.recoded.len(), 6, "{codec:?}");
        let cos = document.cos();
        for (index, want) in samples.iter().enumerate() {
            let number = 5 + index as u32;
            let dict = dict_of(cos, number);
            let filter = name_of(cos, &dict, b"Filter");
            let bilevel_image = index >= 4;
            if !bilevel_image {
                assert_eq!(filter.as_deref(), Some("FlateDecode"), "image {number}");
                let got = cos.stream_decoded(ObjRef::new(number, 0)).expect("decodes");
                assert_eq!(&got, want, "{codec:?}: image {number}'s samples, exactly");
                continue;
            }
            let coded = cos
                .stream_image_input(ObjRef::new(number, 0))
                .expect("bytes");
            let got = match codec {
                BilevelCodec::Flate => {
                    assert_eq!(filter.as_deref(), Some("FlateDecode"));
                    cos.stream_decoded(ObjRef::new(number, 0)).expect("decodes")
                }
                BilevelCodec::CcittG4 => {
                    assert_eq!(filter.as_deref(), Some("CCITTFaxDecode"));
                    let parms = dict
                        .get_dict(tinker_pdf_cos::Name::DECODE_PARMS)
                        .expect("parameters");
                    assert_eq!(int_of(cos, parms, b"K"), Some(-1), "G4");
                    assert_eq!(int_of(cos, parms, b"Columns"), Some(37));
                    tinker_pdf_filters::ccitt_decode(
                        &coded,
                        &tinker_pdf_filters::CcittParams {
                            k: -1,
                            columns: 37,
                            rows: 20,
                            ..tinker_pdf_filters::CcittParams::default()
                        },
                        1 << 20,
                    )
                    .0
                }
                _ => {
                    assert_eq!(filter.as_deref(), Some("JBIG2Decode"));
                    let mut warnings = Vec::new();
                    let decoded = tinker_pdf_filters::jbig2_decode(
                        &coded,
                        &tinker_pdf_filters::Jbig2Params {
                            globals: &[],
                            width: 37,
                            height: 20,
                            work_ceiling: None,
                        },
                        1 << 20,
                        &mut warnings,
                    )
                    .expect("the region decodes");
                    assert!(warnings.is_empty(), "{warnings:?}");
                    // T.88 codes 1 for black; a one-bit sample is 0 for black.
                    decoded.iter().map(|b| !b).collect()
                }
            };
            assert_eq!(
                bits(&got, 37, 20),
                bits(want, 37, 20),
                "{codec:?}: image {number}'s bits, exactly"
            );
        }
        assert_eq!(
            render(&document),
            pixels,
            "{codec:?}: the page draws the same pixels"
        );
    }
}

/// The type of every segment of a JBIG2 stream whose segments number and refer
/// in the short form, walked by T.88 7.2: the number, the type, the count of
/// segments referred to and their numbers, the page and the data's length.
fn segment_types(stream: &[u8]) -> Vec<u8> {
    let mut types = Vec::new();
    let mut at = 0;
    while at < stream.len() {
        types.push(stream[at + 4] & 0x3F);
        let referred = usize::from(stream[at + 5] >> 5);
        let length = at + 7 + referred;
        let data = u32::from_be_bytes(stream[length..length + 4].try_into().expect("four bytes"));
        at = length + 4 + data as usize;
    }
    assert_eq!(at, stream.len(), "the last segment ends the stream");
    types
}

/// **A JBIG2 image is written as a PDF holds one**: a page information segment
/// and its region. ISO 32000-1 7.4.7: "the JBIG2 file header, end-of-page
/// segments, and end-of-file segment shall not be used in PDF".
#[test]
fn a_jbig2_image_is_written_with_no_segment_to_end_it() {
    let object = hex_image(
        "/Width 37 /Height 20 /ColorSpace /DeviceGray /BitsPerComponent 1",
        &bilevel(37, 20),
    );
    let bytes = pdf(
        "q 74 0 0 40 4 4 cm /A Do Q",
        100,
        60,
        "<< /XObject << /A 5 0 R >> >>",
        &[object],
    );
    let (document, report) = saved(
        bytes,
        &recode(ContinuousCodec::Keep, BilevelCodec::Jbig2Generic),
    );
    assert_eq!(report.recoded.len(), 1, "{report:?}");
    let stream = document
        .cos()
        .stream_image_input(ObjRef::new(5, 0))
        .expect("the coded bytes");
    assert_eq!(segment_types(&stream), [48, 39]);
}

/// A page the size of a `width` by `height` image, object 5, that draws it and
/// nothing else.
fn page_of(object: Vec<u8>, width: usize, height: usize) -> Vec<u8> {
    pdf(
        &format!("0 0.2 0.8 rg q {width} 0 0 {height} 0 0 cm /Im Do Q"),
        width as u32,
        height as u32,
        "<< /XObject << /Im 5 0 R >> >>",
        &[object],
    )
}

/// **A scan is coded as the letters it repeats, and loses nothing.** Each
/// letter once, in the stream the image's `/JBIG2Globals` names; where they
/// stand, and what is no letter, in the image's own; and both in fewer bytes
/// than one region. Whichever coding the scan came in, its samples are exactly
/// the ones this file wrote and the page draws the same pixels. An image with
/// nothing to repeat is coded as one region, in the very bytes
/// [`BilevelCodec::Jbig2Generic`] writes, and reported as that.
#[test]
fn bilevel_images_symbol_code() {
    let five = ObjRef::new(5, 0);
    let (width, height) = (403, 304);
    let ink = scan(width, height);
    let size = format!("/Width {width} /Height {height}");
    let grey = format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 1");
    let fax_parms = format!("/DecodeParms << /K -1 /Columns {width} /Rows {height} >>");
    let cases = [
        ("samples", hex_image(&grey, &ink)),
        (
            "samples turned over",
            hex_image(&format!("{grey} /Decode [1 0]"), &ink),
        ),
        (
            "a stencil",
            hex_image(&format!("{size} /ImageMask true"), &ink),
        ),
        (
            "a fax",
            image(
                &format!("{grey} /Filter /CCITTFaxDecode {fax_parms}"),
                &fax(&ink, width, height),
            ),
        ),
        (
            "a JBIG2 page of one region",
            image(
                &format!("{grey} /Filter /JBIG2Decode"),
                &jbig2(&ink, width, height),
            ),
        ),
    ];
    let symbols = recode(ContinuousCodec::Keep, BilevelCodec::Jbig2Symbols);
    let generic = recode(ContinuousCodec::Keep, BilevelCodec::Jbig2Generic);
    for (what, object) in cases {
        let source = page_of(object, width, height);
        let page = render(&Document::open(source.clone()).expect("it opens"));

        let (document, report) = saved(source.clone(), &symbols);
        let [done] = &report.recoded[..] else {
            panic!("{what}: {report:?}");
        };
        assert_eq!(done.coding, ImageCoding::Jbig2Symbols, "{what}");
        let cos = document.cos();
        let dict = dict_of(cos, 5);
        let filter = name_of(cos, &dict, b"Filter");
        assert_eq!(filter.as_deref(), Some("JBIG2Decode"), "{what}");
        let named = dict
            .get_dict(Name::DECODE_PARMS)
            .and_then(|parms| parms.get_ref(cos.intern(b"JBIG2Globals")));
        assert!(named.is_some(), "{what}: the stream of its letters");
        assert_eq!(named, done.globals, "{what}: the stream the report names");
        // T.88 7.3: a symbol dictionary, and on the image's own page its
        // information, a text region and a generic one, both lossless.
        let letters = cos.stream_decoded(named.expect("one")).expect("it decodes");
        let stream = cos.stream_image_input(five).expect("the coded bytes");
        assert_eq!(segment_types(&letters), [0], "{what}");
        assert_eq!(segment_types(&stream), [48, 7, 39], "{what}");
        assert_eq!(done.after, letters.len() + stream.len(), "{what}: both");

        let is = document.image_samples(five).expect("its samples");
        assert!(is.warnings.is_empty(), "{what}: {:?}", is.warnings);
        assert!(
            bits(&is.samples, width, height) == bits(&ink, width, height),
            "{what}: the samples, exactly"
        );
        assert!(render(&document) == page, "{what}: the same pixels");

        let (_, region) = saved(source, &generic);
        assert!(
            done.after < region.recoded[0].after,
            "{what}: {} bytes and {} as one region",
            done.after,
            region.recoded[0].after
        );
    }

    let plain = hex_image(
        "/Width 37 /Height 20 /ColorSpace /DeviceGray /BitsPerComponent 1",
        &bilevel(37, 20),
    );
    let [as_symbols, as_region] = [&symbols, &generic].map(|options| {
        let (document, report) = saved(page_of(plain.clone(), 37, 20), options);
        assert_eq!(report.recoded.len(), 1, "{report:?}");
        assert_eq!(report.recoded[0].globals, None);
        let cos = document.cos();
        assert!(!dict_of(cos, 5).contains_key(Name::DECODE_PARMS));
        (report, cos.stream_image_input(five).expect("the bytes"))
    });
    assert_eq!(as_symbols.0.recoded[0].coding, ImageCoding::Jbig2Generic);
    assert_eq!(as_symbols, as_region);
}

/// **An image is coded as its symbols only where the file is shorter for it.**
/// The second stream is an object, which the file pays for beside its bytes and
/// an encrypted one again in its cipher's vector and padding. The image here
/// comes as the very segments the pass would write, all in its own stream, and
/// after them a comment (T.88 7.4.15.1) of a length to try: dropping it is all
/// a recoding saves. Wherever the pass recodes, the file is shorter than the
/// save that keeps the image; and it does both.
#[test]
fn an_image_coded_as_symbols_never_lengthens_its_file() {
    let (width, height) = (300, 200);
    let grey = "/Width 300 /Height 200 /ColorSpace /DeviceGray /BitsPerComponent 1";
    let symbols = recode(ContinuousCodec::Keep, BilevelCodec::Jbig2Symbols);
    let (document, report) = saved(
        page_of(hex_image(grey, &scan(width, height)), width, height),
        &symbols,
    );
    let globals = report.recoded[0].globals.expect("a stream of its letters");
    let cos = document.cos();
    let mut segments = cos.stream_decoded(globals).expect("the letters");
    let own = cos.stream_image_input(ObjRef::new(5, 0)).expect("its own");
    segments.extend_from_slice(&own);

    for encrypted in [false, true] {
        let mut outcomes = Vec::new();
        for length in [6, 60, 110, 130, 150, 170, 400] {
            // Segment 9, an extension on page 1: comments in ISO 8859-1, one
            // name with no value to it, and the end of them.
            let mut data = 0x2000_0000u32.to_be_bytes().to_vec();
            data.resize(length - 2, b'-');
            data.extend_from_slice(&[0; 3]);
            let mut stream = segments.clone();
            stream.extend_from_slice(&[0, 0, 0, 9, 62, 0, 1]);
            stream.extend_from_slice(&(data.len() as u32).to_be_bytes());
            stream.extend_from_slice(&data);
            let object = image(&format!("{grey} /Filter /JBIG2Decode"), &stream);
            let document = Document::open(page_of(object, width, height)).expect("it opens");
            let written = |images: ImagePolicy| {
                let encryption = encrypted.then(|| Encryption {
                    user_password: String::new(),
                    owner_password: "owner".to_string(),
                    permissions: -1,
                    entropy: [7; 48],
                });
                let options = SaveOptions {
                    images,
                    write: WriteOptions {
                        encryption,
                        ..WriteOptions::default()
                    },
                    ..SaveOptions::default()
                };
                save(&mut document.editor(), &options)
            };
            let (kept, asked) = (
                written(ImagePolicy::Keep).bytes.len(),
                written(symbols.images.clone()),
            );
            let report = asked.images.report().expect("the pass ran");
            let recoded = match (&report.recoded[..], &report.untouched[..]) {
                ([done], []) => {
                    assert_eq!(done.coding, ImageCoding::Jbig2Symbols);
                    assert!(
                        asked.bytes.len() < kept,
                        "a comment of {length}, encrypted {encrypted}: {} bytes and {kept} kept",
                        asked.bytes.len()
                    );
                    true
                }
                ([], [left]) => {
                    assert_eq!(left.reason, UntouchedImageReason::NotSmaller);
                    assert_eq!(asked.bytes.len(), kept);
                    false
                }
                _ => panic!("one image: {report:?}"),
            };
            outcomes.push(recoded);
        }
        assert!(outcomes.is_sorted(), "{outcomes:?}");
        assert_eq!(outcomes.first(), Some(&false), "for the least of them");
        assert_eq!(outcomes.last(), Some(&true), "for the longest");
    }
}

// ---------------------------------------------------------------------------
// Downsampling.
// ---------------------------------------------------------------------------

/// The means of `factor`-sized blocks over interleaved eight-bit samples,
/// rounded half up — `floor((2 * sum + count) / (2 * count))` — and the size.
fn means(
    samples: &[u8],
    width: usize,
    height: usize,
    n: usize,
    factor: (usize, usize),
) -> (Vec<u8>, usize, usize) {
    means_by(samples, &vec![1; width * height], width, height, n, factor)
}

/// The same, each sample counted as often as `shows` says, and once where none
/// of its block shows.
fn means_by(
    samples: &[u8],
    shows: &[u8],
    width: usize,
    height: usize,
    n: usize,
    (fx, fy): (usize, usize),
) -> (Vec<u8>, usize, usize) {
    let (ow, oh) = (width.div_ceil(fx), height.div_ceil(fy));
    let mut out = Vec::new();
    for oy in 0..oh {
        for ox in 0..ow {
            let block: Vec<usize> = (oy * fy..((oy + 1) * fy).min(height))
                .flat_map(|y| (ox * fx..((ox + 1) * fx).min(width)).map(move |x| y * width + x))
                .collect();
            let is_hidden = block.iter().all(|at| shows[*at] == 0);
            for c in 0..n {
                let (mut sum, mut count) = (0u64, 0u64);
                for &at in &block {
                    let shows = if is_hidden { 1 } else { u64::from(shows[at]) };
                    sum += shows * u64::from(samples[at * n + c]);
                    count += shows;
                }
                out.push(((2 * sum + count) / (2 * count)) as u8);
            }
        }
    }
    (out, ow, oh)
}

/// **Downsampling is an exact integer box filter at the finest placement.**
/// A grey image 10 x 6 drawn twice — once 72 x 36 points, which is 10 ppi
/// across and 12 ppi down, once twice that — and an RGB image 9 x 7 drawn only
/// inside a form whose `/Matrix` halves it, so the form is walked; at a
/// maximum of 4 ppi the factors are ceil(10 / 4) = 3 and ceil(12 / 4) = 3 for
/// the grey image, whose output is 4 x 2 with a one-column partial block on
/// the right, and the RGB image's are worked out the same way.
#[test]
fn downsampling_is_an_exact_box_filter_at_the_finest_placement() {
    let g = grey(10, 6);
    let c = rgb(9, 7);
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 400 400] /Matrix [0.5 0 0 0.5 0 0] \
         /Resources << /XObject << /C 6 0 R >> >>",
        // 9 samples over 108 x 0.5 = 54 points is 12 ppi; 7 over 28 points, 18.
        b"q 108 0 0 56 0 0 cm /C Do Q",
    );
    let bytes = pdf(
        "q 72 0 0 36 0 0 cm /G Do Q q 144 0 0 72 50 20 cm /G Do Q /F Do",
        300,
        200,
        "<< /XObject << /G 5 0 R /F 7 0 R >> >>",
        &[
            hex_image(
                "/Width 10 /Height 6 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &g,
            ),
            hex_image(
                "/Width 9 /Height 7 /ColorSpace /DeviceRGB /BitsPerComponent 8",
                &c,
            ),
            form,
        ],
    );
    let options = SaveOptions {
        images: ImagePolicy::Recode(
            ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep).with_max_ppi(4.0),
        ),
        ..SaveOptions::default()
    };
    let (document, report) = saved(bytes, &options);
    let cos = document.cos();

    let (want, w, h) = means(&g, 10, 6, 1, (3, 3));
    assert_eq!((w, h), (4, 2));
    let grey_row = report
        .recoded
        .iter()
        .find(|r| r.image.num == 5)
        .expect("the grey image was resampled");
    assert_eq!(grey_row.size, (10, 6));
    assert_eq!(grey_row.resized, (4, 2));
    assert_eq!(
        grey_row.coding,
        ImageCoding::Flate,
        "`Keep` deflates what it resamples"
    );
    assert_eq!(grey_row.resolution_kept, None);
    let dict = dict_of(cos, 5);
    assert_eq!(
        (int_of(cos, &dict, b"Width"), int_of(cos, &dict, b"Height")),
        (Some(4), Some(2))
    );
    assert_eq!(
        cos.stream_decoded(ObjRef::new(5, 0)).expect("decodes"),
        want
    );

    // 12 ppi across and 18 down at 4: factors 3 and 5, so 3 x 2.
    let (want, w, h) = means(&c, 9, 7, 3, (3, 5));
    assert_eq!((w, h), (3, 2));
    let colour_row = report
        .recoded
        .iter()
        .find(|r| r.image.num == 6)
        .expect("the form's image was resampled");
    assert_eq!(
        colour_row.resized,
        (3, 2),
        "the placement inside the form was the one measured"
    );
    assert_eq!(
        cos.stream_decoded(ObjRef::new(6, 0)).expect("decodes"),
        want
    );
}

/// **An image drawn at several sizes is measured at the one asked for**: the
/// smallest, which leaves no placement finer than asked, or the largest, which
/// leaves none with less; each axis by itself, a mask by every image that it
/// masks, and the threshold as the resolution is.
#[test]
fn an_image_drawn_at_two_sizes_is_measured_at_the_one_asked_for() {
    let image = |keys: &str, side: usize| {
        let size = format!("/Width {side} /Height {side}");
        hex_image(
            &format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 8 {keys}"),
            &grey(side, side),
        )
    };
    let bytes = pdf(
        "q 72 0 0 36 0 0 cm /A Do Q q 36 0 0 108 100 0 cm /A Do Q \
         q 144 0 0 18 0 150 cm /B Do Q",
        300,
        200,
        "<< /XObject << /A 5 0 R /B 6 0 R >> >>",
        &[
            image("/SMask 7 0 R", 48),
            image("/SMask 7 0 R", 48),
            image("", 96),
        ],
    );
    let (smallest, largest) = (MeasuredAt::Smallest, MeasuredAt::Largest);
    // At 24 to the inch: the first image is half an inch by half of one where
    // each axis is shortest, and an inch by one and a half where it is longest,
    // the second two by a quarter, and the mask what both are.
    for (at, threshold, sizes) in [
        (smallest, 0.0, [(12, 12), (48, 6), (12, 6)]),
        (largest, 0.0, [(24, 36), (48, 6), (48, 36)]),
        // Of 48 samples an inch and 32 the first is left alone, and its mask
        // has 48 and 64.
        (smallest, 50.0, [(12, 12), (48, 6), (12, 6)]),
        (largest, 50.0, [(48, 48), (48, 6), (48, 36)]),
    ] {
        let options = SaveOptions {
            images: ImagePolicy::Recode(
                ImageRecoding::new(ContinuousCodec::Flate, BilevelCodec::Keep)
                    .with_max_ppi(24.0)
                    .with_threshold_ppi(threshold)
                    .with_resampling(Resampling::Average)
                    .with_measured_at(at),
            ),
            ..SaveOptions::default()
        };
        let (_, report) = saved(bytes.clone(), &options);
        let resized: Vec<(u32, (u32, u32))> = report
            .recoded
            .iter()
            .map(|image| (image.image.num, image.resized))
            .collect();
        let [first, second, mask] = sizes;
        assert_eq!(
            resized,
            [(5, first), (6, second), (7, mask)],
            "{at:?} past {threshold}"
        );
    }
}

/// **An image drawn only by a tiling pattern's cell, a Type 3 glyph's
/// procedure, a soft mask's group or an annotation is resampled at the
/// resolution it is drawn at there**: the pattern's `/Matrix` onto the space of
/// the stream that paints with it, the font's onto the text it is shown in, the
/// transform in force where the mask is set, and the appearance's box onto the
/// annotation's. 24 samples an inch are asked for, so an axis drawn `s` points
/// to a sample is averaged by `ceil(3 / s)`.
#[test]
fn images_in_patterns_glyphs_and_masks_resample() {
    let (w, h) = (24usize, 16usize);
    let tones = grey(w, h);
    let object = hex_image(
        "/Width 24 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8",
        &tones,
    );
    let own = "/Resources << /XObject << /Im 5 0 R >> >>";
    let draw = "24 0 0 16 0 0 cm /Im Do";
    // A pattern of a 24 by 16 cell, which draws the image a sample a unit
    // unless `content` says otherwise.
    let cell = |matrix: &str, resources: &str, content: &str| {
        stream(
            &format!(
                "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 24 16] \
                 /XStep 24 /YStep 16 /Matrix [{matrix}] {resources}"
            ),
            content.as_bytes(),
        )
    };
    let form = |keys: &str, content: &str| {
        stream(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 200 200] {keys}"),
            content.as_bytes(),
        )
    };
    // Glyphs a unit square, which `matrix` takes onto text of one unit.
    let font = |matrix: &str, resources: &str| {
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [{matrix}] \
             /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> \
             /FirstChar 97 /LastChar 97 /Widths [1] {resources} >>"
        )
        .into_bytes()
    };
    let glyphs = "0.5 0 0 0.25 0 0";
    let procedure = |content: &str| stream("", content.as_bytes());
    let fill = "/Pattern cs /P scn 0 0 72 72 re f";
    let pattern = "/Pattern << /P 6 0 R >>";
    let page_image = "/XObject << /Im 5 0 R >>";
    let helvetica = "/Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    let type3 = "/Font << /T 6 0 R >>";
    let masked = "/ExtGState << /M << /SMask << /S /Luminosity /G 7 0 R >> >> >>";
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let painted_by = |a: &str, b: &str| {
        let painting = |matrix: &str| {
            form(
                &format!("/Matrix [{matrix}] /Resources << {pattern} >>"),
                fill,
            )
        };
        vec![cell("1 0 0 1 0 0", own, draw), painting(a), painting(b)]
    };
    let forms = "/XObject << /A 7 0 R /B 8 0 R >>";

    // What the page draws, by its content, its resources and the objects from
    // 6 on, and the factors its image is averaged by; `None` where nothing a
    // reader draws reaches it.
    type Case<'a> = (
        &'a str,
        &'a str,
        String,
        Vec<Vec<u8>>,
        Option<(usize, usize)>,
    );
    let mut cases: Vec<Case<'_>> = vec![
        (
            "a fill",
            fill,
            pattern.into(),
            vec![cell("2 0 0 1 0 0", own, draw)],
            Some((2, 3)),
        ),
        (
            "a stroke, the cell drawing by a name of the page's",
            "/Pattern CS /P SCN 10 w 0 36 m 72 36 l S",
            format!("{pattern} {page_image}"),
            vec![cell("0.5 0 0 1 0 0", "", draw)],
            Some((6, 3)),
        ),
        (
            "filled text",
            "/Pattern cs /P scn BT /F 40 Tf 10 20 Td (Hi) Tj ET",
            format!("{pattern} {helvetica}"),
            vec![cell("1 0 0 0.5 0 0", own, draw)],
            Some((3, 6)),
        ),
        (
            "outlined text",
            "/Pattern CS /P SCN BT 1 Tr /F 40 Tf 10 20 Td (Hi) Tj ET",
            format!("{pattern} {helvetica}"),
            vec![cell("0.5 0 0 2 0 0", own, draw)],
            Some((6, 2)),
        ),
        (
            "a stencil mask, the cell turned",
            "/Pattern cs /P scn 72 0 0 72 0 0 cm /S Do",
            format!("{pattern} /XObject << /S 7 0 R >>"),
            vec![
                cell("0 2 1 0 0 0", own, draw),
                hex_image("/Width 8 /Height 1 /ImageMask true", &[0x55]),
            ],
            Some((2, 3)),
        ),
        (
            "a cell in a cell",
            fill,
            pattern.into(),
            vec![
                cell(
                    "2 0 0 2 0 0",
                    "/Resources << /Pattern << /P 7 0 R >> >>",
                    fill,
                ),
                cell("0.5 0 0 0.25 0 0", own, draw),
            ],
            Some((3, 6)),
        ),
        (
            "one cell painted coarsely and then finely",
            "/A Do /B Do",
            forms.into(),
            painted_by("1 0 0 1 0 0", "0.25 0 0 0.5 0 0"),
            Some((12, 6)),
        ),
        (
            "and finely first",
            "/B Do /A Do",
            forms.into(),
            painted_by("1 0 0 1 0 0", "0.25 0 0 0.5 0 0"),
            Some((12, 6)),
        ),
        (
            "one painted finely across and one finely down",
            "/A Do /B Do",
            forms.into(),
            painted_by("0.5 0 0 2 0 0", "2 0 0 0.5 0 0"),
            Some((6, 6)),
        ),
        (
            "a Type 3 glyph",
            "BT /T 48 Tf 10 20 Td (a) Tj ET",
            type3.into(),
            vec![font(glyphs, own), procedure("1 0 d0 /Im Do")],
            Some((3, 4)),
        ),
        (
            "a Type 3 glyph drawing by a name of the page's",
            "BT /T 96 Tf 10 20 Td (aa) Tj ET",
            format!("{type3} {page_image}"),
            vec![font(glyphs, ""), procedure("1 0 d0 /Im Do")],
            Some((2, 2)),
        ),
        (
            "a Type 3 glyph painted in a pattern of its own",
            "BT /T 48 Tf 10 20 Td (a) Tj ET",
            type3.into(),
            vec![
                font(glyphs, "/Resources << /Pattern << /P 8 0 R >> >>"),
                procedure("1 0 d0 /Pattern cs /P scn 0 0 1 1 re f"),
                cell("0.0625 0 0 0.0625 0 0", own, draw),
            ],
            Some((2, 4)),
        ),
        (
            "a Type 3 glyph painted in the pattern of its text, whose mode is not its own",
            "/Pattern cs /P scn BT 3 Tr /T 1 Tf 10 20 Td (a) Tj ET",
            format!("{type3} /Pattern << /P 8 0 R >>"),
            vec![
                font("1 0 0 1 0 0", ""),
                procedure("1 0 0 0 1 1 d1 0 0 1 1 re f"),
                cell("2 0 0 1 0 0", own, draw),
            ],
            Some((2, 3)),
        ),
        (
            "a soft mask's group, by the transform it is set in",
            "0.5 0 0 0.25 0 0 cm /M gs 8 0 0 8 0 0 cm 0 0 30 30 re f",
            masked.into(),
            vec![
                Vec::from(&b"null"[..]),
                form(&format!("{group} {own}"), "48 0 0 32 0 0 cm /Im Do"),
            ],
            Some((3, 6)),
        ),
        (
            "a soft mask's group that fills in the pattern it is set under",
            "/Pattern cs /P scn /M gs 0 g 0 0 30 30 re f",
            format!("{masked} {pattern}"),
            vec![
                cell("2 0 0 1 0 0", own, draw),
                form(group, "0 0 72 72 re f"),
            ],
            Some((2, 3)),
        ),
        (
            "an appearance drawing by a name of the page's",
            "",
            // What is beside the resources of the page goes on after them.
            format!("{page_image} >> /Annots [6 0 R] /PieceInfo <<"),
            vec![
                b"<< /Type /Annot /Subtype /Stamp /Rect [0 0 48 16] /AP << /N 7 0 R >> >>".to_vec(),
                stream(
                    "/Type /XObject /Subtype /Form /BBox [0 0 24 16]",
                    draw.as_bytes(),
                ),
            ],
            Some((2, 3)),
        ),
        (
            "a pattern nothing is painted with",
            "/Pattern cs /P scn 0 g 0 0 72 72 re f",
            pattern.into(),
            vec![cell("2 0 0 1 0 0", own, draw)],
            None,
        ),
    ];
    // A cell is drawn in cells four deep, and in no deeper.
    let within = |deep: usize| -> Vec<Vec<u8>> {
        let next = |number: usize| format!("/Resources << /Pattern << /P {number} 0 R >> >>");
        (1..=deep)
            .map(|depth| match depth {
                _ if depth == deep => cell("2 0 0 1 0 0", own, draw),
                _ => cell("1 0 0 1 0 0", &next(6 + depth), fill),
            })
            .collect()
    };
    cases.push((
        "the fourth cell in",
        fill,
        pattern.into(),
        within(4),
        Some((2, 3)),
    ));
    cases.push(("the fifth", fill, pattern.into(), within(5), None));

    let options = SaveOptions {
        images: ImagePolicy::Recode(
            ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep).with_max_ppi(24.0),
        ),
        ..SaveOptions::default()
    };
    for (what, content, resources, rest, factors) in cases {
        let mut objects = vec![object.clone()];
        objects.extend(rest);
        let source = pdf(content, 72, 72, &format!("<< {resources} >>"), &objects);
        let (document, report) = saved(source, &options);
        let Some(factors) = factors else {
            let left = report.untouched.iter().find(|left| left.image.num == 5);
            assert_eq!(
                left.map(|left| &left.reason),
                Some(&UntouchedImageReason::Unplaced),
                "{what}: {report:?}"
            );
            continue;
        };
        let (want, ow, oh) = means(&tones, w, h, 1, factors);
        let done = report.recoded.iter().find(|done| done.image.num == 5);
        let done = done.unwrap_or_else(|| panic!("{what}: {report:?}"));
        assert_eq!(done.resized, (ow as u32, oh as u32), "{what}");
        let got = document.cos().stream_decoded(ObjRef::new(5, 0));
        assert_eq!(
            got.expect("it decodes"),
            want,
            "{what}: the box filter's means"
        );
    }
}

/// The kernel of [`Resampling::Bicubic`] `t` new samples from its middle:
/// Keys' cubic convolution, written out in its parameter `a`, which is -1/2.
fn cubic(t: f64) -> f64 {
    let a = -0.5;
    let (squared, cubed) = (t * t, t * t * t);
    if t <= 1.0 {
        (a + 2.0) * cubed - (a + 3.0) * squared + 1.0
    } else if t < 2.0 {
        a * cubed - 5.0 * a * squared + 8.0 * a * t - 4.0 * a
    } else {
        0.0
    }
}

/// `samples` of `n` components brought from `from` to `to` by the definition
/// of `filter`, the average's or the bicubic's: every old sample weighed in
/// every new one, by the area of it that it covers or by the kernel between
/// their two centres kept to 2^-20ths, and the mean rounded half up. Each is
/// held to the mean by the kernel as it is, which those 2^-20ths move by less
/// than a thousandth.
fn weighed(
    samples: &[u8],
    from: (usize, usize),
    n: usize,
    to: (usize, usize),
    filter: Resampling,
) -> Vec<u8> {
    weighed_by(samples, &vec![1; from.0 * from.1], from, n, to, filter)
}

/// The same, every old sample weighed by how much of it `shows` too; and by
/// itself again where none of those a new one is made of shows.
fn weighed_by(
    samples: &[u8],
    shows: &[u8],
    from: (usize, usize),
    n: usize,
    to: (usize, usize),
    filter: Resampling,
) -> Vec<u8> {
    // For each new sample of an axis what each old one weighs, kept and as it
    // is.
    let axis = |from: usize, to: usize| -> Vec<Vec<(i64, f64)>> {
        let weight = |i: usize, j: usize| {
            if filter == Resampling::Average {
                // The axis `from * to` long: an old sample is `to` of it.
                let covered = ((j + 1) * to)
                    .min((i + 1) * from)
                    .saturating_sub((j * to).max(i * from));
                (covered as i64, covered as f64)
            } else {
                let centre = |k: usize, of: usize| (k as f64 + 0.5) / of as f64;
                let t = (centre(j, from) - centre(i, to)).abs() * to as f64;
                ((cubic(t) * 1_048_576.0).round() as i64, cubic(t))
            }
        };
        (0..to)
            .map(|i| (0..from).map(|j| weight(i, j)).collect())
            .collect()
    };
    let (across, down) = (axis(from.0, to.0), axis(from.1, to.1));
    let mut out = Vec::new();
    for down in &down {
        for across in &across {
            let summed = |c: usize, shows: &dyn Fn(usize) -> u8| {
                let (mut sum, mut all) = (0i64, 0i64);
                let (mut exact, mut whole) = (0f64, 0f64);
                for (y, down) in down.iter().enumerate() {
                    for (x, across) in across.iter().enumerate() {
                        let at = y * from.0 + x;
                        let (sample, shows) = (samples[at * n + c], shows(at));
                        let weight = down.0 * across.0 * i64::from(shows);
                        sum += weight * i64::from(sample);
                        all += weight;
                        let weight = down.1 * across.1 * f64::from(shows);
                        exact += weight * f64::from(sample);
                        whole += weight;
                    }
                }
                (sum, all, exact / whole)
            };
            for c in 0..n {
                let (mut sum, mut all, mut exact) = summed(c, &|at| shows[at]);
                if all <= 0 {
                    (sum, all, exact) = summed(c, &|_| 1);
                }
                let mean = (2 * sum + all).div_euclid(2 * all).clamp(0, 255);
                let apart = mean as f64 - exact.clamp(0.0, 255.0);
                assert!(apart.abs() < 0.501, "{mean} is {apart} from the mean");
                out.push(mean as u8);
            }
        }
    }
    out
}

/// **Each filter's output equals the filter computed here from its
/// definition**, a sample at a time: the box filter's blocks at the whole
/// factor that is fine enough, and the average and the bicubic at the size the
/// resolution asked for gives, which no whole factor does. An image's soft
/// mask and a JPEG 2000 image's own opacity are brought down by the filter
/// their image is, and the image by what they show of it: each of its samples
/// by the mean of the mask over its place. An image no finer than the
/// threshold is left alone.
#[test]
fn every_filter_equals_its_computation() {
    // 23 samples over 36 points are 46 an inch, and 17 rows over 30 are 40.8:
    // more than twice 19 on both axes and less than three times, and half an
    // inch and five twelfths of one hold 9.5 samples of 19 to the inch and
    // 7.9.
    let (w, h) = (23usize, 17usize);
    let (blocks, fitted) = ((8, 6), (9, 7));
    let filters = [Resampling::Box, Resampling::Average, Resampling::Bicubic];
    let brought = |samples: &[u8], from: (usize, usize), n, filter| match filter {
        Resampling::Box => {
            let factor = (from.0.div_ceil(blocks.0), from.1.div_ceil(blocks.1));
            means(samples, from.0, from.1, n, factor).0
        }
        _ => weighed(samples, from, n, fitted, filter),
    };
    // Hard edges over texture, so that the bicubic passes both ends of a byte.
    let edged = |width: usize, height: usize, n: usize| -> Vec<u8> {
        textured(width * n, height, 0x9E37_79B9)
            .into_iter()
            .enumerate()
            .map(|(i, tone)| match (i / n / 3) % 4 {
                0 => 255,
                1 => 0,
                _ => tone,
            })
            .collect()
    };
    let recoding = || ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep);
    let options = |recoding| SaveOptions {
        images: ImagePolicy::Recode(recoding),
        ..SaveOptions::default()
    };
    let drawn = |objects: &[Vec<u8>]| {
        pdf(
            "36 0 0 30 10 10 cm /Im Do",
            100,
            100,
            "<< /XObject << /Im 5 0 R >> >>",
            objects,
        )
    };

    for (space, n) in [("DeviceGray", 1), ("DeviceRGB", 3), ("DeviceCMYK", 4)] {
        let samples = edged(w, h, n);
        let object = hex_image(
            &format!("/Width 23 /Height 17 /ColorSpace /{space} /BitsPerComponent 8"),
            &samples,
        );
        let source = drawn(&[object]);
        let mut sizes = Vec::new();
        for filter in filters {
            let recoding = recoding().with_max_ppi(19.0).with_resampling(filter);
            let (document, report) = saved(source.clone(), &options(recoding));
            let done = report.recoded.first().expect("it was resampled");
            let got = document.image_samples(done.image).expect("samples");
            assert_eq!(
                got.samples,
                brought(&samples, (w, h), n, filter),
                "{filter:?}, {space}"
            );
            assert_eq!(done.resized, (got.width, got.height), "{filter:?}, {space}");
            assert_eq!(done.resolution_kept, None, "{filter:?}, {space}");
            sizes.push((got.width as usize, got.height as usize));
        }
        assert_eq!(sizes, [blocks, fitted, fitted], "{space}");
    }

    // A soft mask of more samples than its image, and an opacity of the
    // codestream's own.
    let tones = edged(w, h, 1);
    let (mw, mh) = (40usize, 30usize);
    let coverage = edged(mw, mh, 1);
    let masked = drawn(&[
        hex_image(
            "/Width 23 /Height 17 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R",
            &tones,
        ),
        hex_image(
            "/Width 40 /Height 30 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &coverage,
        ),
    ]);
    let alpha: Vec<u8> = (0..w * h).map(|i| (i * 37 % 256) as u8).collect();
    let own = drawn(&[padded(
        "/Width 23 /Height 17 /SMaskInData 1",
        "JPXDecode",
        &with_opacity(&tones, &alpha, (w, h), Last::Opacity),
    )]);
    for filter in [Resampling::Average, Resampling::Bicubic] {
        let recoding = recoding().with_max_ppi(19.0).with_resampling(filter);
        for (source, size, opacity) in [(&masked, (mw, mh), &coverage), (&own, (w, h), &alpha)] {
            let shows = weighed(opacity, size, 1, (w, h), Resampling::Average);
            let (document, report) = saved(source.clone(), &options(recoding.clone()));
            let mask = report.recoded[0].soft_mask;
            let mask = mask.unwrap_or(ObjRef::new(6, 0));
            for (image, want) in [
                (
                    report.recoded[0].image,
                    weighed_by(&tones, &shows, (w, h), 1, fitted, filter),
                ),
                (mask, weighed(opacity, size, 1, fitted, filter)),
            ] {
                let got = document.image_samples(image).expect("samples");
                assert_eq!((got.width, got.height), (9, 7), "{filter:?}, {image:?}");
                assert_eq!(got.samples, want, "{filter:?}, {image:?}");
            }
        }
    }

    // The threshold: the image is resampled on both axes where it is finer on
    // either, and is not a candidate where it is on neither.
    let source = drawn(&[hex_image(
        "/Width 23 /Height 17 /ColorSpace /DeviceGray /BitsPerComponent 8",
        &tones,
    )]);
    for (filter, threshold, finer) in filters.into_iter().flat_map(|filter| {
        [
            (1.0, true),
            (40.8, true),
            (45.9, true),
            (46.0, false),
            (500.0, false),
        ]
        .map(|(threshold, finer)| (filter, threshold, finer))
    }) {
        let recoding = recoding()
            .with_max_ppi(19.0)
            .with_resampling(filter)
            .with_threshold_ppi(threshold);
        let (document, report) = saved(source.clone(), &options(recoding.clone()));
        let got = document.image_samples(ObjRef::new(5, 0)).expect("samples");
        let what = format!("{filter:?} past {threshold}");
        if finer {
            assert_eq!(got.samples, brought(&tones, (w, h), 1, filter), "{what}");
            continue;
        }
        assert_eq!(got.samples, tones, "{what}");
        assert_eq!(report.recoded, [], "{what}");
        assert_eq!(
            report.untouched[0].reason,
            UntouchedImageReason::NotAsked,
            "{what}"
        );
        // Coded again it keeps its size, and nothing was kept from it.
        let mut recoding = recoding;
        recoding.continuous = ContinuousCodec::Flate;
        let (document, report) = saved(source.clone(), &options(recoding));
        let got = document.image_samples(ObjRef::new(5, 0)).expect("samples");
        assert_eq!(got.samples, tones, "{what}, deflated");
        assert_eq!(report.recoded[0].resized, (23, 17), "{what}, deflated");
        assert_eq!(report.recoded[0].resolution_kept, None, "{what}, deflated");
    }
}

/// **What a mask hides stays hidden when an image is brought down.** A red disc, black
/// where its mask hides the rest: brought down, whatever masks it and by each filter that is
/// a mean, a sample that any of the disc is in has the disc's colour, and the others none.
#[test]
fn what_a_mask_hides_does_not_show_when_its_image_is_brought_down() {
    let side = 96usize;
    let within = |x: usize, y: usize| {
        let of = |at: usize| (2 * at + 1) as i64 - side as i64;
        of(x) * of(x) + of(y) * of(y) < (side * side * 3 / 5) as i64
    };
    let inside: Vec<bool> = (0..side * side)
        .map(|at| within(at % side, at / side))
        .collect();
    let red: Vec<u8> = inside
        .iter()
        .flat_map(|inside| if *inside { [255, 40, 0] } else { [0; 3] })
        .collect();
    let covers: Vec<u8> = inside
        .iter()
        .map(|inside| 255 * u8::from(*inside))
        .collect();
    // A stencil paints where it is 0 (8.9.6.2), and where it is 1 when `/Decode` says so.
    let bits: Vec<u8> = inside
        .chunks(8)
        .map(|eight| {
            let each = eight.iter().enumerate();
            each.fold(0, |byte, (at, inside)| byte | u8::from(*inside) << (7 - at))
        })
        .collect();
    let turned: Vec<u8> = covers.iter().map(|covers| 255 - covers).collect();
    let size = format!("/Width {side} /Height {side}");
    let image = |mask: &str| {
        let keys = format!("{size} /ColorSpace /DeviceRGB /BitsPerComponent 8 {mask}");
        hex_image(&keys, &red)
    };
    let grey = "/ColorSpace /DeviceGray /BitsPerComponent 8";
    let own = with_opacity(&red, &covers, (side, side), Last::Opacity);
    let cases = [
        (
            "a soft mask",
            vec![
                image("/SMask 6 0 R"),
                hex_image(&format!("{size} {grey}"), &covers),
            ],
        ),
        (
            "a soft mask turned about, and a stencil it stands before",
            vec![
                image("/Mask 7 0 R /SMask 6 0 R"),
                hex_image(&format!("{size} {grey} /Decode [1 0]"), &turned),
                hex_image(&format!("{size} /ImageMask true"), &bits),
            ],
        ),
        (
            "a stencil",
            vec![
                image("/Mask 6 0 R"),
                hex_image(&format!("{size} /ImageMask true /Decode [1 0]"), &bits),
            ],
        ),
        (
            "an opacity of its own",
            vec![padded(&format!("{size} /SMaskInData 1"), "JPXDecode", &own)],
        ),
    ];
    for (what, objects) in cases {
        let resources = "<< /XObject << /Im 5 0 R >> >>";
        let source = pdf("80 0 0 80 10 10 cm /Im Do", 100, 100, resources, &objects);
        for filter in [Resampling::Box, Resampling::Average] {
            let recoding = ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep)
                .with_max_ppi(37.0)
                .with_resampling(filter);
            let options = SaveOptions {
                images: ImagePolicy::Recode(recoding),
                ..SaveOptions::default()
            };
            let (document, report) = saved(source.clone(), &options);
            assert!(report.recoded[0].resized.0 < 50, "{what}: {report:?}");
            let image = document.image_samples(report.recoded[0].image);
            let image = image.expect("samples");
            let (mut disc, mut rest) = (0, 0);
            for sample in image.samples.chunks_exact(3) {
                match sample {
                    [255, 40, 0] => disc += 1,
                    [0, 0, 0] => rest += 1,
                    other => panic!("{what}, {filter:?}: {other:?} is of both"),
                }
            }
            // The disc is 47 parts in a hundred of the image, and is in more of its samples.
            let all = disc + rest;
            assert!(disc * 100 > all * 48, "{what}, {filter:?}: {disc} of {all}");
            assert!(rest * 100 > all * 40, "{what}, {filter:?}: {disc} of {all}");
        }
    }
}

// ---------------------------------------------------------------------------
// JPEG.
// ---------------------------------------------------------------------------

/// T.81 A.3.3's basis, `C(u)/2 cos((2x+1) u pi / 16)`.
fn basis(x: usize, u: usize) -> f64 {
    let c = if u == 0 {
        std::f64::consts::FRAC_1_SQRT_2
    } else {
        1.0
    };
    c / 2.0 * ((2.0 * x as f64 + 1.0) * u as f64 * std::f64::consts::PI / 16.0).cos()
}

/// The same, as a coder holding it at 1/16384 holds it.
fn held(x: usize, u: usize) -> f64 {
    (basis(x, u) * 16384.0).round() / 16384.0
}

/// The largest error a baseline round trip can put on each sample of one 8x8
/// plane, from the caller's table `q` (natural order) and the plane's values
/// `p` (`margin` either side of them).
///
/// - The quantiser rounds each coefficient to the nearest multiple of its
///   `Q`, so the coefficient comes back within `Q / 2`, plus `eF`, what the
///   encoder's 1/16384 basis can move the coefficient before it rounds.
/// - That error reaches a sample through the inverse DCT,
///   `sum (Q/2 + eF) |T(x,u) T(y,v)|`, which is A.3.3's equation applied to
///   the error rather than to the coefficient.
/// - A decoder holding the basis at 1/16384 moves the result by at most
///   `sum |F'| |T~ T~ - T T|`, where `|F'| <= |F| + Q/2 + eF`.
/// - A separable integer IDCT that floors after each pass loses less than one
///   unit per row pass, carried through the column pass (`sum_v |T~(y,v)|`),
///   and less than one more at the end.
fn plane_bound(q: &[u8; 64], p: &[[f64; 8]; 8], margin: f64) -> [[f64; 8]; 8] {
    let mut bound = [[0.0; 8]; 8];
    let shifted = |x: usize, y: usize| p[y][x] - 128.0;
    // The coefficients of the plane as T.81 defines them, and how far a
    // 1/16384 basis can move each one.
    let mut f = [[0.0f64; 8]; 8];
    let mut e = [[0.0f64; 8]; 8];
    for v in 0..8 {
        for u in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    let s = shifted(x, y);
                    f[v][u] += s * basis(x, u) * basis(y, v);
                    e[v][u] += (s.abs() + margin)
                        * (held(x, u) * held(y, v) - basis(x, u) * basis(y, v)).abs();
                }
                // The margin's own reach into the coefficient.
            }
            let reach: f64 = (0..8)
                .flat_map(|y| (0..8).map(move |x| (basis(x, u) * basis(y, v)).abs()))
                .sum();
            f[v][u] = f[v][u].abs() + margin * reach;
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let mut total = 1.0;
            for v in 0..8 {
                total += held(y, v).abs();
                for u in 0..8 {
                    let half = f64::from(q[v * 8 + u]) / 2.0 + e[v][u];
                    total += half * (basis(x, u) * basis(y, v)).abs();
                    total += (f[v][u] + half)
                        * (held(x, u) * held(y, v) - basis(x, u) * basis(y, v)).abs();
                }
            }
            bound[y][x] = total;
        }
    }
    bound
}

/// The 8x8 block of a `width`-wide plane at block `(bx, by)`.
fn block(plane: &[f64], width: usize, bx: usize, by: usize) -> [[f64; 8]; 8] {
    let mut out = [[0.0; 8]; 8];
    for (y, row) in out.iter_mut().enumerate() {
        for (x, value) in row.iter_mut().enumerate() {
            *value = plane[(by * 8 + y) * width + bx * 8 + x];
        }
    }
    out
}

/// Figure A.6's zig-zag: the natural index of the `k`th coefficient.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The tables a JPEG's DQT segments carry, by destination, in natural order,
/// and each component's destination from SOF0.
fn tables_in(jpeg: &[u8]) -> (Vec<(u8, [u8; 64])>, Vec<u8>) {
    let (mut tables, mut components) = (Vec::new(), Vec::new());
    let mut at = 2;
    while at + 4 <= jpeg.len() && jpeg[at] == 0xFF {
        let marker = jpeg[at + 1];
        let length = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        let body = &jpeg[at + 4..at + 2 + length];
        match marker {
            0xDB => {
                for table in body.chunks(65) {
                    let mut natural = [0u8; 64];
                    for (k, value) in table[1..].iter().enumerate() {
                        natural[ZIGZAG[k]] = *value;
                    }
                    tables.push((table[0] & 0x0F, natural));
                }
            }
            0xC0 => {
                let count = usize::from(body[5]);
                components = (0..count).map(|i| body[6 + i * 3 + 2]).collect();
            }
            0xDA => break,
            _ => {}
        }
        at += 2 + length;
    }
    (tables, components)
}

/// Holds the JPEG `coded` to `luminance` — its one table exactly — and every
/// sample of it to the bound the table puts on the grey samples `original`,
/// `width` by `height` in whole blocks; and answers the largest error.
fn grey_within(
    coded: &[u8],
    original: &[u8],
    (width, height): (usize, usize),
    luminance: &[u8; 64],
) -> f64 {
    let (written, components) = tables_in(coded);
    assert_eq!(components, vec![0]);
    assert_eq!(
        written,
        vec![(0, *luminance)],
        "the caller's table, exactly"
    );
    let decoded = tinker_pdf_filters::jpeg_decode(coded, 1 << 20).expect("decodes");
    let plane: Vec<f64> = original.iter().map(|&v| f64::from(v)).collect();
    let mut worst = 0.0f64;
    for by in 0..height / 8 {
        for bx in 0..width / 8 {
            let bound = plane_bound(luminance, &block(&plane, width, bx, by), 0.0);
            for y in 0..8 {
                for x in 0..8 {
                    let i = (by * 8 + y) * width + bx * 8 + x;
                    let error = (f64::from(decoded.data[i]) - plane[i]).abs();
                    assert!(
                        error <= bound[y][x],
                        "grey ({}, {}): {error} past the bound {}",
                        bx * 8 + x,
                        by * 8 + y,
                        bound[y][x]
                    );
                    worst = worst.max(error);
                }
            }
        }
    }
    worst
}

/// The same for a colour JPEG at 4:4:4 and the RGB samples `original`, `Y`
/// through the luminance table and `Cb` and `Cr` through the chrominance one,
/// the bounds carried through T.871 clause 7's exact transform.
fn rgb_within(coded: &[u8], original: &[u8], (width, height): (usize, usize), tables: &JpegTables) {
    let JpegTables {
        luminance,
        chrominance,
        ..
    } = tables;
    let (written, components) = tables_in(coded);
    let table = |id: u8| written.iter().find(|(d, _)| *d == id).map(|(_, t)| *t);
    assert_eq!(components.len(), 3);
    assert_eq!(
        table(components[0]),
        Some(*luminance),
        "Y through the luminance table"
    );
    assert_eq!(
        table(components[1]),
        Some(*chrominance),
        "Cb through the chrominance table"
    );
    assert_eq!(table(components[2]), Some(*chrominance), "Cr likewise");
    let decoded = tinker_pdf_filters::jpeg_decode(coded, 1 << 20).expect("decodes");
    let pixel = |i: usize| {
        (
            f64::from(original[i * 3]),
            f64::from(original[i * 3 + 1]),
            f64::from(original[i * 3 + 2]),
        )
    };
    let luma = |(r, g, b): (f64, f64, f64)| 0.299 * r + 0.587 * g + 0.114 * b;
    let count = width * height;
    let planes: [Vec<f64>; 3] = [
        (0..count).map(|i| luma(pixel(i))).collect(),
        (0..count)
            .map(|i| (pixel(i).2 - luma(pixel(i))) / 1.772 + 128.0)
            .collect(),
        (0..count)
            .map(|i| (pixel(i).0 - luma(pixel(i))) / 1.402 + 128.0)
            .collect(),
    ];
    // The encoder rounds each plane to a byte (half a level) in fixed point
    // (a hundredth more is generous), and clamps, which only moves a value
    // towards the range the original is in.
    let margin = 0.51;
    for by in 0..height / 8 {
        for bx in 0..width / 8 {
            let b: Vec<[[f64; 8]; 8]> = (0..3)
                .map(|k| {
                    let q = if k == 0 { luminance } else { chrominance };
                    plane_bound(q, &block(&planes[k], width, bx, by), margin)
                })
                .collect();
            for y in 0..8 {
                for x in 0..8 {
                    let i = (by * 8 + y) * width + bx * 8 + x;
                    let (dy, dcb, dcr) = (
                        b[0][y][x] + margin,
                        b[1][y][x] + margin,
                        b[2][y][x] + margin,
                    );
                    // T.871: R = Y + 1.402 (Cr - 128), G = Y - 0.344136 (Cb -
                    // 128) - 0.714136 (Cr - 128), B = Y + 1.772 (Cb - 128);
                    // and a decoder that truncates to a byte loses up to one
                    // level more (a thousandth for its arithmetic).
                    let limits = [
                        dy + 1.402 * dcr + 1.001,
                        dy + 0.344_137 * dcb + 0.714_137 * dcr + 1.001,
                        dy + 1.772 * dcb + 1.001,
                    ];
                    let (r, g, bl) = pixel(i);
                    for (k, original) in [r, g, bl].into_iter().enumerate() {
                        let error = (f64::from(decoded.data[i * 3 + k]) - original).abs();
                        assert!(
                            error <= limits[k],
                            "RGB ({}, {}) component {k}: {error} past {}",
                            bx * 8 + x,
                            by * 8 + y,
                            limits[k]
                        );
                    }
                }
            }
        }
    }
}

/// A textured plane — noise over a ramp, which a coarse table would visibly
/// get wrong — so a bound computed from a fine table is a real constraint.
fn textured(width: usize, height: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    (0..width * height)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let (x, y) = (i % width, i / width);
            ((x * 6 + y * 4) as u64 % 160 + state % 64) as u8
        })
        .collect()
}

/// **JPEG decodes within the error the caller's tables bound.** A grey and an
/// RGB image, 64 x 64 and textured, coded with the caller's own tables at
/// 4:4:4: the DQT segments carry exactly those tables, and every sample read
/// back is within the bound worked out above from them — for RGB, through
/// T.871's inverse transform: the encoder's rounding of each of `Y`, `Cb`,
/// `Cr` (half a level and its fixed point), each plane's bound, and the
/// decoder's truncation to a byte.
#[test]
fn jpeg_decodes_within_the_bound_the_callers_tables_give() {
    let mut luminance = [0u8; 64];
    let mut chrominance = [0u8; 64];
    for (k, (l, c)) in luminance.iter_mut().zip(chrominance.iter_mut()).enumerate() {
        let (u, v) = (k % 8, k / 8);
        *l = (2 + u + v) as u8;
        *c = (3 + 2 * (u + v)) as u8;
    }
    let tables = JpegTables {
        luminance,
        chrominance,
        subsampled: false,
    };
    let g = textured(64, 64, 0x1234_5678);
    let c: Vec<u8> = textured(64, 64, 0x9E37_79B9)
        .into_iter()
        .zip(textured(64, 64, 0x7F4A_7C15))
        .zip(textured(64, 64, 0x0BAD_F00D))
        .flat_map(|((r, g), b)| [r, g, b])
        .collect();
    let bytes = pdf(
        "q 72 0 0 72 0 0 cm /G Do Q q 72 0 0 72 100 0 cm /C Do Q",
        200,
        100,
        "<< /XObject << /G 5 0 R /C 6 0 R >> >>",
        &[
            hex_image(
                "/Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &g,
            ),
            hex_image(
                "/Width 64 /Height 64 /ColorSpace /DeviceRGB /BitsPerComponent 8",
                &c,
            ),
        ],
    );
    let (document, report) = saved(
        bytes,
        &recode(ContinuousCodec::Jpeg(tables), BilevelCodec::Keep),
    );
    assert_eq!(report.recoded.len(), 2, "{report:?}");
    assert!(report.recoded.iter().all(|r| r.coding == ImageCoding::Jpeg));
    let cos = document.cos();

    let jpeg = cos.stream_raw(ObjRef::new(5, 0)).expect("bytes");
    assert_eq!(
        name_of(cos, &dict_of(cos, 5), b"Filter").as_deref(),
        Some("DCTDecode")
    );
    let worst = grey_within(&jpeg, &g, (64, 64), &luminance);
    assert!(worst > 0.0, "it is lossy: this is a JPEG and not a copy");
    let jpeg = cos.stream_raw(ObjRef::new(6, 0)).expect("bytes");
    rgb_within(&jpeg, &c, (64, 64), &tables);
}

/// **A preset's tables are taken by its name, and how a JPEG is laid out
/// changes no sample of it**: the DQT segments carry the tables the preset
/// states, and under either process and on either Huffman tables the images
/// decode to the same samples and the page draws the same pixels, in fewer
/// bytes on tables of each image's own.
#[test]
fn a_jpeg_takes_a_preset_by_name_and_its_layout_changes_no_sample() {
    let colour: Vec<u8> = textured(64, 48, 0x51ED_2701)
        .into_iter()
        .zip(textured(64, 48, 0x1F12_3BB5))
        .zip(textured(64, 48, 0x2545_F491))
        .flat_map(|((r, g), b)| [r, g, b])
        .collect();
    let bytes = pdf(
        "q 64 0 0 48 0 0 cm /G Do Q q 64 0 0 48 100 0 cm /C Do Q",
        200,
        100,
        "<< /XObject << /G 5 0 R /C 6 0 R >> >>",
        &[
            hex_image(
                "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &textured(64, 48, 0x0BAD_F00D),
            ),
            hex_image(
                "/Width 64 /Height 48 /ColorSpace /DeviceRGB /BitsPerComponent 8",
                &colour,
            ),
        ],
    );
    for preset in JpegPreset::ALL {
        let (luminance, chrominance) = preset.tables();
        let plain = ImageRecoding::new(
            ContinuousCodec::Jpeg(JpegTables::preset(preset)),
            BilevelCodec::Keep,
        );
        let baseline = (JpegProcess::Baseline, JpegHuffman::AnnexK);
        let mut first = None;
        for (process, huffman) in [
            baseline,
            (JpegProcess::Baseline, JpegHuffman::Optimised),
            (JpegProcess::Progressive, JpegHuffman::Optimised),
        ] {
            let label = format!("{preset:?} {process:?} {huffman:?}");
            let recoding = plain
                .clone()
                .with_jpeg_process(process)
                .with_jpeg_huffman(huffman);
            if (process, huffman) == baseline {
                assert_eq!(
                    recoding, plain,
                    "what nobody names is baseline on Annex K's"
                );
            }
            let (document, report) = saved(
                bytes.clone(),
                &SaveOptions {
                    images: ImagePolicy::Recode(recoding),
                    ..SaveOptions::default()
                },
            );
            assert_eq!(report.recoded.len(), 2, "{label}: {report:?}");
            let cos = document.cos();
            let coded: Vec<_> = [5, 6]
                .map(|number| cos.stream_raw(ObjRef::new(number, 0)).expect("bytes"))
                .into_iter()
                .collect();
            assert_eq!(tables_in(&coded[0]).0, vec![(0, luminance)], "{label}");
            assert_eq!(
                tables_in(&coded[1]).0,
                vec![(0, luminance), (1, chrominance)],
                "{label}"
            );
            let decoded = [0, 1].map(|at: usize| {
                let image = tinker_pdf_filters::jpeg_decode(&coded[at], 1 << 20).expect("decodes");
                image.data
            });
            let size = report.bytes_after();
            let drawn = render(&document);
            let (held, page, whole) =
                first.get_or_insert_with(|| (decoded.clone(), drawn.clone(), size));
            assert_eq!(&decoded, held, "{label}");
            assert_eq!(&drawn, page, "{label}");
            if huffman == JpegHuffman::Optimised {
                assert!(size < *whole, "{label}: {size} bytes against {whole}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Images stored through an image codec.
// ---------------------------------------------------------------------------

/// An image XObject of `keys` whose data, as `filter` codes it, is written in
/// hexadecimal twice over: four bytes for each of the codec's, so that no
/// coding of an image this small is refused for its weight.
fn padded(keys: &str, filter: &str, data: &[u8]) -> Vec<u8> {
    let hex = |data: &[u8]| {
        let mut digits: Vec<u8> = data
            .iter()
            .flat_map(|b| format!("{b:02X}").into_bytes())
            .collect();
        digits.push(b'>');
        digits
    };
    image(
        &format!("{keys} /Filter [/ASCIIHexDecode /ASCIIHexDecode /{filter}]"),
        &hex(&hex(data)),
    )
}

/// `/DecodeParms` of [`padded`]'s codec: the two filters before it have none.
fn padded_parms(parms: &str) -> String {
    format!("/DecodeParms [null null << {parms} >>]")
}

/// Object 5, `size` samples drawn a sample a pixel over a colour, `others`
/// numbered from 6 beside it.
fn drawn_one_to_one(object: Vec<u8>, size: (u32, u32), others: &[Vec<u8>]) -> Vec<u8> {
    let content = format!(
        "0.9 0.3 0.1 rg 0 0 72 72 re f 0 0.2 0.8 rg q {} 0 0 {} 4 5 cm /Im Do Q",
        size.0, size.1
    );
    let mut objects = vec![object];
    objects.extend_from_slice(others);
    pdf(&content, 72, 72, "<< /XObject << /Im 5 0 R >> >>", &objects)
}

/// The values of `components` planes, one of them the opacity beside the
/// colours it is `last` for, as a JP2 file of eight bits says them.
fn with_opacity(colours: &[u8], opacity: &[u8], size: (usize, usize), last: Last) -> Vec<u8> {
    let components = colours.len() / opacity.len();
    let together: Vec<u8> = colours
        .chunks(components)
        .zip(opacity)
        .flat_map(|(pixel, alpha)| pixel.iter().chain([alpha]).copied().collect::<Vec<u8>>())
        .collect();
    let coded = codestream(&together, size, components + 1, 8);
    // T.800 Table I.10: 16 is sRGB and 17 a grey of the same curve.
    let space = if components == 1 { 17 } else { 16 };
    jp2(
        &coded,
        (size.0 as u32, size.1 as u32),
        (components as u16 + 1, 8),
        space,
        last,
    )
}

/// **An image stored through an image codec is recoded as any other is**, and
/// where a save undoes the filters of its streams it is behind none.
/// Under a lossless coding the samples that come back are the ones its codec
/// held — what a JPEG's frame decodes to, and what this file coded as a
/// JPEG 2000 image, a fax or a JBIG2 page — in the space, at the size and under
/// the `/Decode` the image was read in, and the page draws the same pixels.
/// The dictionary says what the codec said: a size that is its frame's, a depth
/// and a space it left out, and as a soft mask the opacity a JPEG 2000 image
/// was masked by.
#[test]
fn codec_images_recode() {
    let (w, h) = (24usize, 16usize);
    let size = "/Width 24 /Height 16";
    let (tones, colours, ink) = (grey(w, h), rgb(w, h), bilevel(37, 20));
    let frame = |data: &[u8]| {
        let decoded = tinker_pdf_filters::jpeg_decode(data, 1 << 20);
        decoded.expect("it decodes").data
    };
    let (shades, photo) = (jpeg(&tones, w, h, 1), jpeg(&colours, w, h, 3));
    let ycck = flat_jpeg(&[40, -30, 20, -50], 8, Some(2));
    let wide = |count: usize| -> Vec<u8> {
        (0..count as u32)
            .flat_map(|i| ((i * 40_503 % 65_536) as u16).to_be_bytes())
            .collect()
    };
    let (inks, deep) = (wide(w * h * 4), wide(w * h * 3));
    let indices: Vec<u8> = (0..w * h).map(|i| (i % 16) as u8).collect();
    let palette: String = (0..16).map(|i| format!("{:06x}", i * 0x10_20_0F)).collect();
    let alpha: Vec<u8> = (0..w * h).map(|i| (i * 37 % 256) as u8).collect();
    let masked = with_opacity(&colours, &alpha, (w, h), Last::Opacity);
    let spot = "[/Separation /Gold /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
                /C0 [0 0 0 0] /C1 [0 0.2 0.7 0.1] /N 1 >>]";
    let calibrated = "[/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [1.8 1.8 1.8] >>]";
    let two = "[/Indexed /DeviceRGB 1 <c0102000a0f0>]";
    let coded =
        |samples: &[u8], components, precision| codestream(samples, (w, h), components, precision);

    /// An image, and what its codec holds.
    struct Case<'a> {
        what: &'a str,
        object: Vec<u8>,
        size: (u32, u32),
        samples: &'a [u8],
        /// The opacity the page masks it by.
        opacity: Option<&'a [u8]>,
    }
    let case = |what, object, samples| Case {
        what,
        object,
        size: (w as u32, h as u32),
        samples,
        opacity: None,
    };
    let (shades_read, photo_read, ycck_read) = (frame(&shades), frame(&photo), frame(&ycck));
    let continuous = [
        case(
            "a grey JPEG of a spot colour, turned over",
            padded(
                &format!("{size} /BitsPerComponent 8 /ColorSpace {spot} /Decode [1 0]"),
                "DCTDecode",
                &shades,
            ),
            &shades_read,
        ),
        case(
            "a colour JPEG that names no space",
            padded(size, "DCTDecode", &photo),
            &photo_read,
        ),
        case(
            "a grey JPEG under a colour key",
            padded(
                &format!("{size} /ColorSpace /DeviceGray /Mask [0 90]"),
                "DCTDecode",
                &shades,
            ),
            &shades_read,
        ),
        Case {
            size: (8, 8),
            ..case(
                "a YCCK JPEG that is its frame's size and not its dictionary's",
                padded(
                    &format!("{size} /ColorSpace /DeviceCMYK /Decode [1 0 1 0 1 0 1 0]"),
                    "DCTDecode",
                    &ycck,
                ),
                &ycck_read,
            )
        },
        case(
            "a grey codestream, of which a /Decode says nothing",
            padded(
                &format!("{size} /ColorSpace /DeviceGray /Decode [1 0]"),
                "JPXDecode",
                &coded(&tones, 1, 8),
            ),
            &tones,
        ),
        case(
            "a colour codestream that names no space",
            padded(size, "JPXDecode", &coded(&colours, 3, 8)),
            &colours,
        ),
        case(
            "a codestream of four-bit indices",
            padded(
                &format!("{size} /ColorSpace [/Indexed /DeviceRGB 15 <{palette}>]"),
                "JPXDecode",
                &coded(&indices, 1, 4),
            ),
            &indices,
        ),
        case(
            "a codestream of sixteen-bit inks",
            padded(
                &format!("{size} /ColorSpace /DeviceCMYK"),
                "JPXDecode",
                &coded(&inks, 4, 16),
            ),
            &inks,
        ),
        case(
            "a codestream of sixteen bits in a calibrated space",
            padded(
                &format!("{size} /ColorSpace {calibrated}"),
                "JPXDecode",
                &coded(&deep, 3, 16),
            ),
            &deep,
        ),
        Case {
            opacity: Some(&alpha),
            ..case(
                "a JP2 file masked by its own opacity",
                padded(
                    &format!("{size} /ColorSpace /DeviceRGB /SMaskInData 1"),
                    "JPXDecode",
                    &masked,
                ),
                &colours,
            )
        },
        case(
            "a JP2 file whose opacity the page passes over",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB"),
                "JPXDecode",
                &masked,
            ),
            &colours,
        ),
    ];
    let fax_parms = padded_parms("/K -1 /Columns 37 /Rows 20");
    let scan = |what, object| Case {
        size: (37, 20),
        ..case(what, object, &ink)
    };
    let one_bit = [
        scan(
            "a fax, turned over",
            padded(
                &format!("/Width 37 /Height 20 /ColorSpace /DeviceGray /Decode [1 0] {fax_parms}"),
                "CCITTFaxDecode",
                &fax(&ink, 37, 20),
            ),
        ),
        scan(
            "a fax that is a stencil",
            padded(
                &format!("/Width 37 /Height 20 /ImageMask true {fax_parms}"),
                "CCITTFaxDecode",
                &fax(&ink, 37, 20),
            ),
        ),
        scan(
            "a JBIG2 page of two colours",
            padded(
                &format!("/Width 37 /Height 20 /BitsPerComponent 1 /ColorSpace {two}"),
                "JBIG2Decode",
                &jbig2(&ink, 37, 20),
            ),
        ),
        scan(
            "a JBIG2 page that is a stencil, turned over",
            padded(
                "/Width 37 /Height 20 /ImageMask true /Decode [1 0]",
                "JBIG2Decode",
                &jbig2(&ink, 37, 20),
            ),
        ),
    ];
    // Each recoding, and what it codes an image as; and none, which is a save
    // that undoes filters.
    let policies = |bilevel: bool| -> Vec<Option<(SaveOptions, ImageCoding)>> {
        if !bilevel {
            let flate = recode(ContinuousCodec::Flate, BilevelCodec::Keep);
            return vec![Some((flate, ImageCoding::Flate)), None];
        }
        let recoded = [
            (BilevelCodec::Flate, ImageCoding::Flate),
            (BilevelCodec::CcittG4, ImageCoding::CcittG4),
            (BilevelCodec::Jbig2Generic, ImageCoding::Jbig2Generic),
            (BilevelCodec::Jbig2Symbols, ImageCoding::Jbig2Generic),
        ]
        .map(|(codec, coding)| Some((recode(ContinuousCodec::Keep, codec), coding)));
        recoded.into_iter().chain([None]).collect()
    };
    let five = ObjRef::new(5, 0);
    for (case, bilevel) in continuous
        .iter()
        .map(|case| (case, false))
        .chain(one_bit.iter().map(|case| (case, true)))
    {
        let source = drawn_one_to_one(case.object.clone(), case.size, &[]);
        let before = Document::open(source.clone()).expect("it opens");
        let was = before.image_samples(five).expect("samples");
        let page = render(&before);
        for policy in policies(bilevel) {
            let coding = policy.as_ref().map(|(_, coding)| *coding);
            let what = format!("{} as {coding:?}", case.what);
            let (document, soft_mask) = match policy {
                Some((options, coding)) => {
                    let (document, report) = saved(source.clone(), &options);
                    assert_eq!(report.recoded.len(), 1, "{what}: {report:?}");
                    let done = &report.recoded[0];
                    assert_eq!(done.coding, coding, "{what}");
                    assert_eq!((done.size, done.resized), (case.size, case.size), "{what}");
                    (document, done.soft_mask)
                }
                None => {
                    let document = undone(source.clone());
                    let cos = document.cos();
                    let dict = dict_of(cos, 5);
                    let soft_mask = dict.get_ref(cos.intern(b"SMask"));
                    for image in [Some(five), soft_mask].into_iter().flatten() {
                        assert!(filters_of(cos, image.num).is_empty(), "{what}");
                        let parms = dict_of(cos, image.num).contains_key(Name::DECODE_PARMS);
                        assert!(!parms, "{what}: what the codec was given");
                        let is = document.image_samples(image).expect("samples");
                        let raw = cos.stream_raw(image).expect("bytes");
                        assert_eq!(raw, is.samples, "{what}: the samples and no more");
                    }
                    (document, soft_mask)
                }
            };
            let is = document.image_samples(five).expect("samples");
            // A row of one-bit samples ends in bits that are no sample.
            if bilevel {
                assert_eq!(
                    bits(&is.samples, 37, 20),
                    bits(case.samples, 37, 20),
                    "{what}: the samples it held"
                );
            } else {
                assert_eq!(is.samples, case.samples, "{what}: the samples it held");
            }
            assert_eq!((is.width, is.height), case.size, "{what}");
            assert_eq!(is.components, was.components, "{what}");
            assert_eq!(is.bits_per_component, was.bits_per_component, "{what}");
            assert_eq!(is.color_space, was.color_space, "{what}");
            assert_eq!(is.decode, was.decode, "{what}");
            assert_eq!(is.stencil, was.stencil, "{what}");
            assert!(is.space_stated || is.stencil, "{what}: a stream says all");
            assert!(is.warnings.is_empty(), "{what}: {:?}", is.warnings);
            let cos = document.cos();
            let dict = dict_of(cos, 5);
            assert_eq!(int_of(cos, &dict, b"SMaskInData"), None, "{what}");
            assert_eq!(
                dict.get_ref(cos.intern(b"SMask")),
                soft_mask,
                "{what}: the mask the report names"
            );
            let mask = soft_mask.map(|mask| {
                let mask = document.image_samples(mask).expect("the mask's samples");
                assert_eq!(mask.color_space, Some(ImageSpace::DeviceGray), "{what}");
                assert_eq!((mask.width, mask.height), case.size, "{what}");
                assert_eq!(mask.codec, SampleCodec::Stream, "{what}: losslessly");
                mask.samples
            });
            assert_eq!(mask.as_deref(), case.opacity, "{what}: its opacity");
            assert!(
                render(&document) == page,
                "{what}: the page draws the same pixels"
            );
        }
    }
}

/// **As a JPEG, an image codec's image is within the bound of the tables the
/// caller names, and averaged it is the means of the samples it held** — a
/// JPEG 2000 image's own opacity coded losslessly beside it and averaged as it
/// is.
#[test]
fn a_codecs_image_is_coded_as_a_jpeg_and_averaged_as_any_other() {
    let (w, h) = (32usize, 24usize);
    let size = "/Width 32 /Height 24";
    let tones = textured(w, h, 0x2545_F491);
    let colours: Vec<u8> = textured(w, h, 0x51ED_2701)
        .into_iter()
        .zip(textured(w, h, 0x1F12_3BB5))
        .zip(textured(w, h, 0x0BAD_F00D))
        .flat_map(|((r, g), b)| [r, g, b])
        .collect();
    let alpha: Vec<u8> = (0..w * h).map(|i| (i * 37 % 256) as u8).collect();
    let photo = jpeg(&colours, w, h, 3);
    let photo_read = tinker_pdf_filters::jpeg_decode(&photo, 1 << 20).expect("it decodes");
    let objects = [
        padded(
            &format!("{size} /ColorSpace /DeviceRGB"),
            "DCTDecode",
            &photo,
        ),
        padded(
            &format!("{size} /ColorSpace /DeviceGray"),
            "JPXDecode",
            &codestream(&tones, (w, h), 1, 8),
        ),
        padded(
            &format!("{size} /SMaskInData 1"),
            "JPXDecode",
            &with_opacity(&colours, &alpha, (w, h), Last::Opacity),
        ),
    ];
    // A sample a point, so 72 to the inch.
    let bytes = pdf(
        "q 32 0 0 24 0 0 cm /A Do 1 0 0 1 1 0 cm /B Do 1 0 0 1 1 0 cm /C Do Q",
        100,
        30,
        "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R >> >>",
        &objects,
    );
    let mut tables = JpegTables {
        luminance: [0; 64],
        chrominance: [0; 64],
        subsampled: false,
    };
    for k in 0..64 {
        tables.luminance[k] = (2 + k % 8 + k / 8) as u8;
        tables.chrominance[k] = (3 + 2 * (k % 8 + k / 8)) as u8;
    }
    let object = |number| ObjRef::new(number, 0);

    let (document, report) = saved(
        bytes.clone(),
        &recode(ContinuousCodec::Jpeg(tables), BilevelCodec::Keep),
    );
    assert_eq!(report.recoded.len(), 3, "{report:?}");
    assert!(report.recoded.iter().all(|r| r.coding == ImageCoding::Jpeg));
    let cos = document.cos();
    let stored = |number| cos.stream_raw(object(number)).expect("bytes");
    rgb_within(&stored(5), &photo_read.data, (w, h), &tables);
    grey_within(&stored(6), &tones, (w, h), &tables.luminance);
    rgb_within(&stored(7), &colours, (w, h), &tables);
    let mask = report.recoded[2].soft_mask.expect("a soft mask");
    assert_eq!(cos.stream_decoded(mask).expect("it decodes"), alpha);

    // 72 to the inch at no more than 24: three by three.
    let options = SaveOptions {
        images: ImagePolicy::Recode(
            ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep).with_max_ppi(24.0),
        ),
        ..SaveOptions::default()
    };
    let (document, report) = saved(bytes, &options);
    assert_eq!(report.recoded.len(), 3, "{report:?}");
    let averaged = |samples: &[u8], n| means(samples, w, h, n, (3, 3)).0;
    for (done, want) in report.recoded.iter().zip([
        averaged(&photo_read.data, 3),
        averaged(&tones, 1),
        // By how much of each shows.
        means_by(&colours, &alpha, w, h, 3, (3, 3)).0,
    ]) {
        assert_eq!((done.size, done.resized), ((32, 24), (11, 8)), "{done:?}");
        assert_eq!(done.coding, ImageCoding::Flate, "{done:?}");
        let got = document.image_samples(done.image).expect("samples");
        assert_eq!(got.samples, want, "{done:?}: the box filter's means");
    }
    let mask = report.recoded[2].soft_mask.expect("a soft mask");
    let mask = document.image_samples(mask).expect("samples");
    assert_eq!((mask.width, mask.height), (11, 8), "the image's new size");
    assert_eq!(mask.samples, averaged(&alpha, 1), "and its means");
}

/// **An image the policy has nothing to do with is not decoded to find it so**
/// (`Stats::images_decoded`): its dictionary says its kind, and a codec's own
/// header the size a resolution is measured by, whatever size the dictionary
/// states.
#[test]
fn an_image_nothing_is_asked_of_is_not_decoded() {
    let (tones, ink) = (grey(24, 16), bilevel(37, 20));
    let objects = [
        // A frame of 24 by 16 samples whose dictionary says it is one.
        padded(
            "/Width 1 /Height 1 /ColorSpace /DeviceGray",
            "DCTDecode",
            &jpeg(&tones, 24, 16, 1),
        ),
        padded(
            "/Width 1 /Height 1 /ColorSpace /DeviceGray",
            "JPXDecode",
            &codestream(&tones, (24, 16), 1, 8),
        ),
        padded(
            &format!(
                "/Width 37 /Height 20 /ImageMask true {}",
                padded_parms("/K -1 /Columns 37 /Rows 20")
            ),
            "CCITTFaxDecode",
            &fax(&ink, 37, 20),
        ),
        hex_image(
            "/Width 24 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &tones,
        ),
    ];
    let bytes = pdf(
        "q 24 0 0 16 0 0 cm /A Do 2 0 0 2 0 0 cm /B Do /C Do /D Do Q",
        100,
        50,
        "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R /D 8 0 R >> >>",
        &objects,
    );
    let (keep, flate) = (ContinuousCodec::Keep, ContinuousCodec::Flate);
    let as_stored = UntouchedImageReason::NotAsked;
    let cases = [
        (ImageRecoding::new(keep, BilevelCodec::Keep), 0),
        (ImageRecoding::new(keep, BilevelCodec::CcittG4), 1),
        (ImageRecoding::new(flate, BilevelCodec::Keep), 3),
        // The first is drawn at 72 to the inch and the others at 36.
        (
            ImageRecoding::new(keep, BilevelCodec::Keep).with_max_ppi(72.0),
            0,
        ),
        (
            ImageRecoding::new(keep, BilevelCodec::Keep).with_max_ppi(36.0),
            1,
        ),
    ];
    for (recoding, decoded) in cases {
        let document = Document::open(bytes.clone()).expect("it opens");
        let options = SaveOptions {
            images: ImagePolicy::Recode(recoding.clone()),
            stats: true,
            ..SaveOptions::default()
        };
        let out = save(&mut document.editor(), &options);
        let stats = out.stats.expect("it was asked to count");
        assert_eq!(stats.images_decoded, decoded, "{recoding:?}");
        let report = out.images.report().expect("the pass ran").clone();
        assert_eq!(report.recoded.len() as u64, decoded, "{recoding:?}");
        for image in &report.untouched {
            let why = if recoding.max_ppi.is_some() && image.image.num == 7 {
                &UntouchedImageReason::Bilevel
            } else {
                &as_stored
            };
            assert_eq!(&image.reason, why, "{recoding:?}: {image}");
        }
        rewritten("a document of codecs' images", &bytes, out.bytes);
    }
}

// ---------------------------------------------------------------------------
// What is left whole.
// ---------------------------------------------------------------------------

/// **What a coding or a resample cannot keep is left whole and named by
/// object reference**, and what can be kept is: an image through a filter
/// nobody here knows, a colour-key mask, an indexed image, a CMYK image and a
/// sixteen-bit one, each asked for JPEG; a soft mask asked for
/// JPEG, which is coded losslessly instead; a `/Matte` pair and an image only
/// a pattern draws that nothing is painted with, asked to downsample, recoded
/// at their own resolution and saying why; and an image already deflated,
/// which deflates to no smaller.
#[test]
fn what_cannot_be_kept_is_left_whole_by_name() {
    let deflated = tinker_pdf_filters::zlib_compress(&grey(64, 48));
    let cell = stream(
        "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 \
         /Resources << /XObject << /T 14 0 R >> >>",
        b"q 10 0 0 10 0 0 cm /T Do Q",
    );
    let objects = vec![
        // 5: a filter of somebody's own.
        image(
            "/Width 16 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /OursDecode",
            &grey(16, 8),
        ),
        // 6: a colour-key mask.
        hex_image(
            "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8 /Mask [0 10]",
            &grey(64, 48),
        ),
        // 7: indexed.
        hex_image(
            "/Width 12 /Height 4 /ColorSpace [/Indexed /DeviceRGB 3 <ff000000ff000000ffffff00>] \
             /BitsPerComponent 8",
            &(0..48).map(|i| (i % 4) as u8).collect::<Vec<u8>>(),
        ),
        // 8: CMYK.
        hex_image(
            "/Width 6 /Height 4 /ColorSpace /DeviceCMYK /BitsPerComponent 8",
            &(0..96).map(|i| (i * 3 % 256) as u8).collect::<Vec<u8>>(),
        ),
        // 9: sixteen bits.
        hex_image(
            "/Width 6 /Height 4 /ColorSpace /DeviceGray /BitsPerComponent 16",
            &(0..48).map(|i| (i * 5 % 256) as u8).collect::<Vec<u8>>(),
        ),
        // 10: an image with a soft mask (11), which is asked for JPEG.
        hex_image(
            "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 11 0 R",
            &grey(64, 48),
        ),
        // 11: the soft mask.
        hex_image(
            "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &grey(64, 48),
        ),
        // 12: already deflated, as this build deflates, and drawn by nothing.
        stream(
            "/Type /XObject /Subtype /Image /Width 64 /Height 48 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /FlateDecode",
            &deflated,
        ),
        // 13: the pattern.
        cell,
        // 14: an image only the pattern draws.
        hex_image(
            "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &grey(64, 48),
        ),
        // 15: an image whose soft mask (16) carries /Matte.
        hex_image(
            "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 16 0 R",
            &grey(64, 48),
        ),
        // 16: that soft mask.
        hex_image(
            "/Width 64 /Height 48 /ColorSpace /DeviceGray /BitsPerComponent 8 /Matte [0.5]",
            &grey(64, 48),
        ),
    ];
    let content = "q 10 0 0 10 0 0 cm /A Do /B Do /C Do /D Do /E Do /F Do /M Do Q \
                   /Pattern cs /P scn 0 g 50 50 40 40 re f";
    let resources = "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R /D 8 0 R /E 9 0 R /F 10 0 R \
                     /H 12 0 R /M 15 0 R >> /Pattern << /P 13 0 R >> >>";
    let bytes = pdf(content, 200, 100, resources, &objects);

    let reason = |report: &ImageReport, number: u32| {
        report
            .untouched
            .iter()
            .find(|u| u.image == ObjRef::new(number, 0))
            .map(|u| u.reason.clone())
    };
    let recoded = |report: &ImageReport, number: u32| {
        report
            .recoded
            .iter()
            .find(|r| r.image == ObjRef::new(number, 0))
            .cloned()
    };

    // JPEG asked of everything continuous.
    let mut luminance = [4u8; 64];
    luminance[0] = 2;
    let tables = JpegTables {
        luminance,
        chrominance: [6; 64],
        subsampled: false,
    };
    let (_, report) = saved(
        bytes.clone(),
        &recode(ContinuousCodec::Jpeg(tables), BilevelCodec::Keep),
    );
    assert_eq!(
        reason(&report, 5),
        Some(UntouchedImageReason::Filter {
            name: "OursDecode".into()
        })
    );
    assert_eq!(
        reason(&report, 6),
        Some(UntouchedImageReason::ColourKeyMask)
    );
    assert_eq!(reason(&report, 7), Some(UntouchedImageReason::Indexed));
    assert_eq!(
        reason(&report, 8),
        Some(UntouchedImageReason::Components { count: 4 })
    );
    assert_eq!(
        reason(&report, 9),
        Some(UntouchedImageReason::Depth { bits: 16 })
    );
    assert_eq!(
        recoded(&report, 10).map(|r| r.coding),
        Some(ImageCoding::Jpeg)
    );
    assert_eq!(
        recoded(&report, 11).map(|r| r.coding),
        Some(ImageCoding::Flate),
        "a soft mask is coverage, and is coded losslessly"
    );
    // A ramp deflates to less than a JPEG's own Huffman tables.
    assert_eq!(reason(&report, 12), Some(UntouchedImageReason::NotSmaller));

    // Deflate and a resolution asked of everything.
    let options = SaveOptions {
        images: ImagePolicy::Recode(
            ImageRecoding::new(ContinuousCodec::Flate, BilevelCodec::Keep).with_max_ppi(1.0),
        ),
        ..SaveOptions::default()
    };
    let (_, report) = saved(bytes.clone(), &options);
    assert_eq!(
        reason(&report, 12),
        Some(UntouchedImageReason::NotSmaller),
        "deflate of what this build deflated is the same bytes, and nothing \
         draws it, so it is not resampled into something smaller"
    );
    let kept = |number: u32| recoded(&report, number).and_then(|r| r.resolution_kept);
    assert_eq!(kept(6), Some(UntouchedImageReason::ColourKeyMask));
    assert_eq!(kept(7), Some(UntouchedImageReason::Indexed));
    assert_eq!(kept(9), Some(UntouchedImageReason::Depth { bits: 16 }));
    assert_eq!(
        kept(14),
        Some(UntouchedImageReason::Unplaced),
        "nothing is painted with its pattern"
    );
    assert_eq!(kept(15), Some(UntouchedImageReason::Matte));
    assert_eq!(kept(16), Some(UntouchedImageReason::Matte));
    // A placed eight-bit image is resampled: 64 samples over 10 points is
    // 460.8 ppi, so 1 ppi takes every sample of a row into one.
    assert_eq!(recoded(&report, 10).map(|r| r.resized), Some((1, 1)));
    // And its soft mask follows it, placed where its image is.
    assert_eq!(recoded(&report, 11).map(|r| r.resized), Some((1, 1)));

    // A resolution and no coding: what keeps the resolution is the answer for
    // an image the pass then leaves alone, not "nothing was asked".
    let options = SaveOptions {
        images: ImagePolicy::Recode(
            ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep).with_max_ppi(1.0),
        ),
        ..SaveOptions::default()
    };
    let (_, report) = saved(bytes, &options);
    assert_eq!(
        reason(&report, 6),
        Some(UntouchedImageReason::ColourKeyMask)
    );
    assert_eq!(reason(&report, 14), Some(UntouchedImageReason::Unplaced));
    assert_eq!(
        recoded(&report, 10).map(|r| r.coding),
        Some(ImageCoding::Flate)
    );
}

/// **What a codec's image says that a stream of its samples would not is left
/// whole and named**: an image is never coded into one the page draws
/// otherwise, and samples that are partly this reader's way past damage are
/// not written down as the picture. Nor are they where a save undoes the
/// filters of its streams, which leaves such an image its codec.
#[test]
fn what_a_stream_cannot_say_of_a_codecs_image_is_left_whole() {
    let size = "/Width 24 /Height 16";
    let (tones, colours) = (grey(24, 16), rgb(24, 16));
    let alpha: Vec<u8> = (0..24 * 16).map(|i| (i * 37 % 256) as u8).collect();
    let (shades, photo) = (jpeg(&tones, 24, 16, 1), jpeg(&colours, 24, 16, 3));
    let deep: Vec<u8> = (0..24 * 16 * 3u32)
        .flat_map(|i| ((i * 40_503 % 65_536) as u16).to_be_bytes())
        .collect();
    let opaque = with_opacity(&colours, &alpha, (24, 16), Last::Opacity);
    let multiplied = with_opacity(&colours, &alpha, (24, 16), Last::Premultiplied);
    let plain = codestream(&colours, (24, 16), 3, 8);
    // Its headers, and half of what its one scan codes.
    let scan = photo.windows(2).position(|marker| marker == [0xFF, 0xDA]);
    let scan = scan.expect("a scan");
    let half_a_photo = &photo[..scan + (photo.len() - scan) / 2];
    let mask = hex_image(
        &format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 8"),
        &alpha,
    );
    let ink = bilevel(37, 20);
    let page = fax(&ink, 37, 20);
    let depth = |bits| UntouchedImageReason::Depth { bits };
    let filter = |name: &str| UntouchedImageReason::Filter { name: name.into() };
    let cut = || UntouchedImageReason::Damaged {
        warnings: vec!["truncated-input".into()],
    };
    let cases = [
        (
            "a codestream under a colour key, which is of the depth it is coded in",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB /Mask [0 90 0 90 0 90]"),
                "JPXDecode",
                &plain,
            ),
            UntouchedImageReason::ColourKeyMask,
        ),
        (
            "a JPEG of twelve bits",
            padded(
                "/Width 8 /Height 8 /ColorSpace /DeviceGray",
                "DCTDecode",
                &flat_jpeg(&[300], 12, None),
            ),
            depth(12),
        ),
        (
            "a codestream of sixteen bits in a device space",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB"),
                "JPXDecode",
                &codestream(&deep, (24, 16), 3, 16),
            ),
            depth(16),
        ),
        (
            "the same, that names none",
            padded(size, "JPXDecode", &codestream(&deep, (24, 16), 3, 16)),
            depth(16),
        ),
        (
            "colours multiplied by the opacity they are masked by",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB /SMaskInData 1"),
                "JPXDecode",
                &multiplied,
            ),
            UntouchedImageReason::Opacity,
        ),
        (
            "the same, as the dictionary says it",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB /SMaskInData 2"),
                "JPXDecode",
                &opaque,
            ),
            UntouchedImageReason::Opacity,
        ),
        (
            "an opacity beside a soft mask",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB /SMaskInData 1 /SMask 6 0 R"),
                "JPXDecode",
                &opaque,
            ),
            UntouchedImageReason::Opacity,
        ),
        (
            "a JPEG cut short",
            padded(
                &format!("{size} /ColorSpace /DeviceRGB"),
                "DCTDecode",
                half_a_photo,
            ),
            cut(),
        ),
        (
            "a fax cut short",
            padded(
                &format!(
                    "/Width 37 /Height 20 /ImageMask true {}",
                    padded_parms("/K -1 /Columns 37 /Rows 20")
                ),
                "CCITTFaxDecode",
                &page[..page.len() / 2],
            ),
            cut(),
        ),
        (
            "a stencil stored as a JPEG",
            padded(&format!("{size} /ImageMask true"), "DCTDecode", &shades),
            UntouchedImageReason::Stencil,
        ),
        (
            "three components in a space of one",
            padded(
                &format!("{size} /ColorSpace /DeviceGray"),
                "DCTDecode",
                &photo,
            ),
            UntouchedImageReason::SpaceMismatch {
                space: 1,
                samples: 3,
            },
        ),
        (
            "a JP2 file in a colour of its own",
            // T.800 Table I.10: 18 is sYCC.
            padded(
                size,
                "JPXDecode",
                &jp2(&plain, (24, 16), (3, 8), 18, Last::Colour),
            ),
            UntouchedImageReason::CodestreamColour,
        ),
        (
            "a JPEG another filter follows",
            image(
                &format!("{size} /ColorSpace /DeviceGray /Filter [/DCTDecode /FlateDecode]"),
                &shades,
            ),
            filter("DCTDecode"),
        ),
        (
            "a JPEG through a security handler's filter",
            image(
                &format!("{size} /ColorSpace /DeviceGray /Filter [/Crypt /DCTDecode]"),
                &shades,
            ),
            filter("Crypt"),
        ),
    ];
    let options = recode(ContinuousCodec::Flate, BilevelCodec::Flate);
    let five = ObjRef::new(5, 0);
    let untouched = |report: &ImageReport, number| {
        let row = report.untouched.iter().find(|row| row.image.num == number);
        row.map(|row| row.reason.clone())
    };
    for (what, object, reason) in cases {
        let source = drawn_one_to_one(object, (24, 16), std::slice::from_ref(&mask));
        let stored = Document::open(source.clone()).expect("it opens");
        let (document, report) = saved(source.clone(), &options);
        assert_eq!(untouched(&report, 5), Some(reason), "{what}: {report:?}");
        let raw = |doc: &Document| doc.cos().stream_raw(five).expect("bytes");
        assert_eq!(raw(&document), raw(&stored), "{what}: the file's own bytes");

        let document = undone(source);
        // No filter is undone of a stream that has a codec before another.
        let was = filters_of(stored.cos(), 5);
        let codec = was
            .iter()
            .position(|name| !["ASCIIHexDecode", "Crypt"].contains(&name.as_str()));
        let is_last = codec == Some(was.len() - 1);
        let left = if is_last { &was[was.len() - 1..] } else { &was };
        assert_eq!(filters_of(document.cos(), 5), left, "{what}, undone");
        assert!(render(&document) == render(&stored), "{what}, undone");
    }

    // A codec's own refusal is its reason.
    let refused = padded(
        &format!("{size} /ColorSpace /DeviceGray"),
        "JPXDecode",
        b"no codestream",
    );
    let (_, report) = saved(drawn_one_to_one(refused, (24, 16), &[]), &options);
    let reason = untouched(&report, 5).expect("it is left");
    assert!(
        matches!(&reason, UntouchedImageReason::Codec { codec: SampleCodec::Jpx, why } if !why.is_empty()),
        "{reason:?}"
    );

    // An opacity on an image that is itself a mask, which has no soft mask to
    // give it to.
    let parent = hex_image(
        &format!("{size} /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R"),
        &tones,
    );
    let mask = padded(
        &format!("{size} /ColorSpace /DeviceGray /SMaskInData 1"),
        "JPXDecode",
        &with_opacity(&tones, &alpha, (24, 16), Last::Opacity),
    );
    let (_, report) = saved(drawn_one_to_one(parent, (24, 16), &[mask]), &options);
    assert_eq!(untouched(&report, 5), None, "{report:?}");
    assert_eq!(
        untouched(&report, 6),
        Some(UntouchedImageReason::Opacity),
        "{report:?}"
    );

    // 8.6.5.6: a default takes the place of a space an image names. The first
    // image names none and is drawn in its own; the second names it.
    let bytes = pdf(
        "q 24 0 0 16 0 0 cm /A Do /B Do Q",
        72,
        72,
        "<< /XObject << /A 5 0 R /B 6 0 R >> /ColorSpace << /DefaultRGB \
         [/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [3 3 3] >>] >> >>",
        &[
            padded(size, "DCTDecode", &photo),
            padded(
                &format!("{size} /ColorSpace /DeviceRGB"),
                "DCTDecode",
                &photo,
            ),
        ],
    );
    let page = render(&Document::open(bytes.clone()).expect("it opens"));
    let (document, report) = saved(bytes.clone(), &options);
    assert_eq!(
        untouched(&report, 5),
        Some(UntouchedImageReason::UnstatedSpace)
    );
    assert_eq!(untouched(&report, 6), None, "{report:?}");
    assert!(render(&document) == page, "the page draws the same pixels");
    let document = undone(bytes);
    assert_eq!(filters_of(document.cos(), 5), ["DCTDecode"]);
    assert!(filters_of(document.cos(), 6).is_empty());
    assert!(render(&document) == page, "undone, the page draws the same");
}

/// **A coding's parameters go with it, under whichever name they are written**:
/// a predictor under `/DP`, which a reader takes for `/DecodeParms` where that
/// is missing, says nothing of the samples the pass deflates.
#[test]
fn the_parameters_of_the_old_coding_go_with_it() {
    let tones = grey(24, 16);
    // 7.4.4.4: each row behind the tag of the PNG filter it takes, here none.
    let rows: Vec<u8> = tones
        .chunks(24)
        .flat_map(|row| [&[0u8][..], row].concat())
        .collect();
    // RFC 1950 and 1951: one block stored as it is, so that deflating it is
    // worth doing.
    let length = rows.len() as u16;
    let (low, high) = rows.iter().fold((1u32, 0u32), |(low, high), byte| {
        let low = (low + u32::from(*byte)) % 65_521;
        (low, (high + low) % 65_521)
    });
    let deflated = [
        &[0x78, 0x01, 0x01][..],
        &length.to_le_bytes(),
        &(!length).to_le_bytes(),
        &rows,
        &(high << 16 | low).to_be_bytes(),
    ]
    .concat();
    let source = drawn_one_to_one(
        image(
            "/Width 24 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8 \
             /Filter /FlateDecode /DP << /Predictor 12 /Colors 1 /Columns 24 >>",
            &deflated,
        ),
        (24, 16),
        &[],
    );
    let page = render(&Document::open(source.clone()).expect("it opens"));
    let (document, report) = saved(source, &recode(ContinuousCodec::Flate, BilevelCodec::Keep));
    assert_eq!(report.recoded.len(), 1, "{report:?}");
    let decoded = document.cos().stream_decoded(ObjRef::new(5, 0));
    assert_eq!(decoded.expect("it decodes"), tones);
    assert!(render(&document) == page, "the page draws the same pixels");
}

/// **An appended save says the originals are still in the file**, as the
/// font pass does: the recoded streams are what a reader draws, and the
/// prefix still holds every stored one.
#[test]
fn an_incremental_save_says_the_originals_remain() {
    let bytes = pdf(
        "q 72 0 0 36 0 0 cm /A Do Q",
        200,
        100,
        "<< /XObject << /A 5 0 R >> >>",
        &[hex_image(
            "/Width 24 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &grey(24, 16),
        )],
    );
    let document = Document::open(bytes.clone()).expect("opens");
    let mut editor = document.editor();
    let out = save(
        &mut editor,
        &SaveOptions {
            write: WriteOptions {
                mode: WriteMode::Incremental,
                ..WriteOptions::default()
            },
            ..recode(ContinuousCodec::Flate, BilevelCodec::Keep)
        },
    );
    let ImageOutcome::RecodedButTheOriginalsRemain(report) = &out.images else {
        panic!("{:?}", out.images)
    };
    assert_eq!(report.recoded.len(), 1);
    assert!(
        out.bytes.starts_with(&bytes),
        "7.5.6: the original is the prefix"
    );
    let reopened = rewritten("a page of images, recoded in an update", &bytes, &out.bytes);
    assert_eq!(
        reopened
            .cos()
            .stream_decoded(ObjRef::new(5, 0))
            .expect("decodes"),
        grey(24, 16)
    );
}

/// **An image wider than sixty-five thousand samples is an image.** Its
/// samples decode under the ceiling every stream decodes under, so a lossless
/// coding of 70 000 x 1 is written and gives them back exactly; and a coding
/// that cannot carry the width — a JPEG frame states it in sixteen bits
/// (T.81 B.2.2) — leaves the image whole in the encoder's own words, never as
/// samples that "would not decode", which is what a width cap in front of the
/// decode said of a valid image.
#[test]
fn an_image_wider_than_a_jpeg_frame_is_recoded_or_refused_by_its_encoder() {
    let width = 70_000usize;
    let samples = grey(width, 1);
    let objects = vec![hex_image(
        "/Width 70000 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
        &samples,
    )];
    let bytes = pdf(
        "q 200 0 0 2 0 4 cm /A Do Q",
        200,
        10,
        "<< /XObject << /A 5 0 R >> >>",
        &objects,
    );

    let (document, report) = saved(
        bytes.clone(),
        &recode(ContinuousCodec::Flate, BilevelCodec::Keep),
    );
    assert!(report.untouched.is_empty(), "{:?}", report.untouched);
    assert_eq!(report.recoded.len(), 1);
    let got = document
        .cos()
        .stream_decoded(ObjRef::new(5, 0))
        .expect("decodes");
    assert_eq!(got, samples, "the samples, exactly");

    let (_, report) = saved(
        bytes,
        &recode(
            ContinuousCodec::Jpeg(JpegTables {
                luminance: [4; 64],
                chrominance: [6; 64],
                subsampled: false,
            }),
            BilevelCodec::Keep,
        ),
    );
    assert!(report.recoded.is_empty());
    assert!(
        matches!(
            report.untouched.first().map(|u| &u.reason),
            Some(UntouchedImageReason::Encoder(_))
        ),
        "the JPEG encoder's own refusal: {:?}",
        report.untouched
    );
}

/// **The pass never panics on a hostile document** (ruling 1): mutated
/// versions of the fixtures above — bytes flipped, runs deleted, numbers
/// replaced — saved with every coding and a resolution, and each save must
/// reopen or be a file this reader refuses by name.
#[test]
fn a_hostile_document_never_panics_the_pass() {
    let pages = vec![
        pdf(
            "q 72 0 0 36 0 0 cm /A Do Q q 74 0 0 40 4 50 cm /E Do Q /F Do",
            200,
            100,
            "<< /XObject << /A 5 0 R /E 6 0 R /F 7 0 R >> >>",
            &[
                hex_image(
                    "/Width 24 /Height 16 /ColorSpace [/ICCBased 8 0 R] /BitsPerComponent 8 \
                     /Decode [1 0]",
                    &grey(24, 16),
                ),
                hex_image("/Width 37 /Height 20 /ImageMask true", &bilevel(37, 20)),
                stream(
                    "/Type /XObject /Subtype /Form /BBox [0 0 9 9] /Matrix [2 0 0 2 0 0] \
                     /Resources << /XObject << /F 7 0 R /A 5 0 R >> >>",
                    b"/F Do q 9 0 0 9 0 0 cm /A Do Q",
                ),
                stream("/N 1", b""),
            ],
        ),
        pdf(
            "q 1e300 0 0 0 0 0 cm /A Do Q q 0 0 0 0 0 0 cm /A Do Q",
            50,
            50,
            "<< /XObject << /A 5 0 R >> >>",
            &[hex_image(
                "/Width 3 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 5 0 R",
                &rgb(3, 2),
            )],
        ),
        pdf(
            "q 72 0 0 36 0 0 cm /A Do /B Do /C Do /D Do Q",
            100,
            50,
            "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R /D 8 0 R >> >>",
            &[
                image(
                    "/Width 24 /Height 16 /ColorSpace /DeviceRGB /Filter /DCTDecode",
                    &jpeg(&rgb(24, 16), 24, 16, 3),
                ),
                image(
                    "/Width 24 /Height 16 /SMaskInData 1 /Filter /JPXDecode",
                    &with_opacity(&rgb(24, 16), &grey(24, 16), (24, 16), Last::Opacity),
                ),
                image(
                    "/Width 37 /Height 20 /ImageMask true /Filter /CCITTFaxDecode \
                     /DecodeParms << /K -1 /Columns 37 /Rows 20 >>",
                    &fax(&bilevel(37, 20), 37, 20),
                ),
                image(
                    "/Width 37 /Height 20 /ColorSpace /DeviceGray /Filter /JBIG2Decode",
                    &jbig2(&bilevel(37, 20), 37, 20),
                ),
            ],
        ),
        page_of(
            hex_image(
                "/Width 300 /Height 200 /ColorSpace /DeviceGray /BitsPerComponent 1",
                &scan(300, 200),
            ),
            300,
            200,
        ),
    ];
    let mut chrominance = [1u8; 64];
    chrominance[63] = 0;
    let policies = [
        ImageRecoding::new(ContinuousCodec::Flate, BilevelCodec::CcittG4).with_max_ppi(3.0),
        ImageRecoding::new(
            ContinuousCodec::Jpeg(JpegTables {
                luminance: [3; 64],
                chrominance,
                subsampled: true,
            }),
            BilevelCodec::Jbig2Generic,
        )
        .with_max_ppi(f64::NAN),
        ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Flate)
            .with_max_ppi(1e-300)
            .with_resampling(Resampling::Average),
        ImageRecoding::new(ContinuousCodec::Flate, BilevelCodec::Keep)
            .with_max_ppi(5.0)
            .with_resampling(Resampling::Bicubic)
            .with_threshold_ppi(8.0),
        ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Jbig2Symbols),
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut ran = 0usize;
    for page in &pages {
        for round in 0..55 {
            let mut bytes = page.clone();
            for _ in 0..1 + next() % 5 {
                let at = (next() as usize) % bytes.len().max(1);
                match next() % 4 {
                    0 => bytes[at] ^= 1 << (next() % 8),
                    1 => {
                        let end = (at + 1 + next() as usize % 12).min(bytes.len());
                        bytes.drain(at..end);
                    }
                    2 => bytes
                        .splice(at..at, b" 99999 ".iter().copied())
                        .for_each(drop),
                    _ => bytes
                        .splice(at..at, b" -1 0.5 ".iter().copied())
                        .for_each(drop),
                }
                if bytes.is_empty() {
                    bytes.push(b' ');
                }
            }
            let Ok(document) = Document::open(bytes.clone()) else {
                continue;
            };
            let mut editor = document.editor();
            let options = SaveOptions {
                images: ImagePolicy::Recode(policies[round % policies.len()].clone()),
                ..SaveOptions::default()
            };
            let out = save(&mut editor, &options);
            ran += 1;
            // A rewrite of somebody else's damaged file owns its structure and
            // leaves the rest no worse than it was.
            rewritten(
                &format!("a damaged page of images, round {round}"),
                &bytes,
                out.bytes,
            );
        }
    }
    assert!(ran > 30, "the campaign reached the pass {ran} times");
}

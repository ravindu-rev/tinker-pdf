//! The optimisation presets (`docs/design/optimisation.md`): what a save under
//! each of them writes, and how far what that draws may be from what the
//! document drew.
//!
//! The document says how far in three rules. Outside the images a save codes
//! again a page draws the same bytes; an image that keeps its samples has the
//! same ones; and in one that was brought down every place has something
//! between the least and the greatest that the document had within the
//! preset's distance of it. Here the first two are asked of every document the
//! tree commits and of pages built for it, and the third of the samples of
//! every image and, on the pages built, of the pixels they come to.
//!
//! The passes a preset is a bundle of are asked by themselves too: programs cut
//! from one face are made one, whatever form they are embedded in, and content is
//! written in fewer bytes. So are the two no preset asks for: one takes out the
//! programs of the standard fonts, the other rounds what content draws by a
//! distance on the page.
//!
//! What each preset saves is a table beside this file, `optimise_savings.tsv`,
//! which `optimise_savings` writes.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::collections::BTreeMap;
use std::path::Path;

use tinker_pdf::subset::{ApartReason, KeptProgram, KeptReason, UntouchedReason};
use tinker_pdf::write::{
    save, ContentOutcome, ContentPolicy, MinifiedStream, Preset, SaveOptions, Saved,
    Standard14Outcome, Standard14Programs, Type1Programs,
};
use tinker_pdf::{
    BilevelCodec, Bitmap, ContinuousCodec, Document, FontEmbedding, FontPolicy, ImageCoding,
    ImageMask, ImageOutcome, ImagePolicy, MeasuredAt, Page, PageImage, PathItem, PathSegment,
    RenderOptions, Resampling, SubsetOutcome, VectorOptions, WriteMode, WriteOptions,
};
use tinker_pdf_cos::{CosDocument, Name, ObjRef};
use tinker_pdf_font::{Type1CffRefusal, UnionRefusal};

mod written_support;
use written_support::rewritten;

mod committed_support;
use committed_support::{committed, shown, Source};

mod embed_support;
use embed_support::{object, pdf, stream, widths_of, Face};

mod render_support;
use render_support::{curvy_font_objects, raw_pdf, raw_stream};

mod type1_support;

/// The resolution a preset leaves an image at, where it names one.
fn cap(preset: Preset) -> Option<f64> {
    match preset.options().images {
        ImagePolicy::Recode(recoding) => recoding.max_ppi,
        ImagePolicy::Keep => None,
    }
}

/// A preset is save options with a name. What they set is what the design
/// says, and none of them codes an image with a loss (ruling 23).
#[test]
fn a_preset_is_options_that_lose_nothing_but_resolution() {
    for preset in Preset::ALL {
        assert_eq!(Preset::named(preset.name()), Some(preset));
        let options = preset.options();
        let write = &options.write;
        assert_eq!(write.mode, WriteMode::Rewrite, "{preset:?}");
        assert!(write.compress && write.garbage_collect && write.deduplicate_streams);
        assert!(!write.linearize && write.encryption.is_none(), "{preset:?}");
        assert!(matches!(options.embed, FontEmbedding::Leave), "{preset:?}");
        assert_eq!(options.standard_14, Standard14Programs::Keep, "{preset:?}");
        assert_eq!(options.content, ContentPolicy::Minify, "{preset:?}");
        if preset == Preset::Prepress {
            assert_eq!(options.images, ImagePolicy::Keep);
            assert_eq!(options.fonts, FontPolicy::Keep);
            assert_eq!(options.type1, Type1Programs::Keep);
            assert!(!options.unify_fonts && !write.object_streams);
            continue;
        }
        let ImagePolicy::Recode(recoding) = &options.images else {
            panic!("{preset:?} brings images down");
        };
        let (ppi, threshold, bilevel, packed) = match preset {
            Preset::Screen => (96.0, 144.0, BilevelCodec::Jbig2Symbols, true),
            Preset::Ebook => (150.0, 225.0, BilevelCodec::Jbig2Symbols, true),
            _ => (300.0, 450.0, BilevelCodec::CcittG4, false),
        };
        assert_eq!(recoding.max_ppi, Some(ppi), "{preset:?}");
        assert_eq!(recoding.threshold_ppi, Some(threshold), "{preset:?}");
        assert_eq!(recoding.measured_at, MeasuredAt::Largest, "{preset:?}");
        assert_eq!(recoding.resampling, Resampling::Average, "{preset:?}");
        assert_eq!(recoding.continuous, ContinuousCodec::Flate, "{preset:?}");
        assert_eq!(recoding.bilevel, bilevel, "{preset:?}");
        assert_eq!(options.fonts, FontPolicy::Subset, "{preset:?}");
        assert_eq!(options.type1, Type1Programs::Convert, "{preset:?}");
        assert!(options.unify_fonts, "{preset:?}");
        assert_eq!(write.object_streams, packed, "{preset:?}");
    }
    assert_eq!(Preset::named("Screen"), None);
    assert_eq!(Preset::named(""), None);
}

/// Saves a document under a preset and opens what was written, held strictly
/// valid.
#[track_caller]
fn under(preset: Preset, source: &Source) -> (Saved, Document) {
    let saved = save(&mut source.doc.editor(), &preset.options());
    let label = format!("{}, {}", source.name, preset.name());
    let document = source.written(&label, saved.bytes.clone());
    (saved, document)
}

/// An image's samples as numbers, row after row, without the bits that fill a
/// row up to whole bytes.
struct Samples {
    width: usize,
    height: usize,
    components: usize,
    values: Vec<u16>,
}

impl Samples {
    #[track_caller]
    fn of(label: &str, image: &PageImage) -> Samples {
        assert_eq!(image.refused, None, "{label}");
        let (width, height) = (image.width as usize, image.height as usize);
        let (components, bits) = (
            usize::from(image.components),
            usize::from(image.bits_per_component),
        );
        let stride = (width * components * bits).div_ceil(8);
        assert_eq!(image.samples.len(), stride * height, "{label}: whole");
        let values = image.samples.chunks_exact(stride).flat_map(|row| {
            (0..width * components).map(move |at| match bits {
                16 => u16::from_be_bytes([row[at * 2], row[at * 2 + 1]]),
                8 => u16::from(row[at]),
                _ => {
                    let shift = 8 - bits - at * bits % 8;
                    u16::from(row[at * bits / 8] >> shift) & ((1 << bits) - 1)
                }
            })
        });
        Samples {
            width,
            height,
            components,
            values: values.collect(),
        }
    }

    /// Holds that each of `new`'s samples is, a component at a time, between
    /// the least and the greatest of those of `self` that it has a part of.
    #[track_caller]
    fn has_between(&self, label: &str, new: &Samples) {
        let cell = |at: usize, of: usize, new: usize| at * of / new..((at + 1) * of).div_ceil(new);
        for (at, value) in new.values.iter().enumerate() {
            let (pixel, component) = (at / new.components, at % new.components);
            let columns = cell(pixel % new.width, self.width, new.width);
            let (mut least, mut most) = (u16::MAX, 0);
            for y in cell(pixel / new.width, self.height, new.height) {
                for x in columns.clone() {
                    let was = self.values[(y * self.width + x) * self.components + component];
                    (least, most) = (least.min(was), most.max(was));
                }
            }
            assert!(
                (least..=most).contains(value),
                "{label}, sample {at}: {value} of {least} to {most}"
            );
        }
    }
}

/// Holds an image, drawn over `inches` in each of its places, to what it was:
/// the same samples in the same space, or fewer, each of them between those it
/// is made of and no wider than two samples of `cap` to the inch, which is all
/// the tolerance leans on. Answers whether it was brought down.
#[track_caller]
fn image_held(
    label: &str,
    was: &PageImage,
    is: &PageImage,
    inches: &[(f64, f64)],
    cap: Option<f64>,
) -> bool {
    assert_eq!(is.color_space, was.color_space, "{label}: its space");
    assert_eq!(is.decode, was.decode, "{label}: its /Decode");
    assert_eq!(is.stencil, was.stencil, "{label}: what it is");
    assert_eq!(is.components, was.components, "{label}: its components");
    assert_eq!(is.bits_per_component, was.bits_per_component, "{label}");
    let (had, has) = (Samples::of(label, was), Samples::of(label, is));
    if (had.width, had.height) == (has.width, has.height) {
        assert!(had.values == has.values, "{label}: its samples");
        return false;
    }
    let cap = cap.expect("nothing but a resolution brings an image down");
    had.has_between(label, &has);
    for (x, y) in inches {
        for (inches, had, has) in [(x, had.width, has.width), (y, had.height, has.height)] {
            assert!(
                had == has || inches / has as f64 <= 2.0 / cap,
                "{label}: {had} samples over {inches} inches are {has}"
            );
        }
    }
    true
}

/// Holds a page to what it was, by the rules of the design: the same text, the
/// same images as [`image_held`] has it, and the same pixels at `dpi` wherever
/// no image was brought down or is read by another decoder. Answers how many
/// were brought down.
#[track_caller]
fn page_held(label: &str, was: &Page, is: &Page, dpi: f64, cap: Option<f64>) -> usize {
    assert_eq!(
        is.text().plain_text(),
        was.text().plain_text(),
        "{label}: its text"
    );
    let (had, has) = (was.images(), is.images());
    assert_eq!(had.len(), has.len(), "{label}: its images");
    let (mut fewer, mut elsewhere) = (0, Vec::new());
    for (at, (had, has)) in had.iter().zip(&has).enumerate() {
        let label = format!("{label}, image {at}");
        assert_eq!(has.placements, had.placements, "{label}: where it is");
        // How many inches it is drawn over (8.9.5.2), which is where its masks
        // are as well.
        let resolutions = had.resolutions.iter().flatten();
        let inches: Vec<(f64, f64)> = resolutions
            .map(|(x, y)| (f64::from(had.width) / x, f64::from(had.height) / y))
            .collect();
        let mut apart = image_held(&label, had, has, &inches, cap);
        fewer += usize::from(apart);
        apart |= had.codec != has.codec;
        assert!(had.opacity.is_none(), "{label}: no such document is here");
        let masks = |image: &PageImage| -> Vec<PageImage> {
            let stencil = match &image.mask {
                Some(ImageMask::Stencil(mask)) => Some((**mask).clone()),
                _ => None,
            };
            let soft = image.soft_mask.as_deref().cloned();
            soft.into_iter().chain(stencil).collect()
        };
        let (had, has) = (masks(had), masks(has));
        assert_eq!(had.len(), has.len(), "{label}: what masks it");
        for (had, has) in had.iter().zip(&has) {
            apart |= image_held(&format!("{label}, its mask"), had, has, &inches, cap);
        }
        if apart {
            elsewhere.push(at);
        }
    }

    let render = RenderOptions::at_dpi(dpi);
    let (mut had, mut has) = (was.render(&render), is.render(&render));
    let blocks = was.image_blocks();
    let owners = was
        .images()
        .into_iter()
        .enumerate()
        .flat_map(|(at, image)| image.placements.into_iter().map(move |_| at));
    for (at, block) in owners.zip(&blocks) {
        if elsewhere.contains(&at) {
            blank(&mut had, was, block.bbox, dpi);
            blank(&mut has, was, block.bbox, dpi);
        }
    }
    assert!(had.data == has.data, "{label}: its pixels");
    fewer
}

/// Paints every pixel a rectangle of the page reaches into, and one more
/// about them.
fn blank(bitmap: &mut Bitmap, page: &Page, (x0, y0, x1, y1): (f64, f64, f64, f64), dpi: f64) {
    let corners = [
        page.user_to_view(x0, y0, dpi),
        page.user_to_view(x1, y1, dpi),
    ];
    let [(ax, ay), (bx, by)] = corners;
    let within = |a: f64, b: f64, size: u32| {
        let first = (a.min(b).floor() - 1.0).max(0.0) as usize;
        first..((a.max(b).ceil() + 1.0).max(0.0) as usize).min(size as usize)
    };
    let (columns, rows) = (within(ax, bx, bitmap.width), within(ay, by, bitmap.height));
    let (stride, components) = (bitmap.stride, bitmap.components());
    for y in rows {
        let row = &mut bitmap.data[y * stride..];
        for x in columns.clone() {
            row[x * components..][..components].fill(0);
        }
    }
}

/// Holds the third rule over a page: every pixel `is` draws at `dpi` is, a
/// component at a time, between the least and the greatest that `was` draws
/// `times` as fine, at any point within `inches` of the pixel. `slack` is what
/// rounding may add.
#[track_caller]
fn pixels_between(
    label: &str,
    (was, is): (&Page, &Page),
    (dpi, times): (u32, usize),
    inches: f64,
    slack: u8,
) {
    let fine = f64::from(dpi) * times as f64;
    let had = was.render(&RenderOptions::at_dpi(fine));
    let has = is.render(&RenderOptions::at_dpi(f64::from(dpi)));
    assert_eq!(had.components(), has.components(), "{label}");
    let components = has.components();
    let reach = (inches * fine).ceil() as usize;
    // The fine pixels within reach of each pixel of an axis.
    let near = |at: usize, size: u32| {
        (at * times).saturating_sub(reach)..((at + 1) * times + reach).min(size as usize)
    };
    // The least and the greatest, along each row and then down each column.
    let mut across = Vec::new();
    for row in had.data.chunks_exact(had.stride) {
        for at in 0..has.width as usize * components {
            let near = near(at / components, had.width);
            let values = near.map(|x| row[x * components + at % components]);
            across.push(values.fold((u8::MAX, 0), |(least, most), value| {
                (least.min(value), most.max(value))
            }));
        }
    }
    let wide = has.width as usize * components;
    for (y, row) in has.data.chunks_exact(has.stride).enumerate() {
        let near = near(y, had.height);
        for (at, value) in row[..wide].iter().enumerate() {
            let (least, most) = near.clone().fold((u8::MAX, 0), |(least, most), fine| {
                let (low, high) = across[fine * wide + at];
                (least.min(low), most.max(high))
            });
            assert!(
                (least.saturating_sub(slack)..=most.saturating_add(slack)).contains(value),
                "{label}, at {}, {y} of {dpi} an inch: {value} of {least} to {most}",
                at / components
            );
        }
    }
}

// ---- what they save -------------------------------------------------------

/// The table [`optimise_savings`] writes, committed beside this file: ruling 16
/// puts a measured figure in data, and `docs/features/writing.md` points here.
const SAVINGS: &str = include_str!("optimise_savings.tsv");

/// The table's header: a document, its bytes, and those of a save under each preset.
const SAVINGS_HEADER: &str = "document\tas it is\tscreen\tebook\tprint\tprepress";

/// One document's row: its bytes, or those of the PDF it is converted to, and
/// how many each preset writes it in.
fn savings_of(name: &str) -> Vec<usize> {
    let source = Source::open(name);
    let mut row = vec![source.bytes.len()];
    row.extend(Preset::ALL.map(|preset| {
        let saved = save(&mut source.doc.editor(), &preset.options());
        saved.bytes.len()
    }));
    row
}

/// The table's rows, each a document and its figures.
fn savings_table() -> Vec<(&'static str, Vec<usize>)> {
    let mut lines = SAVINGS.lines();
    assert_eq!(lines.next(), Some(SAVINGS_HEADER));
    lines
        .map(|line| {
            let (name, figures) = line.split_once('\t').expect("a document and its figures");
            let figures = figures.split('\t').map(|n| n.parse().expect("a number"));
            (name, figures.collect())
        })
        .collect()
}

/// **The census of what the presets save**: every committed document weighed
/// under each ([`savings_of`]) and their total, written to
/// `optimise_savings.tsv`, where they are committed. Run it again when a
/// converted document or what a pass writes changes:
///
/// ```text
/// cargo test -p tinker-pdf --test optimise -- --ignored optimise_savings --exact
/// ```
#[cfg(feature = "full")]
#[test]
#[ignore = "the census: writes optimise_savings.tsv, which is committed"]
fn optimise_savings() {
    let mut table = format!("{SAVINGS_HEADER}\n");
    let mut total = vec![0; 1 + Preset::ALL.len()];
    let mut add = |name: &str, row: &[usize]| {
        let figures: Vec<String> = row.iter().map(usize::to_string).collect();
        println!("optimise-savings {name}: {}", figures.join(", "));
        table.push_str(&format!("{name}\t{}\n", figures.join("\t")));
    };
    for name in committed() {
        let row = savings_of(&name);
        for (total, figure) in total.iter_mut().zip(&row) {
            *total += figure;
        }
        add(&name, &row);
    }
    add("total", &total);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/optimise_savings.tsv");
    std::fs::write(&path, table).expect("the table is written beside this file");
}

/// The committed table is the census's: a row for each committed document in
/// its order and their total, `testdata/`'s weighed again here. A preset that
/// packs a document's objects writes each in fewer bytes than it has, and every
/// preset does so of them all, one that keeps less of the images in no more.
#[cfg(feature = "full")]
#[test]
fn the_savings_table_is_the_censuss() {
    let mut rows = savings_table();
    let (name, total) = rows.pop().expect("a total");
    assert_eq!(name, "total");
    let names: Vec<&str> = rows.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, committed());

    let mut sum = vec![0; 1 + Preset::ALL.len()];
    for (name, row) in &rows {
        assert_eq!(row.len(), sum.len(), "{name}");
        for (preset, bytes) in Preset::ALL.iter().zip(&row[1..]) {
            let packed = preset.options().write.object_streams;
            assert!(!packed || *bytes < row[0], "{name}, {preset:?}");
        }
        for (sum, figure) in sum.iter_mut().zip(row) {
            *sum += figure;
        }
        if name.starts_with("testdata/") {
            assert_eq!(*row, savings_of(name), "{name}");
        }
    }
    assert_eq!(sum, total);
    assert!(total[1..].iter().all(|bytes| *bytes < total[0]));
    assert!(total[1..].is_sorted(), "{total:?}");
}

// ---- pages of pictures ----------------------------------------------------

/// How many samples a picture has a side, and how many points that is drawn
/// over: 600 to the inch, finer than any preset leaves alone, on a sixth of
/// an inch, which is a whole number of samples at what each brings it to.
const SIDE: usize = 100;
const POINTS: f64 = 12.0;

/// How many samples a side the stencil over a picture has: a whole number of
/// them lie in each sample of the picture, whichever preset brought it down.
const FINE: usize = 400;

/// A picture's samples, a value for each component of each place.
fn samples<const N: usize>(at: impl Fn(usize, usize) -> [u8; N]) -> Vec<u8> {
    let places = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
    places.flat_map(|(x, y)| at(x, y)).collect()
}

/// Whether a place lies on one of the hard-edged bars across a picture.
fn bar(x: usize, y: usize) -> bool {
    (x / 7 + y / 5) % 3 == 0
}

/// Whether a place lies in the disc in the middle of a picture of `side`.
fn disc(side: usize, x: usize, y: usize) -> bool {
    let from = |at: usize| (2 * at + 1).abs_diff(side);
    from(x).pow(2) + from(y).pow(2) <= side.pow(2) * 3 / 4
}

/// An image XObject, `SIDE` samples a side unless `keys` says otherwise.
fn image(keys: &str, data: &[u8]) -> Vec<u8> {
    let size = if keys.contains("/Width") {
        String::new()
    } else {
        format!("/Width {SIDE} /Height {SIDE} ")
    };
    raw_stream(
        &format!("/Type /XObject /Subtype /Image {size}{keys}"),
        data,
    )
}

/// The same with its data in hex, which any coding of it is smaller than.
fn hex_image(keys: &str, data: &[u8]) -> Vec<u8> {
    let mut hex: Vec<u8> = data
        .iter()
        .flat_map(|byte| format!("{byte:02x}").into_bytes())
        .collect();
    hex.push(b'>');
    image(&format!("{keys} /Filter /ASCIIHexDecode"), &hex)
}

/// Where the pictures are numbered from.
const PICTURES: usize = 20;

/// Pages of pictures finer than what any preset leaves alone, each kind on a
/// page of its own:
///
/// - one in RGB and one in grey, and one of a palette and one of one bit,
///   which no preset brings down, beside text and a path;
/// - three that something masks: a disc and a soft edge of their own size,
///   and a stencil finer than they are, over samples that are bright where they
///   are seen and black where they are not;
/// - a grey one drawn at its size and four times as large, where it is 150 to
///   the inch;
/// - and one in CMYK.
fn pictures() -> Source {
    let bits = |side: usize, ink: &dyn Fn(usize, usize) -> bool| -> Vec<u8> {
        let mut out = vec![0; side.div_ceil(8) * side];
        for (y, row) in out.chunks_exact_mut(side.div_ceil(8)).enumerate() {
            for x in (0..side).filter(|x| ink(*x, y)) {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out
    };
    let seen = |shown: bool, y: usize| {
        if shown {
            [255, (y * 2) as u8, 240]
        } else {
            [0, 0, 0]
        }
    };
    let soft = |x: usize| (x.saturating_sub(25) * 4).min(255) as u8;
    let hidden = |x: usize, y: usize| !disc(FINE, x, y);
    let seen_through = |x: usize, y: usize| {
        let of = FINE / SIDE;
        (0..of * of).any(|at| !hidden(x * of + at % of, y * of + at / of))
    };
    let rgb = "/ColorSpace /DeviceRGB /BitsPerComponent 8";
    let grey = "/ColorSpace /DeviceGray /BitsPerComponent 8";
    let masked = |by: &str, number: usize| format!("{rgb} {by} {} 0 R", PICTURES + number);
    let pictures = [
        image(
            rgb,
            &samples(|x, y| {
                [
                    (x * 2) as u8,
                    (y * 2) as u8,
                    if bar(x, y) { 20 } else { 220 },
                ]
            }),
        ),
        image(
            grey,
            &samples(|x, y| [if bar(x, y) { 255 - x * 2 } else { x + y } as u8]),
        ),
        hex_image(
            "/ColorSpace [/Indexed /DeviceRGB 3 <FF8000 0080FF 102030 F0E0D0>] /BitsPerComponent 8",
            &samples(|x, y| [(x / 9 + y / 4) as u8 % 4]),
        ),
        hex_image(
            "/ColorSpace /DeviceGray /BitsPerComponent 1",
            &bits(SIDE, &bar),
        ),
        image(
            &masked("/SMask", 5),
            &samples(|x, y| seen(disc(SIDE, x, y), y)),
        ),
        image(
            grey,
            &samples(|x, y| [if disc(SIDE, x, y) { 255 } else { 0 }]),
        ),
        image(&masked("/SMask", 7), &samples(|x, y| seen(soft(x) > 0, y))),
        image(grey, &samples(|x, _| [soft(x)])),
        image(
            &masked("/Mask", 9),
            &samples(|x, y| seen(seen_through(x, y), y)),
        ),
        hex_image(
            &format!("/Width {FINE} /Height {FINE} /ImageMask true /BitsPerComponent 1"),
            &bits(FINE, &hidden),
        ),
        image(
            grey,
            &samples(|x, y| [if bar(y, x) { 250 - y } else { 2 * y } as u8]),
        ),
        image(
            "/ColorSpace /DeviceCMYK /BitsPerComponent 8",
            &samples(|x, y| {
                let black = if bar(x, y) { 90 } else { 0 };
                [(x * 2) as u8, (y * 2) as u8, 128, black]
            }),
        ),
    ];

    // Each page: its size, what it draws besides pictures, and the pictures,
    // each with its corner, twelfths of an inch along and up, and how large it
    // is.
    type Drawn = (usize, u32, u32, f64);
    let pages: [((u32, u32), &str, &[Drawn]); 4] = [
        (
            (60, 60),
            "0.2 0.4 0.6 rg 22 5 12 12 re f BT /F0 9 Tf 4 48 Td (Agate) Tj ET",
            &[
                (0, 6, 24, POINTS),
                (1, 24, 24, POINTS),
                (2, 42, 24, POINTS),
                (3, 42, 6, POINTS),
            ],
        ),
        (
            (60, 24),
            "",
            &[(4, 6, 6, POINTS), (6, 24, 6, POINTS), (8, 42, 6, POINTS)],
        ),
        (
            (78, 60),
            "",
            &[(10, 6, 6, POINTS * 4.0), (10, 60, 6, POINTS)],
        ),
        ((24, 24), "", &[(11, 6, 6, POINTS)]),
    ];
    let first = 8;
    let kids: String = (0..pages.len())
        .map(|page| format!("{} 0 R ", first + 2 * page))
        .collect();
    let names: String = (0..pictures.len())
        .map(|at| format!("/P{at} {} 0 R ", PICTURES + at))
        .collect();
    let resources = format!("<< /Font << /F0 5 0 R >> /XObject << {names}>> >>");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).into_bytes(),
        resources.into_bytes(),
        b"null".to_vec(),
    ];
    objects.extend(curvy_font_objects());
    for (at, ((width, height), besides, drawn)) in pages.iter().enumerate() {
        let pictures: String = drawn
            .iter()
            .map(|(at, x, y, size)| format!("q {size} 0 0 {size} {x} {y} cm /P{at} Do Q\n"))
            .collect();
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
                 /Resources 3 0 R /Contents {} 0 R >>",
                first + 2 * at + 1
            )
            .into_bytes(),
        );
        objects.push(raw_stream("", format!("{pictures}{besides}").as_bytes()));
    }
    objects.resize(PICTURES - 1, b"null".to_vec());
    objects.extend(pictures);
    Source::of("the pages of pictures", raw_pdf(&objects))
}

/// **Every document the tree commits, and pages of pictures finer than every
/// preset leaves alone, under each preset: strictly valid, and drawn within
/// the preset's distance of what they were** (`docs/design/optimisation.md`,
/// *How far a page may be from what it was*).
#[test]
fn each_preset_validates_and_renders_within_its_tolerance() {
    for name in committed() {
        let source = Source::open(&name);
        for preset in Preset::ALL {
            let (_, after) = under(preset, &source);
            document_held(&source, &after, preset, 36.0);
        }
    }

    let source = pictures();
    for preset in Preset::ALL {
        let (saved, after) = under(preset, &source);
        let label = format!("{}, {}", source.name, preset.name());
        let count = document_held(&source, &after, preset, 72.0);
        let packed = matches!(preset, Preset::Screen | Preset::Ebook);
        let is_packed = saved.bytes.windows(7).any(|bytes| bytes == b"/ObjStm");
        assert_eq!(is_packed, packed, "{label}: its objects");
        let Some(cap) = cap(preset) else {
            assert_eq!(saved.images, ImageOutcome::Kept, "{label}");
            assert_eq!(saved.fonts, SubsetOutcome::Kept, "{label}");
            assert_eq!(count, 0, "{label}");
            continue;
        };

        // What a sixth of an inch holds at that resolution, and two thirds of
        // one where the picture has more than the preset leaves alone.
        let one = (cap / 6.0) as u32;
        let whole = SIDE as u32;
        let four = match preset {
            Preset::Screen => one * 4,
            _ => whole,
        };
        let mut sizes: BTreeMap<u32, u32> = [0, 1, 4, 5, 6, 7, 8, 11]
            .into_iter()
            .map(|at| (at, one))
            .collect();
        sizes.extend([(2, whole), (3, whole), (9, FINE as u32), (10, four)]);
        let report = saved.images.report().expect("the pass ran");
        assert_eq!(report.untouched, [], "{label}: each is smaller");
        for image in &report.recoded {
            let at = image.image.num - PICTURES as u32;
            assert_eq!(image.resized, (sizes[&at], sizes[&at]), "{label}, P{at}");
            let (bilevel, packed) = (matches!(at, 3 | 9), preset != Preset::Print);
            let coding = image.coding;
            let expected = match (bilevel, packed) {
                (false, _) => coding == ImageCoding::Flate,
                (true, false) => coding == ImageCoding::CcittG4,
                (true, true) => {
                    matches!(
                        coding,
                        ImageCoding::Jbig2Generic | ImageCoding::Jbig2Symbols
                    )
                }
            };
            assert!(expected, "{label}, P{at}: {coding:?}");
        }
        assert_eq!(report.recoded.len(), sizes.len(), "{label}");
        assert_eq!(
            count,
            if preset == Preset::Screen { 7 } else { 6 },
            "{label}"
        );

        // The pixels, at two to a sample of what is left, and at a size at
        // which one is many samples. Where a pixel has a part of several the
        // renderer means their colours and their opacities apart, so the masked
        // pictures are asked where each has a part of one, before as after. A
        // colour that was divided by its opacity and is multiplied by it again
        // is rounded twice.
        let page = |document: &Document, index| document.page(index).expect("a page");
        for index in 0..3 {
            let pages = (page(&source.doc, index), page(&after, index));
            let pages = (&pages.0, &pages.1);
            let label = format!("{label}, page {index}");
            let reach = 3.0 / cap;
            if index == 1 {
                let whole = match preset {
                    Preset::Screen => (96, 25),
                    _ => (300, 2),
                };
                pixels_between(&label, pages, whole, reach, 1);
                continue;
            }
            let close = match preset {
                Preset::Screen => (192, 4),
                Preset::Ebook => (300, 4),
                _ => (600, 2),
            };
            pixels_between(&label, pages, close, reach, 0);
            pixels_between(&label, pages, (48, 16), reach, 0);
        }
    }
}

/// [`page_held`] of every page.
#[track_caller]
fn document_held(source: &Source, after: &Document, preset: Preset, dpi: f64) -> usize {
    assert_eq!(after.page_count(), source.doc.page_count());
    (0..after.page_count())
        .map(|index| {
            let label = format!("{}, {}, page {index}", source.name, preset.name());
            let was = source.doc.page(index).expect("a page");
            let is = after.page(index).expect("a page");
            page_held(&label, &was, &is, dpi, cap(preset))
        })
        .sum()
}

// ---------------------------------------------------------------------------
// One face, one program.
// ---------------------------------------------------------------------------

/// How a document embeds a face, and what a font finds its glyphs there by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// A TrueType program, by the numbers of its glyphs.
    Number,
    /// One whose glyphs a subsetter numbered anew, by those numbers.
    OwnNumber,
    /// A TrueType program, by a `/CIDToGIDMap` of the CIDs from this one on.
    Told(u16),
    /// A TrueType program, by its `cmap`.
    Code,
    /// One whose glyphs a subsetter numbered anew, by its `cmap`.
    OwnCode,
    /// A CFF, by the names that the font dictionary gives the codes.
    Name,
    /// A CFF, by its own encoding.
    Encoding,
    /// A CFF in an `OpenType` face, by name.
    WrappedName,
    /// A CFF in an `OpenType` face, by the numbers of its glyphs (9.7.4.2).
    WrappedNumber,
    /// A CFF whose glyphs a subsetter numbered anew, by those numbers.
    OwnCffNumber,
    /// A CID-keyed CFF, by CID.
    Cid,
    /// A Type 1 program, by its own encoding.
    Type1,
    /// One that sets a side bearing down the page, for which a CFF has no place.
    VerticalType1,
}

impl Form {
    /// The forms in which two subsets of a face make one program.
    const JOINED: [Form; 11] = [
        Form::Number,
        Form::OwnNumber,
        Form::Told(0x100),
        Form::Code,
        Form::OwnCode,
        Form::Name,
        Form::Encoding,
        Form::WrappedName,
        Form::WrappedNumber,
        Form::Cid,
        Form::Type1,
    ];

    /// The `/BaseFont` of a face embedded so, without a tag.
    fn name(self) -> String {
        match self {
            Form::Told(_) => "Told".to_string(),
            form => format!("{form:?}"),
        }
    }

    /// Whether a composite font shows it.
    fn is_composite(self) -> bool {
        use Form::{Cid, Number, OwnCffNumber, OwnNumber, Told, WrappedNumber};
        matches!(
            self,
            Number | OwnNumber | Told(_) | WrappedNumber | OwnCffNumber | Cid
        )
    }

    /// The CID of the first glyph of a face: the number of the glyph, or `A`'s in
    /// the Japan1 collection.
    fn first_cid(self) -> u16 {
        match self {
            Form::Told(from) => from,
            Form::Cid => 34,
            _ => 1,
        }
    }

    /// The key of a descriptor and the stream under it that embed `face` so, its
    /// glyphs under `cids` where they have any.
    fn program(self, face: &Face, cids: &[u16]) -> (&'static str, Vec<u8>) {
        let of = |kind: &str, program: &[u8]| stream(&format!("/Subtype /{kind}"), program);
        match self {
            Form::Type1 | Form::VerticalType1 => {
                let program = type1(face, self == Form::VerticalType1);
                ("FontFile", type1_support::font_file(&program))
            }
            Form::Name | Form::Encoding | Form::OwnCffNumber => {
                ("FontFile3", of("Type1C", &face.cff()))
            }
            Form::WrappedName | Form::WrappedNumber => {
                ("FontFile3", of("OpenType", &face.opentype_cff()))
            }
            Form::Cid => {
                let program = face.cid_cff("Adobe", "Japan1", 6, cids);
                ("FontFile3", of("CIDFontType0C", &program))
            }
            _ => {
                let program = face.truetype();
                let length = format!("/Length1 {}", program.len());
                ("FontFile2", stream(&length, &program))
            }
        }
    }

    /// The font that shows `text` in `face` so, added to `objects`: its number,
    /// and the string that shows the text.
    fn font(self, face: &Face, text: &str, objects: &mut Vec<Vec<u8>>) -> (u32, String) {
        let mut add = |object: Vec<u8>| {
            objects.push(object);
            objects.len() as u32
        };
        let mut face = face.clone();
        let mut name = self.name();
        if matches!(self, Form::OwnNumber | Form::OwnCode | Form::OwnCffNumber) {
            face.glyphs.retain(|glyph| text.contains(glyph.ch));
            // As that subsetter tagged it.
            name = format!("{text}{text}+{name}");
        }
        let cids: Vec<u16> = (self.first_cid()..).take(face.glyphs.len()).collect();
        let (key, program) = self.program(&face, &cids);
        let program = add(program);

        let has_own_codes = matches!(self, Form::Encoding | Form::Type1 | Form::VerticalType1);
        let states = if self.is_composite() {
            let mut bits = vec![0x80u8; 1];
            for cid in &cids {
                let at = usize::from(cid / 8);
                bits.resize(bits.len().max(at + 1), 0);
                bits[at] |= 0x80 >> (cid % 8);
            }
            format!("/CIDSet {} 0 R", add(stream("", &bits)))
        } else {
            let names = face.glyphs.iter().map(|glyph| format!("/{}", glyph.ch));
            format!("/CharSet ({})", String::from_iter(names))
        };
        let flags = if self.is_composite() || has_own_codes {
            4
        } else {
            32
        };
        let descriptor = add(object(&format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} \
             /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 800 /Descent -200 \
             /CapHeight 700 /StemV 80 /{key} {program} 0 R {states} >>"
        )));

        if !self.is_composite() {
            let kind = if key == "FontFile2" {
                "TrueType"
            } else {
                "Type1"
            };
            let encoding = if has_own_codes {
                ""
            } else {
                "/Encoding /WinAnsiEncoding"
            };
            let widths = widths_of(&face, b'A', b'E');
            let font = add(object(&format!(
                "<< /Type /Font /Subtype /{kind} /BaseFont /{name} {widths} {encoding} \
                 /FontDescriptor {descriptor} 0 R >>"
            )));
            return (font, format!("({text})"));
        }

        let map = match self {
            Form::Told(from) => {
                let mut map = vec![0u8; usize::from(from) * 2];
                map.extend((1..=face.glyphs.len() as u16).flat_map(u16::to_be_bytes));
                format!("/CIDToGIDMap {} 0 R", add(stream("", &map)))
            }
            _ if key == "FontFile2" => "/CIDToGIDMap /Identity".to_string(),
            _ => String::new(),
        };
        let ordering = match self {
            Form::Cid => "(Japan1) /Supplement 6",
            _ => "(Identity) /Supplement 0",
        };
        // Over a CIDFontType0 a font's name says its CMap too (9.7.6.2).
        let (kind, by) = match key {
            "FontFile2" => (2, ""),
            _ => (0, "-Identity-H"),
        };
        let cid_font = add(object(&format!(
            "<< /Type /Font /Subtype /CIDFontType{kind} /BaseFont /{name} /CIDSystemInfo \
             << /Registry (Adobe) /Ordering {ordering} >> /FontDescriptor {descriptor} 0 R \
             /DW 600 {map} >>"
        )));
        let font = add(object(&format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name}{by} /Encoding /Identity-H \
             /DescendantFonts [{cid_font} 0 R] >>"
        )));
        let codes = text.chars().map(|ch| {
            let glyph = face.glyph_of(ch).expect("the face has it");
            format!("{:04X}", self.first_cid() + glyph - 1)
        });
        (font, format!("<{}>", String::from_iter(codes)))
    }
}

/// `face` as a Type 1 program whose encoding has the codes of its characters.
/// Where `is_vertical` its first letter sets its side bearing with `sbw`, and one
/// down the page with it.
fn type1(face: &Face, is_vertical: bool) -> type1_support::Program {
    use type1_support::{n, rect, ENDCHAR, HSBW, SBW};

    let names: Vec<String> = face
        .glyphs
        .iter()
        .map(|glyph| glyph.ch.to_string())
        .collect();
    let (hsbw, endchar) = (vec![HSBW], vec![ENDCHAR]);
    let mut glyphs = vec![(".notdef", [n(&[0, 600]), hsbw, endchar].concat())];
    for (name, glyph) in names.iter().zip(&face.glyphs) {
        let (width, height) = (glyph.width.into(), glyph.height.into());
        glyphs.push((name, rect(glyph.advance.into(), 0, 0, width, height)));
    }
    if is_vertical {
        let own = glyphs[1].1.split_off(n(&[0, 600]).len() + 1);
        glyphs[1].1 = [n(&[0, 10, 600, 0]), SBW.to_vec(), own].concat();
    }
    let codes: Vec<(u8, &str)> = names
        .iter()
        .map(|name| (name.as_bytes()[0], &**name))
        .collect();
    type1_support::program(&glyphs, &[], &codes)
}

/// A document of one page, a line of `text` in each of `fonts`, whose programs
/// this engine has cut to what the page shows.
fn document_of(fonts: &[(Form, Face)], text: &str) -> Vec<u8> {
    let mut objects = vec![
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        Vec::new(),
        Vec::new(),
    ];
    let (mut names, mut content) = (String::new(), String::new());
    for (line, (form, face)) in fonts.iter().enumerate() {
        let (font, shown) = form.font(face, text, &mut objects);
        names += &format!("/F{line} {font} 0 R ");
        content += &format!(
            "BT /F{line} 20 Tf 10 {} Td {shown} Tj ET\n",
            10 + LINE * line
        );
    }
    objects[2] = object(&format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 {}] \
         /Resources << /Font << {names}>> >> /Contents 4 0 R >>",
        10 + LINE * fonts.len()
    ));
    objects[3] = stream("", content.as_bytes());
    let bytes = pdf(&objects);
    let mut editor = Document::open(bytes.clone()).expect("it opens").editor();
    let saved = save(&mut editor, &SaveOptions::default());
    written_support::rewritten("a document of a merge", &bytes[..], &saved.bytes);
    saved.bytes
}

/// How far apart the lines of [`document_of`] are, in points.
const LINE: usize = 24;

/// The page of the second document after that of the first.
fn merged(documents: &[Vec<u8>; 2], options: &SaveOptions) -> Saved {
    let [first, second] = documents;
    let mut editor = Document::open(first.clone()).expect("it opens").editor();
    let other = CosDocument::open(second.clone()).expect("it opens");
    let page = editor.import_page(&other, 0, 1);
    page.expect("the page is brought in");
    let saved = save(&mut editor, options);
    written_support::authored("a merge", &saved.bytes);
    saved
}

/// What the pages of a document show, at 144 dots an inch, and read as; each of
/// the lines of [`document_of`] shows something.
fn pages_of(bytes: &[u8]) -> Vec<(Vec<u8>, String)> {
    let doc = Document::open(bytes.to_vec()).expect("it opens");
    let page = |at| {
        let page = doc.page(at).expect("a page");
        let bitmap = page.render(&RenderOptions::at_dpi(144.0));
        let line = bitmap.data.len() / bitmap.height as usize * LINE * 2;
        for (at, line) in bitmap.data.chunks_exact(line).enumerate() {
            assert!(
                line.iter().any(|value| *value < 128),
                "line {at} from the top"
            );
        }
        (bitmap.data, page.text().plain_text())
    };
    (0..doc.page_count()).map(page).collect()
}

/// A descriptor that names a program: the name it states, its tag apart, and
/// what it says the program has.
#[derive(Debug)]
struct Embedded {
    tag: String,
    name: String,
    program: ObjRef,
    /// The glyph names of `/CharSet`, or the CIDs of `/CIDSet`.
    has: String,
}

/// The descriptors of a document that name a program.
fn embedded(bytes: &[u8]) -> Vec<Embedded> {
    let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
    let mut out = Vec::new();
    for (number, _) in doc.xref().iter() {
        let object = doc.get(ObjRef::new(number, 0));
        let dict = object.ok().and_then(|object| object.as_dict().cloned());
        let Some(dict) = dict.filter(|dict| dict.contains_key(doc.intern(b"FontName"))) else {
            continue;
        };
        let name = dict.get_name(doc.intern(b"FontName"));
        let name = doc.name_bytes(name.expect("a name")).expect("its bytes");
        let name = String::from_utf8(name.to_vec()).expect("a name");
        let (tag, name) = name.split_once('+').unwrap_or(("", &name));
        let keys = [&b"FontFile"[..], b"FontFile2", b"FontFile3"];
        let program = keys.iter().find_map(|key| dict.get_ref(doc.intern(key)));
        let names = dict.get(doc.intern(b"CharSet"));
        let cids = dict.get_ref(doc.intern(b"CIDSet"));
        let has = match (names.and_then(|names| names.as_string()), cids) {
            (Some(names), _) => String::from_utf8(names.bytes.to_vec()).expect("names"),
            (_, Some(cids)) => {
                let bits = doc.stream_decoded(cids).expect("it decodes");
                let has = |cid: &usize| bits[cid / 8] & 0x80 >> (cid % 8) != 0;
                let cids = (0..bits.len() * 8).filter(has);
                cids.map(|cid| format!("{cid} ")).collect()
            }
            _ => String::new(),
        };
        out.push(Embedded {
            tag: tag.to_string(),
            name: name.to_string(),
            program: program.expect("a program"),
            has,
        });
    }
    out
}

/// A save that makes one program of the subsets of a face.
fn unified() -> SaveOptions {
    SaveOptions {
        unify_fonts: true,
        ..SaveOptions::default()
    }
}

/// **A merge of documents that cut one face differently holds one program a
/// face**, whatever form the face is embedded in, and each page draws and reads
/// as it did in the document it is from. Every font of the face states one name
/// under one tag, and its descriptor says of the glyphs what the one program has.
#[test]
fn unification_leaves_one_program_per_face() {
    let face = Face::covering("TinkerSans-Regular", "ABCDE", 600);
    let fonts = Form::JOINED.map(|form| (form, face.clone()));
    let documents = ["ABC", "CDE"].map(|text| document_of(&fonts, text));
    let was = [pages_of(&documents[0]), pages_of(&documents[1])].concat();
    assert_ne!(was[0].0, was[1].0, "they show another text each");

    let presets = Preset::ALL.map(|preset| preset.options());
    let apart = merged(&documents, &SaveOptions::default());
    for options in [unified()].into_iter().chain(presets) {
        let saved = merged(&documents, &options);
        let label = format!("{options:?}");
        assert!(pages_of(&saved.bytes) == was, "{label}: the pages");
        let mut one: BTreeMap<String, Vec<(String, ObjRef)>> = BTreeMap::new();
        for font in embedded(&saved.bytes) {
            one.entry(font.name)
                .or_default()
                .push((font.tag, font.program));
        }
        assert_eq!(one.len(), Form::JOINED.len(), "{label}");
        let is_one = options.unify_fonts;
        for (name, programs) in one {
            assert_eq!(
                programs.len(),
                2,
                "{label}: a descriptor a document, {name}"
            );
            assert_eq!(programs[0] == programs[1], is_one, "{label}: {name}");
        }
        if !is_one {
            assert_eq!(saved.fonts, SubsetOutcome::Kept, "{label}");
            continue;
        }
        let report = saved.fonts.report().expect("the programs were cut");
        assert_eq!(report.apart, [], "{label}");
        assert_eq!(report.untouched, [], "{label}");
        assert_eq!(report.subsetted.len(), Form::JOINED.len(), "{label}");
        assert_eq!(report.joined.len(), Form::JOINED.len(), "{label}");
        for joined in &report.joined {
            let mut there = report.subsetted.iter();
            assert!(
                there.any(|cut| cut.program == joined.into),
                "{label}: {joined:?}"
            );
        }
        if !options.write.compress {
            assert!(saved.bytes.len() < apart.bytes.len(), "{label}");
        }
    }

    // What a descriptor says its program has.
    let (names, numbers) = ("/A/B/C/D/E", "0 1 2 3 4 5 ");
    for font in embedded(&merged(&documents, &unified()).bytes) {
        let has = match &*font.name {
            "Name" | "Encoding" | "WrappedName" | "Type1" => names,
            "Number" | "WrappedNumber" => numbers,
            "Told" => "0 256 257 258 259 260 ",
            "Cid" => "0 34 35 36 37 38 ",
            // The second document's three are told where theirs are.
            "OwnNumber" if font.has.len() < numbers.len() => "0 1 2 3 ",
            "OwnNumber" => numbers,
            _ => &font.has,
        };
        assert_eq!(font.has, has, "{}", font.name);
    }
}

/// **A program that is one with no other of its name says why**: one of another
/// face, and one of the same whose glyphs would not be found or that would be no
/// smaller. Each is cut by itself, and the pages draw what they drew.
#[test]
fn a_program_that_is_one_with_no_other_is_named_with_its_reason() {
    let face = Face::covering("TinkerSans-Regular", "ABCDE", 600);
    // The same characters, every glyph of them another box.
    let mut other = face.clone();
    other.glyphs.iter_mut().for_each(|glyph| glyph.height += 40);
    let refused = ApartReason::Refused;
    let vertical = ApartReason::Unconverted(Type1CffRefusal::VerticalMetrics);
    let cases = [
        (
            Form::Number,
            &face.clone().at_units(1200),
            refused(UnionRefusal::Unlike),
        ),
        (Form::Code, &other, refused(UnionRefusal::Code)),
        (Form::Name, &other, refused(UnionRefusal::Glyph)),
        (Form::WrappedName, &other, refused(UnionRefusal::Unlike)),
        (Form::Cid, &other, refused(UnionRefusal::Glyph)),
        (Form::Type1, &other, refused(UnionRefusal::Glyph)),
        (Form::VerticalType1, &face, vertical),
        (Form::OwnCffNumber, &face, ApartReason::DrawsAnotherGlyph),
        // Its glyphs get other numbers, and the map of that is long.
        (Form::Told(0xF000), &other, ApartReason::NotSmaller),
    ];
    for (form, second, reason) in cases {
        let first = document_of(&[(form, face.clone())], "ABC");
        let documents = [first, document_of(&[(form, second.clone())], "CDE")];
        let was = [pages_of(&documents[0]), pages_of(&documents[1])].concat();
        let saved = merged(&documents, &unified());
        assert!(pages_of(&saved.bytes) == was, "{form:?}: the pages");
        let report = saved.fonts.report().expect("the programs were cut");
        let reasons: Vec<_> = report.apart.iter().map(|apart| apart.reason).collect();
        assert_eq!(report.joined, [], "{form:?}");
        let fonts = embedded(&saved.bytes);
        assert_eq!(fonts.len(), 2, "{form:?}");
        assert_ne!(fonts[0].program, fonts[1].program, "{form:?}");
        let programs: Vec<_> = report.apart.iter().map(|apart| apart.program).collect();
        let is_named = |font: &Embedded| programs.contains(&font.program);
        if form == Form::VerticalType1 {
            // The first shows the letter, and the second has nothing left to be
            // tried with.
            assert_eq!(reasons, [reason]);
            assert_eq!(fonts.iter().filter(|font| is_named(font)).count(), 1);
        } else {
            assert_eq!(reasons, [reason; 2], "{form:?}");
            assert!(fonts.iter().all(is_named), "{form:?}");
        }

        // Deflated that map is short, and nothing asks that a face be one.
        let mut options = unified();
        options.write.compress = true;
        let saved = merged(&documents, &options);
        assert!(
            pages_of(&saved.bytes) == was,
            "{form:?}: deflated, the pages"
        );
        let report = saved.fonts.report().expect("the programs were cut");
        let is_long = reason == ApartReason::NotSmaller;
        assert_eq!(
            report.joined.len(),
            usize::from(is_long),
            "{form:?}: deflated"
        );
        assert_eq!(report.apart.is_empty(), is_long, "{form:?}: deflated");
    }
}

// ---------------------------------------------------------------------------
// The programs of the standard fonts.
// ---------------------------------------------------------------------------

/// A page that shows a line through one program, embedded under a name. Object 5
/// is the descriptor, 6 the program and 7 the font, and `more` are those from 8
/// on.
#[derive(Clone)]
struct Embedding {
    /// The font's `/Subtype`.
    kind: &'static str,
    name: &'static str,
    /// What else the font states, its descriptor apart.
    states: String,
    flags: u32,
    key: &'static str,
    program: Vec<u8>,
    /// The fonts the page names, and what it is drawn by.
    fonts: String,
    content: String,
    catalog: String,
    more: Vec<Vec<u8>>,
}

impl Embedding {
    /// `ABC` through `face` in one of the forms of a simple font.
    fn of(form: Form, name: &'static str, face: &Face) -> Embedding {
        let (key, program) = form.program(face, &[]);
        let has_own_codes = matches!(form, Form::Encoding | Form::Type1);
        let (encoding, flags) = match has_own_codes {
            true => ("", 4),
            false => ("/Encoding /WinAnsiEncoding", 32),
        };
        Embedding {
            kind: match key {
                "FontFile2" => "TrueType",
                _ => "Type1",
            },
            name,
            states: format!("{} {encoding}", widths_of(face, b'A', b'C')),
            flags,
            key,
            program,
            fonts: "/F0 7 0 R".to_string(),
            content: "BT /F0 20 Tf 10 10 Td (ABC) Tj ET".to_string(),
            catalog: String::new(),
            more: Vec::new(),
        }
    }

    fn document(&self) -> Vec<u8> {
        let mut objects = vec![
            object(&format!(
                "<< /Type /Catalog /Pages 2 0 R {} >>",
                self.catalog
            )),
            object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
            object(&format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 34] \
                 /Resources << /Font << {} >> >> /Contents 4 0 R >>",
                self.fonts
            )),
            stream("", self.content.as_bytes()),
            object(&format!(
                "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [0 0 1000 1000] \
                 /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 \
                 /CharSet (/A/B/C) /{} 6 0 R >>",
                self.name, self.flags, self.key
            )),
            self.program.clone(),
            object(&format!(
                "<< /Type /Font /Subtype /{} /BaseFont /{} {} /FontDescriptor 5 0 R >>",
                self.kind, self.name, self.states
            )),
        ];
        objects.extend(self.more.iter().cloned());
        pdf(&objects)
    }
}

/// Helvetica's first letters, each a box of its own, as wide as that font has
/// them.
fn helvetica() -> Face {
    Face::covering("Helvetica", "ABC", 667).with_advance('C', 722)
}

/// A save that takes out the programs of the standard fonts.
fn dropping() -> SaveOptions {
    SaveOptions {
        standard_14: Standard14Programs::Drop,
        ..SaveOptions::default()
    }
}

/// What a page shows to a reader that has `face`, and each character with where
/// it begins and ends.
fn read_with(bytes: &[u8], face: &Face) -> (Vec<u8>, Vec<(String, f64, f64)>) {
    let doc = Document::open(bytes.to_vec()).expect("it opens");
    let doc = doc.with_fonts(embed_support::provider(face.truetype()));
    let page = doc.page(0).expect("a page");
    let text = page.text();
    let chars = text.blocks().iter().flat_map(|block| &block.lines);
    let chars = chars.flat_map(|line| &line.chars);
    let chars = chars.map(|char| (char.text.clone(), char.origin.0, char.quad.ur.0));
    let bitmap = page.render(&RenderOptions::at_dpi(144.0));
    assert!(render_support::ink(&bitmap) > 0, "the page shows something");
    (bitmap.data, chars.collect())
}

/// The dictionary that object `number` of a document is.
fn dict_of(bytes: &[u8], number: u32) -> BTreeMap<String, String> {
    let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
    let object = doc.get(ObjRef::new(number, 0)).expect("it is there");
    let dict = object.as_dict().expect("a dictionary");
    let entries = dict.iter().map(|(key, value)| {
        let key = doc.name_bytes(*key).expect("a name");
        let mut written = Vec::new();
        tinker_pdf_cos::write::write_object(&mut written, value, doc.names_table());
        let written = String::from_utf8_lossy(&written).into_owned();
        (String::from_utf8_lossy(&key).into_owned(), written)
    });
    entries.collect()
}

/// A program embedded under a standard font's name, whose glyphs that font has
/// at the same widths, goes, and leaves a font that a reader has: each character
/// stands where it stood and is as wide, and to a reader whose own face is the
/// one that was embedded the page is the same.
#[test]
fn standard_14_programs_drop() {
    let face = helvetica();
    let other = Face::covering("Other", "CBA", 500);
    for form in [
        Form::Code,
        Form::Name,
        Form::Encoding,
        Form::WrappedName,
        Form::Type1,
    ] {
        let label = format!("{form:?}");
        let source = Embedding::of(form, "ABCDEF+Helvetica", &face).document();
        let mut editor = Document::open(source.clone()).expect("it opens").editor();
        let saved = save(&mut editor, &dropping());
        written_support::rewritten(&label, &source[..], &saved.bytes);
        let Standard14Outcome::Dropped(report) = &saved.standard_14 else {
            panic!("{label}: {:?}", saved.standard_14);
        };
        assert_eq!(report.kept, [], "{label}");
        let gone: Vec<_> = report.dropped.iter().collect();
        assert_eq!(gone.len(), 1, "{label}");
        assert_eq!(gone[0].program, ObjRef::new(6, 0), "{label}");
        assert_eq!(gone[0].base_font, "Helvetica", "{label}");
        assert_eq!(saved.fonts.report().map(|cut| cut.subsetted.len()), Some(0));

        let doc = CosDocument::open(saved.bytes.clone()).expect("it opens");
        let program = doc.get(ObjRef::new(6, 0));
        assert!(program.is_ok_and(|object| object.as_stream().is_none()));
        let font = dict_of(&saved.bytes, 7);
        assert_eq!(font["Subtype"], "/Type1", "{label}");
        assert_eq!(font["BaseFont"], "/Helvetica", "{label}");
        let descriptor = dict_of(&saved.bytes, 5);
        assert_eq!(descriptor["FontName"], "/Helvetica", "{label}");
        assert_eq!(descriptor["Flags"], "32", "{label}: the standard Latin set");
        let is_of_the_program = |key: &String| key.starts_with("FontFile") || key == "CharSet";
        assert!(!descriptor.keys().any(is_of_the_program), "{label}");

        let (was, is) = (read_with(&source, &face), read_with(&saved.bytes, &face));
        assert!(was.0 == is.0, "{label}: the page, drawn with the same face");
        assert_eq!(was.1, is.1, "{label}: where its characters stand");
        assert_eq!(was.1.len(), 3, "{label}");
        let is = read_with(&saved.bytes, &other);
        assert!(was.0 != is.0, "{label}: the shapes are the reader's");
        assert_eq!(was.1, is.1, "{label}: and nothing else is");
    }

    // An appended save has the same page, and the program in what came before.
    let source = Embedding::of(Form::Name, "Helvetica", &face).document();
    let mut options = dropping();
    options.write.mode = WriteMode::Incremental;
    let mut editor = Document::open(source.clone()).expect("it opens").editor();
    let saved = save(&mut editor, &options);
    written_support::rewritten("appended", &source[..], &saved.bytes);
    assert!(saved.bytes.starts_with(&source));
    let Standard14Outcome::DroppedButTheOriginalsRemain(report) = &saved.standard_14 else {
        panic!("{:?}", saved.standard_14);
    };
    assert_eq!((report.dropped.len(), report.kept.len()), (1, 0));
    assert!(read_with(&saved.bytes, &face) == read_with(&source, &face));

    // And one that is not asked to has nothing to say of it.
    let mut editor = Document::open(source).expect("it opens").editor();
    let saved = save(&mut editor, &SaveOptions::default());
    written_support::authored("unasked", &saved.bytes);
    assert_eq!(saved.standard_14, Standard14Outcome::Kept);
}

/// A code whose glyph the program alone named has that name in the font when the
/// program is gone, and a code that the standard font's own encoding has at the
/// same glyph needs none.
#[test]
fn what_only_a_dropped_program_said_is_written_into_its_font() {
    // A program of glyphs that are each a letter of a face, under a name.
    let program = |face: &Face, glyphs: &[(&'static str, char)], codes: &[(u8, &str)]| {
        let drawn = |ch: char| {
            let glyph = face.glyphs.iter().find(|glyph| glyph.ch == ch);
            let glyph = glyph.expect("the face has it");
            let (width, height) = (glyph.width.into(), glyph.height.into());
            type1_support::rect(glyph.advance.into(), 0, 0, width, height)
        };
        let mut all = vec![(".notdef", drawn(glyphs[0].1))];
        all.extend(glyphs.iter().map(|(name, ch)| (*name, drawn(*ch))));
        type1_support::font_file(&type1_support::program(&all, &[], codes))
    };
    let face = helvetica();
    let letters = [("A", 'A'), ("B", 'B'), ("C", 'C')];
    // Symbol has alpha at a and beta at b (Annex D.5).
    let greek = Face::covering("Greek", "\u{3B1}\u{3B2}", 631).with_advance('\u{3B2}', 549);
    let signs = [("alpha", '\u{3B1}'), ("beta", '\u{3B2}')];
    let cases = [
        (
            "Helvetica",
            program(&face, &letters, &[(b'A', "A"), (1, "B"), (2, "C")]),
            format!(
                "/FirstChar 1 /LastChar 65 /Widths [667 722 {} 667]",
                "0 ".repeat(62)
            ),
            "<410102>",
            &face,
            "[1 /B 2 /C]",
            "BC",
            &[667.0, 667.0, 722.0][..],
        ),
        (
            "Symbol",
            program(&greek, &signs, &[(b'a', "alpha"), (3, "beta")]),
            format!(
                "/FirstChar 3 /LastChar 97 /Widths [549 {} 631]",
                "0 ".repeat(93)
            ),
            "<6103>",
            &greek,
            "[3 /beta]",
            "\u{3B2}",
            &[631.0, 549.0],
        ),
    ];
    for (name, program, widths, shown, face, differences, named, advances) in cases {
        let mut page = Embedding::of(Form::Type1, name, &helvetica());
        page.program = program;
        page.states = widths;
        page.content = format!("BT /F0 20 Tf 10 10 Td {shown} Tj ET");
        let source = page.document();
        let mut editor = Document::open(source.clone()).expect("it opens").editor();
        let saved = save(&mut editor, &dropping());
        written_support::rewritten(name, &source[..], &saved.bytes);
        let report = saved.standard_14.report().expect("the pass ran");
        assert_eq!((report.kept.as_slice(), report.dropped.len()), (&[][..], 1));
        let encoding = &dict_of(&saved.bytes, 7)["Encoding"];
        assert!(encoding.contains(differences), "{name}: {encoding}");
        let flags = &dict_of(&saved.bytes, 5)["Flags"];
        assert_eq!(flags, if name == "Symbol" { "4" } else { "32" }, "{name}");

        let (was, is) = (read_with(&source, face), read_with(&saved.bytes, face));
        assert!(was.0 == is.0, "{name}: the page");
        // Each character stands as far on as those before it are wide, and those that
        // read as something before stand where they stood.
        let mut at = 10.0;
        assert_eq!(is.1.len(), advances.len(), "{name}");
        for ((text, from, to), advance) in is.1.iter().zip(advances) {
            let end = at + advance * 0.02;
            let off = (from - at).abs().max((to - end).abs());
            assert!(off < 1e-9, "{name}: {text} from {from} to {to}");
            at = end;
        }
        let same =
            |(was, is): (&(String, f64, f64), &(String, f64, f64))| (was.1, was.2) == (is.1, is.2);
        assert!(was.1.iter().zip(&is.1).all(same), "{name}: {:?}", was.1);
        // The first had its name already and reads as it did; the others, of which
        // nothing was said but their codes, read as their names do.
        let read: Vec<_> = is.1.iter().map(|(text, ..)| &**text).collect();
        assert_eq!(read[0], was.1[0].0, "{name}");
        assert_eq!(read[1..].concat(), named, "{name}");
    }
}

/// A program under a standard font's name that says anything the standard font
/// does not stays, with the reason, and the file is the one that a save not asked
/// for it writes.
#[test]
fn a_program_that_says_more_than_a_standard_font_stays() {
    let face = helvetica();
    let simple = |form| Embedding::of(form, "Helvetica", &face);
    let with = |change: fn(&mut Embedding), form| {
        let mut page = simple(form);
        change(&mut page);
        page
    };
    let claims = |property: &str| {
        let packet = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
             xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
             rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" \
             xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\" \
             xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\" {property}/></rdf:RDF></x:xmpmeta>"
        );
        let mut page = simple(Form::Name);
        page.catalog = "/Metadata 8 0 R".to_string();
        page.more = vec![stream("/Type /Metadata /Subtype /XML", packet.as_bytes())];
        page
    };

    let cases = [
        (
            "the font states another width",
            with(
                |page| page.states = page.states.replacen("667", "650", 1),
                Form::Name,
            ),
            KeptReason::OtherWidth { code: 65 },
        ),
        (
            "the program has another advance",
            Embedding {
                states: simple(Form::Code).states,
                ..Embedding::of(
                    Form::Code,
                    "Helvetica",
                    &face.clone().with_advance('B', 700),
                )
            },
            KeptReason::OtherWidth { code: 66 },
        ),
        (
            "a glyph that is another font's",
            Embedding {
                states: format!(
                    "{} /Encoding << /Differences [67 /Alpha] >>",
                    widths_of(&face, b'A', b'C')
                ),
                ..Embedding::of(Form::Name, "Helvetica", &face.clone().named('C', "Alpha"))
            },
            KeptReason::OtherGlyph { code: 67 },
        ),
        (
            "a glyph without a name",
            with(
                |page| {
                    page.states = page.states.replace("/Encoding /WinAnsiEncoding", "");
                    page.flags = 4;
                },
                Form::Code,
            ),
            KeptReason::Unnamed { code: 65 },
        ),
        (
            "a code that reads as another character",
            with(
                |page| {
                    page.states += " /ToUnicode 8 0 R";
                    page.more = vec![stream(
                        "",
                        b"1 begincodespacerange <00> <FF> endcodespacerange \
                          1 beginbfchar <42> <0058> endbfchar",
                    )];
                },
                Form::Name,
            ),
            KeptReason::OtherText { code: 66 },
        ),
        (
            "a font of another name shows it too",
            with(
                |page| {
                    page.fonts += " /F1 8 0 R";
                    page.content += " BT /F1 5 Tf 10 2 Td (A) Tj ET";
                    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Other /FirstChar 65 \
                                /LastChar 65 /Widths [667] /Encoding /WinAnsiEncoding \
                                /FontDescriptor 5 0 R >>";
                    page.more = vec![object(font)];
                },
                Form::Name,
            ),
            KeptReason::OtherFont,
        ),
        (
            "a composite font shows it too",
            with(
                |page| {
                    page.fonts += " /F1 8 0 R";
                    page.content += " BT /F1 5 Tf 10 2 Td <0001> Tj ET";
                    let font = "<< /Type /Font /Subtype /Type0 /BaseFont /Helvetica \
                                /Encoding /Identity-H /DescendantFonts [9 0 R] >>";
                    let cid_font = "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Helvetica \
                                    /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) \
                                    /Supplement 0 >> /CIDToGIDMap /Identity /DW 667 \
                                    /FontDescriptor 5 0 R >>";
                    page.more = vec![object(font), object(cid_font)];
                },
                Form::Code,
            ),
            KeptReason::OtherFont,
        ),
        (
            "a field may show it",
            with(
                |page| {
                    page.catalog = "/AcroForm << /Fields [] /DA (/F0 9 Tf 0 g) \
                                    /DR << /Font << /F0 7 0 R >> >> >>"
                        .to_string();
                },
                Form::Name,
            ),
            KeptReason::Unbounded(UntouchedReason::FieldResource),
        ),
        (
            "a program that is none",
            with(
                |page| page.program = stream("/Subtype /Type1C", b"no font at all"),
                Form::Name,
            ),
            KeptReason::Unreadable,
        ),
        (
            "PDF/A",
            claims("pdfaid:part=\"2\" pdfaid:conformance=\"B\""),
            KeptReason::Claimed,
        ),
        ("PDF/UA", claims("pdfuaid:part=\"1\""), KeptReason::Claimed),
        (
            "PDF/X",
            claims("pdfxid:GTS_PDFXVersion=\"PDF/X-4\""),
            KeptReason::Claimed,
        ),
        (
            "PDF/X in the information",
            simple(Form::Name),
            KeptReason::Claimed,
        ),
        (
            "faces are asked for",
            simple(Form::Name),
            KeptReason::FacesEmbedded,
        ),
    ];
    for (label, page, reason) in cases {
        let source = page.document();
        let mut options = dropping();
        if reason == KeptReason::FacesEmbedded {
            let provider = embed_support::provider(face.truetype());
            options.embed = FontEmbedding::Embed(provider);
        }
        let written = |options: &SaveOptions| {
            let mut editor = Document::open(source.clone()).expect("it opens").editor();
            if label == "PDF/X in the information" {
                editor.set_info(b"GTS_PDFXVersion", "PDF/X-3:2003");
            }
            save(&mut editor, options)
        };
        let saved = written(&options);
        let report = saved.standard_14.report().expect("the pass ran");
        assert_eq!(report.dropped, [], "{label}");
        let kept = [KeptProgram {
            program: ObjRef::new(6, 0),
            base_font: "Helvetica".to_string(),
            reason,
        }];
        assert_eq!(report.kept, kept, "{label}");
        options.standard_14 = Standard14Programs::Keep;
        assert!(saved.bytes == written(&options).bytes, "{label}: the file");
    }
}

/// What a save asks for that writes content in fewer bytes and does nothing else but
/// `compress`.
fn minifying(compress: bool) -> SaveOptions {
    SaveOptions {
        write: WriteOptions {
            compress,
            ..WriteOptions::default()
        },
        content: ContentPolicy::Minify,
        fonts: FontPolicy::Keep,
        ..SaveOptions::default()
    }
}

/// How many bytes a file has of the stream `stream`.
#[track_caller]
fn stored(document: &Document, stream: ObjRef) -> usize {
    let raw = document.cos().stream_raw(stream);
    raw.expect("a stream").len()
}

/// **Content written in fewer bytes is drawn and read as it was**, to the last byte of
/// a render, in every document the tree commits; and the file has as many bytes fewer
/// as the report says, of the streams it says so of and of no other.
#[test]
fn minified_content_draws_the_same() {
    let (mut documents, mut smaller) = (0, 0);
    for name in committed() {
        let source = Source::open(&name);
        let options = minifying(true);
        let plain = SaveOptions {
            content: ContentPolicy::Keep,
            ..options.clone()
        };
        let plain = save(&mut source.doc.editor(), &plain);
        assert_eq!(plain.content, ContentOutcome::Kept, "{name}");
        let saved = save(&mut source.doc.editor(), &options);
        let ContentOutcome::Minified(report) = &saved.content else {
            panic!("{name}: {:?}", saved.content);
        };
        let had = source.written(&format!("{name}, as it is"), plain.bytes.clone());
        let has = source.written(&name, saved.bytes.clone());
        assert!(shown(&has) == source.pages, "{name}: what it shows");

        let mut fewer = 0;
        for MinifiedStream {
            stream,
            before,
            after,
            is_rounded,
        } in &report.minified
        {
            let label = format!("{name}, {stream:?}");
            assert!(!is_rounded, "{label}: nobody asked for it");
            assert_eq!(stored(&had, *stream), *before, "{label}");
            assert_eq!(stored(&has, *stream), *after, "{label}");
            assert!(after < before, "{label}: {after} of {before}");
            fewer += before - after;
        }
        for stream in &report.kept {
            assert_eq!(stored(&had, *stream), stored(&has, *stream), "{name}");
        }
        assert!(
            saved.bytes.len() + fewer <= plain.bytes.len(),
            "{name}: {} of {} for {fewer} fewer",
            saved.bytes.len(),
            plain.bytes.len()
        );
        documents += 1;
        smaller += usize::from(fewer > 0);
    }
    // Some hold nothing but what is as short as it can be.
    assert!(2 * smaller > documents, "{smaller} of {documents}");
}

/// **Every stream of content that a page reaches is written in fewer bytes, once and
/// where it is**: the parts of a page's own content, those that another page draws too
/// among them, and what they name, at any remove. One stays that comes out otherwise for
/// each page, that is no shorter, or that no filter reads whole.
#[test]
fn each_stream_of_content_is_minified_where_it_is() {
    let wordy: &[u8] = b" 0.50  g % grey\n 1.0 1.0 m 5 1.0 l 5 5.0 l 1 5 l h  f";
    let short = ".5 g\n1 1 4 4 re\nf";
    // Long enough to be worth a filter in fewer bytes too.
    let long = &wordy.repeat(3);
    let shorter_long = &[short, &short[4..], &short[4..]].concat();
    let own = b"/X Do  /Pattern cs  /P scn  20 20 9 9 re f  /M gs  40 40 20 20 re f \
        BT /F 9 Tf 5 60 Td (a) Tj (b) Tj /T 9 Tf (A) Tj ET ";
    let deflated = |entries: &str, data: &[u8]| {
        let data = tinker_pdf_filters::zlib_compress(data);
        stream(&format!("{entries} /Filter /FlateDecode"), &data)
    };
    let cut = {
        let data = tinker_pdf_filters::zlib_compress(&wordy.repeat(20));
        stream("/Filter /FlateDecode", &data[..data.len() - 12])
    };
    let boxed = "/Type /XObject /Subtype /Form /BBox [0 0 99 99]";
    let page = |rest: &str| object(&format!("<< /Type /Page /Parent 2 0 R {rest} >>"));
    let input = pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /MediaBox [0 0 99 99] >>"),
        page(
            "/Contents [7 0 R 8 0 R 9 0 R] /Resources << /Font << /F 13 0 R /T 14 0 R >> \
             /XObject << /X 16 0 R >> /Pattern << /P 18 0 R >> \
             /ExtGState << /M << /SMask << /S /Luminosity /G 19 0 R >> >> >> >> \
             /Annots [<< /Type /Annot /Subtype /Stamp /Rect [50 50 90 90] /F 4 \
             /AP << /N 20 0 R >> >>]",
        ),
        page("/Contents [8 0 R 9 0 R 10 0 R] /Resources << /Font << /F 21 0 R >> >>"),
        page("/Contents 11 0 R"),
        page("/Contents 12 0 R"),
        // The first page's own, the two that both draw, and the second's.
        stream("", own),
        deflated("", long),
        stream("", b"BT /F 9 Tf 5 40 Td (a) Tj (bc) Tj ET"),
        stream("", b"0 g"),
        // What is not all there, and what is coded as nothing knows.
        cut,
        stream("/Filter /Nonesuch", wordy),
        object("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
        object(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
             /FontMatrix [0.001 0 0 0.001 0 0] /Encoding << /Differences [65 /a] >> \
             /FirstChar 65 /LastChar 65 /Widths [1000] /CharProcs << /a 15 0 R >> \
             /Resources << >> >>",
        ),
        stream("", b"1000.0 0 d0  0 0 m 500 0 l 500 500 l 0 500 l h  f"),
        stream(
            &format!("{boxed} /Resources << /XObject << /In 17 0 R >> >>"),
            b"/In  Do",
        ),
        stream(boxed, wordy),
        stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 \
             /YStep 9 /Resources << >>",
            wordy,
        ),
        stream(
            &format!("{boxed} /Group << /S /Transparency /CS /DeviceGray >>"),
            wordy,
        ),
        deflated(
            &format!("{boxed} /DP << /Predictor 10 /Columns 1 >>"),
            &long.iter().flat_map(|byte| [0, *byte]).collect::<Vec<u8>>(),
        ),
        object(
            "<< /Type /Font /Subtype /Type0 /BaseFont /Two /Encoding /Identity-H \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Two /DW 500 \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>] >>",
        ),
    ]);
    let opened = Document::open(input.clone()).expect("the page");
    let before = shown(&opened);
    let at = |num| ObjRef::new(num, 0);
    let own = "/X Do/Pattern cs/P scn\n20 20 9 9 re\nf/M gs\n40 40 20 20 re\nf\nBT/F 9 Tf\n\
        5 60 Td(ab)Tj/T 9 Tf(A)Tj\nET";
    let shorter = [
        (7, own),
        (8, shorter_long),
        (15, "1000 0 d0\n0 0 500 500 re\nf"),
        (16, "/In Do"),
        (17, short),
        (18, short),
        (19, short),
        (20, shorter_long),
    ];
    let has_filter = |document: &Document, num| {
        let object = document.cos().get(at(num)).expect("an object");
        let stream = object.as_stream().expect("a stream");
        stream.dict.contains_key(Name::FILTER)
    };
    for compress in [false, true] {
        let label = format!("compressed: {compress}");
        let saved = save(&mut opened.editor(), &minifying(compress));
        let counted = SaveOptions {
            stats: true,
            ..minifying(compress)
        };
        let counted = save(&mut opened.editor(), &counted);
        assert!(
            counted.bytes == saved.bytes,
            "{label}: a count changes nothing"
        );
        assert_eq!(counted.content, saved.content, "{label}");
        let stats = counted.stats.expect("it was asked");
        assert!(stats.streams_decoded >= 14, "{label}: {stats:?}");

        let ContentOutcome::Minified(report) = &saved.content else {
            panic!("{label}: {:?}", saved.content);
        };
        let after = rewritten(&label, input.clone(), saved.bytes);
        assert!(shown(&after) == before, "{label}: what is drawn");
        let mut found: Vec<u32> = report.minified.iter().map(|one| one.stream.num).collect();
        found.sort_unstable();
        assert_eq!(found, shorter.map(|(num, _)| num), "{label}");
        let mut kept = report.kept.clone();
        kept.sort_unstable();
        assert_eq!(kept, [9, 10, 11, 12].map(at), "{label}");
        for (num, written) in shorter {
            let content = after.cos().stream_decoded(at(num)).expect("content");
            assert_eq!(String::from_utf8_lossy(&content), written, "{label}, {num}");
            // One stays coded that was, whatever a save does with one that was not.
            let is_coded = has_filter(&after, num);
            assert!(
                compress || is_coded == matches!(num, 8 | 20),
                "{label}, {num}"
            );
        }
        for num in [9, 10, 11, 12] {
            let of = |document: &Document| document.cos().stream_decoded(at(num)).ok();
            assert_eq!(of(&after), of(&opened), "{label}, {num}");
        }
        assert!(has_filter(&after, 11) && has_filter(&after, 12), "{label}");
    }

    let mut options = minifying(true);
    options.write.mode = WriteMode::Incremental;
    let saved = save(&mut opened.editor(), &options);
    assert!(saved.bytes.starts_with(&input), "an update appends");
    let ContentOutcome::MinifiedButTheOriginalsRemain(report) = &saved.content else {
        panic!("{:?}", saved.content);
    };
    assert_eq!(report.minified.len(), shorter.len());
    let after = rewritten("an update", input, saved.bytes);
    assert!(shown(&after) == before, "an update: what is drawn");
}

/// What a save asks for that rounds content by `distance` and does nothing else but
/// `compress`.
fn rounding(distance: f64, compress: bool) -> SaveOptions {
    SaveOptions {
        content: ContentPolicy::MinifyWithin(distance),
        ..minifying(compress)
    }
}

/// The paths of a page, those of its annotations too, with no point in them; and those
/// points, where each path has its space and where each character is, in order.
fn places(page: &Page) -> (Vec<PathItem>, Vec<(f64, f64)>) {
    let mut places = Vec::new();
    let mut take = |x: &mut f64, y: &mut f64| {
        places.push((std::mem::take(x), std::mem::take(y)));
    };
    let options = VectorOptions {
        annotations: true,
        ..VectorOptions::default()
    };
    let mut items = page.vector_data(&options).items;
    for item in &mut items {
        for segment in &mut item.segments {
            match segment {
                PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => take(x, y),
                PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    take(x1, y1);
                    take(x2, y2);
                    take(x3, y3);
                }
                PathSegment::Close => {}
            }
        }
        let [_, _, _, _, x, y] = &mut item.ctm;
        take(x, y);
        (item.bbox, item.visible) = (None, None);
    }
    let text = page.text();
    let lines = text.blocks().iter().flat_map(|block| &block.lines);
    places.extend(lines.flat_map(|line| &line.chars).map(|char| char.origin));
    (items, places)
}

/// Holds a page to what it was but for where its points are, each of which is within
/// `distance` of its own, in the units of the page. How far the furthest is.
#[track_caller]
fn points_held(label: &str, was: &Page, is: &Page, distance: f64) -> f64 {
    let (text, had) = (is.text().plain_text(), was.text().plain_text());
    assert_eq!(text, had, "{label}: its text");
    let ((had, was), (has, is)) = (places(was), places(is));
    assert!(had == has, "{label}: its paths");
    assert_eq!(was.len(), is.len(), "{label}: its points");
    let far = was.iter().zip(&is).map(|(was, is)| {
        let (x, y) = (was.0 - is.0, was.1 - is.1);
        (x * x + y * y).sqrt()
    });
    let most = far.fold(0.0, f64::max);
    assert!(most <= distance * (1.0 + 1e-9), "{label}: {most}");
    most
}

/// **Content rounded by a distance draws every point within it of where it was**, in
/// every document the tree commits, and so a pixel changes by no more than the edges that
/// cross it may: each crosses the part of it that the distance is, and one more of the
/// sixteen heights it is sampled at. That takes fewer bytes than the same without a
/// distance, and in no stream more.
#[test]
fn minified_content_renders_within_tolerance() {
    // Dots an inch, a point each. A stem of a letter that is no wider has both its edges
    // in one.
    const DPI: f64 = 72.0;
    const EDGES: f64 = 2.0;
    let mut fewer = [0; 2];
    for name in committed() {
        let source = Source::open(&name);
        let exact = save(&mut source.doc.editor(), &minifying(true));
        let report = exact.content.report().expect("the pass ran");
        let exact: BTreeMap<ObjRef, usize> = report
            .minified
            .iter()
            .map(|one| (one.stream, one.after))
            .collect();
        for (distance, fewer) in [0.01, 0.05].into_iter().zip(&mut fewer) {
            let label = format!("{name}, within {distance}");
            let saved = save(&mut source.doc.editor(), &rounding(distance, true));
            let report = saved.content.report().expect("the pass ran").clone();
            let after = source.written(&label, saved.bytes);
            for one in &report.minified {
                let exact = exact.get(&one.stream).unwrap_or(&one.before);
                assert_eq!(stored(&after, one.stream), one.after, "{label}");
                assert_eq!(one.is_rounded, one.after < *exact, "{label}: {one:?}");
                assert!(one.after <= *exact, "{label}: {one:?} for {exact}");
                *fewer += exact - one.after;
            }
            for page in 0..source.doc.page_count() {
                let label = format!("{label}, page {page}");
                let page = |document: &Document| document.page(page).expect("a page");
                let (was, is) = (page(&source.doc), page(&after));
                let most = points_held(&label, &was, &is, distance);
                let options = RenderOptions::at_dpi(DPI);
                let (was, is) = (was.render(&options), is.render(&options));
                let levels = was.data.iter().zip(&is.data);
                let levels = levels.map(|(was, is)| was.abs_diff(*is)).max();
                let an_edge = 255.0 * (most + 1.0 / 16.0);
                let levels = f64::from(levels.unwrap_or(0));
                assert!(levels <= (EDGES * an_edge).ceil(), "{label}: {levels}");
            }
        }
    }
    // The numbers that a distance shortens are those of the converted documents.
    let [least, most] = fewer;
    let is_shorter = 0 < least && least < most;
    assert!(is_shorter || !cfg!(feature = "full"), "{fewer:?}");
}

/// **A stream is rounded by how large it is drawn on the page, at the most**, by all that
/// draws it: with the unit of the page, in the largest space of several, and through
/// fonts and soft masks. One keeps its numbers whose size nothing says, and is minified
/// all the same: what a cell or an appearance draws or may draw, what comes to other
/// things for the pages it is the content of, and what sets a pen by a name it has from
/// what draws it.
#[test]
fn a_stream_is_rounded_by_the_largest_it_is_drawn_at() {
    let path = "1.23456  2.34567 m 9 9 l 0.50 3 l f";
    let own = "/Path Do q 10 0 0 10 0 0 cm /Large Do Q /Large Do q .1 0 0 .1 0 0 cm /Small Do \
               /Bare Do Q /Both Do /Pattern cs /Cell scn 9 9 9 9 re f /Drawn Do \
               BT /Glyphs 10 Tf (A) Tj ET /Masked gs 1 1 5 5 re f ";
    // The cell with what it brings, and the content of the form that is drawn large.
    let document = |cell: &str, large: &str| {
        let boxed = "/Type /XObject /Subtype /Form /BBox [0 0 99 99]";
        let form = |entries: &str, content: &str| {
            stream(&format!("{boxed} {entries}"), content.as_bytes())
        };
        pdf(&[
            object("<< /Type /Catalog /Pages 2 0 R >>"),
            object("<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 99 99] >>"),
            object(
                "<< /Type /Page /Parent 2 0 R /Contents [5 0 R 7 0 R] /Resources << \
                 /XObject << /Path 8 0 R /Large 9 0 R /Small 10 0 R /Bare 11 0 R /Both 12 0 R \
                 /Drawn 13 0 R >> /Pattern << /Cell 14 0 R >> /Font << /Glyphs 15 0 R >> \
                 /ExtGState << /Wide << /LW 9 >> \
                 /Masked << /SMask << /S /Luminosity /G 17 0 R >> >> >> >> \
                 /Annots [<< /Type /Annot /Subtype /Stamp /Rect [50 50 90 90] /F 4 \
                 /AP << /N 18 0 R >> >>] >>",
            ),
            object("<< /Type /Page /Parent 2 0 R /Contents [6 0 R 7 0 R] /UserUnit 10 >>"),
            stream("", own.as_bytes()),
            stream("", path.as_bytes()),
            stream("", path.as_bytes()),
            form("", path),
            form("/Resources << /XObject << /Again 9 0 R >> >>", large),
            form("/Resources << >>", path),
            form("", &format!("/Wide gs {path} S")),
            form("", path),
            form("", path),
            stream(
                &format!(
                    "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] \
                     /XStep 9 /YStep 9 {cell}"
                ),
                path.as_bytes(),
            ),
            object(
                "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
                 /FontMatrix [0.001 0 0 0.001 0 0] /Encoding << /Differences [65 /a] >> \
                 /FirstChar 65 /LastChar 65 /Widths [1000] /CharProcs << /a 16 0 R >> \
                 /Resources << >> >>",
            ),
            stream("", format!("1000 0 d0 {path}").as_bytes()),
            form("/Group << /S /Transparency /CS /DeviceGray >>", path),
            form(
                "/Resources << /XObject << /Drawn 13 0 R >> >>",
                &format!("/Drawn Do {path}"),
            ),
        ])
    };
    let is = |x: f64, y: f64| format!("{x} {y} m\n9 9 l\n.5 3 l\nf");
    let (as_it_was, at_one, at_ten) = (is(1.23456, 2.34567), is(1.23, 2.35), is(1.235, 2.346));
    // Each stream, what it is drawn at, and what it comes to there.
    let drawn = |cell: &str, large: &str| {
        let input = document(cell, large);
        let opened = Document::open(input.clone()).expect("the pages");
        let saved = save(&mut opened.editor(), &rounding(0.01, false));
        let report = saved.content.report().expect("the pass ran").clone();
        let label = format!("{cell}, {large}");
        let after = rewritten(&label, input, saved.bytes);
        for (page, unit) in [(0, 1.0), (1, 10.0)] {
            let page = |document: &Document| document.page(page).expect("a page");
            points_held(&label, &page(&opened), &page(&after), 0.01 / unit);
        }
        let mut each = BTreeMap::new();
        for one in &report.minified {
            let content = after.cos().stream_decoded(one.stream).expect("content");
            let content = String::from_utf8(content.to_vec()).expect("text");
            each.insert(one.stream.num, (one.is_rounded, content));
        }
        each
    };
    let cell = "/Resources << /XObject << /Both 12 0 R >> >>";
    let mut each = drawn(cell, path);
    each.remove(&5);
    let kept = |before: &str, after: &str| (false, format!("{before}{as_it_was}{after}"));
    let rounded = |content: &str| (true, content.to_string());
    let expected = BTreeMap::from([
        (6, rounded(&at_ten)),
        (7, kept("", "")),
        (8, rounded(&at_one)),
        (9, rounded(&at_ten)),
        (10, rounded(&is(1.2, 2.3))),
        (11, kept("/Wide gs\n", "\nS")),
        (12, kept("", "")),
        (13, kept("", "")),
        (14, kept("", "")),
        (16, rounded("1000 0 d0\n1 2 m\n9 9 l\n1 3 l\nf")),
        (17, rounded(&at_one)),
        (18, kept("/Drawn Do\n", "")),
    ]);
    assert_eq!(each, expected);

    // A cell that brings no names may draw anything, and nothing says how large what
    // draws itself is in the end.
    for (cell, large) in [
        ("", path),
        (cell, "/Again Do 1.23456 2.34567 m 9 9 l 0.50 3 l f"),
    ] {
        for (stream, (is_rounded, content)) in drawn(cell, large) {
            let is_content = matches!(stream, 5 | 6);
            assert!(is_rounded == (stream == 6), "{cell}, {stream}: {content}");
            assert!(
                is_content || content.contains("1.23456 2.34567 m"),
                "{content}"
            );
        }
    }

    // What is no distance rounds nothing.
    let opened = Document::open(document(cell, path)).expect("the pages");
    let exact = save(&mut opened.editor(), &minifying(false));
    for distance in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let saved = save(&mut opened.editor(), &rounding(distance, false));
        assert!(saved.bytes == exact.bytes, "{distance}");
    }
}

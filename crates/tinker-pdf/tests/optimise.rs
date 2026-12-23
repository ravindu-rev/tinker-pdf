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

use std::collections::BTreeMap;

use tinker_pdf::write::{save, Preset, Saved, Type1Programs};
use tinker_pdf::{
    BilevelCodec, Bitmap, ContinuousCodec, Document, FontEmbedding, FontPolicy, ImageCoding,
    ImageMask, ImageOutcome, ImagePolicy, MeasuredAt, Page, PageImage, RenderOptions, Resampling,
    SubsetOutcome, WriteMode,
};

mod written_support;

mod committed_support;
use committed_support::{committed, Source};

mod render_support;
use render_support::{curvy_font_objects, raw_pdf, raw_stream};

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
        if preset == Preset::Prepress {
            assert_eq!(options.images, ImagePolicy::Keep);
            assert_eq!(options.fonts, FontPolicy::Keep);
            assert_eq!(options.type1, Type1Programs::Keep);
            assert!(!write.object_streams);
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

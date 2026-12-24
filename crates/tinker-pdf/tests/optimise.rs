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
//! from one face are made one, whatever form they are embedded in.

use std::collections::BTreeMap;

use tinker_pdf::subset::ApartReason;
use tinker_pdf::write::{save, Preset, SaveOptions, Saved, Type1Programs};
use tinker_pdf::{
    BilevelCodec, Bitmap, ContinuousCodec, Document, FontEmbedding, FontPolicy, ImageCoding,
    ImageMask, ImageOutcome, ImagePolicy, MeasuredAt, Page, PageImage, RenderOptions, Resampling,
    SubsetOutcome, WriteMode,
};
use tinker_pdf_cos::{CosDocument, ObjRef};
use tinker_pdf_font::{Type1CffRefusal, UnionRefusal};

mod written_support;

mod committed_support;
use committed_support::{committed, Source};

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

        let of = |kind: &str, program: &[u8]| stream(&format!("/Subtype /{kind}"), program);
        let (key, program) = match self {
            Form::Type1 | Form::VerticalType1 => {
                let program = type1(&face, self == Form::VerticalType1);
                ("FontFile", type1_support::font_file(&program))
            }
            Form::Name | Form::Encoding | Form::OwnCffNumber => {
                ("FontFile3", of("Type1C", &face.cff()))
            }
            Form::WrappedName | Form::WrappedNumber => {
                ("FontFile3", of("OpenType", &face.opentype_cff()))
            }
            Form::Cid => {
                let program = face.cid_cff("Adobe", "Japan1", 6, &cids);
                ("FontFile3", of("CIDFontType0C", &program))
            }
            _ => {
                let program = face.truetype();
                let length = format!("/Length1 {}", program.len());
                ("FontFile2", stream(&length, &program))
            }
        };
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

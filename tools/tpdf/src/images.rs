//! `tpdf images`: the images each page draws, listed, and with `--out` their
//! samples written out.
//!
//! A wrapper over [`tinker_pdf::Page::images`] with no logic of its own
//! (ruling 11). The samples are written **as the facade hands them over** —
//! before any colour conversion, `/Decode` unapplied, rows from the top padded
//! to a byte, sixteen-bit values big-endian — and nothing here converts them
//! into a picture format, because doing so would mean evaluating the colour
//! space, and a second answer to what a sample looks like is a second
//! renderer. What a reader needs to interpret the bytes is on the listing
//! line beside each file — the geometry, the depth, the component count, the
//! codec that produced them and the space they are in — and in the files
//! written beside them: the space **whole**, as far as the facade hands it
//! over. A CIE space's parameters are a handful of numbers and go on the
//! listing line; what is bytes goes in a file of its own, wherever in the
//! space it sits — an `/Indexed` palette, and every `ICCBased` profile,
//! whether it is the space, an indexed base, a separation's alternate or
//! another profile's `/Alternate`. A `/Separation` or `/DeviceN` space's tint
//! transform is the one part not written: `ImageSpace` carries the colorants'
//! names and the alternate, not the function between them.
//!
//! Where the page draws an image is on its line too: how many times, and
//! where any placement is drawn other than by the page's own content — in a
//! tiling pattern's cell, a soft mask's group or an annotation's appearance —
//! the path of every placement, in order. A JPEG 2000 image's own opacity
//! channel is named there with its `/SMaskInData`, and written beside the
//! samples as they are written.
//!
//! `--out DIR --files` writes each image instead as the file
//! [`tinker_pdf::Page::image_files`] hands back — a coded image's own bytes
//! as its codec's file, every other image a PNG of its samples — and says
//! under its line each placement's resolution ([`PageImage::resolutions`]),
//! what the file does not carry ([`tinker_pdf::ImageFile::not_carried`]) and
//! why an image has no file ([`tinker_pdf::ImageFileRefusal`]), each as the
//! facade answers it.

use std::path::Path;

use tinker_pdf::{
    Document, ImageFileRefusal, ImageMask, ImagePath, ImageSpace, NotCarried, PageImage,
};

use crate::Options;

/// How deep a colour space description follows `/Alternate` and `/Indexed`
/// bases before it stops.
///
/// 8.6.6.3 forbids an indexed base that is itself indexed or a pattern, and
/// an alternate is a device or CIE space, so a real space is two levels deep.
/// The bound is for a document that says otherwise: a description is not
/// worth a stack.
const SPACE_DEPTH: u32 = 8;

/// Lists the images each page draws and, with `--out DIR`, writes them.
pub(crate) fn images(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    for line in image_lines(options, path, doc)? {
        println!("{line}");
    }
    Ok(())
}

/// What `images` prints, built rather than printed so it can be asserted on.
///
/// Files are named `<stem>-pNNNN-NNN` by page and by the image's position on
/// it: `.raw` for the samples, `-smask.raw` for a soft mask's, `-mask.raw` for
/// a stencil mask's, `-opacity.raw` for a JPEG 2000 image's own opacity
/// channel, and for the space what [`space_files`] names. With `--files`,
/// the one file the facade hands back for the image instead, by the
/// extension its kind takes ([`tinker_pdf::ImageFileKind::extension`]).
pub(crate) fn image_lines(
    options: &Options,
    path: &str,
    doc: &Document,
) -> Result<Vec<String>, String> {
    let stem = Path::new(path)
        .file_stem()
        .map_or_else(|| "image".to_string(), |s| s.to_string_lossy().into_owned());
    if let Some(dir) = options.out.as_deref() {
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {dir}: {e}"))?;
    }

    let mut lines = vec![];
    let mut found = 0usize;
    for index in options.pages(doc) {
        let Some(page) = doc.page(index) else {
            continue;
        };
        let images = page.images();
        crate::sound()?;
        // Every image's file, from one walk of the page, where they are
        // written.
        let files = if options.as_files && options.out.is_some() {
            page.image_files()
        } else {
            Vec::new()
        };
        crate::sound()?;
        for (position, image) in images.iter().enumerate() {
            found += 1;
            lines.push(format!(
                "  page {} #{position} {}",
                index + 1,
                describe(image)
            ));
            if let Some(refused) = &image.refused {
                lines.push(format!("    refused: {refused}"));
            }
            for warning in &image.warnings {
                lines.push(format!("    warning: {warning}"));
            }
            let Some(dir) = options.out.as_deref() else {
                continue;
            };
            let base = format!("{dir}/{stem}-p{:04}-{position:03}", index + 1);
            if options.as_files {
                lines.extend(resolution_lines(image));
                match files.get(position) {
                    Some(Ok(file)) => {
                        for what in &file.not_carried {
                            lines.push(format!("    not carried: {}", not_carried(*what)));
                        }
                        let name = format!("{base}.{}", file.kind.extension());
                        lines.extend(write(&name, &file.bytes)?);
                    }
                    Some(Err(why)) => lines.push(format!("    no file: {}", refusal(why))),
                    // The files are the list's, one each; a second walk that
                    // listed fewer hands back none for the rest.
                    None => lines.push(format!(
                        "    no file: {}",
                        refusal(&ImageFileRefusal::NoSuchImage {
                            position,
                            count: files.len(),
                        })
                    )),
                }
                continue;
            }
            lines.extend(write(&format!("{base}.raw"), &image.samples)?);
            if let Some(space) = &image.color_space {
                for (suffix, bytes) in space_files(space, String::new(), 0) {
                    lines.extend(write(&format!("{base}{suffix}"), bytes)?);
                }
            }
            if let Some(ImageMask::Stencil(mask)) = &image.mask {
                lines.extend(write(&format!("{base}-mask.raw"), &mask.samples)?);
            }
            if let Some(soft) = &image.soft_mask {
                lines.extend(write(&format!("{base}-smask.raw"), &soft.samples)?);
            }
            if let Some(opacity) = &image.opacity {
                lines.extend(write(&format!("{base}-opacity.raw"), &opacity.samples)?);
            }
        }
    }
    lines.insert(0, format!("{path}: {found} images"));
    Ok(lines)
}

/// The parts of a space that are bytes, each with the suffix its file takes:
/// `.icc` for a profile and `-palette.raw` for an `/Indexed` lookup table,
/// after a `-base` or `-alternate` for each step down into the space that
/// reached it.
///
/// So an `ICCBased` image's profile is `.icc`, an indexed image's palette
/// `-palette.raw` and the profile that palette's entries are in `-base.icc`,
/// and a separation's fallback profile `-alternate.icc`. Every family names
/// at most one space inside it, so each path down is a suffix of its own and
/// no two files collide. An empty profile — a stream that would not decode —
/// or an empty palette writes nothing.
fn space_files(space: &ImageSpace, suffix: String, depth: u32) -> Vec<(String, &[u8])> {
    if depth > SPACE_DEPTH {
        return Vec::new();
    }
    let mut files = Vec::new();
    let inner = match space {
        ImageSpace::Icc {
            profile, alternate, ..
        } => {
            if !profile.is_empty() {
                files.push((format!("{suffix}.icc"), profile.as_slice()));
            }
            alternate.as_deref().map(|a| (a, "-alternate"))
        }
        ImageSpace::Indexed { base, lookup, .. } => {
            if !lookup.is_empty() {
                files.push((format!("{suffix}-palette.raw"), lookup.as_slice()));
            }
            Some((base.as_ref(), "-base"))
        }
        ImageSpace::Separation { alternate, .. } | ImageSpace::DeviceN { alternate, .. } => {
            Some((alternate.as_ref(), "-alternate"))
        }
        _ => None,
    };
    if let Some((inner, step)) = inner {
        files.extend(space_files(inner, format!("{suffix}{step}"), depth + 1));
    }
    files
}

/// Each placement's resolution ([`PageImage::resolutions`]), one line each in
/// the order of [`PageImage::placements`], counted from 0 as the images are:
/// samples an inch along the image's own `x` and `y` axes, or none for a
/// placement that has none, an axis drawn degenerate.
fn resolution_lines(image: &PageImage) -> Vec<String> {
    image
        .resolutions
        .iter()
        .enumerate()
        .map(|(at, resolution)| match resolution {
            Some((across, up)) => {
                format!("    placement {at}: {across} \u{d7} {up} samples per inch")
            }
            None => format!("    placement {at}: no resolution"),
        })
        .collect()
}

/// What a file does not carry of its image's dictionary, by the key that
/// says it (`docs/design/image-files.md`).
fn not_carried(what: NotCarried) -> String {
    match what {
        NotCarried::Decode => "/Decode".to_string(),
        NotCarried::ColorSpace => "/ColorSpace".to_string(),
        NotCarried::Calibration => "the /CalGray or /CalRGB calibration".to_string(),
        NotCarried::Mask => "/Mask".to_string(),
        NotCarried::SoftMask => "/SMask".to_string(),
        NotCarried::Matte => "/Matte".to_string(),
        NotCarried::ColorTransform => "/ColorTransform".to_string(),
        NotCarried::SMaskInData => "/SMaskInData".to_string(),
        NotCarried::StencilPaint => "an image mask's paint, the page's fill colour".to_string(),
        // `#[non_exhaustive]`: named by its debug form until this learns
        // its words.
        other => format!("{other:?}"),
    }
}

/// Why the facade hands back no file for an image, in its words.
fn refusal(why: &ImageFileRefusal) -> String {
    match why {
        ImageFileRefusal::NoSuchImage { position, count } => {
            format!("no image at {position} of the page's {count}")
        }
        ImageFileRefusal::Undecoded(reason) => format!("the image did not decode: {reason}"),
        ImageFileRefusal::Fax(reason) => format!("a TIFF cannot state the fax: {reason}"),
        ImageFileRefusal::Jbig2(reason) => format!("no JBIG2 file frames the stream: {reason}"),
        ImageFileRefusal::Space(family) => {
            format!("a PNG cannot carry /{family} without converting it")
        }
        ImageFileRefusal::Png(reason) => format!("no PNG describes the samples: {reason}"),
        other => format!("{other:?}"),
    }
}

/// Writes one file and says so.
fn write(file: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    std::fs::write(file, bytes).map_err(|e| format!("writing {file}: {e}"))?;
    Ok(vec![format!("    wrote {file} ({} bytes)", bytes.len())])
}

/// One image on one line: what it is called, its geometry and depth, the
/// codec and space its samples are in, and how it is masked and drawn.
pub(crate) fn describe(image: &PageImage) -> String {
    let name = match (image.reference, image.name.is_empty()) {
        (Some(r), false) => format!("/{} ({} {} R)", lossy(&image.name), r.num, r.gen),
        (Some(r), true) => format!("({} {} R)", r.num, r.gen),
        (None, _) => "inline".to_string(),
    };
    let space = match &image.color_space {
        Some(space) => space_name(space, 0),
        None if image.stencil => "a stencil mask".to_string(),
        None => "the space its codestream names".to_string(),
    };
    let mut text = format!(
        "{name} {}x{}, {} bits x {}, {:?}, {space}",
        image.width, image.height, image.bits_per_component, image.components, image.codec
    );
    if !image.decode.is_empty() {
        let pairs: Vec<String> = image
            .decode
            .iter()
            .map(|(min, max)| format!("{min} {max}"))
            .collect();
        text.push_str(&format!(", /Decode [{}]", pairs.join(" ")));
    }
    match &image.mask {
        Some(ImageMask::ColorKey(ranges)) => {
            let pairs: Vec<String> = ranges
                .iter()
                .map(|(min, max)| format!("{min} {max}"))
                .collect();
            text.push_str(&format!(", colour key [{}]", pairs.join(" ")));
        }
        Some(ImageMask::Stencil(mask)) => {
            text.push_str(&format!(", stencil mask {}x{}", mask.width, mask.height));
        }
        Some(_) => text.push_str(", a mask"),
        None => {}
    }
    if let Some(soft) = &image.soft_mask {
        text.push_str(&format!(
            ", soft mask {}x{} at {} bits",
            soft.width, soft.height, soft.bits_per_component
        ));
    }
    if let Some(opacity) = &image.opacity {
        text.push_str(if opacity.premultiplied {
            ", a premultiplied opacity channel"
        } else {
            ", an opacity channel"
        });
        match opacity.smask_in_data {
            Some(value) => text.push_str(&format!(", /SMaskInData {value}")),
            None => text.push_str(", no /SMaskInData"),
        }
    }
    let times = image.placements.len();
    text.push_str(&format!(
        ", drawn {times} {}",
        if times == 1 { "time" } else { "times" }
    ));
    // Drawn by the page's own content alone, the line reads as it always
    // has; drawn anywhere else, it names every placement's path, in order.
    if image.paths.iter().any(|path| *path != ImagePath::Content) {
        let paths: Vec<String> = image.paths.iter().map(path_name).collect();
        text.push_str(&format!(": {}", paths.join("; ")));
    }
    text
}

/// What drew one placement ([`PageImage::paths`]), as the listing line names
/// it: the page, a tiling pattern's cell with the pattern's steps, a soft
/// mask's group, or an annotation by its position in `/Annots`.
fn path_name(path: &ImagePath) -> String {
    match path {
        ImagePath::Content => "on the page".to_string(),
        ImagePath::TilingCell {
            pattern,
            xstep,
            ystep,
        } => format!(
            "in a cell of pattern ({} {} R), /XStep {xstep} /YStep {ystep}",
            pattern.num, pattern.gen
        ),
        ImagePath::SoftMask { group } => {
            format!("in the soft mask group ({} {} R)", group.num, group.gen)
        }
        ImagePath::Annotation { index } => format!("in annotation {index}"),
        // `#[non_exhaustive]`: a path the facade learns to name later is
        // named by its debug form until this learns its words.
        other => format!("{other:?}"),
    }
}

/// A colour space named as 8.6 names it, with what tells two of one family
/// apart — the profile's size, the palette's length, the colorants.
fn space_name(space: &ImageSpace, depth: u32) -> String {
    if depth > SPACE_DEPTH {
        return "...".to_string();
    }
    let inner = |space: &ImageSpace| space_name(space, depth + 1);
    match space {
        ImageSpace::DeviceGray => "DeviceGray".to_string(),
        ImageSpace::DeviceRgb => "DeviceRGB".to_string(),
        ImageSpace::DeviceCmyk => "DeviceCMYK".to_string(),
        // 8.6.5: a CIE space is its parameters, few enough to print in the
        // dictionary's own spelling.
        ImageSpace::CalGray { white, gamma } => {
            format!("CalGray /WhitePoint {} /Gamma {gamma}", numbers(white))
        }
        ImageSpace::CalRgb {
            white,
            gamma,
            matrix,
        } => format!(
            "CalRGB /WhitePoint {} /Gamma {} /Matrix {}",
            numbers(white),
            numbers(gamma),
            numbers(matrix)
        ),
        ImageSpace::Lab { white, range } => format!(
            "Lab /WhitePoint {} /Range {}",
            numbers(white),
            numbers(range)
        ),
        ImageSpace::Icc {
            components,
            profile,
            alternate,
        } => {
            let mut text = format!("ICCBased /N {components}, a {}-byte profile", profile.len());
            if let Some(alternate) = alternate {
                text.push_str(&format!(", alternate {}", inner(alternate)));
            }
            text
        }
        ImageSpace::Indexed { base, high, lookup } => {
            format!(
                "Indexed over {}, {} entries, a {}-byte palette",
                inner(base),
                u32::from(*high) + 1,
                lookup.len()
            )
        }
        ImageSpace::Separation {
            colorant,
            alternate,
        } => format!("Separation /{} over {}", lossy(colorant), inner(alternate)),
        ImageSpace::DeviceN {
            colorants,
            alternate,
        } => {
            let names: Vec<String> = colorants.iter().map(|c| format!("/{}", lossy(c))).collect();
            format!("DeviceN [{}] over {}", names.join(" "), inner(alternate))
        }
        ImageSpace::Unreadable { family } => format!("an unreadable space /{}", lossy(family)),
        // `#[non_exhaustive]`: a family the facade learns to describe later
        // is named by its debug form until this learns its words.
        other => format!("{other:?}"),
    }
}

/// Numbers as a PDF array spells them: `[0.9505 1 1.089]`.
fn numbers(values: &[f64]) -> String {
    let spelled: Vec<String> = values.iter().map(f64::to_string).collect();
    format!("[{}]", spelled.join(" "))
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf::{
        CompressedImage, DeviceSpace, DocumentBuilder, ImageColorSpace, ImageData, SoftMask,
    };

    fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("tpdf-images-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        dir.to_string_lossy().replace('\\', "/")
    }

    fn parse(args: &[&str]) -> Options {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        Options::parse(&args).expect("the arguments parse")
    }

    const RGB: &[u8] = &[
        255, 0, 0, 0, 255, 0, 0, 0, 255, 9, 8, 7, 1, 2, 3, 250, 251, 252,
    ];
    const GREY: &[u8] = &[0, 64, 128, 255];
    const PALETTE: &[u8] = &[0, 0, 0, 255, 255, 255];
    const INDICES: &[u8] = &[0b1010_0000, 0b0101_0000];
    const ALPHA: &[u8] = &[255, 128, 64, 0];
    /// A profile's bytes. Nothing reads inside it here: the listing reports
    /// its size and `--out` writes it, which is all the test asks.
    const PROFILE: &[u8] = b"not a real ICC profile";
    const TONES: &[u8] = &[10, 20];

    /// Two pages: an RGB image drawn twice and a grey one on the first, and
    /// on the second an indexed one-bit image with a soft mask and a
    /// one-component ICC-based image. Built from known arrays, so the right
    /// answer is the array (ruling 13).
    fn document() -> Document {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Rgb8 {
                width: 3,
                height: 2,
                data: RGB
            }
        ));
        assert!(builder.add_image(
            b"Im1",
            &ImageData::Gray8 {
                width: 2,
                height: 2,
                data: GREY
            }
        ));
        assert!(builder.add_image(
            b"Im2",
            &ImageData::Compressed(CompressedImage {
                width: 4,
                height: 2,
                bits_per_component: 1,
                color_space: ImageColorSpace::Indexed {
                    base: DeviceSpace::Rgb,
                    lookup: PALETTE,
                },
                filter: None,
                data: INDICES,
                color_key_mask: None,
                soft_mask: Some(SoftMask {
                    width: 2,
                    height: 2,
                    bits_per_component: 8,
                    filter: None,
                    data: ALPHA,
                }),
            })
        ));
        builder.add_page(100.0, 100.0, |page| {
            page.image(b"Im0", 0.0, 0.0, 30.0, 20.0);
            page.image(b"Im1", 40.0, 0.0, 20.0, 20.0);
            page.image(b"Im0", 0.0, 50.0, 30.0, 20.0);
        });
        assert!(builder.add_icc_color_space(b"CS0", PROFILE, 1));
        assert!(builder.add_image(
            b"Im3",
            &ImageData::Compressed(CompressedImage {
                width: 2,
                height: 1,
                bits_per_component: 8,
                color_space: ImageColorSpace::Icc {
                    resource: b"CS0",
                    components: 1,
                },
                filter: None,
                data: TONES,
                color_key_mask: None,
                soft_mask: None,
            })
        ));
        builder.add_page(100.0, 100.0, |page| {
            page.image(b"Im2", 0.0, 0.0, 40.0, 20.0);
            page.image(b"Im3", 50.0, 0.0, 20.0, 10.0);
        });
        let bytes = builder.finish();
        crate::written_support::authored("a page of every kind of image", &bytes);
        Document::open(bytes).expect("the built document opens")
    }

    /// The listing names each image once with its geometry, depth, codec and
    /// space, and `--out` writes exactly the samples the document holds.
    #[test]
    fn each_image_is_listed_and_its_samples_written_as_the_facade_hands_them() {
        let dir = scratch("listing");
        let doc = document();
        let lines =
            image_lines(&parse(&["doc.pdf", "--out", &dir]), "doc.pdf", &doc).expect("lists");
        let text = lines.join("\n");
        assert_eq!(lines[0], "doc.pdf: 4 images", "{text}");
        assert!(
            text.contains("page 1 #0 /Im0") && text.contains("3x2, 8 bits x 3, Stream, DeviceRGB"),
            "{text}"
        );
        assert!(
            text.contains("drawn 2 times"),
            "an image drawn twice is listed once: {text}"
        );
        assert!(
            text.contains("page 1 #1 /Im1") && text.contains("DeviceGray"),
            "{text}"
        );
        assert!(
            text.contains("page 2 #0 /Im2")
                && text.contains(
                    "4x2, 1 bits x 1, Stream, Indexed over DeviceRGB, 2 entries, a 6-byte palette"
                )
                && text.contains("soft mask 2x2 at 8 bits"),
            "{text}"
        );
        assert!(
            text.contains("page 2 #1 /Im3")
                && text.contains(&format!(
                    "2x1, 8 bits x 1, Stream, ICCBased /N 1, a {}-byte profile, drawn 1 time",
                    PROFILE.len()
                )),
            "{text}"
        );

        let read = |name: &str| std::fs::read(format!("{dir}/{name}")).expect(name);
        assert_eq!(read("doc-p0001-000.raw"), RGB);
        assert_eq!(read("doc-p0001-001.raw"), GREY);
        assert_eq!(read("doc-p0002-000.raw"), INDICES, "indices, not colours");
        assert_eq!(
            read("doc-p0002-000-palette.raw"),
            PALETTE,
            "and beside them the colours they index"
        );
        assert_eq!(read("doc-p0002-000-smask.raw"), ALPHA);
        assert_eq!(read("doc-p0002-001.raw"), TONES);
        assert_eq!(
            read("doc-p0002-001.icc"),
            PROFILE,
            "the space, beside its samples"
        );
        let written = std::fs::read_dir(&dir).expect("the directory").count();
        assert_eq!(
            written, 7,
            "one file a sample array, palette or profile, and nothing else"
        );
    }

    /// `--page` and `--pages` choose the pages, as they do for `text`; with
    /// no `--out` nothing is written.
    #[test]
    fn the_page_flags_choose_the_pages_and_no_out_writes_nothing() {
        let doc = document();
        let lines =
            image_lines(&parse(&["doc.pdf", "--page", "2"]), "doc.pdf", &doc).expect("lists");
        assert_eq!(lines[0], "doc.pdf: 2 images");
        assert!(lines.iter().all(|l| !l.contains("wrote")), "{lines:?}");
        let lines =
            image_lines(&parse(&["doc.pdf", "--pages", "1-2"]), "doc.pdf", &doc).expect("lists");
        assert_eq!(lines[0], "doc.pdf: 4 images");
    }

    /// One page over hand-written objects, for what `DocumentBuilder` does not
    /// write: `resources` is the page's `/XObject` dictionary's body, the
    /// content draws each name in `names` once, and `objects` follow the
    /// catalog, the page tree, the page and its content, which are 1 to 4.
    fn written(names: &[&str], resources: &str, objects: &[u8]) -> Document {
        let content: String = names
            .iter()
            .enumerate()
            .map(|(at, name)| format!("q 10 0 0 10 {} 0 cm /{name} Do Q ", 10 * at))
            .collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.extend_from_slice(
            format!(
                "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100]\n\
                 /Resources << /XObject << {resources} >> >> /Contents 4 0 R >>\nendobj\n\
                 4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
                content.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(objects);
        out.extend_from_slice(b"trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        Document::open(out).expect("the written document opens")
    }

    /// An image XObject `number` with `dict` beside the geometry and `data`
    /// as its unfiltered samples.
    fn image_object(number: u32, dict: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "{number} 0 obj\n<< /Type /XObject /Subtype /Image {dict} /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out
    }

    /// A stream object `number` with `dict` and `data`: a profile here.
    fn stream_object(number: u32, dict: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "{number} 0 obj\n<< {dict} /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out
    }

    const UNDER_THE_PALETTE: &[u8] = b"the profile an indexed image's palette is in";
    const UNDER_THE_TINT: &[u8] = b"the profile a separation falls back to";
    const OUTER: &[u8] = b"an ICC-based image's own profile";
    const ITS_ALTERNATE: &[u8] = b"the profile its /Alternate names";
    const TWO_COLOURS: &[u8] = &[255, 0, 0, 0, 255, 0];

    /// **The space is written out whole**, not only a top-level profile: a
    /// palette beside its indices, a profile wherever in the space it sits —
    /// under an `/Indexed` base, a `/Separation`'s alternate, an `ICCBased`
    /// space's own `/Alternate` — and a CIE space's parameters on the listing
    /// line. Every number and every byte is one this test wrote.
    #[test]
    fn every_part_of_the_space_is_written_beside_the_samples() {
        let dir = scratch("spaces");
        let white = "/WhitePoint [0.875 1 1.125]";
        let mut objects = Vec::new();
        objects.extend(image_object(
            5,
            &format!(
                "/Width 2 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace [/CalGray << {white} /Gamma 2.25 >>]"
            ),
            &[1, 2],
        ));
        objects.extend(image_object(
            6,
            &format!(
                "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace [/CalRGB << {white} \
                 /Gamma [1.75 2 2.5] /Matrix [0.5 0.25 0.125 0.25 0.5 0.125 0.125 0.25 0.5] >>]"
            ),
            &[3, 4, 5],
        ));
        objects.extend(image_object(
            7,
            &format!(
                "/Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace [/Lab << {white} /Range [-128 127 -64 63] >>]"
            ),
            &[6, 7, 8],
        ));
        objects.extend(image_object(
            8,
            "/Width 2 /Height 1 /BitsPerComponent 8 \
             /ColorSpace [/Indexed [/ICCBased 20 0 R] 1 <FF000000FF00>]",
            &[0, 1],
        ));
        objects.extend(image_object(
            9,
            "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace [/Separation /Gold \
             [/ICCBased 21 0 R] << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [1 1 0] /N 1 >>]",
            &[9],
        ));
        objects.extend(image_object(
            10,
            "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace [/ICCBased 22 0 R]",
            &[10],
        ));
        objects.extend(stream_object(20, "/N 3", UNDER_THE_PALETTE));
        objects.extend(stream_object(21, "/N 3", UNDER_THE_TINT));
        objects.extend(stream_object(
            22,
            "/N 1 /Alternate [/ICCBased 23 0 R]",
            OUTER,
        ));
        objects.extend(stream_object(23, "/N 1", ITS_ALTERNATE));
        let doc = written(
            &["Im0", "Im1", "Im2", "Im3", "Im4", "Im5"],
            "/Im0 5 0 R /Im1 6 0 R /Im2 7 0 R /Im3 8 0 R /Im4 9 0 R /Im5 10 0 R",
            &objects,
        );

        let lines =
            image_lines(&parse(&["doc.pdf", "--out", &dir]), "doc.pdf", &doc).expect("lists");
        let text = lines.join("\n");
        assert_eq!(lines[0], "doc.pdf: 6 images", "{text}");
        for described in [
            "/Im0 (5 0 R) 2x1, 8 bits x 1, Stream, \
             CalGray /WhitePoint [0.875 1 1.125] /Gamma 2.25,",
            "/Im1 (6 0 R) 1x1, 8 bits x 3, Stream, CalRGB /WhitePoint [0.875 1 1.125] \
             /Gamma [1.75 2 2.5] /Matrix [0.5 0.25 0.125 0.25 0.5 0.125 0.125 0.25 0.5],",
            "/Im2 (7 0 R) 1x1, 8 bits x 3, Stream, \
             Lab /WhitePoint [0.875 1 1.125] /Range [-128 127 -64 63],",
            &format!(
                "/Im3 (8 0 R) 2x1, 8 bits x 1, Stream, Indexed over ICCBased /N 3, \
                 a {}-byte profile, 2 entries, a 6-byte palette,",
                UNDER_THE_PALETTE.len()
            ),
            &format!(
                "/Im4 (9 0 R) 1x1, 8 bits x 1, Stream, Separation /Gold over ICCBased /N 3, \
                 a {}-byte profile,",
                UNDER_THE_TINT.len()
            ),
            &format!(
                "/Im5 (10 0 R) 1x1, 8 bits x 1, Stream, ICCBased /N 1, a {}-byte profile, \
                 alternate ICCBased /N 1, a {}-byte profile,",
                OUTER.len(),
                ITS_ALTERNATE.len()
            ),
        ] {
            assert!(text.contains(described), "{described}\n{text}");
        }

        let read = |name: &str| std::fs::read(format!("{dir}/{name}")).expect(name);
        assert_eq!(read("doc-p0001-000.raw"), [1, 2]);
        assert_eq!(read("doc-p0001-001.raw"), [3, 4, 5]);
        assert_eq!(read("doc-p0001-002.raw"), [6, 7, 8]);
        assert_eq!(read("doc-p0001-003.raw"), [0, 1], "indices");
        assert_eq!(
            read("doc-p0001-003-palette.raw"),
            TWO_COLOURS,
            "and the colours they index"
        );
        assert_eq!(
            read("doc-p0001-003-base.icc"),
            UNDER_THE_PALETTE,
            "and the space those colours are in"
        );
        assert_eq!(read("doc-p0001-004.raw"), [9]);
        assert_eq!(read("doc-p0001-004-alternate.icc"), UNDER_THE_TINT);
        assert_eq!(read("doc-p0001-005.raw"), [10]);
        assert_eq!(read("doc-p0001-005.icc"), OUTER);
        assert_eq!(read("doc-p0001-005-alternate.icc"), ITS_ALTERNATE);
        let written = std::fs::read_dir(&dir).expect("the directory").count();
        assert_eq!(written, 11, "six sample arrays, a palette, four profiles");
    }

    /// A stencil mask's samples are its own, written beside the image's; an
    /// image that will not decode says why; one decoded with a leniency says
    /// what was forgiven (ruling 10).
    #[test]
    fn a_stencil_mask_a_refusal_and_a_leniency_are_each_reported() {
        let dir = scratch("masks");
        // `page_images.rs`'s damaged fax: one good row, then a code T.4 does
        // not have, replicated from the row above.
        let fax = [0b0010_0110, 0b1010_1111, 0b1000_0000, 0b1000_0000];
        let mut objects = Vec::new();
        objects.extend(image_object(
            5,
            "/Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Mask 8 0 R",
            &[11, 12],
        ));
        objects.extend(image_object(
            6,
            "/Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /DCTDecode",
            b"not a JPEG",
        ));
        objects.extend(image_object(
            7,
            "/Width 8 /Height 4 /BitsPerComponent 1 /ColorSpace /DeviceGray \
             /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 8 /Rows 4 >>",
            &fax,
        ));
        objects.extend(image_object(
            8,
            "/Width 8 /Height 1 /BitsPerComponent 1 /ImageMask true",
            &[0b1010_0101],
        ));
        let doc = written(
            &["Im0", "Im1", "Im2"],
            "/Im0 5 0 R /Im1 6 0 R /Im2 7 0 R",
            &objects,
        );

        let lines =
            image_lines(&parse(&["doc.pdf", "--out", &dir]), "doc.pdf", &doc).expect("lists");
        let text = lines.join("\n");
        let at = |prefix: &str| {
            lines
                .iter()
                .position(|l| l.starts_with(prefix))
                .unwrap_or_else(|| panic!("{prefix}\n{text}"))
        };
        assert!(
            lines[at("  page 1 #0 /Im0")].contains("stencil mask 8x1"),
            "{text}"
        );
        let refused = at("  page 1 #1 /Im1");
        assert!(
            lines[refused + 1].starts_with("    refused: "),
            "the refusal is under its image: {text}"
        );
        let forgiven = at("  page 1 #2 /Im2");
        assert!(
            lines[forgiven + 1].starts_with("    warning: "),
            "the leniency is under its image: {text}"
        );

        let read = |name: &str| std::fs::read(format!("{dir}/{name}")).expect(name);
        assert_eq!(read("doc-p0001-000.raw"), [11, 12]);
        assert_eq!(
            read("doc-p0001-000-mask.raw"),
            [0b1010_0101],
            "the mask's samples, not the image's"
        );
        assert_eq!(
            read("doc-p0001-002.raw").len(),
            4,
            "every row, one replicated"
        );
    }

    /// A page with no images says so rather than printing nothing.
    #[test]
    fn a_document_with_no_images_counts_none() {
        let path = format!(
            "{}/../../testdata/simple-text.pdf",
            env!("CARGO_MANIFEST_DIR")
        );
        let doc = Document::open(std::fs::read(&path).expect("the fixture")).expect("it opens");
        let lines = image_lines(&parse(&[&path]), &path, &doc).expect("lists");
        assert_eq!(lines, vec![format!("{path}: 0 images")]);
    }

    /// One page over hand-written objects: its dictionary carries `entries`
    /// beside `/Contents`, its content is `content`, and `objects` follow the
    /// catalog, the page tree, the page and its content, which are 1 to 4.
    fn page_of(entries: &str, content: &[u8], objects: &[u8]) -> Document {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.extend_from_slice(
            format!(
                "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] {entries} \
                 /Contents 4 0 R >>\nendobj\n4 0 obj\n<< /Length {} >>\nstream\n",
                content.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(content);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out.extend_from_slice(objects);
        out.extend_from_slice(b"trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        Document::open(out).expect("the written document opens")
    }

    /// One JP2 box: `LBox`, `TBox`, contents (T.800 I.4).
    fn jp2_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(body.len() + 8)
            .expect("a small box")
            .to_be_bytes()
            .to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// The opacity T.800 J.10's nine samples read through [`jpx_opacity`]'s
    /// palette: 101, 103, 104, 105, 96, 97, 96, 102 and 109 (J.10.5), each
    /// three times over, modulo 256.
    const J10_OPACITY: [u8; 9] = [47, 53, 56, 59, 32, 35, 32, 50, 71];

    /// T.800 J.10's 1 by 9 codestream — the filters crate's committed
    /// `annex-j10.j2c` — in a JP2 whose four-column `pclr` maps its one
    /// component through 256 entries, entry `i` being `(i, 255 − i, i / 2,
    /// 3i mod 256)`, and whose `cdef` types the fourth channel opacity
    /// (I.5.3.4 to I.5.3.6).
    fn jpx_opacity() -> Vec<u8> {
        let codestream = std::fs::read(format!(
            "{}/../../crates/tinker-pdf-filters/tests/jpx/annex-j10.j2c",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("the codestream");
        let mut pclr = vec![0x01, 0x00, 4, 7, 7, 7, 7]; // NE = 256, NPC = 4, 8-bit unsigned
        for i in 0..=255u8 {
            pclr.extend_from_slice(&[i, 255 - i, i / 2, i.wrapping_mul(3)]);
        }
        let cmap: Vec<u8> = (0..4u8).flat_map(|column| [0, 0, 1, column]).collect();
        let mut cdef = 4u16.to_be_bytes().to_vec();
        for (channel, kind, association) in [(0u16, 0u16, 1u16), (1, 0, 2), (2, 0, 3), (3, 1, 0)] {
            for field in [channel, kind, association] {
                cdef.extend_from_slice(&field.to_be_bytes());
            }
        }
        let mut ihdr = 9u32.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[0, 1, 7, 7, 0, 0]);
        let mut header = jp2_box(b"ihdr", &ihdr);
        header.extend(jp2_box(b"colr", &[1, 0, 0, 0, 0, 0, 16])); // EnumCS 16, sRGB
        header.extend(jp2_box(b"pclr", &pclr));
        header.extend(jp2_box(b"cmap", &cmap));
        header.extend(jp2_box(b"cdef", &cdef));
        let mut file = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
        file.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
        file.extend(jp2_box(b"jp2h", &header));
        file.extend(jp2_box(b"jp2c", &codestream));
        file
    }

    /// **Every placement's path and the opacity channel are listed**
    /// (FT-28.5): one image the page draws, a tiling pattern's cell draws, a
    /// soft mask's group draws and an annotation's appearance draws is one
    /// entry whose line names the four paths in the order drawn; a JPEG 2000
    /// image whose `cdef` types an opacity channel names it with its
    /// `/SMaskInData`, its line, drawn by the page alone, reading as a line
    /// always has; and `--out` writes the channel as `-opacity.raw`, equal to
    /// `PageImage::opacity`'s samples and to J.10's samples read through the
    /// palette's fourth column.
    #[test]
    fn every_placement_path_and_the_opacity_channel_are_listed() {
        let dir = scratch("paths");
        let mut objects = image_object(
            5,
            "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray",
            &[0x40],
        );
        objects.extend(stream_object(
            6,
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
             /XStep 10 /YStep 12 /Resources << /XObject << /Im0 5 0 R >> >>",
            b"q 5 0 0 5 0 0 cm /Im0 Do Q",
        ));
        objects.extend_from_slice(
            b"7 0 obj\n<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 8 0 R >> >>\n\
              endobj\n",
        );
        objects.extend(stream_object(
            8,
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] \
             /Group << /S /Transparency /CS /DeviceGray >> \
             /Resources << /XObject << /Im0 5 0 R >> >>",
            b"q 4 0 0 4 0 0 cm /Im0 Do Q",
        ));
        objects.extend_from_slice(
            b"9 0 obj\n<< /Type /Annot /Subtype /Stamp /Rect [100 100 110 110] \
              /AP << /N 10 0 R >> >>\nendobj\n",
        );
        objects.extend(stream_object(
            10,
            "/Type /XObject /Subtype /Form /BBox [0 0 1 1] \
             /Resources << /XObject << /Im0 5 0 R >> >>",
            b"/Im0 Do",
        ));
        objects.extend(image_object(
            11,
            "/Width 1 /Height 9 /Filter /JPXDecode /SMaskInData 1",
            &jpx_opacity(),
        ));
        let doc = page_of(
            "/Resources << /XObject << /Im0 5 0 R /Jp 11 0 R >> /Pattern << /P0 6 0 R >> \
             /ExtGState << /GS0 7 0 R >> >> /Annots [9 0 R]",
            b"q 10 0 0 10 0 0 cm /Im0 Do Q\n\
              /Pattern cs /P0 scn 0 0 50 50 re f\n\
              q /GS0 gs Q\n\
              q 1 0 0 9 150 0 cm /Jp Do Q",
            &objects,
        );

        let lines =
            image_lines(&parse(&["doc.pdf", "--out", &dir]), "doc.pdf", &doc).expect("lists");
        let text = lines.join("\n");
        assert_eq!(
            lines[0], "doc.pdf: 2 images",
            "one entry for four paths: {text}"
        );
        assert_eq!(
            lines[1],
            "  page 1 #0 /Im0 (5 0 R) 1x1, 8 bits x 1, Stream, DeviceGray, drawn 4 times: \
             on the page; in a cell of pattern (6 0 R), /XStep 10 /YStep 12; \
             in the soft mask group (8 0 R); in annotation 0",
            "{text}"
        );
        assert_eq!(
            lines[3],
            "  page 1 #1 /Jp (11 0 R) 1x9, 8 bits x 3, Jpx, the space its codestream names, \
             an opacity channel, /SMaskInData 1, drawn 1 time",
            "drawn by the page alone, the line ends as it always has: {text}"
        );

        let page = doc.page(0).expect("a page");
        let images = page.images();
        let opacity = images[1].opacity.as_ref().expect("cdef types an opacity");
        let read = |name: &str| std::fs::read(format!("{dir}/{name}")).expect(name);
        assert_eq!(read("doc-p0001-001-opacity.raw"), opacity.samples);
        assert_eq!(opacity.samples, J10_OPACITY, "the palette's fourth column");
        assert_eq!(read("doc-p0001-000.raw"), [0x40]);
        assert_eq!(read("doc-p0001-001.raw"), images[1].samples);
        let written = std::fs::read_dir(&dir).expect("the directory").count();
        assert_eq!(written, 3, "two sample arrays and one opacity channel");
    }

    /// The lines `--files` puts under image `position` of `page`'s list,
    /// from `lines`: everything after its line until the next image's.
    fn under(lines: &[String], page: u32, position: usize) -> &[String] {
        let head = format!("  page {page} #{position} ");
        let at = lines
            .iter()
            .position(|line| line.starts_with(&head))
            .unwrap_or_else(|| panic!("{head}\n{}", lines.join("\n")));
        let end = lines[at + 1..]
            .iter()
            .position(|line| line.starts_with("  page "))
            .map_or(lines.len(), |next| at + 1 + next);
        &lines[at + 1..end]
    }

    /// Each placement's resolution as `--files` prints it, from the facade's
    /// own numbers.
    fn placements_of(image: &PageImage) -> Vec<String> {
        image
            .resolutions
            .iter()
            .enumerate()
            .map(|(at, resolution)| match resolution {
                Some((across, up)) => {
                    format!("    placement {at}: {across} \u{d7} {up} samples per inch")
                }
                None => format!("    placement {at}: no resolution"),
            })
            .collect()
    }

    /// **Each image is written as a file a reader opens** (FT-29.8): with
    /// `--out DIR --files`, every image of the built document comes out as
    /// `<stem>-pNNNN-NNN.<extension>`, the bytes `Page::image_files` hands
    /// back and nothing else in the directory — here four PNGs, the indexed
    /// one naming the soft mask of another size it does not carry — and a
    /// hand-written page's damaged fax as the TIFF the facade wraps it in,
    /// beside a CMYK image and a JPEG that will not decode, each named under
    /// its line as the image the facade hands back no file for. Every image
    /// line carries each placement's resolution, the facade's
    /// `PageImage::resolutions` — 3 samples over 30 points and 2 over 20 are
    /// 7.2 an inch — before what it names of the file. `--files` with
    /// nowhere to write is refused.
    #[test]
    fn each_image_is_written_as_a_file_a_reader_opens() {
        let dir = scratch("files");
        let doc = document();
        let lines = image_lines(
            &parse(&["doc.pdf", "--out", &dir, "--files"]),
            "doc.pdf",
            &doc,
        )
        .expect("lists");
        let text = lines.join("\n");
        assert_eq!(lines[0], "doc.pdf: 4 images", "{text}");
        let read = |name: &str| std::fs::read(format!("{dir}/{name}")).expect(name);
        for (index, count) in [(0u32, 2usize), (1, 2)] {
            let page = doc.page(index).expect("a page");
            let images = page.images();
            let files = page.image_files();
            assert_eq!(images.len(), count);
            for (position, (image, file)) in images.iter().zip(&files).enumerate() {
                let file = file.as_ref().expect("every built image has a file");
                assert_eq!(file.kind, tinker_pdf::ImageFileKind::Png, "{text}");
                let name = format!("doc-p{:04}-{position:03}.png", index + 1);
                assert_eq!(read(&name), file.bytes, "{name}: the facade's bytes");
                let below = under(&lines, index + 1, position);
                let placements = placements_of(image);
                assert_eq!(
                    below[..placements.len()],
                    placements[..],
                    "{name}: the resolutions first\n{text}"
                );
                assert!(
                    placements
                        .iter()
                        .all(|line| line.ends_with(": 7.2 \u{d7} 7.2 samples per inch")),
                    "{name}: {placements:?}"
                );
                let carried: Vec<String> = file
                    .not_carried
                    .iter()
                    .map(|what| format!("    not carried: {}", not_carried(*what)))
                    .collect();
                assert_eq!(
                    below[placements.len()..placements.len() + carried.len()],
                    carried[..],
                    "{name}\n{text}"
                );
                assert!(
                    below[placements.len() + carried.len()].starts_with(&format!(
                        "    wrote {dir}/{name} ({} bytes)",
                        file.bytes.len()
                    )),
                    "{name}\n{text}"
                );
            }
        }
        assert_eq!(
            placements_of(&doc.page(0).expect("a page").images()[0]).len(),
            2,
            "an image drawn twice has two resolutions"
        );
        assert_eq!(
            under(&lines, 2, 0)[1],
            "    not carried: /SMask",
            "the indexed image's soft mask is another size: {text}"
        );
        let in_dir = std::fs::read_dir(&dir).expect("the directory").count();
        assert_eq!(in_dir, 4, "one file an image, and nothing raw: {text}");

        // `page_images.rs`'s damaged fax, a CMYK image and a JPEG that is
        // not one.
        let dir = scratch("refused-files");
        let fax = [0b0010_0110, 0b1010_1111, 0b1000_0000, 0b1000_0000];
        let mut objects = Vec::new();
        objects.extend(image_object(
            5,
            "/Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceCMYK",
            &[1, 2, 3, 4],
        ));
        objects.extend(image_object(
            6,
            "/Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /DCTDecode",
            b"not a JPEG",
        ));
        objects.extend(image_object(
            7,
            "/Width 8 /Height 4 /BitsPerComponent 1 /ColorSpace /DeviceGray \
             /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 8 /Rows 4 >>",
            &fax,
        ));
        let doc = written(
            &["Im0", "Im1", "Im2"],
            "/Im0 5 0 R /Im1 6 0 R /Im2 7 0 R",
            &objects,
        );
        let lines = image_lines(
            &parse(&["doc.pdf", "--out", &dir, "--files"]),
            "doc.pdf",
            &doc,
        )
        .expect("lists");
        let text = lines.join("\n");
        let page = doc.page(0).expect("a page");
        let images = page.images();
        let files = page.image_files();
        assert_eq!(
            under(&lines, 1, 0),
            [
                "    placement 0: 7.2 \u{d7} 7.2 samples per inch".to_string(),
                "    no file: a PNG cannot carry /DeviceCMYK without converting it".to_string(),
            ],
            "{text}"
        );
        let Err(tinker_pdf::ImageFileRefusal::Undecoded(why)) = &files[1] else {
            panic!("{:?}", files[1]);
        };
        assert_eq!(
            under(&lines, 1, 1),
            [
                format!(
                    "    refused: {}",
                    images[1].refused.as_deref().unwrap_or("")
                ),
                "    placement 0: 14.4 \u{d7} 14.4 samples per inch".to_string(),
                format!("    no file: the image did not decode: {why}"),
            ],
            "the listing's refusal, then the file's: {text}"
        );
        let tiff = files[2].as_ref().expect("the fax is wrapped");
        assert_eq!(tiff.kind, tinker_pdf::ImageFileKind::Tiff);
        let below = under(&lines, 1, 2);
        assert!(below[0].starts_with("    warning: "), "{text}");
        assert_eq!(
            below[1], "    placement 0: 57.6 \u{d7} 28.8 samples per inch",
            "{text}"
        );
        assert_eq!(read_in(&dir, "doc-p0001-002.tif"), tiff.bytes);
        let in_dir = std::fs::read_dir(&dir).expect("the directory").count();
        assert_eq!(in_dir, 1, "the TIFF alone: {text}");

        let refused = Options::parse(&["doc.pdf".to_string(), "--files".to_string()]);
        assert!(refused.is_err(), "--files with nowhere to write");
    }

    /// `name`'s bytes in `dir`.
    fn read_in(dir: &str, name: &str) -> Vec<u8> {
        std::fs::read(format!("{dir}/{name}")).expect(name)
    }
}

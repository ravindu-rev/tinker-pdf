//! A page that is one image of what it looks like, and nothing else.
//!
//! A redaction takes out what is under its rectangles and leaves the rest of a page as that
//! is: text, paths and images, each with all that a file can have to say of it. Where nothing
//! of a page is to be left but what can be seen of it, the page is drawn once, and the image
//! that comes of it is its content from then on. What else the page had is not in there,
//! whether anything reads it or not.
//!
//! The image has a sample for each pixel that was drawn and stands where those did, so the
//! page drawn at the same resolution again looks the same to the last of them.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use tinker_pdf_content::{write_operation, Matrix, Token};
use tinker_pdf_cos::limits::MAX_DECODED_STREAM;
use tinker_pdf_cos::{Dict, DrawnItem, Name, ObjRef, Object, OpenError, StreamData};

use super::annotated::listed;
use super::residue::shed_document;
use crate::content_filter::inverse;
use crate::drawers::Drawers;
use crate::stamps::is_marked;
use crate::{Bitmap, Document, DocumentEditor, Page, PixelFormat, RenderOptions, RenderWarning};

/// A page that [`flatten_to_image`] made an image of.
#[derive(Clone, Debug, PartialEq)]
pub struct FlattenedPage {
    /// The page, counted from zero.
    pub page: u32,
    /// The image that is all of its content.
    pub image: ObjRef,
    /// How many samples that is wide.
    pub width: u32,
    /// How many it is high.
    pub height: u32,
    /// What the render of the page could not draw exactly (ruling 2), which is not in the
    /// image then and not in the page any more. A page that would have more pixels at the
    /// resolution that was asked for than an image has that is read whole is drawn at a lower
    /// one, and [`RenderWarning::PageScaledDown`] is the first of them then.
    pub warnings: Vec<RenderWarning>,
}

/// Why no page was flattened. Nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FlattenError {
    /// A page was asked for that the document does not have.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage {
        /// The page, counted from zero.
        page: u32,
        /// How many there are.
        pages: u32,
    },
    /// The resolution is no number above zero.
    ///
    /// Remedy: give a resolution of more than 0.
    NoResolution,
    /// The document as it is edited does not open, or something of the pages, or of what the
    /// document says of them, has not arrived ([`OpenError::SourceUnavailable`]).
    Unreadable(OpenError),
}

impl core::fmt::Display for FlattenError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            FlattenError::NoSuchPage { page, pages } => {
                write!(f, "page {page}, counted from zero, of {pages}")
            }
            FlattenError::NoResolution => {
                f.write_str("a resolution is a number of pixels an inch, above zero")
            }
            FlattenError::Unreadable(why) => {
                write!(f, "the edited document does not open: {why}")
            }
        }
    }
}

impl std::error::Error for FlattenError {}

/// Makes each of `pages`, counted from zero, one image of itself: the page as `editor` has it
/// by now, and so after what [`apply`](super::apply) took out of it, drawn at `dpi` pixels an
/// inch with the faces that `document`, the one that is edited, was opened with.
///
/// The image is the page as [`Page::render`] has it by [`RenderOptions::at_dpi`], without
/// loss, in `/DeviceGray` where no pixel has a colour and in `/DeviceRGB` otherwise. Rendered
/// at that resolution again the page looks the same, to the pixel.
///
/// Nothing else is left of what the page had: no text, no path and no image of its own, none
/// of its annotations nor of the fields that were on it and nowhere else, no element of the
/// structure tree for any of it, no thumbnail, no metadata and nothing that another program
/// kept with it. In a tagged document the image is an artifact (14.8.2.2), for nobody knows
/// what there is to be said of it. The boxes of the page stay, how it is turned and how large
/// its units are, how it comes on in a presentation, and the articles that lead over it.
///
/// Whatever the rest of the document says of the page stays, for it can be seen there yet.
/// What was taken out is out of the file with any save but an incremental one.
///
/// # Errors
///
/// [`FlattenError`], and then nothing was changed.
pub fn flatten_to_image(
    document: &Document,
    editor: &mut DocumentEditor,
    pages: &[u32],
    dpi: f64,
) -> Result<Vec<FlattenedPage>, FlattenError> {
    let _entry = editor.enter("redact::flatten_to_image");
    let flattened = editor.if_arrived(|editor| flattened(document, editor, pages, dpi));
    flattened.map_err(|miss| FlattenError::Unreadable(OpenError::SourceUnavailable(miss)))?
}

/// [`flatten_to_image`] of what is there of the document.
fn flattened(
    document: &Document,
    editor: &mut DocumentEditor,
    pages: &[u32],
    dpi: f64,
) -> Result<Vec<FlattenedPage>, FlattenError> {
    if !dpi.is_finite() || dpi <= 0.0 {
        return Err(FlattenError::NoResolution);
    }
    let options = RenderOptions {
        format: PixelFormat::Rgb8,
        ..RenderOptions::at_dpi(dpi)
    };
    let edited = document.as_edited(editor.view().map_err(FlattenError::Unreadable)?);
    let mut asked = BTreeSet::new();
    let once = pages.iter().filter(|page| asked.insert(**page));
    let found = once.map(|page| {
        edited.page(*page).ok_or(FlattenError::NoSuchPage {
            page: *page,
            pages: edited.page_count(),
        })
    });
    let found = found.collect::<Result<Vec<Page>, FlattenError>>()?;

    // One that the document has at another place as well is flattened at this one.
    let found = found.into_iter().filter_map(|page| {
        let reference = editor.part_page(page.index())?;
        Some((page, reference))
    });
    let found: Vec<(Page, ObjRef)> = found.collect();
    let references: Vec<ObjRef> = found.iter().map(|(_, reference)| *reference).collect();
    leave_nothing_around(editor, &references);

    let mut flattened = Vec::with_capacity(found.len());
    for (page, reference) in found {
        let sheet = page.sheet();
        let (requested, applied) = sheet.scales(&options);
        let applied = fitted(sheet.size(), applied);
        let drawn = page.render(&RenderOptions {
            scale: applied,
            ..options.clone()
        });
        let image = put_image(editor, &drawn);
        let size = (drawn.width, drawn.height);
        put_page(
            editor,
            reference,
            (image, &placed(size, &sheet.base_at(applied))),
        );
        let mut warnings = drawn.warnings;
        if applied < requested {
            let less = RenderWarning::PageScaledDown { requested, applied };
            warnings.insert(0, less);
        }
        flattened.push(FlattenedPage {
            page: page.index(),
            image,
            width: drawn.width,
            height: drawn.height,
            warnings,
        });
    }
    if !flattened.is_empty() {
        shed_document(editor);
        editor.shed_loose();
    }
    Ok(flattened)
}

/// Takes what is about the pages `flattened` and what they draw off them: their annotations,
/// and what the structure tree has of either.
fn leave_nothing_around(editor: &mut DocumentEditor, flattened: &[ObjRef]) {
    let with_all = flattened.iter().map(|page| {
        let places: Vec<usize> = (0..listed(editor, *page).len()).collect();
        (*page, places)
    });
    let annotations: Vec<(ObjRef, Vec<usize>)> = with_all.collect();

    let mut holders = editor.holders();
    if !holders.is_empty() {
        let pages: HashSet<u32> = flattened.iter().map(|page| page.num).collect();
        let mut drawers = Drawers::read(editor);
        let mut is_gone = |item: &DrawnItem| {
            let within = ObjRef::new(item.0, 0);
            pages.contains(&item.0)
                || (drawers.beyond(within, |_| false) == Some(true)
                    && drawers.outside_of(within, &pages) == Some(false))
        };
        let mut items: BTreeMap<DrawnItem, bool> = BTreeMap::new();
        for item in holders.items() {
            if is_gone(&item) {
                items.insert(item, true);
            }
        }
        for (page, places) in &annotations {
            let its = editor.annotations_with(*page, places).into_iter();
            items.extend(its.map(|annotation| ((annotation.num, None), true)));
        }
        editor.leave_items(&mut holders, &items);
    }
    for (page, places) in &annotations {
        editor.take_annotations(*page, places);
    }
}

/// How many pixels a page has at most that is made an image of: one of more, in three
/// components of a byte each, is longer than any stream that is read whole.
const MOST_PIXELS: u64 = MAX_DECODED_STREAM as u64 / 3;

/// `scale`, or the one below it at which a page of `size` points has no more than
/// [`MOST_PIXELS`].
fn fitted((width, height): (f64, f64), mut scale: f64) -> f64 {
    loop {
        let (across, down) = tinker_pdf_render::page_pixels(width, height, scale);
        let pixels = u64::from(across) * u64::from(down);
        if pixels <= MOST_PIXELS {
            return scale;
        }
        // By a little more than that much, since each side is rounded outward. Where one is a
        // pixel already the other goes on alone, in as many steps as that takes.
        scale *= (MOST_PIXELS as f64 / pixels as f64).sqrt() * 0.999;
    }
}

/// What places an image of `width` by `height` samples so that each is where the pixel it is
/// of is on a page that is seen by `view`. The first row is the uppermost (8.9.5.1).
fn placed((width, height): (u32, u32), view: &Matrix) -> Matrix {
    let (width, height) = (f64::from(width), f64::from(height));
    let onto_pixels = Matrix {
        a: width,
        b: 0.0,
        c: 0.0,
        d: -height,
        e: 0.0,
        f: height,
    };
    // One that takes every point to the same has nothing to be seen on it.
    onto_pixels.then(&inverse(view).unwrap_or(Matrix::IDENTITY))
}

/// Writes `drawn` as an image, without loss.
fn put_image(editor: &mut DocumentEditor, drawn: &Bitmap) -> ObjRef {
    let is_grey = |pixel: &[u8]| pixel.iter().all(|light| *light == pixel[0]);
    let grey = drawn.data.chunks_exact(3).all(is_grey);
    let (space, data): (&[u8], _) = match grey {
        true => {
            let samples: Vec<u8> = drawn.data.iter().step_by(3).copied().collect();
            (b"DeviceGray", tinker_pdf_filters::zlib_compress(&samples))
        }
        false => (b"DeviceRGB", tinker_pdf_filters::zlib_compress(&drawn.data)),
    };
    let mut dict = Dict::new();
    for (key, name) in [
        (&b"Type"[..], &b"XObject"[..]),
        (b"Subtype", b"Image"),
        (b"ColorSpace", space),
        (b"Filter", b"FlateDecode"),
    ] {
        dict.insert(editor.intern(key), Object::Name(editor.intern(name)));
    }
    for (key, number) in [
        (&b"Width"[..], drawn.width),
        (b"Height", drawn.height),
        (b"BitsPerComponent", 8),
    ] {
        dict.insert(editor.intern(key), Object::Int(i64::from(number)));
    }
    let image = editor.allocate();
    editor.put_stream(image, StreamData { dict, data });
    image
}

/// What stays of a page: where it is in the document, what of it is seen and how, how it comes
/// on (12.4.4), the articles that lead over it (12.4.3) and the part of the document that it
/// is of (14.12).
const STAYS: [&[u8]; 13] = [
    b"Type",
    b"Parent",
    b"MediaBox",
    b"CropBox",
    b"BleedBox",
    b"TrimBox",
    b"ArtBox",
    b"Rotate",
    b"UserUnit",
    b"Dur",
    b"Trans",
    b"B",
    b"DPart",
];

/// Has the page `reference` draw `image`, in the unit square of what `placed` places, and
/// nothing else.
fn put_page(editor: &mut DocumentEditor, reference: ObjRef, (image, placed): (ObjRef, &Matrix)) {
    let Some(Object::Dict(page)) = editor.get(reference) else {
        return;
    };
    let is_marked = is_marked(editor);
    let mut data = Vec::new();
    if is_marked {
        write_operation(&mut data, &[Token::Name(b"Artifact".to_vec())], b"BMC");
    }
    let Matrix { a, b, c, d, e, f } = *placed;
    write_operation(&mut data, &[], b"q");
    write_operation(
        &mut data,
        &[a, b, c, d, e, f].map(|number| Token::Number(number + 0.0)),
        b"cm",
    );
    write_operation(&mut data, &[Token::Name(b"Im0".to_vec())], b"Do");
    write_operation(&mut data, &[], b"Q");
    if is_marked {
        write_operation(&mut data, &[], b"EMC");
    }
    let content = editor.allocate();
    let dict = Dict::new();
    editor.put_stream(content, StreamData { dict, data });

    let stays = STAYS.map(|key| editor.intern(key));
    let its = page.iter().filter(|(key, _)| stays.contains(key));
    let mut left: Dict = its.cloned().collect();
    left.insert(Name::CONTENTS, Object::Ref(content));
    let [objects, name] = [&b"XObject"[..], b"Im0"].map(|key| editor.intern(key));
    let (mut named, mut resources) = (Dict::new(), Dict::new());
    named.insert(name, Object::Ref(image));
    resources.insert(objects, Object::Dict(named));
    left.insert(Name::RESOURCES, Object::Dict(resources));
    editor.put_stated(reference, Object::Dict(left));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page has as many pixels as were asked for, or as many as its image can be read with
    /// and hardly less, however long and narrow it is.
    #[test]
    fn a_page_has_no_more_pixels_than_its_image_can_be_read_with() {
        let pixels = |(width, height): (f64, f64), scale: f64| {
            let (across, down) = tinker_pdf_render::page_pixels(width, height, scale);
            u64::from(across) * u64::from(down)
        };
        // A4 at 600 pixels an inch has room.
        let (a4, a3) = ((595.0, 842.0), (842.0, 1191.0));
        assert_eq!(fitted(a4, 600.0 / 72.0), 600.0 / 72.0);
        for (size, scale) in [
            (a3, 600.0 / 72.0),
            (a4, 1e9),
            ((14_400.0, 14_400.0), 1.0),
            ((1.0, 5e7), 1.0),
            ((1e-3, 1e30), 4.0),
        ] {
            let fits = fitted(size, scale);
            assert!(fits < scale, "{size:?}");
            let has = pixels(size, fits);
            assert!(has <= MOST_PIXELS, "{size:?}: {has}");
            assert!(has > MOST_PIXELS / 100 * 99, "{size:?}: {has}");
        }
    }
}

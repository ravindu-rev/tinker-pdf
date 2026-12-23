//! The pages of a JBIG2 file become image XObjects.
//!
//! ISO 32000-1 7.4.7 takes a JBIG2 file apart rather than in: a stream under
//! `/JBIG2Decode` holds the segments of one page, that page numbered 1, what
//! several of them share is a stream of its own that each names as its
//! `/JBIG2Globals`, and the file's header and the segments that end its pages
//! and itself are in neither. [`tinker_pdf_filters::jbig2_pages`] does that and
//! changes no byte that is coded.
//!
//! Each page is decoded before a document holds it, since a stream can be whole
//! and still not be one that a reader of 7.4.7 draws: one in the colours or the
//! twelve-pixel templates that amendments to ITU-T T.88 add, say. The decode
//! names what it does not draw, and such a page is refused by that name.

use core::fmt;
use std::sync::Arc;

use tinker_pdf_filters::{
    jbig2_decode_attributed, jbig2_pages, ImageResolution, Jbig2FilePage, Jbig2PagesError,
    Jbig2Params, Jbig2Refusal, LengthUnit, Limits, PictureShown,
};

use crate::build::{ImageData, Jbig2Image};

/// Why a JBIG2 file, or a page of one, is none a document holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jbig2ImageError {
    /// It does not come apart into pages.
    File(Jbig2PagesError),
    /// It has no page of this number, the file's first being 0.
    NoPage(usize),
    /// A page that is not drawn whole.
    Page {
        /// Which one, the file's first being 0.
        page: usize,
        /// The first thing of it that is not drawn.
        refusal: Jbig2Refusal,
    },
}

impl fmt::Display for Jbig2ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Jbig2ImageError::File(error) => {
                write!(f, "it is a JBIG2 file that does not read: {error}")
            }
            Jbig2ImageError::NoPage(page) => {
                write!(f, "it is a JBIG2 file with no page {}", page + 1)
            }
            Jbig2ImageError::Page { page, refusal } => write!(
                f,
                "page {} of the JBIG2 file is not drawn whole: {}",
                page + 1,
                refusal.warning()
            ),
        }
    }
}

impl core::error::Error for Jbig2ImageError {}

/// A JBIG2 file taken apart into its pages.
#[derive(Clone, Debug)]
pub struct Jbig2ImageData {
    globals: Arc<[u8]>,
    pages: Vec<Arc<Jbig2FilePage>>,
}

/// Reads a JBIG2 file, in the sequential or in the random-access organisation,
/// for its pages to be embedded. It decodes none of them.
///
/// # Errors
/// [`Jbig2ImageError::File`], for a file that does not come apart.
pub fn jbig2_image(bytes: &[u8]) -> Result<Jbig2ImageData, Jbig2ImageError> {
    let file = jbig2_pages(bytes).map_err(Jbig2ImageError::File)?;
    Ok(Jbig2ImageData {
        globals: file.globals.into(),
        pages: file.pages.into_iter().map(Arc::new).collect(),
    })
}

impl Jbig2ImageData {
    /// How many pages it has, which is one or more.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// Page `page`, the first being 0, prepared for
    /// [`crate::DocumentBuilder::add_image`] once it is found to be one that is
    /// drawn whole.
    ///
    /// `limits` bounds the raster it is decoded to, which is not kept.
    ///
    /// # Errors
    /// [`Jbig2ImageError::NoPage`] and [`Jbig2ImageError::Page`].
    pub fn page(&self, page: usize, limits: &Limits) -> Result<Jbig2PageData, Jbig2ImageError> {
        let held = self.pages.get(page);
        let held = held.ok_or(Jbig2ImageError::NoPage(page))?;
        match undrawn(held, &self.globals, limits) {
            Some(refusal) => Err(Jbig2ImageError::Page { page, refusal }),
            None => Ok(Jbig2PageData {
                page: Arc::clone(held),
                globals: Arc::clone(&self.globals),
            }),
        }
    }
}

/// The first thing of a page that its decode does not draw.
fn undrawn(page: &Jbig2FilePage, globals: &[u8], limits: &Limits) -> Option<Jbig2Refusal> {
    let params = Jbig2Params {
        globals,
        width: page.width,
        height: page.height,
        work_ceiling: None,
    };
    let mut refusals = Vec::new();
    let drawn = jbig2_decode_attributed(&page.stream, &params, limits.max_output, &mut refusals);
    let first = refusals.first().copied();
    first.or(drawn.is_err().then_some(Jbig2Refusal::NoRegion))
}

/// One page of a [`Jbig2ImageData`], prepared for
/// [`crate::DocumentBuilder::add_image`].
#[derive(Clone, Debug)]
pub struct Jbig2PageData {
    page: Arc<Jbig2FilePage>,
    globals: Arc<[u8]>,
}

impl Jbig2PageData {
    /// What to hand [`crate::DocumentBuilder::add_image`]. A document has the
    /// segments that the pages of one file share once, however many of them it
    /// has.
    #[must_use]
    pub fn image(&self) -> ImageData<'_> {
        ImageData::Jbig2(Jbig2Image {
            width: self.page.width,
            height: self.page.height,
            data: &self.page.stream,
            globals: &self.globals,
        })
    }

    /// Width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.page.width
    }

    /// Height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.page.height
    }

    /// What the page says of how it is shown, which is its resolution alone
    /// (T.88 7.4.8.3 and 7.4.8.4).
    #[must_use]
    pub fn shown(&self) -> PictureShown {
        let per_metre = self.page.per_metre;
        PictureShown {
            orientation: None,
            resolution: per_metre.map(|(across, down)| ImageResolution {
                x: (across, 1),
                y: (down, 1),
                per: LengthUnit::Metre,
            }),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::object::Object;
    use crate::written_support::authored;
    use crate::{CosDocument, DocumentBuilder, ObjRef};

    /// ISO 32000-1 7.4.7's own example: its EXAMPLE 2, a JBIG2 file of one page
    /// that says two of the symbols it shares, and the data its EXAMPLE 1 has in
    /// objects 5 and 6 for it.
    const FILE: &str = "\
        974A42320D0A1A0A0100000001000000000001000000003200\
        0003FFFDFF02FEFEFE00000001000000012AE225AEA9A5A538\
        B4D9999C5C8E56EF0F8727F2B53D4E37EF795CC5506DFFAC\
        0000000130000100000013000000340000004200000000000000\
        0040000000000002062000010000001E00000034000000420000\
        0000000000000200100000000231DB51CE51FFAC\
        000000033100010000000000000004330100000000";
    const PAGE: &str = "\
        000000013000010000001300000034000000420000000000\
        00000040000000000002062000010000001e000000340000\
        004200000000000000000200100000000231db51ce51ffac";
    const GLOBALS: &str = "\
        0000000000010000000032000003fffdff02fefefe000000\
        01000000012ae225aea9a5a538b4d9999c5c8e56ef0f872\
        7f2b53d4e37ef795cc5506dffac";

    const CAP: Limits = Limits::new(1 << 20);

    /// The bytes of [`FILE`].
    pub(crate) fn example() -> Vec<u8> {
        bytes(FILE)
    }

    fn bytes(hexadecimal: &str) -> Vec<u8> {
        let digits: Vec<u8> = hexadecimal
            .bytes()
            .map(|digit| char::from(digit).to_digit(16).expect("a digit") as u8)
            .collect();
        assert_eq!(digits.len() % 2, 0);
        digits
            .chunks(2)
            .map(|pair| pair[0] << 4 | pair[1])
            .collect()
    }

    /// The image XObjects of a document, each with the object its parameters
    /// name.
    fn images(doc: &CosDocument) -> Vec<(ObjRef, Option<ObjRef>)> {
        let names = doc.names_table();
        let mut found = Vec::new();
        for number in 1..200 {
            let image = ObjRef::new(number, 0);
            let Ok(object) = doc.get(image) else {
                continue;
            };
            let Object::Stream(stream) = &*object else {
                continue;
            };
            let named = |key: &[u8]| {
                let value = stream.dict.get(names.intern(key))?;
                let name = value.as_name()?;
                Some(names.bytes(name)?.to_vec())
            };
            if named(b"Subtype").as_deref() != Some(b"Image") {
                continue;
            }
            assert_eq!(named(b"Filter").as_deref(), Some(&b"JBIG2Decode"[..]));
            assert_eq!(named(b"ColorSpace").as_deref(), Some(&b"DeviceGray"[..]));
            let parameters = stream.dict.get(names.intern(b"DecodeParms"));
            let shared = parameters.map(|parameters| {
                let parameters = parameters.as_dict().expect("a dictionary");
                assert_eq!(parameters.len(), 1);
                parameters.get_ref(names.intern(b"JBIG2Globals"))
            });
            found.push((image, shared.map(|shared| shared.expect("an object"))));
        }
        found
    }

    /// **The standard's own file becomes the standard's own objects**: the page
    /// is an image of its size whose data is the segments of page 1, and the
    /// dictionary of symbols it refers to is a stream of its own. Two of a
    /// document's images of one file name one of those.
    #[test]
    fn the_example_of_7_4_7_is_embedded_as_the_standard_has_it() {
        let file = jbig2_image(&bytes(FILE)).expect("it comes apart");
        assert_eq!(file.pages(), 1);
        let page = file.page(0, &CAP).expect("it is drawn");
        assert_eq!((page.width(), page.height()), (52, 66));
        assert_eq!(page.shown(), PictureShown::default());
        let ImageData::Jbig2(held) = page.image() else {
            panic!("another coding");
        };
        assert_eq!(held.data, bytes(PAGE));
        assert_eq!(held.globals, bytes(GLOBALS));

        let mut builder = DocumentBuilder::new();
        for name in [&b"Im0"[..], b"Im1"] {
            assert!(builder.add_image(name, &page.image()));
        }
        builder.add_page(52.0, 66.0, |page| {
            page.image(b"Im0", 0.0, 0.0, 26.0, 33.0);
            page.image(b"Im1", 26.0, 33.0, 26.0, 33.0);
        });
        let doc = authored("a page of a JBIG2 file", builder.finish());
        let [(first, Some(shared)), (second, again)] = images(&doc)[..] else {
            panic!("not the two images");
        };
        assert_eq!(again, Some(shared), "one object for what both share");
        for image in [first, second] {
            assert_eq!(doc.stream_raw(image).expect("its data"), bytes(PAGE));
        }
        assert_eq!(doc.stream_raw(shared).expect("its data"), bytes(GLOBALS));
    }

    /// A file that does not come apart, a page it has not got and a page with
    /// something in it that is not drawn each say so.
    #[test]
    fn a_page_that_is_not_drawn_whole_is_refused_by_name() {
        let whole = bytes(FILE);
        assert_eq!(
            jbig2_image(&whole[..40]).err(),
            Some(Jbig2ImageError::File(Jbig2PagesError::Truncated))
        );
        let file = jbig2_image(&whole).expect("it comes apart");
        let absent = file.page(1, &CAP).err();
        assert_eq!(absent, Some(Jbig2ImageError::NoPage(1)));

        // Without the symbols it refers to, the text region draws nothing.
        let alone = [&whole[..13], &bytes(PAGE)[..]].concat();
        let file = jbig2_image(&alone).expect("it comes apart");
        let refused = file.page(0, &CAP).err();
        assert!(
            matches!(refused, Some(Jbig2ImageError::Page { page: 0, .. })),
            "{refused:?}"
        );
        for error in [absent, refused].into_iter().flatten() {
            assert!(error.to_string().contains("JBIG2"), "{error}");
        }
    }
}

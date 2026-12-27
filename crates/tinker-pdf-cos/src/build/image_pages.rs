//! The pictures of a file, each on a page of its own size.
//!
//! Feature documentation: `docs/features/creation.md`, *Pages from pictures*.
//!
//! A picture is as large as its samples are many over its resolution: what its
//! file states, each picture of a file for itself, or what the caller says. Its
//! page is that large as the picture is shown, so that one whose rows are to be
//! columns has a page as wide as they are many; what is on the page is the image
//! as the file has it, and the matrix that draws it turns it.

use core::fmt;
use core::ops::RangeInclusive;

use super::{image, ArchivalRefusal, DocumentBuilder, USER_UNIT_SINCE};
use crate::picture_file::{Picture, PictureError, PictureFile};
use crate::write::StreamData;

/// How long a side of a page is, at the least and at the most, in units of
/// default user space (ISO 32000-1 C.2), however large those are.
const SIDE: RangeInclusive<f64> = 3.0..=14_400.0;

/// The largest unit [`page_unit`] answers with: of the powers of two that are an
/// integer a file may have (Table C.1), the last.
const LARGEST_UNIT: f64 = 1_073_741_824.0;

/// How many points a unit of a page of `size` points is
/// ([`PageBuilder::set_user_unit`](super::PageBuilder::set_user_unit)), for the page
/// to be of no more than the 14 400 units a side that Annex C.2 has as the most: one,
/// or the least power of two that will do, since a side divided by that is a short
/// decimal, which the file states whole. No unit does for a side that is past the
/// limit in the largest of them, which is what the answer is then.
#[must_use]
pub fn page_unit((width, height): (f64, f64)) -> f64 {
    let mut unit = 1.0;
    while width.max(height) / unit > *SIDE.end() && unit < LARGEST_UNIT {
        unit *= 2.0;
    }
    unit
}

/// How [`DocumentBuilder::add_image_pages`] makes pages of pictures.
///
/// A scan whose file does not say how large the sheet was, at the resolution it was made with:
///
/// ```
/// # use tinker_pdf_cos::{pages, CosDocument};
/// use tinker_pdf_cos::{DocumentBuilder, ImagePages, PictureFile};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let scan = std::fs::read(path)?;
/// let file = PictureFile::read(&scan)?;
/// let (across, _) = file.picture(0)?.size();
/// let at_150 = ImagePages { dpi: 150.0, stated: false, ..ImagePages::default() };
/// let mut builder = DocumentBuilder::new();
/// assert_eq!(builder.add_image_pages(&file, &at_150)?, 1);
///
/// let doc = CosDocument::open(builder.finish())?;
/// let (width, _) = pages::at(&doc, 0).ok_or("no page")?.size();
/// assert!((width - f64::from(across) / 150.0 * 72.0).abs() < 0.01);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImagePages {
    /// The resolution of a picture whose file states none, in samples to an
    /// inch: 72 unless it is said, at which a sample is a unit of the page.
    pub dpi: f64,
    /// Whether the resolution a file states is taken, as it is unless it is said.
    /// Where it is not, every picture is of [`ImagePages::dpi`].
    pub stated: bool,
    /// The most bytes that the images of one file may come to together, as the
    /// document holds them: 512 MiB unless it is said.
    pub most: usize,
}

impl Default for ImagePages {
    fn default() -> ImagePages {
        ImagePages {
            dpi: 72.0,
            stated: true,
            most: 512 << 20,
        }
    }
}

impl ImagePages {
    /// How wide and how high `picture` is as it is shown, in units of default
    /// user space, to the six places a number of a PDF is written to.
    fn size(&self, picture: &Picture) -> (f64, f64) {
        let shown = picture.shown();
        let stated = shown.resolution.filter(|_| self.stated);
        let stated = stated.and_then(|resolution| resolution.dpi());
        let (across, down) = stated.unwrap_or((self.dpi, self.dpi));
        let side = |samples: u32, dpi: f64| {
            let units = f64::from(samples) * 72.0 / dpi;
            (units * 1e6).round() / 1e6
        };
        let (columns, rows) = picture.size();
        let size = (side(columns, across), side(rows, down));
        shown.orientation.unwrap_or_default().shown(size)
    }
}

/// Why [`DocumentBuilder::add_image_pages`] added no page.
///
/// A picture whose page nobody could print, and what to do about it:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, ImagePages, ImagePagesProblem, PictureFile};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let picture = std::fs::read(path)?;
/// let file = PictureFile::read(&picture)?;
/// let mut builder = DocumentBuilder::new();
/// let microscope = ImagePages { dpi: 25_400.0, stated: false, ..ImagePages::default() };
/// let Err(error) = builder.add_image_pages(&file, &microscope) else {
///     return Err("it was taken".into());
/// };
/// assert_eq!(error.picture, 0);
/// let ImagePagesProblem::PageSize { width, .. } = error.problem else {
///     return Err(error.into());
/// };
/// let enlarged = ImagePages { dpi: microscope.dpi * width / 200.0, ..microscope };
/// assert_eq!(builder.add_image_pages(&file, &enlarged)?, 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ImagePagesError {
    /// The picture it is of, the first of the file being 0.
    pub picture: usize,
    /// What is wrong.
    pub problem: ImagePagesProblem,
}

/// What of a picture is no page of a document.
///
/// What a person is told of a picture that made no page:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, ImagePages, ImagePagesProblem, PictureFile};
///
/// let told = |problem: &ImagePagesProblem| match problem {
///     ImagePagesProblem::Picture(error) => format!("it does not read: {error}"),
///     ImagePagesProblem::PageSize { .. } => "its page would have no size to print".to_string(),
///     ImagePagesProblem::TooLarge { most } => format!("it takes more than {most} bytes"),
///     _ => "the document may not have it".to_string(),
/// };
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let picture = std::fs::read(path)?;
/// let small = ImagePages { most: 100, ..ImagePages::default() };
/// let added = DocumentBuilder::new().add_image_pages(&PictureFile::read(&picture)?, &small);
/// let error = added.err().ok_or("it was taken")?;
/// assert_eq!(told(&error.problem), "it takes more than 100 bytes");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImagePagesProblem {
    /// It does not read, or no document holds it.
    Picture(PictureError),
    /// Its page would have a side of less than 3 units or of more than 14 400,
    /// which no reader has to show (ISO 32000-1 C.2), and no larger unit has both
    /// within them; or one would, and the document is of a version before 1.6, as
    /// PDF/A-1 is, whose units are all points. [`ImagePages::dpi`] is what has it
    /// larger or smaller, for a picture whose file states a resolution once
    /// [`ImagePages::stated`] is not.
    ///
    /// Remedy: have the page larger or smaller with `ImagePages::dpi`.
    PageSize {
        /// The page's width, in points.
        width: f64,
        /// Its height, in points.
        height: f64,
    },
    /// The profile the document is written under does not admit it.
    Refused(ArchivalRefusal),
    /// With it the images are of more than [`ImagePages::most`] bytes.
    ///
    /// Remedy: raise `ImagePages::most`, or give the pictures a few at a time.
    TooLarge {
        /// That bound.
        most: usize,
    },
}

impl fmt::Display for ImagePagesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "picture {}: ", self.picture)?;
        match &self.problem {
            ImagePagesProblem::Picture(error) => error.fmt(f),
            ImagePagesProblem::PageSize { width, height } => write!(
                f,
                "its page would be {width} units by {height}, and a page's sides are of \
                 {} to {} units",
                SIDE.start(),
                SIDE.end()
            ),
            ImagePagesProblem::Refused(refusal) => refusal.fmt(f),
            ImagePagesProblem::TooLarge { most } => {
                write!(f, "with it the images are of more than {most} bytes")
            }
        }
    }
}

impl core::error::Error for ImagePagesError {}

/// The bytes `written` has in the document.
fn held(written: &image::ImageXObject) -> usize {
    let mask = written.mask.as_ref().map_or(0, |mask| mask.data.len());
    let globals = written.globals.as_ref().map_or(0, Vec::len);
    let StreamData { data, .. } = &written.image;
    data.len().saturating_add(mask).saturating_add(globals)
}

impl DocumentBuilder {
    /// Adds a page for each picture of `file`, in the file's order, and answers how
    /// many they are: a page as large as the picture is at its resolution, and the
    /// picture over all of it, the way up it is shown. A page with a side of more than
    /// 14 400 points is of larger units
    /// ([`PageBuilder::set_user_unit`](super::PageBuilder::set_user_unit)).
    ///
    /// A picture is held as [`Picture::image`] has it, its own coded bytes where a
    /// PDF filter reads them, and in a document under an archival profile where the
    /// part has that filter. The page has the resources that a page begun now has
    /// but for its images and its forms, of which it has the one it draws; and no
    /// page added after it has that one.
    ///
    /// A TIFF of more directories than are read of one has pages that are none here:
    /// [`PictureFile::left_out`] says how many.
    ///
    /// An album, a page for each picture and each as large as its own:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, ImagePages, PictureFile};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let pictures = [std::fs::read(path)?, std::fs::read(path)?];
    /// let mut builder = DocumentBuilder::new();
    /// for picture in &pictures {
    ///     builder.add_image_pages(&PictureFile::read(picture)?, &ImagePages::default())?;
    /// }
    /// let album = CosDocument::open(builder.finish())?;
    /// assert_eq!(pages::count(&album), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ImagePagesError`], with the picture it is of. Nothing of the file is then
    /// in the document.
    pub fn add_image_pages(
        &mut self,
        file: &PictureFile<'_>,
        pages: &ImagePages,
    ) -> Result<usize, ImagePagesError> {
        // Everything that can fail, before anything is the document's.
        let mut read = Vec::new();
        let mut bytes = 0usize;
        for index in 0..file.pictures() {
            let fault = |problem| ImagePagesError {
                picture: index,
                problem,
            };
            let refused = |error| fault(ImagePagesProblem::Picture(error));
            let picture = file.picture(index).map_err(refused)?;
            let size = pages.size(&picture);
            // Every part of PDF/A whose PDF has the entry lets a page have it, and
            // the limits on a page's sides are in units, however large: ISO 19005-2
            // and -3 6.1.13 have them, and ISO 19005-4 has none.
            let has_units = self.declared_version() >= USER_UNIT_SINCE;
            let unit = if has_units { page_unit(size) } else { 1.0 };
            let (width, height) = (size.0 / unit, size.1 / unit);
            if !(SIDE.contains(&width) && SIDE.contains(&height)) {
                let (width, height) = size;
                return Err(fault(ImagePagesProblem::PageSize { width, height }));
            }
            let written = match self.image_object(&picture.image()) {
                Ok(written) => written.ok_or_else(|| refused(PictureError::Damaged))?,
                Err(refusal) => {
                    self.refuse(refusal.clone());
                    return Err(fault(ImagePagesProblem::Refused(refusal)));
                }
            };
            bytes = bytes.saturating_add(held(&written));
            if bytes > pages.most {
                let most = pages.most;
                return Err(fault(ImagePagesProblem::TooLarge { most }));
            }
            let orientation = picture.shown().orientation.unwrap_or_default();
            read.push((written, orientation, (width, height), unit));
        }

        const NAME: &[u8] = b"Im0";
        let added = read.len();
        for (written, orientation, (width, height), unit) in read {
            let image = self.hold_image(written);
            let mut page = self.begin_page(width, height);
            page.set_user_unit(unit);
            page.resources.draws_only(NAME, image, orientation);
            page.image(NAME, 0.0, 0.0, width, height);
            self.push_page(page);
        }
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use super::{page_unit, LARGEST_UNIT};

    /// **A unit is a point until a side is past 14 400 of them, and then the least
    /// power of two that will do**, whichever side it is; and a size that no unit
    /// does for has one all the same.
    #[test]
    fn a_unit_is_the_least_that_will_do() {
        for (size, unit) in [
            ((612.0, 792.0), 1.0),
            ((14_400.0, 14_400.0), 1.0),
            ((14_400.000_001, 3.0), 2.0),
            ((3.0, 28_800.0), 2.0),
            ((28_800.0, 28_801.0), 4.0),
            ((65_535.0, 65_535.0), 8.0),
            ((14_400.0 * LARGEST_UNIT, 3.0), LARGEST_UNIT),
            ((1e300, 1e300), LARGEST_UNIT),
            ((f64::INFINITY, 3.0), LARGEST_UNIT),
            ((f64::NAN, f64::NAN), 1.0),
            ((-20_000.0, -20_000.0), 1.0),
        ] {
            assert_eq!(page_unit(size), unit, "{size:?}");
        }
    }
}

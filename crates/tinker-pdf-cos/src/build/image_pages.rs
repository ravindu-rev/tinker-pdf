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

use super::{image, ArchivalRefusal, DocumentBuilder};
use crate::picture_file::{Picture, PictureError, PictureFile};
use crate::write::StreamData;

/// How long a side of a page is, at the least and at the most, in units of
/// default user space (ISO 32000-1 C.2).
const SIDE: RangeInclusive<f64> = 3.0..=14_400.0;

/// How [`DocumentBuilder::add_image_pages`] makes pages of pictures.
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
#[derive(Clone, Debug, PartialEq)]
pub struct ImagePagesError {
    /// The picture it is of, the first of the file being 0.
    pub picture: usize,
    /// What is wrong.
    pub problem: ImagePagesProblem,
}

/// What of a picture is no page of a document.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImagePagesProblem {
    /// It does not read, or no document holds it.
    Picture(PictureError),
    /// Its page would have a side of less than 3 units or of more than 14 400,
    /// which no reader has to show (ISO 32000-1 C.2). [`ImagePages::dpi`] is what
    /// has it larger or smaller, for a picture whose file states a resolution
    /// once [`ImagePages::stated`] is not.
    PageSize {
        /// The page's width.
        width: f64,
        /// Its height.
        height: f64,
    },
    /// The profile the document is written under does not admit it.
    Refused(ArchivalRefusal),
    /// With it the images are of more than [`ImagePages::most`] bytes.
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
    /// picture over all of it, the way up it is shown.
    ///
    /// A picture is held as [`Picture::image`] has it, its own coded bytes where a
    /// PDF filter reads them, and in a document under an archival profile where the
    /// part has that filter. The page has the resources that a page begun now has
    /// but for its images and its forms, of which it has the one it draws; and no
    /// page added after it has that one.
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
            let (width, height) = pages.size(&picture);
            if !(SIDE.contains(&width) && SIDE.contains(&height)) {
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
            read.push((written, orientation, (width, height)));
        }

        const NAME: &[u8] = b"Im0";
        let added = read.len();
        for (written, orientation, (width, height)) in read {
            let image = self.hold_image(written);
            let mut page = self.begin_page(width, height);
            page.resources.draws_only(NAME, image, orientation);
            page.image(NAME, 0.0, 0.0, width, height);
            self.push_page(page);
        }
        Ok(added)
    }
}

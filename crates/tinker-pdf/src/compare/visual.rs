//! Two pages compared by their pictures (`docs/features/rendering.md`, "Two pages compared by
//! their pictures"): [`Page::compare_visually`].
//!
//! Both pages are drawn at one scale, each as [`Page::render`] draws it, and laid on each other
//! ([`Laid`]): with their upper left corners together, or the new one as much further to the left
//! and up as [`shift`] finds what is on it to be to the right and down
//! ([`VisualOptions::align`]). [`regions`] groups the pixels that differ, and [`overlay`] makes a
//! picture of them ([`Page::compare_overlaid`]). Everything that is worked out from pixels is
//! worked out in integers (ruling 4). [`objects`] compares what the pages draw, laid on each
//! other in the same way ([`VisualOptions::objects`]). [`documents`] compares two documents so,
//! page by page ([`Document::compare_visually`](crate::Document::compare_visually)), each with
//! the page that [`pairs`] has it be.

mod documents;
mod objects;
mod overlay;
mod pairs;
mod regions;
mod shift;

pub use documents::{VisualComparison, VisualPair, VISUAL_COMPARISON_FORMAT_VERSION};
pub use objects::{
    VisualObject, VisualObjectChange, VisualObjectKind, VisualObjectPlace, VisualObjects,
};
pub use overlay::OverlayColours;

use std::ops::Range;

use crate::{Bitmap, Clamp, Page, PixelFormat, PixelRegion, RenderOptions, RenderWarning, Sheet};

/// How two pages are compared by their pictures ([`Page::compare_visually`]).
///
/// Two scans of one plan, of which the second lies a point and a half to the right:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualOptions};
/// # let scan = |x: f64| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0 + x, 10.0, 80.0, 4.0, 0.0);
/// #         page.fill_rect(20.0 + x, 14.0, 6.0, 40.0, 0.5);
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (scan(0.0)?, scan(1.5)?);
/// let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// assert!(!old.compare_visually(&new, &VisualOptions::default()).is_same());
/// let options = VisualOptions { align: 3.0, ..VisualOptions::default() };
/// let compared = old.compare_visually(&new, &options);
/// assert!(compared.is_same());
/// assert_eq!(compared.shift, (1.5, 0.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct VisualOptions {
    /// How the pages are drawn, both alike: at which scale, what of them and in which way. By
    /// default as a render by default is, at two pixels a point.
    ///
    /// They are drawn whole and opaque, in light: [`RenderOptions::format`],
    /// [`RenderOptions::allow_cmyk`], [`RenderOptions::region`],
    /// [`RenderOptions::transparent`], [`RenderOptions::premultiplied`] and
    /// [`RenderOptions::destination`] are not read.
    pub render: RenderOptions,
    /// How far, of 255, the red, the green and the blue of a pixel in the one picture may each be
    /// from those in the other without the two being different: 8 by default. Two renders of
    /// one content are the same to the last bit, and differ at 0.
    pub threshold: u8,
    /// How far apart two pixels that differ may be, in points, across and down, and be of one
    /// region: 4 by default, which has the letters of a word in one and mostly the words of a
    /// line. At 0, or what is no number, they are where they touch, by a side or a corner.
    pub gap: f64,
    /// How far, in points across and down, what is on the new page may be from where it is on the
    /// old one, all of it alike, without being different for it: 0 by default.
    ///
    /// Above 0 the two pages are laid on each other where they look most alike, no further off
    /// than this, and [`VisualPage::shift`] is by how much. A pixel then differs by more than
    /// having it all a sixteenth of a pixel further on makes of it, since a page is not drawn the
    /// same to the last bit where it lies a part of a pixel further on.
    pub align: f64,
    /// What is left out of the comparison: nothing by default.
    pub ignored: Vec<IgnoredRegion>,
    /// Whether what the two pages draw is compared too, path by path, image by image and glyph
    /// by glyph ([`VisualPage::objects`]): no by default.
    ///
    /// It is what the content of the pages draws, without their annotations, where a render of
    /// [`VisualOptions::render`] shows its layer and its class of content
    /// ([`RenderOptions::layers`], [`RenderOptions::cull`]).
    pub objects: bool,
    /// The colours of the picture that [`Page::compare_overlaid`] makes.
    pub colours: OverlayColours,
}

/// A rectangle that is left out of a comparison ([`VisualOptions::ignored`]): whatever is in it,
/// nothing there differs. It is as many pixels as it touches.
///
/// Whatever stands in the corner where a page has its date is no difference:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, IgnoredRegion, VisualOptions};
/// # let page = |date: f64| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 30.0, 0.5);
/// #         page.fill_rect(70.0, 70.0, date, 5.0, 0.0);
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (page(20.0)?, page(12.0)?);
/// let date = IgnoredRegion { page: None, rect: (68.0, 68.0, 100.0, 80.0) };
/// let options = VisualOptions { ignored: vec![date], ..VisualOptions::default() };
/// assert!(!old.compare_visually(&new, &VisualOptions::default())?.is_same());
/// assert!(old.compare_visually(&new, &options)?.is_same());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IgnoredRegion {
    /// The page of the old document it is on, counted from 0: each of them where it is `None`,
    /// as a rectangle round a page number or a date is.
    pub page: Option<u32>,
    /// Two of its corners that are across from each other, first the one and then the other, x
    /// before y, in the default user space of the old page, `/Rotate` not applied.
    pub rect: (f64, f64, f64, f64),
}

impl Default for VisualOptions {
    fn default() -> VisualOptions {
        VisualOptions {
            render: RenderOptions {
                scale: 2.0,
                ..RenderOptions::default()
            },
            threshold: 8,
            gap: 4.0,
            align: 0.0,
            ignored: Vec::new(),
            objects: false,
            colours: OverlayColours::default(),
        }
    }
}

/// What two pages look like beside each other: the answer of [`Page::compare_visually`].
///
/// A door that stands elsewhere on a new plan, which is two places where the plans differ:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualOptions, VisualPage};
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// let compared: VisualPage = old.compare_visually(&new, &VisualOptions::default());
/// assert!(!compared.is_same());
/// assert_eq!((compared.regions.len(), compared.scale), (2, 2.0));
/// assert_eq!((compared.old.width, compared.new.height), (200, 160));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VisualPage {
    /// The page of the old document.
    pub old: VisualSide,
    /// The page of the new one.
    pub new: VisualSide,
    /// How many pixels of the pictures a point is: what was asked for, or less where the pages
    /// are too large to be drawn at that ([`RenderWarning::PageScaledDown`]).
    pub scale: f64,
    /// How far apart two pixels of a region are at most, in points: what was asked for, or more
    /// where there would be more than 4096 regions.
    pub gap: f64,
    /// By how much what is on the new page is further to the right, and further down, than it is
    /// on the old one, in points of the pages as they are shown: how the two were laid on each
    /// other. Nothing where [`VisualOptions::align`] did not ask, and where the pages look no more
    /// alike for it.
    pub shift: (f64, f64),
    /// Where the pages differ, from the top down and then from the left.
    pub regions: Vec<VisualRegion>,
    /// What the two pages draw that is not the same on both, where [`VisualOptions::objects`]
    /// asked for it.
    pub objects: Option<VisualObjects>,
}

/// One of the two pages compared by their pictures.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualOptions, VisualSide};
/// # let page = |width: f64| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(width, 80.0, |page| page.fill_rect(10.0, 10.0, 80.0, 30.0, 0.5));
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (page(100.0)?, page(120.0)?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// // Two pages that say the same, and of which one is wider.
/// let compared = old.compare_visually(&new, &VisualOptions::default());
/// let wide = |side: &VisualSide| f64::from(side.width) / compared.scale;
/// assert_eq!((wide(&compared.old), wide(&compared.new)), (100.0, 120.0));
/// assert!(compared.regions.is_empty() && !compared.is_same());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VisualSide {
    /// The page, counted from 0.
    pub page: u32,
    /// How wide its picture is, in pixels.
    pub width: u32,
    /// How high its picture is, in pixels.
    pub height: u32,
    /// What of the page could not be drawn as it is stated.
    pub warnings: Vec<RenderWarning>,
}

/// A part of two pages that differs: the rectangle round pixels that do.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualOptions, VisualRegion};
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// let compared = old.compare_visually(&new, &VisualOptions::default());
/// let VisualRegion { new: place, greatest, .. } = &compared.regions[1];
/// // Where the door is on the new plan, and that it is a good deal darker than the paper.
/// assert_eq!(*place, (60.0, 14.0, 66.0, 34.0));
/// assert!(*greatest > 100);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VisualRegion {
    /// Where it is, in pixels of the two pictures laid on each other: from the left side of the
    /// one that is further to the left and the top of the one that is further up.
    pub pixels: PixelRegion,
    /// Where it is on the old page: the left side, the bottom, the right side and the top, in
    /// the page's default user space, `/Rotate` not applied. Past the sides of the page where
    /// only the new one is as large.
    pub old: (f64, f64, f64, f64),
    /// Where it is on the new page, likewise.
    pub new: (f64, f64, f64, f64),
    /// How many of its pixels differ.
    pub differing: u64,
    /// How far, of 255, the red, the green or the blue of one of them is from that in the other
    /// picture, at most.
    pub greatest: u8,
}

impl VisualPage {
    /// Whether the two pages look the same: they are as large as each other and differ nowhere,
    /// and where [`VisualOptions::objects`] asked, neither draws what the other does not. What is
    /// only further on, as [`VisualOptions::align`] lets it be, is the same.
    #[must_use]
    pub fn is_same(&self) -> bool {
        let size = |side: &VisualSide| (side.width, side.height);
        let objects = self.objects.as_ref();
        size(&self.old) == size(&self.new)
            && self.regions.is_empty()
            && objects.is_none_or(|objects| objects.changes.is_empty())
    }
}

impl Page {
    /// Where this page and `new`, a page of this document or of another, look different.
    ///
    /// Both are drawn at one scale and laid on each other with their upper left corners
    /// together, or where [`VisualOptions::align`] has them look most alike. A pixel differs
    /// where its red, its green or its blue is further from that in the other picture than
    /// [`VisualOptions::threshold`]; past the sides of a page there is white paper. Pixels that
    /// differ and are no further apart than [`VisualOptions::gap`] are one region, and so is
    /// whatever hangs together by such pixels. What [`VisualOptions::ignored`] has in it differs
    /// nowhere.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{Document, VisualOptions};
    /// # use tinker_pdf::DocumentBuilder;
    /// # let plan = |doors: &[f64]| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_page(100.0, 80.0, |page| {
    /// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
    /// #         for x in doors {
    /// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
    /// #         }
    /// #     });
    /// #     Document::open(builder.finish())
    /// # };
    /// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
    /// // Two plans of one floor, on the second of which a door is elsewhere.
    /// let (old, new) = old.page(0).zip(new.page(0)).ok_or("a page is missing")?;
    /// let regions = old.compare_visually(&new, &VisualOptions::default()).regions;
    /// let differs: Vec<_> = regions.iter().map(|region| region.new).collect();
    /// assert_eq!(differs, [(20.0, 14.0, 26.0, 34.0), (60.0, 14.0, 66.0, 34.0)]);
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn compare_visually(&self, new: &Page, options: &VisualOptions) -> VisualPage {
        Compared::of(self, new, options).answer()
    }

    /// Where this page and `new` look different, as [`Page::compare_visually`] says it, and a
    /// picture of it: the two pages laid on each other, as wide as the wider of them and as high
    /// as the higher, in [`PixelFormat::Rgb8`].
    ///
    /// Every pixel that differs is in one of [`VisualOptions::colours`]: by whether only the old
    /// page has something there, further from white than the threshold, only the new one, or
    /// both. Every other is the new page's, grey and faded, and what was left out bluer than
    /// that.
    ///
    /// Each of [`VisualPage::objects`] has a frame round it, a pixel wide: where the old page has
    /// it in the colour of what that alone has, where the new one has it in the colour of what
    /// that has, and in the third where it was altered.
    ///
    /// A picture of what differs: the door that is gone in one colour, and the new one in another:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, VisualOptions};
    /// # let plan = |doors: &[f64]| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_page(100.0, 80.0, |page| {
    /// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
    /// #         for x in doors {
    /// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
    /// #         }
    /// #     });
    /// #     Document::open(builder.finish())
    /// # };
    /// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
    /// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
    /// let options = VisualOptions::default();
    /// let (compared, picture) = old.compare_overlaid(&new, &options);
    /// let colour = |x: usize, y: usize| {
    ///     let at = y * picture.stride + x * 3;
    ///     [picture.data[at], picture.data[at + 1], picture.data[at + 2]]
    /// };
    /// // Two pixels to a point, from the top down.
    /// assert_eq!(colour(2 * 23, 2 * (80 - 24)), options.colours.old);
    /// assert_eq!(colour(2 * 63, 2 * (80 - 24)), options.colours.new);
    /// assert_eq!(compared.regions.len(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn compare_overlaid(&self, new: &Page, options: &VisualOptions) -> (VisualPage, Bitmap) {
        let compared = Compared::of(self, new, options);
        let overlay = compared.overlay();
        (compared.answer(), overlay)
    }
}

/// White paper, which is what there is past the sides of a page.
const PAPER: [u8; 3] = [u8::MAX; 3];

/// How many times a scale is taken down that is too large for the pages: each time takes the
/// square root of what they have too many pixels by, or what is left of it by rounding.
const MOST_SCALED: usize = 64;

/// The most that lying a sixteenth of a pixel further on, across and down, makes of a channel: a
/// sixteenth of it for each of the two. A glyph is drawn at the nearest of sixteen places in a
/// pixel each way, which in two pictures may be the one before and the one after.
const SLACK: u8 = 32;

/// By how many parts of a pixel ([`shift::PARTS`]) what is on the new page is further to the
/// right, and further down, than it is on the old one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Shift([i64; 2]);

/// Two pictures laid on each other.
#[derive(Clone, Copy)]
struct Laid<'p> {
    old: Placed<'p>,
    new: Placed<'p>,
}

/// A picture, with the column and the row that its upper left pixel is in.
#[derive(Clone, Copy)]
struct Placed<'p> {
    picture: &'p Bitmap,
    left: u32,
    top: u32,
}

impl<'p> Laid<'p> {
    /// `old` and `new` laid so that what `shift` has further on in the new one falls on what is
    /// the same in the old one, but for the part of a pixel that it has over whole ones.
    fn of([old, new]: [&'p Bitmap; 2], Shift(shift): Shift) -> Laid<'p> {
        let further = |by: i64| u32::try_from(by.max(0)).unwrap_or(u32::MAX);
        let [across, down] = shift.map(|by| by.div_euclid(shift::PARTS));
        Laid {
            old: Placed {
                picture: old,
                left: further(across),
                top: further(down),
            },
            new: Placed {
                picture: new,
                left: further(-across),
                top: further(-down),
            },
        }
    }

    /// How wide and how high the two pictures are together.
    fn size(&self) -> (u32, u32) {
        let (old, new) = (self.old.end(), self.new.end());
        (old.0.max(new.0), old.1.max(new.1))
    }

    /// How far a row goes that has pixels of either picture.
    fn width(&self, y: u32) -> usize {
        let width = |of: &Placed| if of.has(y) { of.end().0 } else { 0 };
        place(width(&self.old).max(width(&self.new)))
    }

    /// Whether the row `y` is the same in both, looked at as bytes.
    fn is_same(&self, y: u32) -> bool {
        self.old.left == self.new.left && self.old.bytes(y) == self.new.bytes(y)
    }
}

impl<'p> Placed<'p> {
    /// The column to the right of it, and the row below it.
    fn end(&self) -> (u32, u32) {
        let Bitmap { width, height, .. } = self.picture;
        (
            self.left.saturating_add(*width),
            self.top.saturating_add(*height),
        )
    }

    /// Whether it has pixels in the row `y`.
    fn has(&self, y: u32) -> bool {
        (self.top..self.end().1).contains(&y)
    }

    /// The bytes of its pixels in the row `y`, three of each; none where it has none.
    fn bytes(&self, y: u32) -> &'p [u8] {
        if !self.has(y) {
            return &[];
        }
        let start = place(y - self.top).saturating_mul(self.picture.stride);
        let length = place(self.picture.width).saturating_mul(PAPER.len());
        let row = start..start.saturating_add(length);
        self.picture.data.get(row).unwrap_or_default()
    }

    /// The row `y` from the first column on, without an end: its pixels, and paper on either
    /// side of them.
    fn row(&self, y: u32) -> impl Iterator<Item = [u8; 3]> + 'p {
        let pixels = self.bytes(y).chunks_exact(PAPER.len()).map(rgb);
        let before = std::iter::repeat_n(PAPER, place(self.left));
        before.chain(pixels).chain(std::iter::repeat(PAPER))
    }

    /// The pixel in the column `x` and the row `y`, which is paper where there is none of it.
    fn pixel(&self, x: i64, y: i64) -> [u8; 3] {
        let row = u32::try_from(y).map(|y| self.bytes(y)).unwrap_or_default();
        let start =
            usize::try_from(x - i64::from(self.left)).map(|x| x.saturating_mul(PAPER.len()));
        let pixel = start
            .ok()
            .and_then(|start| row.get(start..)?.get(..PAPER.len()));
        pixel.map_or(PAPER, rgb)
    }

    /// By how much the pixels round the one in the column `x` and the row `y`, and that one,
    /// differ among themselves in each channel.
    fn range(&self, x: i64, y: i64) -> [u8; 3] {
        let (mut least, mut most) = ([u8::MAX; 3], [0; 3]);
        for (x, y) in (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y))) {
            let pixel = self.pixel(x, y);
            for ((channel, least), most) in pixel.iter().zip(&mut least).zip(&mut most) {
                (*least, *most) = ((*least).min(*channel), (*most).max(*channel));
            }
        }
        let [r, g, b] = most;
        let [r0, g0, b0] = least;
        [r - r0, g - g0, b - b0]
    }
}

/// Two pages drawn at one scale, the old one first.
struct Compared<'a> {
    pages: [&'a Page; 2],
    pictures: [Bitmap; 2],
    /// What is said of each of them.
    sides: [VisualSide; 2],
    options: &'a VisualOptions,
    /// How many pixels a point is.
    scale: f64,
    /// How the pictures are laid on each other. Of the new one, what this has over whole pixels
    /// is taken off already.
    shift: Shift,
    /// How much of a channel a pixel may have to be another by, beside the threshold, for lying a
    /// sixteenth of a pixel further on, across and down: nothing where no shift is looked for.
    slack: u8,
    /// What is left out, in pixels of the old picture: the first column and row of each
    /// rectangle, and the first after it, which may be past the picture's sides.
    ignored: Vec<[i64; 4]>,
    /// What the two pages draw that is not the same on both, where that was asked for.
    objects: Option<objects::Found>,
}

impl<'a> Compared<'a> {
    fn of(old: &'a Page, new: &'a Page, options: &'a VisualOptions) -> Compared<'a> {
        // Within the pixels that both documents let a page have.
        let most = [old, new].map(|page| crate::limits::of(&page.doc).drawing.max_page_pixels);
        let most = most[0].min(most[1]);
        // The scale is that of a page as wide as the wider of the two and as high as the higher.
        let ((width, height), (other_width, other_height)) = (old.size(), new.size());
        let both = Sheet {
            crop: (0.0, 0.0, width.max(other_width), height.max(other_height)),
            rotation: 0,
            unit: 1.0,
            clamp: Clamp::Area(most),
        };
        let mut render = whole(&options.render, PixelFormat::Rgb8);
        for _ in 0..MOST_SCALED {
            let (asked, applied) = both.scales(&render);
            render.scale = applied;
            if applied == asked {
                break;
            }
        }
        let drawn = [old, new].map(|page| {
            let mut picture = page.render(&render);
            let side = VisualSide {
                page: page.index(),
                width: picture.width,
                height: picture.height,
                warnings: std::mem::take(&mut picture.warnings),
            };
            (picture, side)
        });
        let [(old_picture, old_side), (new_picture, new_side)] = drawn;
        let on_it = |region: &&IgnoredRegion| region.page.is_none_or(|page| page == old.index());
        let ignored = options.ignored.iter().filter(on_it);
        let mut compared = Compared {
            pages: [old, new],
            pictures: [old_picture, new_picture],
            sides: [old_side, new_side],
            options,
            scale: render.scale,
            shift: Shift::default(),
            slack: 0,
            ignored: ignored
                .map(|region| touched(old, render.scale, region))
                .collect(),
            objects: None,
        };
        if options.align > 0.0 {
            compared.slack = SLACK;
            // The cast holds what is further than any page is wide.
            compared.align((options.align * render.scale).floor() as u32, &render);
        }
        if options.objects {
            compared.objects = Some(compared.objects());
        }
        compared
    }

    /// [`VisualOptions::gap`], where it is a distance.
    fn gap(&self) -> f64 {
        if self.options.gap.is_finite() {
            self.options.gap.max(0.0)
        } else {
            0.0
        }
    }

    /// The two pictures as they lie.
    fn laid(&self) -> Laid<'_> {
        let [old, new] = &self.pictures;
        Laid::of([old, new], self.shift)
    }

    /// Fills in how much each pixel of the row `y` differs, as far as one that does may be, and
    /// nothing for one that does not. Answers whether one does.
    fn differing(&self, laid: &Laid, y: u32, out: &mut Vec<u8>) -> bool {
        out.clear();
        if laid.is_same(y) {
            return false;
        }
        let threshold = self.options.threshold;
        let pixels = laid.old.row(y).zip(laid.new.row(y)).take(laid.width(y));
        out.extend((0i64..).zip(pixels).map(|(x, (old, new))| {
            let channels = old.into_iter().zip(new);
            let by = channels.fold(0, |by, (a, b)| by.max(a.abs_diff(b)));
            if by > threshold && !(self.slack > 0 && self.is_placed(laid, x, i64::from(y))) {
                by
            } else {
                0
            }
        }));
        for left_out in self.left_out(laid, y) {
            let end = left_out.end.min(out.len());
            out.get_mut(left_out.start..end).unwrap_or_default().fill(0);
        }
        out.iter().any(|by| *by > 0)
    }

    /// Whether a pixel is another by no more than the threshold and what lying a sixteenth of a
    /// pixel further on may have made of it. That is no more than [`SLACK`], and no more than
    /// the pixels round it differ among themselves in either picture, since what it is then is
    /// some of each of them.
    fn is_placed(&self, laid: &Laid, x: i64, y: i64) -> bool {
        let (old, new) = (laid.old.pixel(x, y), laid.new.pixel(x, y));
        let ranges = laid.old.range(x, y).into_iter().zip(laid.new.range(x, y));
        let mut channels = old.into_iter().zip(new).zip(ranges);
        channels.all(|((old, new), (in_old, in_new))| {
            let slack = self.slack.min(in_old).min(in_new);
            old.abs_diff(new) <= self.options.threshold.saturating_add(slack)
        })
    }

    /// Which pixels of the row `y` are left out, in order and apart from each other.
    fn left_out(&self, laid: &Laid, y: u32) -> Vec<Range<usize>> {
        let width = i64::from(laid.size().0);
        let y = i64::from(y) - i64::from(laid.old.top);
        let on_it = |rectangle: &&[i64; 4]| (rectangle[1]..rectangle[3]).contains(&y);
        let rectangles = self.ignored.iter().filter(on_it);
        let stretches = rectangles.map(|[left, _, right, _]| {
            let on_row = |x: i64| {
                let x = x.saturating_add(i64::from(laid.old.left));
                usize::try_from(x.clamp(0, width)).unwrap_or(0)
            };
            (on_row(*left), on_row(*right))
        });
        let mut stretches: Vec<(usize, usize)> = stretches.collect();
        crate::sort::ascending(&mut stretches);
        let mut apart: Vec<Range<usize>> = Vec::new();
        for (left, right) in stretches {
            match apart.last_mut() {
                Some(last) if left <= last.end => last.end = right.max(last.end),
                _ => apart.push(left..right),
            }
        }
        apart
    }

    /// Where the two pages differ.
    fn answer(self) -> VisualPage {
        let gap = self.gap();
        // Two pixels with none between them are one apart. The cast holds what is too large.
        let asked = ((gap * self.scale).floor() as u32).saturating_add(1);
        let laid = self.laid();
        let differing = |y: u32, out: &mut Vec<u8>| self.differing(&laid, y, out);
        let (regions, reach) = regions::grouped(laid.size(), asked, differing);
        let region = |region: &regions::Region| self.region(&laid, region);
        let regions = regions.iter().map(region).collect();
        let points = |parts: i64| parts as f64 / shift::PARTS as f64 / self.scale;
        let [across, down] = self.shift.0.map(points);
        let [old, new] = self.sides;
        VisualPage {
            old,
            new,
            scale: self.scale,
            gap: if reach == asked {
                gap
            } else {
                f64::from(reach - 1) / self.scale
            },
            shift: (across, down),
            regions,
            objects: self.objects.map(|found| found.objects),
        }
    }

    /// What is said of a region of pixels.
    fn region(&self, laid: &Laid, region: &regions::Region) -> VisualRegion {
        let corners = [(region.left, region.top), (region.right, region.bottom)];
        // Where on `page` that is whose picture lies so and is drawn `over` parts of a pixel
        // further to the left and up.
        let on = |page: &Page, placed: &Placed, over: [i64; 2]| {
            let [over_x, over_y] = over.map(|over| over as f64 / shift::PARTS as f64);
            let corner = |(x, y): (u32, u32)| {
                let x = f64::from(x) - f64::from(placed.left) + over_x;
                let y = f64::from(y) - f64::from(placed.top) + over_y;
                page.placed_from(self.scale, (x, y))
            };
            let [one, other] = corners.map(corner);
            (
                one.0.min(other.0),
                one.1.min(other.1),
                one.0.max(other.0),
                one.1.max(other.1),
            )
        };
        let [old, new] = self.pages;
        VisualRegion {
            pixels: PixelRegion::new(
                region.left,
                region.top,
                region.right - region.left,
                region.bottom - region.top,
            ),
            old: on(old, &laid.old, [0, 0]),
            new: on(new, &laid.new, self.shift.over()),
            differing: region.count,
            greatest: region.greatest,
        }
    }
}

/// The pixels that `region` touches of the picture of `page` at `scale`: the first column and
/// row, and the first after it.
fn touched(page: &Page, scale: f64, region: &IgnoredRegion) -> [i64; 4] {
    /// Past the sides of every page.
    const FAR: f64 = 1e12;
    /// As much of a pixel as no render shows at its left, its right or its lower side, which is
    /// more than rounding is off by. At its upper side one shows whatever there is.
    const NOTHING: f64 = 1.0 / 1024.0;
    let view = page.base_at(scale);
    let (x0, y0, x1, y1) = region.rect;
    let on_picture = |x: f64, y: f64| view.apply(x.clamp(-FAR, FAR), y.clamp(-FAR, FAR));
    let (one, other) = (on_picture(x0, y0), on_picture(x1, y1));
    let first = |a: f64, b: f64| (a.min(b) + NOTHING).floor() as i64;
    [
        first(one.0, other.0),
        first(one.1, other.1),
        (one.0.max(other.0) - NOTHING).ceil() as i64,
        one.1.max(other.1).ceil() as i64,
    ]
}

/// `render`, for a page that is drawn whole and opaque, in light and as `format` has it.
fn whole(render: &RenderOptions, format: PixelFormat) -> RenderOptions {
    RenderOptions {
        format,
        allow_cmyk: false,
        region: None,
        transparent: false,
        premultiplied: false,
        destination: None,
        ..render.clone()
    }
}

/// A count of pixels as a place among them.
fn place(at: u32) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

/// The three channels of a pixel, which are all of `pixel`.
fn rgb(pixel: &[u8]) -> [u8; 3] {
    match pixel {
        [r, g, b] => [*r, *g, *b],
        _ => PAPER,
    }
}

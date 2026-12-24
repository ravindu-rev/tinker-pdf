//! Two pages compared by their pictures (`docs/features/rendering.md`, "Two pages compared by
//! their pictures"): [`Page::compare_visually`].
//!
//! Both pages are drawn at one scale, each as [`Page::render`] draws it, and laid on each other
//! with their upper left corners together ([`Compared`]). [`regions`] groups the pixels that
//! differ. Everything that is worked out from pixels is worked out in integers (ruling 4).

mod regions;

use crate::{Bitmap, Clamp, Page, PixelFormat, PixelRegion, RenderOptions, RenderWarning, Sheet};

/// How two pages are compared by their pictures ([`Page::compare_visually`]).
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
        }
    }
}

/// What two pages look like beside each other: the answer of [`Page::compare_visually`].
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
    /// Where the pages differ, from the top down and then from the left.
    pub regions: Vec<VisualRegion>,
}

/// One of the two pages compared by their pictures.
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
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VisualRegion {
    /// Where it is, in pixels of the two pictures laid on each other.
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
    /// Whether the two pages look the same: they are as large as each other and differ nowhere.
    #[must_use]
    pub fn is_same(&self) -> bool {
        let size = |side: &VisualSide| (side.width, side.height);
        size(&self.old) == size(&self.new) && self.regions.is_empty()
    }
}

impl Page {
    /// Where this page and `new`, a page of this document or of another, look different.
    ///
    /// Both are drawn at one scale and laid on each other with their upper left corners
    /// together. A pixel differs where its red, its green or its blue is further from that in
    /// the other picture than [`VisualOptions::threshold`]; past the sides of a page there is
    /// white paper. Pixels that differ and are no further apart than [`VisualOptions::gap`] are
    /// one region, and so is whatever hangs together by such pixels.
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{Document, VisualOptions};
    /// let old = Document::open(std::fs::read("plan-1.pdf")?)?;
    /// let new = Document::open(std::fs::read("plan-2.pdf")?)?;
    /// if let Some((old, new)) = old.page(0).zip(new.page(0)) {
    ///     for region in old.compare_visually(&new, &VisualOptions::default()).regions {
    ///         println!("{:?} differs", region.new);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn compare_visually(&self, new: &Page, options: &VisualOptions) -> VisualPage {
        Compared::of(self, new, options).answer()
    }
}

/// White paper, which is what there is past the sides of a page.
const PAPER: [u8; 3] = [u8::MAX; 3];

/// How many times a scale is taken down that is too large for the pages: each time takes the
/// square root of what they have too many pixels by, or what is left of it by rounding.
const MOST_SCALED: usize = 64;

/// Two pages drawn at one scale, the old one first, their upper left corners together.
struct Compared<'a> {
    pages: [&'a Page; 2],
    pictures: [Bitmap; 2],
    options: &'a VisualOptions,
    /// How many pixels a point is.
    scale: f64,
}

impl<'a> Compared<'a> {
    fn of(old: &'a Page, new: &'a Page, options: &'a VisualOptions) -> Compared<'a> {
        // The scale is that of a page as wide as the wider of the two and as high as the higher.
        let ((width, height), (other_width, other_height)) = (old.size(), new.size());
        let both = Sheet {
            crop: (0.0, 0.0, width.max(other_width), height.max(other_height)),
            rotation: 0,
            unit: 1.0,
            clamp: Clamp::Area,
        };
        let mut render = RenderOptions {
            format: PixelFormat::Rgb8,
            allow_cmyk: false,
            region: None,
            transparent: false,
            premultiplied: false,
            destination: None,
            ..options.render.clone()
        };
        for _ in 0..MOST_SCALED {
            let (asked, applied) = both.scales(&render);
            render.scale = applied;
            if applied == asked {
                break;
            }
        }
        let pages = [old, new];
        Compared {
            pages,
            pictures: pages.map(|page| page.render(&render)),
            options,
            scale: render.scale,
        }
    }

    /// How wide and how high the two pictures are together.
    fn size(&self) -> (u32, u32) {
        let [old, new] = &self.pictures;
        (old.width.max(new.width), old.height.max(new.height))
    }

    /// Fills in how much each pixel of the row `y` differs, as far as one that does may be, and
    /// nothing for one that does not. Answers whether one does.
    fn differing(&self, y: u32, out: &mut Vec<u8>) -> bool {
        out.clear();
        let [old, new] = self.pictures.each_ref().map(|picture| row(picture, y));
        if old == new {
            return false;
        }
        let width = old.len().max(new.len()) / PAPER.len();
        let pixels = on_paper(old).zip(on_paper(new)).take(width);
        out.extend(pixels.map(|(old, new)| {
            let channels = old.into_iter().zip(new);
            let by = channels.fold(0, |by, (a, b)| by.max(a.abs_diff(b)));
            if by > self.options.threshold {
                by
            } else {
                0
            }
        }));
        out.iter().any(|by| *by > 0)
    }

    /// Where the two pages differ.
    fn answer(self) -> VisualPage {
        let gap = if self.options.gap.is_finite() {
            self.options.gap.max(0.0)
        } else {
            0.0
        };
        // Two pixels with none between them are one apart. The cast holds what is too large.
        let asked = ((gap * self.scale).floor() as u32).saturating_add(1);
        let differing = |y: u32, out: &mut Vec<u8>| self.differing(y, out);
        let (regions, reach) = regions::grouped(self.size(), asked, differing);
        let regions = regions.iter().map(|region| self.region(region)).collect();
        let [old, new] = self.pages.map(Page::index);
        let [old_picture, new_picture] = self.pictures;
        let side = |page: u32, picture: Bitmap| VisualSide {
            page,
            width: picture.width,
            height: picture.height,
            warnings: picture.warnings,
        };
        VisualPage {
            old: side(old, old_picture),
            new: side(new, new_picture),
            scale: self.scale,
            gap: if reach == asked {
                gap
            } else {
                f64::from(reach - 1) / self.scale
            },
            regions,
        }
    }

    /// What is said of a region of pixels.
    fn region(&self, region: &regions::Region) -> VisualRegion {
        let corners = [(region.left, region.top), (region.right, region.bottom)];
        let [old, new] = self.pages.map(|page| {
            let corner =
                |(x, y): (u32, u32)| page.placed_from(self.scale, (f64::from(x), f64::from(y)));
            let [one, other] = corners.map(corner);
            (
                one.0.min(other.0),
                one.1.min(other.1),
                one.0.max(other.0),
                one.1.max(other.1),
            )
        });
        VisualRegion {
            pixels: PixelRegion::new(
                region.left,
                region.top,
                region.right - region.left,
                region.bottom - region.top,
            ),
            old,
            new,
            differing: region.count,
            greatest: region.greatest,
        }
    }
}

/// The bytes of a picture's row, three of each pixel; none past its last row.
fn row(picture: &Bitmap, y: u32) -> &[u8] {
    if y >= picture.height {
        return &[];
    }
    let place = |at: u32| usize::try_from(at).unwrap_or(usize::MAX);
    let start = place(y).saturating_mul(picture.stride);
    let length = place(picture.width).saturating_mul(PAPER.len());
    let row = start..start.saturating_add(length);
    picture.data.get(row).unwrap_or_default()
}

/// The pixels of a row, and then paper without an end.
fn on_paper(row: &[u8]) -> impl Iterator<Item = [u8; 3]> + '_ {
    let pixels = row.chunks_exact(PAPER.len()).map(|pixel| match pixel {
        [r, g, b] => [*r, *g, *b],
        _ => PAPER,
    });
    pixels.chain(std::iter::repeat(PAPER))
}

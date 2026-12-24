//! The frames of a transition from one page to the next (12.4.4), for a host
//! that shows a document as a presentation.
//!
//! Feature documentation: `docs/features/rendering.md`, "Transitions", which says
//! of every style which pixel of a frame is which page's.
//!
//! A page's transition is what [`Page::transition`](crate::Page::transition)
//! reads, and its frames are made of the two pages as the host has rendered them
//! for its screen, each as large as that. They are integers from there on
//! (ruling 4), and frame `n` is a function of nothing but the style, the two
//! pictures and `n`: a host shows the frames its clock comes to, whichever it
//! leaves out.
//!
//! ```
//! use tinker_pdf::transitions;
//! use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
//!
//! let mut builder = DocumentBuilder::new();
//! for colour in [b"1 0 0 rg 0 0 40 20 re f", b"0 0 1 rg 0 0 40 20 re f"] {
//!     builder.add_page(40.0, 20.0, |page| page.raw(colour));
//! }
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! let wipe = tinker_pdf::PageTransition {
//!     style: tinker_pdf::TransitionStyle::Wipe { direction: Default::default() },
//!     duration: 0.5,
//! };
//! assert!(editor.set_page_transition(1, Some(&wipe)));
//! let document = Document::open(editor.save(&Default::default()))?;
//!
//! let options = RenderOptions::default();
//! let [old, new] = [0, 1].map(|page| document.page(page).expect("a page").render(&options));
//! let style = document.page(1).and_then(|page| page.transition()).expect("it has one").style;
//! let half = transitions::frame(&style, &old, &new, 15, 30).expect("two pictures of one size");
//! let (middle, end) = (half.stride / 2, half.stride);
//! assert_eq!(half.data[..middle], new.data[..middle]);
//! assert_eq!(half.data[middle..end], old.data[middle..end]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use tinker_pdf_cos::{
    TransitionDirection as Direction, TransitionLines as Lines, TransitionMotion as Motion,
    TransitionStyle as Style,
};

use crate::Bitmap;

/// How many blinds a `/Blinds` has: 12.4.4 has the lines evenly over the screen,
/// and not how many they are.
const BLINDS: u64 = 8;

/// The pixels of a square that a page dissolves by, one after another in each.
const ORDERED: u64 = 64 * 64;

/// The size that a changed part of a page is drawn at, in parts of its own.
const WHOLE: i64 = 4096;

/// What is on the screen when `at` of the `of` steps are over in which `new` comes
/// to it in the place of `old`: `old` at none of them, `new` when all are over, and
/// between them what `style` has there. Its rows are packed, and its warnings are
/// those of the pages it shows.
///
/// `None` for two bitmaps that are not of one size, one format and one space, or of
/// which one has not the rows it says.
#[must_use]
pub fn frame(style: &Style, old: &Bitmap, new: &Bitmap, at: u32, of: u32) -> Option<Bitmap> {
    let (old_rows, new_rows) = (Rows::of(old)?, Rows::of(new)?);
    let is_alike = old.width == new.width && old.height == new.height;
    if !is_alike
        || old.format != new.format
        || old.premultiplied != new.premultiplied
        || old.space != new.space
    {
        return None;
    }
    let stage = Stage {
        old: old_rows,
        new: new_rows,
        width: u64::from(old.width),
        height: u64::from(old.height),
        at: u64::from(at),
        of: u64::from(of),
    };
    let warnings = match *style {
        _ if at == 0 && of > 0 => old.warnings.clone(),
        Style::Replace => new.warnings.clone(),
        _ if at >= of => new.warnings.clone(),
        _ => [old.warnings.as_slice(), new.warnings.as_slice()].concat(),
    };
    let data = match *style {
        _ if at == 0 && of > 0 => stage.drawn(Pixel::Old),
        _ if at >= of => stage.drawn(Pixel::New),
        Style::Replace => stage.drawn(Pixel::New),
        Style::Fade => stage.faded(old),
        Style::Split { lines, motion } => {
            let is_new = stage.split(lines, motion);
            stage.revealed(|x, y| is_new[stage.depth_in(lines, x, y)])
        }
        Style::Blinds { lines } => {
            let is_new = stage.blinds(lines);
            stage.revealed(|x, y| is_new[stage.depth_in(lines, x, y)])
        }
        Style::Box { motion } => {
            let down = stage.split(Lines::Horizontal, motion);
            let across = stage.split(Lines::Vertical, motion);
            stage.revealed(|x, y| match motion {
                Motion::Inward => down[y as usize] || across[x as usize],
                Motion::Outward => down[y as usize] && across[x as usize],
            })
        }
        Style::Wipe { direction } => {
            let line = stage.part(stage.way(direction));
            stage.revealed(|x, y| stage.depth(direction, x, y) < line)
        }
        Style::Dissolve => {
            let gone = stage.part(ORDERED);
            stage.revealed(|x, y| place(x, y) < gone)
        }
        Style::Glitter { direction } => {
            let way = stage.way(direction);
            let band = way.div_ceil(4);
            let front = stage.part(way + band);
            stage.revealed(|x, y| {
                let behind = front.saturating_sub(stage.depth(direction, x, y));
                u128::from(place(x, y)) * u128::from(band)
                    < u128::from(ORDERED) * u128::from(behind)
            })
        }
        Style::Push { direction } => stage.slid(direction, true, true),
        Style::Cover { direction } => stage.slid(direction, true, false),
        Style::Uncover { direction } => stage.slid(direction, false, true),
        Style::Fly {
            motion,
            direction,
            scale,
            opaque,
        } => stage.flown(motion, direction, scale, opaque),
    };
    Some(Bitmap {
        width: old.width,
        height: old.height,
        format: old.format,
        stride: stage.old.bytes,
        data,
        warnings,
        premultiplied: old.premultiplied,
        stats: None,
        space: old.space.clone(),
    })
}

/// The place a pixel has in the order in which those of its square of 64 by 64 go
/// where a page dissolves, Bayer's: the lowest bits of where it is count most.
fn place(x: u64, y: u64) -> u64 {
    (0..6).fold(0, |place, bit| {
        let (x, y) = (x >> bit & 1, y >> bit & 1);
        place << 2 | (x ^ y) << 1 | y
    })
}

/// Which pixel of which page one of a frame is.
#[derive(Clone, Copy)]
enum Pixel {
    Old(u64, u64),
    New(u64, u64),
}

/// The rows of a bitmap, without what may be between them.
#[derive(Clone, Copy)]
struct Rows<'b> {
    data: &'b [u8],
    stride: usize,
    /// The bytes of a pixel, and of a row.
    pixel: usize,
    bytes: usize,
}

impl<'b> Rows<'b> {
    fn of(bitmap: &'b Bitmap) -> Option<Rows<'b>> {
        let pixel = bitmap.components();
        let bytes = (bitmap.width as usize).checked_mul(pixel)?;
        let rows = bitmap.height as usize;
        let last = rows.checked_sub(1)?.checked_mul(bitmap.stride)?;
        let is_whole = bytes > 0 && bitmap.stride >= bytes;
        (is_whole && bitmap.data.len() >= last.checked_add(bytes)?).then_some(Rows {
            data: &bitmap.data,
            stride: bitmap.stride,
            pixel,
            bytes,
        })
    }

    fn row(&self, y: u64) -> &'b [u8] {
        let from = y as usize * self.stride;
        self.data.get(from..from + self.bytes).unwrap_or_default()
    }

    fn pixel(&self, x: u64, y: u64) -> &'b [u8] {
        let from = x as usize * self.pixel;
        self.row(y).get(from..from + self.pixel).unwrap_or_default()
    }
}

/// Two pages on a screen, so many steps on the way from the one to the other.
struct Stage<'b> {
    old: Rows<'b>,
    new: Rows<'b>,
    width: u64,
    height: u64,
    at: u64,
    of: u64,
}

impl Stage<'_> {
    /// How much of `whole` is over by now, rounded down.
    fn part(&self, whole: u64) -> u64 {
        let part = u128::from(whole) * u128::from(self.at) / u128::from(self.of.max(1));
        u64::try_from(part).unwrap_or(whole)
    }

    /// The frame whose pixels are what `pick` says of each.
    fn drawn(&self, pick: impl Fn(u64, u64) -> Pixel) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.old.bytes * self.height as usize);
        for y in 0..self.height {
            for x in 0..self.width {
                data.extend_from_slice(match pick(x, y) {
                    Pixel::Old(x, y) => self.old.pixel(x, y),
                    Pixel::New(x, y) => self.new.pixel(x, y),
                });
            }
        }
        data
    }

    /// The frame that has the new page where `is_new`, and the old one elsewhere.
    fn revealed(&self, is_new: impl Fn(u64, u64) -> bool) -> Vec<u8> {
        self.drawn(|x, y| match is_new(x, y) {
            true => Pixel::New(x, y),
            false => Pixel::Old(x, y),
        })
    }

    /// How long the way is that something goes across the screen, and how far on it
    /// a pixel is: in pixels, and where it goes from corner to corner in what has the
    /// other two be equally far.
    fn way(&self, direction: Direction) -> u64 {
        match direction {
            Direction::LeftToRight | Direction::RightToLeft => self.width,
            Direction::TopToBottom | Direction::BottomToTop => self.height,
            Direction::TopLeftToBottomRight => 2 * self.width * self.height,
        }
    }

    fn depth(&self, direction: Direction, x: u64, y: u64) -> u64 {
        match direction {
            Direction::LeftToRight => x,
            Direction::RightToLeft => self.width - 1 - x,
            Direction::TopToBottom => y,
            Direction::BottomToTop => self.height - 1 - y,
            Direction::TopLeftToBottomRight => x * self.height + y * self.width,
        }
    }

    /// The side that lines go along, down where they lie and across where they stand.
    fn side(&self, lines: Lines) -> u64 {
        match lines {
            Lines::Horizontal => self.height,
            Lines::Vertical => self.width,
        }
    }

    fn depth_in(&self, lines: Lines, x: u64, y: u64) -> usize {
        match lines {
            Lines::Horizontal => y as usize,
            Lines::Vertical => x as usize,
        }
    }

    /// Which rows, or columns, two lines have gone over.
    fn split(&self, lines: Lines, motion: Motion) -> Vec<bool> {
        let side = self.side(lines);
        let gone = self.part(side);
        let left = (side - gone) / 2;
        let is_new = |at: u64| match motion {
            Motion::Inward => at < gone.div_ceil(2) || at >= side - gone / 2,
            Motion::Outward => (left..left + gone).contains(&at),
        };
        (0..side).map(is_new).collect()
    }

    /// Which rows, or columns, the lines of the blinds have gone over.
    fn blinds(&self, lines: Lines) -> Vec<bool> {
        let side = self.side(lines);
        let mut is_new = Vec::with_capacity(side as usize);
        for blind in 0..BLINDS {
            let blind = (blind + 1) * side / BLINDS - blind * side / BLINDS;
            let gone = self.part(blind);
            is_new.extend((0..blind).map(|at| at < gone));
        }
        is_new
    }

    /// The frame in which the new page slides in, the old one out, or both.
    fn slid(&self, direction: Direction, comes: bool, goes: bool) -> Vec<u8> {
        let (gone_x, gone_y) = (self.part(self.width), self.part(self.height));
        let (width, height) = (self.width as i64, self.height as i64);
        let (gone_x, gone_y) = (gone_x as i64, gone_y as i64);
        // Where the corner of each is by now.
        let (new, old) = match direction {
            Direction::LeftToRight => ((gone_x - width, 0), (gone_x, 0)),
            Direction::RightToLeft => ((width - gone_x, 0), (-gone_x, 0)),
            Direction::TopToBottom => ((0, gone_y - height), (0, gone_y)),
            Direction::BottomToTop => ((0, height - gone_y), (0, -gone_y)),
            Direction::TopLeftToBottomRight => {
                ((gone_x - width, gone_y - height), (gone_x, gone_y))
            }
        };
        let new = if comes { new } else { (width, height) };
        let old = if goes { old } else { (0, 0) };
        let within = |corner: (i64, i64), x: u64, y: u64| {
            let (x, y) = (x as i64 - corner.0, y as i64 - corner.1);
            let is_within = (0..width).contains(&x) && (0..height).contains(&y);
            is_within.then_some((x as u64, y as u64))
        };
        self.drawn(|x, y| match (within(new, x, y), within(old, x, y)) {
            (Some((x, y)), _) => Pixel::New(x, y),
            (None, Some((x, y))) => Pixel::Old(x, y),
            // Where both have gone by, what they leave is the new page.
            (None, None) => Pixel::New(x, y),
        })
    }

    /// The frame in which what is other on the new page comes to its place over the
    /// old one, or what was other on the old page leaves its over the new.
    fn flown(
        &self,
        motion: Motion,
        direction: Option<Direction>,
        scale: f64,
        opaque: bool,
    ) -> Vec<u8> {
        let is_other = |x: u64, y: u64| self.old.pixel(x, y) != self.new.pixel(x, y);
        let (mut left, mut top, mut right, mut foot) = (self.width, self.height, 0, 0);
        for y in 0..self.height {
            for x in (0..self.width).filter(|x| is_other(*x, y)) {
                (left, right) = (left.min(x), right.max(x + 1));
                (top, foot) = (top.min(y), foot.max(y + 1));
            }
        }
        let far = match scale.is_finite() && scale > 0.0 {
            true => (scale * WHOLE as f64)
                .round()
                .clamp(1.0, (WHOLE * WHOLE) as f64) as i64,
            false => WHOLE,
        };
        let on = |from: i64, to: i64| match to >= from {
            true => from + self.part((to - from) as u64) as i64,
            false => from - self.part((from - to) as u64) as i64,
        };
        let size = match motion {
            Motion::Inward => on(far, WHOLE),
            Motion::Outward => on(WHOLE, far),
        };
        let across = Axis::of(left, right, self.width, far);
        let down = Axis::of(top, foot, self.height, far);
        // Where what flies is from its place, along each side: a step to the right or
        // down is one along it.
        let moved = |axis: &Axis, forward: bool| match (motion, forward) {
            (Motion::Inward, true) => on(-axis.before, 0),
            (Motion::Inward, false) => on(axis.after, 0),
            (Motion::Outward, true) => on(0, axis.after),
            (Motion::Outward, false) => on(0, -axis.before),
        };
        let (moved_x, moved_y) = match direction {
            None => (0, 0),
            Some(Direction::LeftToRight) => (moved(&across, true), 0),
            Some(Direction::RightToLeft) => (moved(&across, false), 0),
            Some(Direction::TopToBottom) => (0, moved(&down, true)),
            Some(Direction::BottomToTop) => (0, moved(&down, false)),
            Some(Direction::TopLeftToBottomRight) => (moved(&across, true), moved(&down, true)),
        };
        self.drawn(|x, y| {
            let from = across
                .from(x, moved_x, size)
                .zip(down.from(y, moved_y, size));
            let from = from.filter(|(x, y)| opaque || is_other(*x, *y));
            match (motion, from) {
                (Motion::Inward, Some((x, y))) => Pixel::New(x, y),
                (Motion::Inward, None) => Pixel::Old(x, y),
                (Motion::Outward, Some((x, y))) => Pixel::Old(x, y),
                (Motion::Outward, None) => Pixel::New(x, y),
            }
        })
    }

    /// The frame in which the new page shows through the old, `like` which the two
    /// are.
    fn faded(&self, like: &Bitmap) -> Vec<u8> {
        let wide = like.format.is_wide();
        // A colour that is not multiplied by its alpha counts for as much of it as there is.
        let is_straight = like.format.has_alpha() && !like.premultiplied;
        let (left, over) = (u128::from(self.of - self.at), u128::from(self.at));
        let step = if wide { 2 } else { 1 };
        let value = |bytes: &[u8]| {
            let value = bytes
                .iter()
                .fold(0u32, |value, byte| value << 8 | u32::from(*byte));
            u128::from(value)
        };
        let mut data = Vec::with_capacity(self.old.bytes * self.height as usize);
        for y in 0..self.height {
            for x in 0..self.width {
                let (old, new) = (self.old.pixel(x, y), self.new.pixel(x, y));
                let colours = old.len() - if is_straight { step } else { 0 };
                let alpha = |pixel: &[u8]| pixel.get(colours..).map_or(1, value);
                let (old_part, new_part) = match is_straight {
                    true => (alpha(old) * left, alpha(new) * over),
                    false => (left, over),
                };
                let pairs = old.chunks_exact(step).zip(new.chunks_exact(step));
                for (index, (old, new)) in pairs.enumerate() {
                    let (old_part, new_part) = match index * step < colours {
                        true => (old_part, new_part),
                        false => (left, over),
                    };
                    let whole = old_part + new_part;
                    let mixed = value(old) * old_part + value(new) * new_part + whole / 2;
                    let mixed = mixed.checked_div(whole).unwrap_or(0) as u16;
                    match wide {
                        true => data.extend(mixed.to_be_bytes()),
                        false => data.push(mixed as u8),
                    }
                }
            }
        }
        data
    }
}

/// One side of what flies: from where to where it is at its place, and how far it is
/// from there to off the screen before that and after it, at the size it has there.
struct Axis {
    from: i64,
    to: i64,
    before: i64,
    after: i64,
}

impl Axis {
    fn of(from: u64, to: u64, side: u64, far: i64) -> Axis {
        let (from, to, side) = (from as i64, to as i64, side as i64);
        let (middle, half) = ((from + to) * WHOLE, (to - from) * far);
        Axis {
            from,
            to,
            before: -(-(middle + half)).div_euclid(2 * WHOLE),
            after: side - (middle - half).div_euclid(2 * WHOLE),
        }
    }

    /// Which pixel of its own what flies has at `at`, when it is `moved` from its
    /// place and drawn at `size`.
    fn from(&self, at: u64, moved: i64, size: i64) -> Option<u64> {
        let middle = self.from + self.to;
        let away = 2 * (at as i64 - moved) + 1 - middle;
        let own = (middle * size + away * WHOLE).div_euclid(2 * size);
        (self.from..self.to).contains(&own).then_some(own as u64)
    }
}

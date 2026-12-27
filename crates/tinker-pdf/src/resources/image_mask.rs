//! An image's own mask laid over its samples: a soft mask's grey (11.6.5.3)
//! or an explicit mask's stencil (8.9.6.3), multiplied into its alpha.
//!
//! The two need not have one size, since each is drawn on the unit square,
//! and the mask is often the finer: a scan held in layers lays a stencil of
//! its own resolution over a coarse layer of colour. So a masked image takes
//! the finer of the two along each side, and what is drawn is an ordinary
//! image with an alpha, on every device alike.

use tinker_pdf_render::{DecodedImage, ImagePlates};

use super::held_wide;

/// The most samples the grid a mask and its image meet on holds, as a
/// multiple of those the two hold between them: a tall image under a wide
/// mask meets it on a grid of the product of their longer sides.
const GRID_GROWTH: u64 = 4;

/// Lays `mask` over `image`, on the grid the two meet on ([`grid`]): the
/// image's samples carried to it where the mask is the finer, `smooth` where
/// one that asks to be smoothed is, and the mask's value at each multiplied
/// into the alpha the image has.
pub(super) fn lay(image: &mut DecodedImage, mask: &DecodedImage, smooth: bool, most: u64) {
    let (own, over) = ((image.width, image.height), (mask.width, mask.height));
    if own.0 == 0 || own.1 == 0 || over.0 == 0 || over.1 == 0 {
        return;
    }
    let to = grid(own, over, most);
    if to != own {
        carry(image, to, smooth);
    }
    // A stencil gives its paint: a sample it paints with shows the image's
    // (8.9.6.2). A soft mask is grey, so any channel is its value.
    match (mask.stencil, &mask.two_colour) {
        (true, Some(two)) => multiply(image, over, |at| {
            two.colours[usize::from(two.samples.get(at).is_some_and(|sample| *sample != 0))][3]
        }),
        (true, None) => multiply(image, over, |at| mask.alpha.get(at).copied().unwrap_or(255)),
        (false, _) => multiply(image, over, |at| {
            mask.rgb.get(at * 3).copied().unwrap_or(255)
        }),
    }
}

/// The samples along each side of the grid an image of `own` samples meets a
/// mask of `over` on: the finer of the two along each. Where that is more
/// than [`GRID_GROWTH`] times what the two hold, or more than the pixels of a
/// page, the mask's side is halved until it is not — down to the image's own
/// grid, which its samples are already on.
fn grid(own: (u32, u32), over: (u32, u32), most: u64) -> (u32, u32) {
    let samples = |(across, down): (u32, u32)| u64::from(across) * u64::from(down);
    let room = samples(own)
        .saturating_add(samples(over))
        .saturating_mul(GRID_GROWTH)
        .min(most);
    let side = |own: u32, over: u32, halvings: u32| own.max(over.div_ceil(1 << halvings));
    (0..32)
        .map(|n| (side(own.0, over.0, n), side(own.1, over.1, n)))
        .find(|&grid| grid == own || samples(grid) <= room)
        .unwrap_or(own)
}

/// Carries everything `image` holds a sample of to a finer grid of `to`
/// samples: each of the grid's reads the sample it lies in or, where it is to
/// be `smooth`, is interpolated between the four about it, as an image that
/// asks for `/Interpolate` and is drawn magnified without a mask is.
fn carry(image: &mut DecodedImage, to: (u32, u32), smooth: bool) {
    let from = (image.width, image.height);
    image.rgb = carried(&image.rgb, 3, from, to, smooth);
    if !image.alpha.is_empty() {
        image.alpha = carried(&image.alpha, 1, from, to, smooth);
    }
    if let Some(wide) = image.wide.as_mut().filter(|wide| !wide.rgb.is_empty()) {
        wide.rgb = carried(&wide.rgb, 3, from, to, smooth);
        // Interpolated on its own, a channel's top byte may be the next to
        // the byte beside it, which it is held to.
        for (value, byte) in wide.rgb.iter_mut().zip(&image.rgb) {
            *value = held_wide(*value, *byte);
        }
    }
    if let Some(ImagePlates::Tints {
        tints, channels, ..
    }) = &mut image.plates
    {
        *tints = carried(tints, *channels, from, to, smooth);
    }
    (image.width, image.height) = to;
}

/// `samples` of `channels` values each, an image of `from`, carried to a grid
/// of `to`, neither side of which is the shorter.
fn carried<T>(
    samples: &[T],
    channels: usize,
    from: (u32, u32),
    to: (u32, u32),
    smooth: bool,
) -> Vec<T>
where
    T: Copy + Default + Into<u64> + TryFrom<u64>,
{
    let row = from.0 as usize * channels;
    let value = |x: usize, y: usize, c: usize| {
        samples
            .get(y * row + x * channels + c)
            .copied()
            .unwrap_or_default()
    };
    let mut out = Vec::with_capacity((to.0 as usize * to.1 as usize).saturating_mul(channels));
    if smooth {
        let columns: Vec<Between> = (0..to.0).map(|x| Between::of(x, from.0, to.0)).collect();
        for y in 0..to.1 {
            let down = Between::of(y, from.1, to.1);
            for across in &columns {
                for c in 0..channels {
                    let along = |y: usize| {
                        across.of_two(
                            value(across.first, y, c).into(),
                            value(across.second, y, c).into(),
                        )
                    };
                    let sum = down.of_two(along(down.first), along(down.second));
                    let whole = across.whole * down.whole;
                    // A mean, no greater than the greatest of the four.
                    out.push(T::try_from((sum + whole / 2) / whole).unwrap_or_default());
                }
            }
        }
        return out;
    }
    let columns: Vec<usize> = (0..to.0).map(|x| lies_in(x, from.0, to.0)).collect();
    let mut last = None;
    for y in 0..to.1 {
        let at = lies_in(y, from.1, to.1);
        if last == Some(at) {
            // The grid's row before this one, which reads the same samples.
            out.extend_from_within(out.len() - to.0 as usize * channels..);
            continue;
        }
        last = Some(at);
        for &x in &columns {
            out.extend((0..channels).map(|c| value(x, at, c)));
        }
    }
    out
}

/// Which of `from` samples along a side the middle of sample `at` of a grid
/// of `to` lies in.
fn lies_in(at: u32, from: u32, to: u32) -> usize {
    ((2 * u64::from(at) + 1) * u64::from(from) / (2 * u64::from(to))) as usize
}

/// The two samples along a side whose middles the middle of a grid's sample
/// lies between, and the second's share of `whole`.
struct Between {
    first: usize,
    second: usize,
    share: u64,
    whole: u64,
}

impl Between {
    /// Sample `at` of a grid of `to` between `from` samples, the end ones
    /// reaching past their own middles to the edge.
    fn of(at: u32, from: u32, to: u32) -> Between {
        let whole = 2 * u64::from(to);
        let position = ((2 * u64::from(at) + 1) * u64::from(from)).saturating_sub(u64::from(to));
        let first = position / whole;
        Between {
            first: first as usize,
            second: (first + 1).min(u64::from(from.saturating_sub(1))) as usize,
            share: position % whole,
            whole,
        }
    }

    /// `first` and `second` in their shares, times `whole`.
    fn of_two(&self, first: u64, second: u64) -> u64 {
        first * (self.whole - self.share) + second * self.share
    }
}

/// Multiplies into `image`'s alpha what a mask of `over` samples gives by
/// index: at each of the image's, the mask's sample its corner lies in, or
/// the mean of all it covers where the mask is the finer still.
fn multiply(image: &mut DecodedImage, over: (u32, u32), value: impl Fn(usize) -> u8) {
    let covers = |at: u32, of: u32, over: u32| {
        let edge = |at: u32| (u64::from(at) * u64::from(over) / u64::from(of)) as usize;
        let first = edge(at);
        first..edge(at + 1).max(first + 1)
    };
    let columns: Vec<std::ops::Range<usize>> = (0..image.width)
        .map(|x| covers(x, image.width, over.0))
        .collect();
    let mut alpha = Vec::with_capacity(image.width as usize * image.height as usize);
    for y in 0..image.height {
        let rows = covers(y, image.height, over.1);
        for across in &columns {
            let at = |row: usize, x: usize| u64::from(value(row * over.0 as usize + x));
            let covered = (rows.len() * across.len()) as u64;
            let mean = if covered == 1 {
                at(rows.start, across.start)
            } else {
                let row = |row: usize| across.clone().map(|x| at(row, x)).sum::<u64>();
                (rows.clone().map(row).sum::<u64>() + covered / 2) / covered
            };
            let own = image.alpha.get(alpha.len()).copied().unwrap_or(255);
            alpha.push((u64::from(own) * mean / 255) as u8);
        }
    }
    image.alpha = alpha;
}

#[cfg(test)]
mod tests {
    use super::{carried, grid};
    use tinker_pdf_render::MAX_PAGE_PIXELS;

    /// **A mask and its image meet on the finer of the two along each side**,
    /// where that is no more than four times the samples they hold and no
    /// more than a page's pixels; past either the mask's side is halved until
    /// it is not, down to the image's own grid.
    #[test]
    fn a_mask_and_its_image_meet_on_the_finer_of_the_two() {
        for (image, mask, want, what) in [
            ((4, 4), (2, 2), (4, 4), "a coarser mask"),
            ((4, 4), (4, 4), (4, 4), "a mask of its size"),
            ((1, 1), (300, 200), (300, 200), "one sample"),
            ((310, 438), (2480, 3508), (2480, 3508), "a scan in layers"),
            (
                (1000, 2000),
                (2000, 1000),
                (2000, 2000),
                "each the finer once",
            ),
            // 2^16 samples each: 2^19 is four times both, and the product of
            // the longer sides 2^32, so the mask's is halved thirteen times.
            (
                (1 << 16, 1),
                (1, 1 << 16),
                (1 << 16, 8),
                "a cross of two lines",
            ),
            // 2^28 samples of mask: a page's 2^26 is a halving of both sides.
            (
                (1, 1),
                (1 << 14, 1 << 14),
                (1 << 13, 1 << 13),
                "a mask past a page",
            ),
            // The image is past a page's pixels itself, and stays as it is.
            (
                (1 << 14, 1 << 14),
                (1 << 15, 1),
                (1 << 14, 1 << 14),
                "an image past a page",
            ),
        ] {
            assert_eq!(grid(image, mask, MAX_PAGE_PIXELS), want, "{what}");
            let held = u64::from(want.0) * u64::from(want.1);
            assert!(held <= MAX_PAGE_PIXELS || want == image, "{what}");
        }
    }

    /// **A sample carried to a finer grid is repeated**, whole where the sides
    /// divide and otherwise wherever the middle of the grid's sample lies in
    /// it: three samples over four are the first, the second twice and the
    /// third, their edges at 4/3 and 8/3.
    #[test]
    fn a_sample_carried_to_a_finer_grid_is_repeated() {
        let grey = |samples: &[u8], from, to| carried(samples, 1, from, to, false);
        assert_eq!(
            grey(&[1, 2, 3, 4], (2, 2), (4, 4)),
            [1, 1, 2, 2, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 4, 4]
        );
        assert_eq!(grey(&[1, 2, 3], (3, 1), (4, 1)), [1, 2, 2, 3]);
        assert_eq!(grey(&[1, 2, 3], (1, 3), (1, 4)), [1, 2, 2, 3]);
        assert_eq!(
            carried(&[1u16, 2, 3, 40, 50, 60], 3, (2, 1), (4, 1), false),
            [1, 2, 3, 1, 2, 3, 40, 50, 60, 40, 50, 60]
        );
    }

    /// **Under `/Interpolate` it lies between the two about it**: over four, a
    /// sample of 0 and one of 80 have their middles at 1 and at 3, so the
    /// grid's, at 1/2, 3/2, 5/2 and 7/2, are 0, a quarter and three quarters
    /// of the way, and 80, the outer ones flat to the edge.
    #[test]
    fn an_interpolated_sample_lies_between_the_two_about_it() {
        assert_eq!(
            carried(&[0u8, 80], 1, (2, 1), (4, 1), true),
            [0, 20, 60, 80]
        );
        assert_eq!(
            carried(&[0u8, 80], 1, (1, 2), (1, 4), true),
            [0, 20, 60, 80]
        );
        assert_eq!(
            carried(&[0u8, 80, 80, 160], 1, (2, 2), (4, 4), true),
            [0, 20, 60, 80, 20, 40, 80, 100, 60, 80, 120, 140, 80, 100, 140, 160]
        );
        assert_eq!(
            carried(&[65535u16; 6], 3, (1, 2), (5, 7), true),
            [65535; 5 * 7 * 3],
            "a flat image stays what it is"
        );
    }
}

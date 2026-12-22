//! Symbol-coded JBIG2, without loss: the writer's half of
//! [`super::symbol_dictionary`] and [`super::text_region`] (ITU-T T.88 6.5 and
//! 6.4). `docs/design/jbig2-symbol-text.md`, "The symbol encoder", has the
//! design.
//!
//! A symbol is the shape of an 8-connected component of a page's black pixels,
//! and [`Components`] finds them: two components of one size with the same
//! pixels are one [`Shape`]. A component's box may hold other ink, so a shape
//! is its component's own pixels and no others; components share no pixel, so
//! every shape drawn where its components stand is the page again.

use super::Bitmap;

/// Black pixels side by side: columns `start..end` of row `y`. Runs compare
/// in raster order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    y: u32,
    start: u32,
    end: u32,
}

/// An 8-connected component: its box, and where its runs are.
#[derive(Clone, Copy, Debug)]
struct Component {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// Its first run in [`Components::runs`], and how many follow with it.
    first: usize,
    count: usize,
}

/// The 8-connected components of a bitmap's black pixels, in the raster order
/// of their first ones.
struct Components {
    components: Vec<Component>,
    /// Every component's runs, one component after another, each in raster
    /// order and measured from the corner of its component's box.
    runs: Vec<Run>,
    /// The components ordered by height, then width, then runs, those of one
    /// shape in raster order.
    by_shape: Vec<usize>,
}

impl Components {
    /// Finds them, or `None` where `bitmap` has more than `most` runs.
    ///
    /// A component is found by joining the runs that touch. Under
    /// 8-connection a run touches one in the row above that it overlaps or
    /// meets at a corner, so what is held is the bitmap's runs and never a
    /// label a pixel.
    fn find(bitmap: &Bitmap, most: usize) -> Option<Components> {
        let mut runs = Vec::new();
        let mut rows = Vec::with_capacity(bitmap.height as usize);
        for y in 0..bitmap.height {
            let first = runs.len();
            row_runs(bitmap, y, &mut runs);
            if runs.len() > most {
                return None;
            }
            rows.push(first..runs.len());
        }

        let mut joined = Joined::new(runs.len());
        for pair in rows.windows(2) {
            let (mut above, mut here) = (pair[0].start, pair[1].start);
            while above < pair[0].end && here < pair[1].end {
                let (a, b) = (runs[above], runs[here]);
                if a.start <= b.end && b.start <= a.end {
                    joined.join(above, here);
                }
                // The one that ends first can touch nothing further on.
                if a.end < b.end {
                    above += 1;
                } else {
                    here += 1;
                }
            }
        }

        // A component's root is its first run, so roots come in the order the
        // components are numbered in, each before the runs joined to it.
        let mut components: Vec<Component> = Vec::new();
        let mut owners = Vec::with_capacity(runs.len());
        for (index, run) in runs.iter().enumerate() {
            let root = joined.root(index);
            let owner = if root == index {
                components.push(Component {
                    x: run.start,
                    y: run.y,
                    width: 0,
                    height: 0,
                    first: 0,
                    count: 0,
                });
                components.len() - 1
            } else {
                owners[root]
            };
            owners.push(owner);
            let component = &mut components[owner];
            let right = run.end.max(component.x + component.width);
            component.x = run.start.min(component.x);
            component.width = right - component.x;
            component.height = run.y + 1 - component.y;
            component.count += 1;
        }

        // Each component's runs side by side, in raster order still.
        let mut next = 0;
        for component in &mut components {
            component.first = next;
            next += component.count;
            component.count = 0;
        }
        let mut grouped = runs.clone();
        for (run, &owner) in runs.iter().zip(&owners) {
            let component = &mut components[owner];
            grouped[component.first + component.count] = Run {
                y: run.y - component.y,
                start: run.start - component.x,
                end: run.end - component.x,
            };
            component.count += 1;
        }

        let mut found = Components {
            by_shape: (0..components.len()).collect(),
            components,
            runs: grouped,
        };
        let mut by_shape = std::mem::take(&mut found.by_shape);
        by_shape.sort_by(|&a, &b| found.shape_of(a).cmp(&found.shape_of(b)));
        found.by_shape = by_shape;
        Some(found)
    }

    /// What two components must share to be one shape: a height, a width and
    /// every run.
    fn shape_of(&self, component: usize) -> (u32, u32, &[Run]) {
        let c = &self.components[component];
        (c.height, c.width, &self.runs[c.first..c.first + c.count])
    }

    /// The shapes, by height, then width, then runs.
    fn shapes(&self) -> impl Iterator<Item = Shape<'_>> {
        self.by_shape
            .chunk_by(|&a, &b| self.shape_of(a) == self.shape_of(b))
            .map(|uses| {
                let (height, width, runs) = self.shape_of(uses[0]);
                Shape {
                    width,
                    height,
                    runs,
                    uses,
                }
            })
    }
}

/// The components of a page that are one size with the same pixels, which is
/// what a symbol is.
#[derive(Clone, Copy, Debug)]
struct Shape<'a> {
    width: u32,
    height: u32,
    runs: &'a [Run],
    /// The components, as [`Components::components`] numbers them, in raster
    /// order.
    uses: &'a [usize],
}

impl Shape<'_> {
    /// The shape on a bitmap of its own size.
    fn bitmap(&self) -> Option<Bitmap> {
        let mut bitmap = Bitmap::new(self.width, self.height, usize::MAX)?;
        for run in self.runs {
            blacken(&mut bitmap, run);
        }
        Some(bitmap)
    }
}

/// Which runs are one component: a forest in which each component's earliest
/// run is its root.
struct Joined {
    /// Each run's parent, a root its own.
    parents: Vec<usize>,
}

impl Joined {
    fn new(runs: usize) -> Joined {
        Joined {
            parents: (0..runs).collect(),
        }
    }

    fn root(&mut self, mut run: usize) -> usize {
        while self.parents[run] != run {
            // Halves the path for whoever asks next.
            self.parents[run] = self.parents[self.parents[run]];
            run = self.parents[run];
        }
        run
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.parents[a.max(b)] = a.min(b);
    }
}

/// Appends row `y`'s runs, left to right.
fn row_runs(bitmap: &Bitmap, y: u32, runs: &mut Vec<Run>) {
    let from = y as usize * bitmap.stride;
    let row = bitmap
        .bits
        .get(from..from + bitmap.stride)
        .unwrap_or_default();
    // A bit where a pixel differs from the one to its left is where a run
    // starts, or where the one that is open ends.
    let mut left = 0u8;
    let mut open = None;
    for (index, &byte) in row.iter().enumerate() {
        let mut edges = byte ^ (byte >> 1 | left << 7);
        left = byte & 1;
        while edges != 0 {
            let bit = edges.leading_zeros();
            edges &= !(0x80 >> bit);
            let x = index as u32 * 8 + bit;
            match open.take() {
                Some(start) => runs.push(Run { y, start, end: x }),
                None => open = Some(x),
            }
        }
    }
    if let Some(start) = open {
        runs.push(Run {
            y,
            start,
            end: bitmap.width,
        });
    }
}

/// Blackens `run`'s pixels.
fn blacken(bitmap: &mut Bitmap, run: &Run) {
    let row = run.y as usize * bitmap.stride;
    let (start, end) = (run.start as usize, run.end as usize);
    for index in start / 8..end.div_ceil(8) {
        // The run's part of the byte's eight pixels, the leftmost in bit 7.
        let from = start.saturating_sub(index * 8);
        let to = (end - index * 8).min(8);
        let mask = (0xFF >> from) & !(0xFFu32 >> to);
        if let Some(byte) = bitmap.bits.get_mut(row + index) {
            *byte |= mask as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn drawn(width: u32, height: u32, black: impl Fn(u32, u32) -> bool) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, 1 << 20).expect("a test bitmap");
        for y in 0..height {
            for x in 0..width {
                bitmap.set(x, y, u32::from(black(x, y)));
            }
        }
        bitmap
    }

    /// About one pixel in `one_in` black, by a hash of where it is.
    fn speckled(width: u32, height: u32, one_in: u64, seed: u64) -> Bitmap {
        drawn(width, height, |x, y| {
            let mut hash = (u64::from(y) << 32 | u64::from(x)).wrapping_add(seed);
            hash = (hash ^ (hash >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            hash = (hash ^ (hash >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (hash ^ (hash >> 31)) % one_in == 0
        })
    }

    /// Bitmaps whose components meet every way there is: at a corner, only
    /// further down, around one another, across a byte and at every edge, over
    /// widths that end a byte and ones that do not.
    fn specimens() -> Vec<(String, Bitmap)> {
        let mut all = Vec::new();
        for (width, height) in [(1, 1), (1, 9), (7, 5), (8, 5), (9, 5), (31, 17), (64, 40)] {
            for one_in in [1, 2, 3, 5, 12] {
                all.push((
                    format!("one pixel in {one_in}, {width} x {height}"),
                    speckled(width, height, one_in, u64::from(width) * one_in),
                ));
            }
        }
        all.push(("white".into(), drawn(17, 6, |_, _| false)));
        all.push(("hatching".into(), drawn(40, 33, |x, y| (x + y) % 5 == 0)));
        all.push((
            "hatching the other way".into(),
            drawn(40, 33, |x, y| (x + 2 * 33 - y) % 4 == 0),
        ));
        all.push((
            "teeth joined at the foot".into(),
            drawn(33, 12, |x, y| x % 3 == 0 || y == 11),
        ));
        all.push((
            "teeth joined at the head".into(),
            drawn(33, 12, |x, y| x % 3 == 1 || y == 0),
        ));
        all.push((
            "frames in frames".into(),
            drawn(26, 23, |x, y| x.min(y).min(25 - x).min(22 - y) % 2 == 0),
        ));
        all
    }

    /// The components by another road: a flood from each black pixel no flood
    /// has reached, over its eight neighbours. Each is the pixels it reached,
    /// as rows and columns, in raster order.
    fn flooded(bitmap: &Bitmap) -> Vec<Vec<(u32, u32)>> {
        let (width, height) = (bitmap.width as i32, bitmap.height as i32);
        let mut reached = vec![false; (width * height) as usize];
        let mut components = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let mut waiting = vec![(x, y)];
                let mut component = Vec::new();
                while let Some((x, y)) = waiting.pop() {
                    if bitmap.get(x, y) == 0 || reached[(y * width + x) as usize] {
                        continue;
                    }
                    reached[(y * width + x) as usize] = true;
                    component.push((y as u32, x as u32));
                    for (dy, dx) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dy, dx))) {
                        waiting.push((x + dx, y + dy));
                    }
                }
                if !component.is_empty() {
                    component.sort_unstable();
                    components.push(component);
                }
            }
        }
        components
    }

    /// A flooded component's box: its corner, its width and its height.
    fn box_of(component: &[(u32, u32)]) -> (u32, u32, u32, u32) {
        let left = component.iter().map(|&(_, x)| x).min().expect("a pixel");
        let right = component.iter().map(|&(_, x)| x).max().expect("a pixel");
        let (top, bottom) = (component[0].0, component[component.len() - 1].0);
        (left, top, right - left + 1, bottom - top + 1)
    }

    fn found(bitmap: &Bitmap) -> Components {
        Components::find(bitmap, usize::MAX).expect("no bitmap has more runs than that")
    }

    /// **The components are the ones a flood fill finds**, in the same order,
    /// each with its box and every pixel, and no search is made where there
    /// are more runs than were asked for.
    #[test]
    fn the_components_are_the_ones_a_flood_fill_finds() {
        for (name, bitmap) in specimens() {
            let expected = flooded(&bitmap);
            let components = found(&bitmap);
            assert_eq!(components.components.len(), expected.len(), "{name}");
            for (component, pixels) in components.components.iter().zip(&expected) {
                assert_eq!(
                    (component.x, component.y, component.width, component.height),
                    box_of(pixels),
                    "{name}"
                );
                let runs = &components.runs[component.first..component.first + component.count];
                let own: Vec<(u32, u32)> = runs
                    .iter()
                    .flat_map(|run| (run.start..run.end).map(|x| (run.y, x)))
                    .map(|(y, x)| (component.y + y, component.x + x))
                    .collect();
                assert_eq!(&own, pixels, "{name}");
            }

            let runs = components.runs.len();
            assert!(Components::find(&bitmap, runs).is_some(), "{name}");
            if runs > 0 {
                assert!(Components::find(&bitmap, runs - 1).is_none(), "{name}");
            }
        }
    }

    /// **Components of one size with the same pixels are one symbol, and no
    /// others are**: the shapes and where each stands, against the flooded
    /// components sorted by their pixels measured from their boxes.
    #[test]
    fn components_with_the_same_pixels_are_one_symbol() {
        let mut merged = 0;
        for (name, bitmap) in specimens() {
            let mut expected: BTreeMap<_, Vec<(u32, u32)>> = BTreeMap::new();
            for component in flooded(&bitmap) {
                let (x, y, width, height) = box_of(&component);
                let shape: Vec<_> = component.iter().map(|&(py, px)| (py - y, px - x)).collect();
                expected
                    .entry((height, width, shape))
                    .or_default()
                    .push((x, y));
            }
            let components = found(&bitmap);
            let shapes: Vec<Shape<'_>> = components.shapes().collect();
            assert_eq!(shapes.len(), expected.len(), "{name}");
            for shape in &shapes {
                let pixels: Vec<(u32, u32)> = shape
                    .runs
                    .iter()
                    .flat_map(|run| (run.start..run.end).map(|x| (run.y, x)))
                    .collect();
                let at: Vec<(u32, u32)> = shape
                    .uses
                    .iter()
                    .map(|&c| (components.components[c].x, components.components[c].y))
                    .collect();
                assert_eq!(
                    expected.get(&(shape.height, shape.width, pixels)),
                    Some(&at),
                    "{name}"
                );
                merged += shape.uses.len() - 1;
            }
            assert!(
                shapes
                    .windows(2)
                    .all(|two| (two[0].height, two[0].width) <= (two[1].height, two[1].width)),
                "{name}: by height, then width"
            );
        }
        assert!(merged > 100, "the specimens repeat shapes: {merged}");
    }

    /// **The symbols drawn where they were found are the bitmap**, each from a
    /// bitmap of its own, by OR, so no shape takes in ink that stands inside
    /// its box and is another component's.
    #[test]
    fn the_symbols_where_they_were_found_are_the_bitmap() {
        for (name, bitmap) in specimens() {
            let components = found(&bitmap);
            let mut page = Bitmap::new(bitmap.width, bitmap.height, 1 << 20).expect("a page");
            for shape in components.shapes() {
                let symbol = shape.bitmap().expect("a shape has pixels");
                for &component in shape.uses {
                    let at = &components.components[component];
                    page.composite(&symbol, at.x, at.y, 0);
                }
            }
            assert_eq!(page, bitmap, "{name}");
        }
    }
}

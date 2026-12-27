//! Where a printer's marks stand round a page, worked out from its boxes alone.
//!
//! Everything here is on the page as it is shown, in points, its `y` up the page:
//! boxes are a left, a bottom, a right and a top. What the page's own space makes
//! of it is the caller's.

use super::{PrintMark, PrintMarks};

/// A box: its left, bottom, right and top.
pub(super) type Bounds = [f64; 4];

/// How much further than its ink the box of a mark is, in points: what a reader
/// that is asked for few pixels a point draws of a hairline is wider than it.
const AIR: f64 = 1.0;

/// How near two sides are that are one, in points.
const NEAR: f64 = 1e-6;

/// How a mark is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Drawing {
    /// A line from one point to another.
    Line([f64; 2], [f64; 2]),
    /// A target: a circle of the radius about the point, and a cross that reaches
    /// so far from it.
    Target {
        center: [f64; 2],
        radius: f64,
        reach: f64,
    },
    /// Squares in a row from the left, each as wide as the row is high: those of
    /// the patches from this one on, so many of them.
    Patches { first: usize, count: usize },
    /// Text, whose box's top left corner is here.
    Text([f64; 2]),
}

/// A mark in its place.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Planned {
    pub(super) kind: PrintMark,
    pub(super) drawing: Drawing,
    /// The box of what it draws.
    pub(super) ink: Bounds,
    /// The one that is told of it, which is no smaller and as clear of the bleed.
    pub(super) bounds: Bounds,
}

/// What a page is, for its marks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sheet {
    /// What is left of it once it is cut.
    pub(super) trim: Bounds,
    /// How far what it draws goes past that.
    pub(super) bleed: Bounds,
}

/// The box around two.
pub(super) fn around(a: Bounds, b: Bounds) -> Bounds {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// The rectangles round `sheet` that its marks begin at and are away from: the
/// bleed, with what is cut off within it, and that much further out.
struct Lines {
    /// Where the crop marks begin.
    near: Bounds,
    /// Where they end.
    far: Bounds,
}

impl PrintMarks {
    fn lines(&self, sheet: &Sheet) -> Lines {
        let bleed = around(sheet.bleed, sheet.trim);
        let out = |by: f64| [bleed[0] - by, bleed[1] - by, bleed[2] + by, bleed[3] + by];
        Lines {
            near: out(self.offset),
            far: out(self.offset + self.length),
        }
    }

    /// How much larger than what they draw the boxes of the marks are.
    fn air(&self) -> f64 {
        AIR.min(self.offset / 2.0)
    }

    fn planned(&self, kind: PrintMark, drawing: Drawing, ink: Bounds) -> Planned {
        let air = self.air();
        let [left, bottom, right, top] = ink;
        Planned {
            kind,
            drawing,
            ink,
            bounds: [left - air, bottom - air, right + air, top + air],
        }
    }

    /// A line of the marks' weight, level or upright.
    fn line(&self, kind: PrintMark, from: [f64; 2], to: [f64; 2]) -> Planned {
        let half = self.weight / 2.0;
        // As thick as it is across it, and no longer than it is along it.
        let (across, up) = if from[0] == to[0] {
            (half, 0.0)
        } else {
            (0.0, half)
        };
        let ink = [
            from[0].min(to[0]) - across,
            from[1].min(to[1]) - up,
            from[0].max(to[0]) + across,
            from[1].max(to[1]) + up,
        ];
        self.planned(kind, Drawing::Line(from, to), ink)
    }

    /// The marks round `sheet`: `patches` are how many squares its colour bars
    /// have, and `text` how wide and how high its information is.
    pub(super) fn plan(
        &self,
        sheet: &Sheet,
        patches: usize,
        text: Option<[f64; 2]>,
    ) -> Vec<Planned> {
        let mut marks = Vec::new();
        let Lines { near, far } = self.lines(sheet);
        let [left, bottom, right, top] = sheet.trim;
        if self.crop {
            for x in [left, right] {
                marks.push(self.line(PrintMark::Crop, [x, near[1]], [x, far[1]]));
                marks.push(self.line(PrintMark::Crop, [x, near[3]], [x, far[3]]));
            }
            for y in [bottom, top] {
                marks.push(self.line(PrintMark::Crop, [near[0], y], [far[0], y]));
                marks.push(self.line(PrintMark::Crop, [near[2], y], [far[2], y]));
            }
        }
        if self.bleed {
            // Half as long, and none on a side with no bleed, where it would lie
            // on the crop mark.
            let bleed = around(sheet.bleed, sheet.trim);
            let mid = |side: usize| (near[side] + far[side]) / 2.0;
            for side in [0, 2] {
                if (bleed[side] - sheet.trim[side]).abs() > NEAR {
                    let x = bleed[side];
                    marks.push(self.line(PrintMark::Bleed, [x, near[1]], [x, mid(1)]));
                    marks.push(self.line(PrintMark::Bleed, [x, near[3]], [x, mid(3)]));
                }
            }
            for side in [1, 3] {
                if (bleed[side] - sheet.trim[side]).abs() > NEAR {
                    let y = bleed[side];
                    marks.push(self.line(PrintMark::Bleed, [near[0], y], [mid(0), y]));
                    marks.push(self.line(PrintMark::Bleed, [near[2], y], [mid(2), y]));
                }
            }
        }
        let (width, height) = (right - left, top - bottom);
        let (middle, half_up) = ((left + right) / 2.0, (bottom + top) / 2.0);
        // A target is as large as a crop mark is long, and on a short side a third
        // of it, so that it stands clear of those.
        let across = self.length.min(width / 3.0);
        if self.registration {
            let up = self.length.min(height / 3.0);
            for (center, size) in [
                ([middle, near[1] - across / 2.0], across),
                ([middle, near[3] + across / 2.0], across),
                ([near[0] - up / 2.0, half_up], up),
                ([near[2] + up / 2.0, half_up], up),
            ] {
                marks.push(self.target(center, size));
            }
        }
        if self.color_bars {
            let target = self.registration.then_some((middle, across));
            self.bars(sheet, patches, target, &mut marks);
        }
        if let Some([width, height]) = text {
            // Under the targets, from the side that the page is read from.
            let gap = self.length / 4.0;
            let from = [left, far[1] - gap];
            let ink = [from[0], from[1] - height, from[0] + width, from[1]];
            let mut placed = self.planned(PrintMark::PageInformation, Drawing::Text(from), ink);
            // A letter may lean out of its line, or have marks above it.
            let lean = height.min(gap);
            placed.bounds = [
                ink[0] - lean,
                ink[1] - lean,
                ink[2] + lean,
                ink[3] + lean / 2.0,
            ];
            marks.push(placed);
        }
        marks
    }

    fn target(&self, center: [f64; 2], size: f64) -> Planned {
        let reach = size / 2.0;
        let [x, y] = center;
        self.planned(
            PrintMark::RegistrationTarget,
            Drawing::Target {
                center,
                radius: size / 3.0,
                reach,
            },
            [x - reach, y - reach, x + reach, y + reach],
        )
    }

    /// The colour bars, over the page: rows of squares, the first beside the target
    /// there, which is `target`'s middle and size, and the others over it as wide
    /// as the page.
    fn bars(
        &self,
        sheet: &Sheet,
        patches: usize,
        target: Option<(f64, f64)>,
        marks: &mut Vec<Planned>,
    ) {
        let [left, _, right, _] = sheet.trim;
        let Lines { near, far } = self.lines(sheet);
        let side = self.length.min((right - left) / 4.0);
        let gap = side / 4.0;
        let mut first = 0;
        let mut row = |spans: &[[f64; 2]], from: f64, first: &mut usize| {
            for [begins, ends] in spans {
                let fit = ((ends - begins) / side + NEAR).floor();
                // As many as there are, however many would fit.
                let count = (patches - *first).min(fit.max(0.0) as usize);
                if count == 0 {
                    continue;
                }
                let ink = [*begins, from, begins + side * count as f64, from + side];
                let drawing = Drawing::Patches {
                    first: *first,
                    count,
                };
                marks.push(self.planned(PrintMark::ColorBar, drawing, ink));
                *first += count;
            }
        };
        let (from, to) = (left + gap, right - gap);
        match target {
            Some((middle, size)) => {
                let clear = size / 2.0 + gap;
                row(
                    &[[from, middle - clear], [middle + clear, to]],
                    near[3],
                    &mut first,
                );
            }
            None => row(&[[from, to]], near[3], &mut first),
        }
        // Four of them fit in each, by how large they are, but on a page that has
        // no width.
        let mut up = far[3] + gap;
        while first < patches {
            let before = first;
            row(&[[left, right]], up, &mut first);
            if first == before {
                break;
            }
            up += side + gap;
        }
    }
}

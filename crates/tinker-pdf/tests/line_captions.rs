//! A line's caption and its leader lines (12.5.6.7 Table 175), and a caret's
//! paragraph symbol (12.5.6.11), for an annotation that came without an appearance:
//! where they are, worked out here from the dictionary's entries and the numbers
//! `docs/design/annotation-looks.md` states, and read on the rendered page.

mod look_support;
mod render_support;
mod written_support;

use look_support::{bytes, edited, near, page_file, unlooked, Look, FIRST_OBJECT};

type Point = (f64, f64);

/// The page these tests draw on.
const SHEET: (f64, f64) = (130.0, 110.0);

/// How far each character of the tests' face moves the pen, in ems, and its `A`: a
/// wedge that stands on the baseline and is solid towards its lower left
/// (`render_support::curvy_font`).
const ADVANCE: f64 = 0.64;
const WEDGE: (f64, f64) = (0.56, 0.70);

/// Whether a point, in ems from the pen, is in the wedge: under the curve from its
/// foot's right end to its top, a quadratic by way of its upper right.
fn in_wedge((x, y): Point) -> bool {
    let (x, y) = (x / WEDGE.0, y / WEDGE.1);
    x >= 0.0 && y >= 0.0 && x <= 1.0 && y <= 1.0 && (1.0 - x).sqrt() + (1.0 - y).sqrt() >= 1.0
}

/// A stroke from a point as far as a length along a unit vector, cut square at its
/// ends.
struct Stroke {
    from: Point,
    along: Point,
    length: f64,
}

impl Stroke {
    fn between(a: Point, b: Point) -> Self {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        Self {
            from: a,
            along: (dx / length, dy / length),
            length,
        }
    }

    /// Whether a point is in the stroke, `half` of whose width is given.
    fn has(&self, at: Point, half: f64) -> bool {
        let (x, y) = (at.0 - self.from.0, at.1 - self.from.1);
        let off = x * self.along.1 - y * self.along.0;
        let far = x * self.along.0 + y * self.along.1;
        off <= half && off >= -half && far >= 0.0 && far <= self.length
    }
}

/// Reads every pixel of a look's page, `sheet` in size, that no edge goes through or
/// near against `shown`, which has a point's colour, or `None` where this file does
/// not say what is there. How many were paper, and how many were not.
fn holds(
    look: &Look,
    sheet: Point,
    shown: impl Fn(Point) -> Option<[f64; 3]>,
    what: &str,
) -> [usize; 2] {
    let pixels = look.pixels([0.0, 0.0, sheet.0, sheet.1]);
    let wanted: Vec<_> = pixels.iter().map(|(at, _)| shown(*at)).collect();
    let across = (sheet.0 * Look::SCALE) as usize;
    let mut read = [0usize; 2];
    for (index, &(at, got)) in pixels.iter().enumerate() {
        // An edge is somewhere between two pixels that are not to be the same.
        let is_clear = [across + 1, across, across - 1, 1].iter().all(|by| {
            let beside = [index.checked_sub(*by), index.checked_add(*by)];
            let mut beside = beside.iter().flatten().filter_map(|at| wanted.get(*at));
            beside.all(|want| *want == wanted[index])
        });
        let Some(want) = wanted[index].filter(|_| is_clear) else {
            continue;
        };
        // A corner can end between them, and not between many more points.
        let is_clear = || {
            let far = |step: i32| 0.02 * f64::from(step);
            (-10..=10)
                .flat_map(|x| (-10..=10).map(move |y| (far(x), far(y))))
                .all(|(x, y)| shown((at.0 + x, at.1 + y)) == Some(want))
        };
        assert!(
            near(got, bytes(want), 1) || !is_clear(),
            "{what}: {at:?} is {got:?}, and it is {want:?}"
        );
        read[usize::from(want != [1.0; 3])] += 1;
    }
    read
}

/// A line annotation, and what the design makes of it.
#[derive(Clone)]
struct Line {
    from: Point,
    to: Point,
    width: f64,
    /// `/LL`, `/LLE` and `/LLO`.
    leaders: (f64, f64, f64),
    /// `/LE`'s two names, and how far back along the line each goes, in halves of
    /// an ending's size.
    ends: [(&'static str, f64); 2],
    /// How many `A`s each of the caption's lines has.
    caption: &'static [usize],
    top: bool,
    /// `/CO`.
    moved: Point,
    /// The size and the ink the `/DA` gives, or none of the annotation's own.
    style: Option<(f64, [f64; 3])>,
}

const INK: [f64; 3] = [0.1, 0.3, 0.7];

/// A line with a caption of three letters in it and nothing else.
fn plain(from: Point, to: Point) -> Line {
    Line {
        from,
        to,
        width: 2.0,
        leaders: (0.0, 0.0, 0.0),
        ends: [("None", 0.0); 2],
        caption: &[3],
        top: false,
        moved: (0.0, 0.0),
        style: None,
    }
}

impl Line {
    fn entries(&self) -> String {
        let contents: Vec<String> = self.caption.iter().map(|n| "A".repeat(*n)).collect();
        let mut entries = format!(
            "/L [{} {} {} {}] /BS << /W {} >> /C [{} {} {}] /LE [/{} /{}] /Contents ({}) \
             /Cap {} /CP /{} /CO [{} {}]",
            self.from.0,
            self.from.1,
            self.to.0,
            self.to.1,
            self.width,
            INK[0],
            INK[1],
            INK[2],
            self.ends[0].0,
            self.ends[1].0,
            contents.join("\\n"),
            !self.caption.is_empty(),
            if self.top { "Top" } else { "Inline" },
            self.moved.0,
            self.moved.1,
        );
        let (ll, lle, llo) = self.leaders;
        entries += &format!(" /LL {ll} /LLE {lle} /LLO {llo}");
        if let Some((size, [r, g, b])) = self.style {
            entries += &format!(" /DA (/Cv {size} Tf {r} {g} {b} rg)");
        }
        entries
    }

    /// What the page shows at each point: `None` round an ending that is no line.
    fn shown(&self) -> impl Fn(Point) -> Option<[f64; 3]> {
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let length = dx.hypot(dy);
        let (ux, uy) = (dx / length, dy / length);
        let add = |p: Point, by: Point| (p.0 + by.0, p.1 + by.1);

        // Figure 60: the leader lines are clockwise of the line for a positive
        // /LL, from /LLO off its points to /LLE past the line proper.
        let (ll, lle, llo) = self.leaders;
        let side = if ll < 0.0 { -1.0 } else { 1.0 };
        let aside = move |far: f64| (uy * side * far, -ux * side * far);
        let reach = if ll == 0.0 { 0.0 } else { llo + ll.abs() };
        let (p1, p2) = (add(self.from, aside(reach)), add(self.to, aside(reach)));
        let mut lines = Vec::new();
        if ll != 0.0 {
            for point in [self.from, self.to] {
                lines.push(Stroke::between(
                    add(point, aside(llo)),
                    add(point, aside(reach + lle)),
                ));
            }
        }

        // The caption reads from left to right, and up an upright line.
        let (size, ink) = self.style.unwrap_or((9.0, INK));
        let back = if ux.abs() < 1e-6 { uy < 0.0 } else { ux < 0.0 };
        let turn = if back { -1.0 } else { 1.0 };
        let (rx, ry) = (ux * turn, uy * turn);
        let longest = self.caption.iter().copied().max().unwrap_or(0) as f64;
        let wide = longest * ADVANCE * size;
        let half = 3.0 * self.width.max(1.0);
        let room = length - (self.ends[0].1 + self.ends[1].1) * half;
        let top = self.top || wide + size / 2.0 > room;
        let count = self.caption.len() as f64;
        // The first baseline over the line, and where the caption's middle is.
        let first = if top {
            self.width / 2.0 + size / 4.0 + (count - 1.0) * 1.15 * size
        } else {
            ((count - 1.0) * 1.15 - 0.72) * size / 2.0
        } + self.moved.1;
        let middle = (
            (p1.0 + p2.0) / 2.0 + rx * self.moved.0,
            (p1.1 + p2.1) / 2.0 + ry * self.moved.0,
        );

        // The line, broken round a caption that is in it.
        let last = first - (count - 1.0) * 1.15 * size;
        let on_it = last - size / 4.0 < self.width / 2.0 && first + 0.85 * size > -self.width / 2.0;
        if self.caption.is_empty() || top || !on_it {
            lines.push(Stroke::between(p1, p2));
        } else {
            let at = length / 2.0 + turn * self.moved.0;
            let gap = wide / 2.0 + size / 4.0;
            let point = |far: f64| add(p1, (ux * far, uy * far));
            if at - gap > 0.0 {
                lines.push(Stroke::between(p1, point((at - gap).min(length))));
            }
            if at + gap < length {
                lines.push(Stroke::between(point((at + gap).max(0.0)), p2));
            }
        }

        let shapes: Vec<Point> = [p1, p2]
            .into_iter()
            .zip(&self.ends)
            .filter_map(|(at, (name, _))| (*name != "None").then_some(at))
            .collect();
        let (caption, weight) = (self.caption, self.width / 2.0);
        move |at: Point| {
            for end in &shapes {
                if (at.0 - end.0).hypot(at.1 - end.1) < 3.0 * half {
                    return None;
                }
            }
            // The point in the caption's frame.
            let (x, y) = (at.0 - middle.0, at.1 - middle.1);
            let (along, up) = (x * rx + y * ry, y * rx - x * ry);
            for (row, &letters) in caption.iter().enumerate() {
                let baseline = first - row as f64 * 1.15 * size;
                let from = -(letters as f64) * ADVANCE * size / 2.0;
                // The letter whose cell the point is in, if it is in any.
                let cell = ((along - from) / (ADVANCE * size)).floor();
                if up >= baseline && cell >= 0.0 && cell < letters as f64 {
                    let pen = from + cell * ADVANCE * size;
                    if in_wedge(((along - pen) / size, (up - baseline) / size)) {
                        return Some(ink);
                    }
                }
            }
            let inked = lines.iter().any(|line| line.has(at, weight));
            Some(if inked { INK } else { [1.0; 3] })
        }
    }

    /// Draws the line on the page, alone, and reads every pixel of it that no edge
    /// goes through or near.
    fn is_drawn(&self) {
        let entries = self.entries();
        // The form's own /DA names the tests' face, at a size and in a colour that
        // are for its fields.
        let form = "/DA (/Cv 20 Tf 1 0 0 rg)";
        let annotation = format!("<< /Type /Annot /Subtype /Line /Rect [0 0 130 110] {entries} >>");
        let file = page_file(SHEET, form, &[annotation.into_bytes()]);
        let look = Look::of(&edited(&entries, file, |editor| {
            let dict = unlooked(editor, FIRST_OBJECT);
            editor.add_annotation(0, dict).expect("it is added");
        }));
        let read = holds(&look, SHEET, self.shown(), &entries);
        assert!(read[0] > 100_000 && read[1] > 500, "{entries}: {read:?}");
    }
}

/// **Captions and leaders** ("A line's caption" of the design; Table 175, Figures 60
/// to 62): where each letter of a caption is and what is left of its line, on lines
/// in every direction, in the line and on top of it, moved by `/CO`, in one line and
/// in several, at the design's size and at a `/DA`'s; and leader lines on either
/// side, off the points and past the line. Every pixel of the page is held to what
/// the entries say is there.
#[test]
fn captions_and_leaders_place_as_computed() {
    let (left, right) = ((15.0, 50.0), (115.0, 50.0));
    // Each way a line goes, and both ways along it.
    for (from, to) in [
        (left, right),
        ((25.0, 30.0), (105.0, 85.0)),
        ((25.0, 90.0), (110.0, 35.0)),
        ((65.0, 12.0), (65.0, 98.0)),
    ] {
        for (from, to) in [(from, to), (to, from)] {
            plain(from, to).is_drawn();
            Line {
                top: true,
                moved: (12.0, 4.0),
                leaders: (18.0, 5.0, 3.0),
                ..plain(from, to)
            }
            .is_drawn();
        }
    }

    // /CO along the line and across it, in the line until it is off it, and on top
    // of it, where nothing breaks the line.
    for moved in [
        (25.0, 0.0),
        (-25.0, 2.0),
        (0.0, 11.0),
        (0.0, -9.0),
        (46.0, 0.0),
        (-46.0, 0.0),
    ] {
        Line {
            moved,
            ..plain(left, right)
        }
        .is_drawn();
        Line {
            moved,
            top: moved.1 != 0.0,
            ..plain(right, left)
        }
        .is_drawn();
    }

    // Several lines, one over the other; and the size and the ink a /DA gives.
    for top in [false, true] {
        Line {
            caption: &[2, 5, 3],
            top,
            ..plain(left, right)
        }
        .is_drawn();
        Line {
            caption: &[4, 1],
            top,
            style: Some((14.0, [0.8, 0.2, 0.0])),
            ..plain((25.0, 90.0), (110.0, 35.0))
        }
        .is_drawn();
    }

    // A caption that has no room in the line is on top of it: it is too long for
    // the line, or for what the endings leave of its hundred units. Sixteen letters
    // are 92.2 long and take 96.7, thirteen are 74.9 and take 79.4.
    for (caption, ends) in [
        (&[16][..], [("None", 0.0); 2]),
        (&[17], [("None", 0.0); 2]),
        (&[13], [("ClosedArrow", 2.0), ("OpenArrow", 2.0)]),
        (&[13], [("Butt", 0.0), ("ROpenArrow", 0.0)]),
        (&[15], [("Square", 1.0), ("Diamond", 1.0)]),
        (&[16], [("Slash", 0.5), ("Circle", 1.0)]),
        (&[3], [("RClosedArrow", 0.0), ("Slash", 0.5)]),
    ] {
        Line {
            caption,
            ends,
            ..plain(left, right)
        }
        .is_drawn();
    }

    // Leader lines on either side of the line, off its points and past the line
    // proper, which a caption goes with; and with no caption.
    for leaders in [
        (30.0, 0.0, 0.0),
        (-30.0, 0.0, 0.0),
        (30.0, 8.0, 0.0),
        (-25.0, 6.0, 7.0),
        (0.0, 6.0, 7.0),
    ] {
        Line {
            leaders,
            ..plain(left, right)
        }
        .is_drawn();
        Line {
            leaders,
            caption: &[],
            ..plain((105.0, 40.0), (40.0, 75.0))
        }
        .is_drawn();
    }
}

/// Whether a point is in the caret that fills `[x0, y0, x1, y1]`: its two sides are
/// cubics from the lower corners to the middle of the top, whose control points are
/// the middle of the bottom and of the box. `None` beside its spike where that is
/// thinner than what this test reads a page by.
fn in_caret([x0, y0, x1, y1]: [f64; 4], (x, y): Point) -> Option<bool> {
    let up = (y - y0) / (y1 - y0);
    if !(0.0..=1.0).contains(&up) {
        return Some(false);
    }
    // How far along the side this height is, which only grows with it.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let t: f64 = (low + high) / 2.0;
        if 1.5 * (1.0 - t) * t * t + t * t * t < up {
            low = t;
        } else {
            high = t;
        }
    }
    let half = (x1 - x0) / 2.0 * (1.0 - low) * (1.0 - low) * (1.0 - low);
    let off = (x - (x0 + x1) / 2.0).abs();
    (half > 0.3 || off > 0.5).then_some(off <= half)
}

/// Whether a point is in a pilcrow of this height that stands at `foot`, its lower
/// left ("The pilcrow" of the design, in sixteenths of the height): two stems, a bar
/// along their heads and the left half of a disc.
fn in_pilcrow(foot: Point, height: f64, at: Point) -> bool {
    let (x, y) = (
        (at.0 - foot.0) * 16.0 / height,
        (at.1 - foot.1) * 16.0 / height,
    );
    let within = |from: f64, to: f64| (from..=to).contains(&x);
    let stems = (within(3.5, 4.5) || within(7.5, 8.5)) && (0.0..=16.0).contains(&y);
    let bar = within(3.5, 9.5) && (15.0..=16.0).contains(&y);
    let bowl = x <= 3.5 && (x - 3.5).hypot(y - 12.5) <= 3.5;
    stems || bar || bowl
}

/// **A caret's paragraph symbol** ("A caret's paragraph symbol" of the design;
/// Table 180's `/Sy /P`): the pilcrow in the upper right quarter of the box `/RD`
/// leaves of `/Rect`, as high as nine tenths of it or as wide, in the caret's ink,
/// beside the caret that `/Sy /None` draws alone. Every pixel of the page is held to
/// the two shapes.
#[test]
fn the_carets_paragraph_symbol_is_drawn() {
    let ink = [0.1, 0.4, 0.3];
    for (rect, differences) in [
        ([10.0, 10.0, 70.0, 90.0], [0.0; 4]),
        ([10.0, 10.0, 120.0, 50.0], [0.0; 4]),
        ([20.0, 5.0, 40.0, 105.0], [0.0; 4]),
        ([5.0, 5.0, 125.0, 105.0], [30.0, 8.0, 12.0, 20.0]),
    ] {
        let [x0, y0, x1, y1] = rect;
        let [left, top, right, bottom] = differences;
        let caret = [x0 + left, y0 + bottom, x1 - right, y1 - top];
        let (middle, half) = ((caret[0] + caret[2]) / 2.0, (caret[1] + caret[3]) / 2.0);
        let (wide, high) = (caret[2] - middle, caret[3] - half);
        let height = 0.9 * f64::min(high, wide * 16.0 / 9.5);
        let foot = (middle + (wide - height * 9.5 / 16.0) / 2.0, half);
        for (symbol, is_drawn) in [("/Sy /P", true), ("/Sy /None", false), ("", false)] {
            let annotation = format!(
                "<< /Type /Annot /Subtype /Caret /Rect [{x0} {y0} {x1} {y1}] \
                 /RD [{left} {top} {right} {bottom}] /C [{} {} {}] {symbol} >>",
                ink[0], ink[1], ink[2]
            );
            let look = Look::alone(SHEET, &[], &annotation);
            let shown = |at: Point| {
                let symbol = is_drawn && in_pilcrow(foot, height, at);
                Some(if in_caret(caret, at)? || symbol {
                    ink
                } else {
                    [1.0; 3]
                })
            };
            let read = holds(&look, SHEET, shown, &annotation);
            assert!(read[0] > 100_000 && read[1] > 500, "{annotation}: {read:?}");
        }
    }
}

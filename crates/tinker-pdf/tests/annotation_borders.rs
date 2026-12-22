//! Border effects and styles on annotations that came with no appearance
//! (12.5.4 Tables 164, 166 and 167; `docs/design/annotation-looks.md`,
//! Borders): each is held to the geometry that document gives, computed again
//! here from its numbers and the dictionary's entries, in the appearance's own
//! path and on the rendered page.

mod look_support;
mod render_support;
mod written_support;
use look_support::{bytes, near, Look, WHITE};

type Point = (f64, f64);

/// The page every shape here is alone on.
const SHEET: (f64, f64) = (160.0, 120.0);

fn away((ax, ay): Point, (bx, by): Point) -> f64 {
    (ax - bx).hypot(ay - by)
}

/// The look of an annotation of `subtype` in `rect` with the entries `entries`.
fn look(subtype: &str, rect: [f64; 4], entries: &str) -> Look {
    let [x0, y0, x1, y1] = rect;
    let text =
        format!("<< /Type /Annot /Subtype /{subtype} /Rect [{x0} {y0} {x1} {y1}] {entries} >>");
    let look = Look::alone(SHEET, &[], &text);
    assert_eq!(look.bbox, rect, "{text}: it is sized by /Rect");
    look
}

/// The cubics of a look's first path, each its start, its control points and its
/// end, in their order: one closed ring of them.
fn ring(look: &Look) -> Vec<[Point; 4]> {
    let mut cubics = Vec::new();
    let mut at = None;
    for line in look.content.lines() {
        let (numbers, operator) = line.rsplit_once(' ').unwrap_or(("", line));
        let n: Vec<f64> = numbers
            .split(' ')
            .filter_map(|word| word.parse().ok())
            .collect();
        match (operator, n.as_slice(), at) {
            ("m", &[x, y], None) => at = Some((x, y)),
            ("c", &[a, b, c, d, x, y], Some(from)) => {
                cubics.push([from, (a, b), (c, d), (x, y)]);
                at = Some((x, y));
            }
            ("h", _, Some(_)) => return cubics,
            (_, _, Some(_)) => panic!("{line} is no part of a ring"),
            _ => {}
        }
    }
    panic!("no closed path in {}", look.content)
}

/// A point of a cubic.
fn point(cubic: &[Point; 4], t: f64) -> Point {
    let s = 1.0 - t;
    let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
    cubic.iter().zip(weights).fold((0.0, 0.0), |sum, (at, w)| {
        (sum.0 + w * at.0, sum.1 + w * at.1)
    })
}

/// Points at `corners`, and evenly along each side between them, as few as leave
/// no more than one and a half times `radius` from one to the next.
fn along(corners: &[Point], radius: f64) -> Vec<Point> {
    let mut points = Vec::new();
    for (index, &(ax, ay)) in corners.iter().enumerate() {
        let (bx, by) = corners[(index + 1) % corners.len()];
        let steps = (away((ax, ay), (bx, by)) / (1.5 * radius)).ceil();
        for step in 0..steps as u32 {
            let t = f64::from(step) / steps;
            points.push((ax + (bx - ax) * t, ay + (by - ay) * t));
        }
    }
    points
}

/// Where the circles of `radius` about `a` and `b` meet, on the right of the way
/// from the one to the other: outside a shape gone round counter-clockwise.
fn meeting(a: Point, b: Point, radius: f64) -> Point {
    let apart = away(a, b);
    let (ux, uy) = ((b.0 - a.0) / apart, (b.1 - a.1) / apart);
    let off = (radius * radius - apart * apart / 4.0).sqrt();
    ((a.0 + b.0) / 2.0 + off * uy, (a.1 + b.1) / 2.0 - off * ux)
}

/// Holds a look's border to a cloud's: an arc of the circle of `radius` about
/// each of `centres`, in their order, from where it leaves the circle before to
/// where it meets the one after; and the page to its colours: the border's at the
/// middle of every arc, `inside` between it and the centre, and none a stroke
/// away outside it.
fn is_cloud(
    look: &Look,
    centres: &[Point],
    radius: f64,
    border: [f64; 3],
    inside: [f64; 3],
    what: &str,
) {
    let mut cubics = ring(look).into_iter().peekable();
    let mut clear = 0;
    for (index, &centre) in centres.iter().enumerate() {
        let before = centres[(index + centres.len() - 1) % centres.len()];
        let after = centres[(index + 1) % centres.len()];
        let of_this = |cubic: &[Point; 4]| {
            [0.25, 0.5, 0.75]
                .iter()
                .all(|t| (away(point(cubic, *t), centre) - radius).abs() < 1e-3 * radius)
        };
        let mut arc = Vec::new();
        while let Some(cubic) = cubics.next_if(|cubic| of_this(cubic)) {
            arc.push(cubic);
        }
        let (Some(first), Some(last)) = (arc.first(), arc.last()) else {
            panic!("{what}: no arc about {centre:?}, number {index}");
        };
        let (start, end) = (
            meeting(before, centre, radius),
            meeting(centre, after, radius),
        );
        assert!(
            away(first[0], start) < 1e-3,
            "{what}: {index} starts at {start:?}"
        );
        assert!(away(last[3], end) < 1e-3, "{what}: {index} ends at {end:?}");

        // Out from the centre through the middle of the arc.
        let middle = point(
            &arc[arc.len() / 2],
            if arc.len() % 2 == 0 { 0.0 } else { 0.5 },
        );
        let out = (
            (middle.0 - centre.0) / radius,
            (middle.1 - centre.1) / radius,
        );
        let at = |far: f64| look.at(centre.0 + out.0 * far, centre.1 + out.1 * far);
        assert!(
            near(at(radius), bytes(border), 2),
            "{what}: {index}'s arc {:?}",
            at(radius)
        );
        assert!(
            near(at(radius - 2.0), bytes(inside), 2),
            "{what}: inside {index}"
        );
        // In a corner that turns inwards the next arc is that near.
        let outside = (
            centre.0 + out.0 * (radius + 1.5),
            centre.1 + out.1 * (radius + 1.5),
        );
        if centres.iter().all(|at| away(*at, outside) > radius + 1.4) {
            assert_eq!(at(radius + 1.5), WHITE, "{what}: outside {index}");
            clear += 1;
        }
    }
    assert!(cubics.next().is_none(), "{what}: and no arc besides");
    assert!(clear + 1 >= centres.len(), "{what}: {clear}");
}

/// The corners of a box, from the lower left and counter-clockwise.
fn corners([x0, y0, x1, y1]: [f64; 4]) -> [Point; 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// **Cloudy borders** (Table 167, "Cloudy" of the design): the border of a square,
/// a circle, a polygon and a text box with `/BE /S /C` is the arcs of circles
/// whose radius is five times the intensity, and no more than a quarter of the
/// shorter side of `/Rect`; about points at the outline's corners and evenly
/// between; with the outline drawn in where a scallop would leave `/Rect`; the
/// inside filled out to them.
#[test]
fn cloud_arcs_follow_their_geometry() {
    let rect = [20.0, 15.0, 140.0, 105.0];
    let (red, yellow) = ([0.8, 0.1, 0.1], [1.0, 1.0, 0.6]);
    let paint = "/C [0.8 0.1 0.1] /IC [1 1 0.6] /BS << /W 2 >>";
    let effect = |intensity: &str| format!("/BE << /S /C /I {intensity} >>");

    // (the intensity, /RD, a radius, the box the outline is)
    let whole = |by: f64| [rect[0] + by, rect[1] + by, rect[2] - by, rect[3] - by];
    for (intensity, differences, radius, outline) in [
        ("1", "", 5.0, whole(6.0)),
        ("2", "", 10.0, whole(11.0)),
        ("0.7", "", 3.5, whole(4.5)),
        // Past Table 167's range, the nearest in it.
        ("5", "", 10.0, whole(11.0)),
        // A square that has room round it is where /RD puts it, and on the side
        // where it has not, drawn in.
        ("1", "/RD [10 9 8 7]", 5.0, [30.0, 22.0, 132.0, 96.0]),
        ("2", "/RD [15 3 0 12]", 10.0, [35.0, 27.0, 129.0, 94.0]),
    ] {
        let what = format!("a square, {intensity} {differences}");
        let look = look(
            "Square",
            rect,
            &format!("{paint} {} {differences}", effect(intensity)),
        );
        let centres = along(&corners(outline), radius);
        is_cloud(&look, &centres, radius, red, yellow, &what);
        assert_eq!(look.at(80.0, 60.0), bytes(yellow), "{what}: filled");
    }
    // A quarter of the shorter side of /Rect is the most the radius is.
    let low = [20.0, 40.0, 140.0, 60.0];
    let square = look("Square", low, &format!("{paint} {}", effect("2")));
    let centres = along(&corners([26.0, 46.0, 134.0, 54.0]), 5.0);
    is_cloud(&square, &centres, 5.0, red, yellow, "a low square");

    // A polygon is where its vertices are, whichever way round it goes and with a
    // corner that turns inwards; and drawn in where they are at the edge.
    let l = [
        (40.0, 30.0),
        (120.0, 30.0),
        (120.0, 60.0),
        (80.0, 60.0),
        (80.0, 90.0),
        (40.0, 90.0),
    ];
    let written = |points: &[Point]| {
        let numbers: Vec<String> = points.iter().map(|(x, y)| format!("{x} {y}")).collect();
        format!("/Vertices [{}]", numbers.join(" "))
    };
    let polygon = look(
        "Polygon",
        rect,
        &format!("{paint} {} {}", effect("1"), written(&l)),
    );
    is_cloud(&polygon, &along(&l, 5.0), 5.0, red, yellow, "a polygon");
    let edge = [(20.0, 15.0), (140.0, 15.0), (80.0, 105.0)];
    let polygon = look(
        "Polygon",
        rect,
        &format!("{paint} {} {}", effect("1.6"), written(&edge)),
    );
    let drawn_in = [(29.0, 24.0), (131.0, 24.0), (80.0, 96.0)];
    is_cloud(
        &polygon,
        &along(&drawn_in, 8.0),
        8.0,
        red,
        yellow,
        "a triangle",
    );
    let clockwise: Vec<Point> = l.iter().rev().copied().collect();
    let polygon = look(
        "Polygon",
        rect,
        &format!("{paint} {} {}", effect("1"), written(&clockwise)),
    );
    // The arcs still go round it counter-clockwise, from the first vertex.
    let mut centres = along(&clockwise, 5.0);
    centres[1..].reverse();
    is_cloud(&polygon, &centres, 5.0, red, yellow, "a clockwise polygon");

    // A circle's are evenly along it, from its left end round by its foot.
    let circle = look("Circle", rect, &format!("{paint} {}", effect("1")));
    let (rx, ry) = (54.0, 39.0);
    let around: Vec<Point> = (0..=36_000)
        .map(|step| {
            let angle = std::f64::consts::PI * (1.0 + f64::from(step) / 18_000.0);
            (80.0 + rx * angle.cos(), 60.0 + ry * angle.sin())
        })
        .collect();
    let mut far = vec![0.0];
    for pair in around.windows(2) {
        far.push(far[far.len() - 1] + away(pair[0], pair[1]));
    }
    let half = far[18_000];
    let steps = (half / 7.5).ceil();
    let centres: Vec<Point> = (0..2 * steps as u32)
        .map(|step| {
            let at = f64::from(step) * half / steps;
            around[far.partition_point(|far| *far < at)]
        })
        .collect();
    is_near_cloud(&circle, &centres, 5.0);
    assert_eq!(circle.at(80.0, 60.0), bytes(yellow), "the circle is filled");
    assert_eq!(circle.at(24.0, 19.0), WHITE, "and its corners are not");

    // A text box is bordered in its text's colour and filled with /C, its text two
    // units in from the border as it is inside a straight one.
    let boxed = |effect: &str| {
        look(
            "FreeText",
            rect,
            &format!(
                "/DA (/Cv 20 Tf 0.8 0.1 0.1 rg) /C [1 1 0.6] /Contents (Cloud) /BS << /W 2 >> \
                 /RD [10 10 10 10] {effect}"
            ),
        )
    };
    let cloudy = boxed(&effect("1"));
    let centres = along(&corners(whole(10.0)), 5.0);
    is_cloud(&cloudy, &centres, 5.0, red, yellow, "a text box");
    let text = |look: &Look| {
        let from = look.content.find("BT").expect("it has text");
        look.content[from..].to_owned()
    };
    assert_eq!(text(&cloudy), text(&boxed("")), "its text is where it was");

    // The border's dash goes round the arcs, and no fill is none.
    let dashed = look(
        "Square",
        rect,
        &format!("/C [0 0 0] /BS << /W 2 /S /D /D [9 4] >> {}", effect("2")),
    );
    assert!(dashed.content.contains("[9 4] 0 d\n"));
    assert_eq!(dashed.at(80.0, 60.0), WHITE);
    let on = dashes(&dashed, &[9.0, 4.0]);
    assert!(on.0 > 100 && on.1 > 40, "{on:?}");

    // No effect is a straight border, and so is a cloud of no intensity.
    let straight = look("Square", rect, paint);
    for none in [
        "/BE << /S /S /I 2 >>",
        "/BE << /S /C >>",
        "/BE << /S /C /I 0 >>",
    ] {
        let look = look("Square", rect, &format!("{paint} {none}"));
        assert_eq!(look.content, straight.content, "{none}");
    }
}

/// As [`is_cloud`] for a row that is only known closely: the arcs are as many as
/// the centres, each about one of them.
fn is_near_cloud(look: &Look, centres: &[Point], radius: f64) {
    let ring = ring(look);
    let of = |cubic: &[Point; 4]| {
        let middle = point(cubic, 0.5);
        centres
            .iter()
            .position(|centre| (away(middle, *centre) - radius).abs() < 0.02)
            .unwrap_or_else(|| panic!("{middle:?} is on no circle"))
    };
    let mut order: Vec<usize> = ring.iter().map(of).collect();
    order.dedup();
    assert_eq!(order, (0..centres.len()).collect::<Vec<_>>());
}

/// The first path of a look as the points its pen goes through, close enough
/// together for how far along it is to be their distances added up, and the
/// places where it turns or closes.
fn pen(look: &Look) -> (Vec<Point>, Vec<Point>) {
    let (mut points, mut turns): (Vec<Point>, Vec<Point>) = (Vec::new(), Vec::new());
    let to = |points: &mut Vec<Point>, cubic: [Point; 4]| {
        points.extend((1..=512).map(|step| point(&cubic, f64::from(step) / 512.0)));
    };
    let straight = |a: Point, b: Point| {
        let at = |t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        [a, at(1.0 / 3.0), at(2.0 / 3.0), b]
    };
    for line in look.content.lines() {
        let (numbers, operator) = line.rsplit_once(' ').unwrap_or(("", line));
        let n: Vec<f64> = numbers
            .split(' ')
            .filter_map(|word| word.parse().ok())
            .collect();
        let last = points.last().copied();
        match (operator, n.as_slice(), last) {
            ("re", &[x, y, width, height], None) => {
                let corners = corners([x, y, x + width, y + height]);
                points.push(corners[0]);
                for (index, from) in corners.iter().enumerate() {
                    to(&mut points, straight(*from, corners[(index + 1) % 4]));
                }
                turns.extend(corners);
                return (points, turns);
            }
            // Where it ends is where it started, and what is drawn there first
            // stays.
            ("m", &[x, y], None) => {
                points.push((x, y));
                turns.push((x, y));
            }
            ("l", &[x, y], Some(last)) => to(&mut points, straight(last, (x, y))),
            ("c", &[a, b, c, d, x, y], Some(last)) => {
                to(&mut points, [last, (a, b), (c, d), (x, y)]);
                // A cloud's turns are where its arcs meet.
                if look.content.contains("1 j\n") {
                    turns.extend([last, (x, y)]);
                }
            }
            ("h", _, Some(_)) => return (points, turns),
            _ => {}
        }
    }
    panic!("no closed path in {}", look.content)
}

/// Walks a look's first path and reads the page, whose border is black on white,
/// at every place well inside a dash and well inside a gap of `pattern`, which
/// starts with the path and is gone through again and again: how many of each
/// there were.
fn dashes(look: &Look, pattern: &[f64]) -> (usize, usize) {
    let whole: f64 = pattern.iter().sum();
    let (points, turns) = pen(look);
    let (mut far, mut found) = (0.0, (0, 0));
    for pair in points.windows(2) {
        far += away(pair[0], pair[1]);
        // Which of the pattern's parts this is in, and how far from its ends.
        // One of an odd number has its gaps where it had its dashes the time
        // before.
        let (mut into, mut part) = (far % whole, 0);
        while into > pattern[part] {
            into -= pattern[part];
            part += 1;
        }
        let round = (far / whole) as usize;
        let gap = (part + pattern.len() % 2 * round) % 2 == 1;
        // Where the path turns back, what is drawn beyond the turn is as near as
        // this side of it.
        let turning = turns.iter().any(|turn| away(*turn, pair[1]) < 2.5);
        if turning || into.min(pattern[part] - into) < 1.2 {
            continue;
        }
        let colour = look.at(pair[1].0, pair[1].1);
        let want = if gap { WHITE } else { [0; 3] };
        assert!(
            near(colour, want, 40),
            "{:?}, in part {part} of {pattern:?}: {colour:?}",
            pair[1]
        );
        found.0 += usize::from(!gap);
        found.1 += usize::from(gap);
    }
    found
}

/// Reads every pixel of `look`'s page against `want`, which gives the colour of a
/// point, or `None` too near an edge to say.
fn is_painted(look: &Look, want: impl Fn(Point) -> Option<[f64; 3]>, what: &str) {
    let mut read = 0;
    for (at, got) in look.pixels([0.0, 0.0, SHEET.0, SHEET.1]) {
        if let Some(want) = want(at) {
            assert!(
                near(got, bytes(want), 2),
                "{what}: {at:?} is {got:?}, not {want:?}"
            );
            read += 1;
        }
    }
    assert!(read > 200_000, "{what}: {read} pixels were read");
}

/// **Border styles** (Tables 164 and 166, "Beveled and inset", "Underline" and
/// "Rounded corners" of the design): the two bands of a beveled and an inset
/// box and circle, each a border's width wide and in the shade half way from the
/// interior to white or to black; an underline's one line; every pattern a dash
/// can have; and the corners `/Border`'s radii round.
#[test]
fn border_styles_draw_their_geometry() {
    let rect = [20.0, 15.0, 140.0, 105.0];
    let (blue, sand) = ([0.1, 0.2, 0.6], [0.9, 0.8, 0.6]);
    let paint = "/C [0.1 0.2 0.6] /IC [0.9 0.8 0.6]";
    let half_to = |end: f64| sand.map(|v| (v + end) / 2.0);
    let (light, dark) = (half_to(1.0), half_to(0.0));
    let clear = |distances: &[f64]| distances.iter().all(|d| d.abs() > 0.3);

    // A box's bands: a point of one belongs to the side it is nearest, those
    // above and to the left lit and the others not.
    let width = 6.0;
    for (style, above, below) in [("B", light, dark), ("I", dark, light)] {
        let entries = format!("{paint} /BS << /W 6 /S /{style} >>");
        let want = |(x, y): Point| {
            let lit = (x - rect[0]).min(rect[3] - y);
            let unlit = (rect[2] - x).min(y - rect[1]);
            let deep = lit.min(unlit);
            if !clear(&[deep, deep - width, deep - 2.0 * width, lit - unlit]) {
                return None;
            }
            Some(match deep {
                d if d < 0.0 => [1.0; 3],
                d if d < width => blue,
                d if d < 2.0 * width && lit < unlit => above,
                d if d < 2.0 * width => below,
                _ => sand,
            })
        };
        is_painted(&look("Square", rect, &entries), want, &entries);

        // A circle's meet on the line from its lower left to its upper right.
        let round = [30.0, 10.0, 130.0, 110.0];
        let want = |(x, y): Point| {
            let (dx, dy) = (x - 80.0, y - 60.0);
            let deep = 50.0 - dx.hypot(dy);
            let side = (dy - dx) * 0.5f64.sqrt();
            if !clear(&[deep, deep - width, deep - 2.0 * width, side]) {
                return None;
            }
            Some(match deep {
                d if d < 0.0 => [1.0; 3],
                d if d < width => blue,
                d if d < 2.0 * width && side > 0.0 => above,
                d if d < 2.0 * width => below,
                _ => sand,
            })
        };
        is_painted(&look("Circle", round, &entries), want, &entries);
    }

    // An underline, over a fill that goes to the box's edges, and /RD's box.
    let boxed = [30.0, 20.0, 135.0, 98.0];
    let entries = format!("{paint} /BS << /W 6 /S /U >> /RD [10 7 5 5]");
    let want = |(x, y): Point| {
        let deep = (x - boxed[0])
            .min(boxed[2] - x)
            .min(y - boxed[1])
            .min(boxed[3] - y);
        clear(&[deep, y - boxed[1] - width]).then_some(match deep {
            d if d < 0.0 => [1.0; 3],
            _ if y - boxed[1] < width => blue,
            _ => sand,
        })
    };
    is_painted(&look("Square", rect, &entries), want, &entries);

    // Every dash: the default, one length for dash and gap, several of each, an
    // odd number of them, a gap of none and a dash of none; from the lower left
    // corner to the right and round.
    for (border, pattern) in [
        ("/BS << /W 2 /S /D >>", &[3.0][..]),
        ("/BS << /W 2 /S /D /D [6] >>", &[6.0]),
        ("/BS << /W 2 /S /D /D [9 4] >>", &[9.0, 4.0]),
        (
            "/BS << /W 2 /S /D /D [8 3.5 3 3.5] >>",
            &[8.0, 3.5, 3.0, 3.5],
        ),
        ("/BS << /W 2 /S /D /D [7 3 4] >>", &[7.0, 3.0, 4.0]),
        ("/BS << /W 2 /S /D /D [5 0 5 4] >>", &[5.0, 0.0, 5.0, 4.0]),
        ("/Border [0 0 2 [9 4]]", &[9.0, 4.0]),
        ("/Border [14 14 2 [9 4]]", &[9.0, 4.0]),
    ] {
        for subtype in ["Square", "Circle"] {
            let look = look(subtype, rect, &format!("/C [0 0 0] {border}"));
            let (dashes, gaps) = dashes(&look, pattern);
            assert!(dashes > 20 && gaps > 20, "{border}: {dashes} and {gaps}");
        }
    }
    let nothing = look("Square", rect, "/C [0 0 0] /BS << /W 2 /S /D /D [0 4] >>");
    assert_eq!(nothing.drawn_in([0.0, 0.0, 160.0, 120.0], WHITE), None);

    // Round corners: the border's middle is on an ellipse of the radii about a
    // point that far in, and the fill stops there.
    let entries = format!("{paint} /Border [20 20 6]");
    let want = |(x, y): Point| {
        // How far past the corner's own centre the point is, across and up.
        let past = |v: f64, from: f64, to: f64| (from + 23.0 - v).max(v - to + 23.0).max(0.0);
        let (dx, dy) = (past(x, rect[0], rect[2]), past(y, rect[1], rect[3]));
        let off = if dx > 0.0 && dy > 0.0 {
            dx.hypot(dy) - 20.0
        } else {
            dx.max(dy) - 20.0
        };
        clear(&[off - 3.0, off + 3.0]).then_some(match off {
            d if d > 3.0 => [1.0; 3],
            d if d > -3.0 => blue,
            _ => sand,
        })
    };
    is_painted(&look("Square", rect, &entries), want, &entries);
    // Two radii that are not the same, and ones that are more than a side has.
    for (radii, rx, ry) in [("30 12", 30.0, 12.0), ("500 40", 57.0, 40.0)] {
        let look = look("Square", rect, &format!("{paint} /Border [{radii} 6]"));
        for degrees in (0..=90).step_by(15) {
            let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
            for (cx, sx) in [(23.0 + rx, -1.0), (137.0 - rx, 1.0)] {
                for (cy, sy) in [(18.0 + ry, -1.0), (102.0 - ry, 1.0)] {
                    let got = look.at(cx + sx * rx * cos, cy + sy * ry * sin);
                    assert!(near(got, bytes(blue), 2), "[{radii}] at {degrees}: {got:?}");
                }
            }
        }
        assert_eq!(look.at(22.0, 17.0), WHITE, "[{radii}]: no corner");
    }

    // A text box and a poster have the same border, and what is in them is inside
    // it: the clip of the one's text, the picture of the other.
    let text = |border: &str| {
        let entries = "/DA (/Cv 12 Tf 0.1 0.2 0.6 rg) /C [0.9 0.8 0.6] /Contents (nnn nnn nnn)";
        look("FreeText", rect, &format!("{entries} {border}"))
    };
    for (border, inside) in [
        ("/BS << /W 6 /S /B >>", 14.0),
        ("/BS << /W 6 /S /I >>", 14.0),
        ("/BS << /W 6 /S /U >>", 8.0),
        ("/Border [20 20 6]", 8.0 + 20.0 * (1.0 - 0.5f64.sqrt())),
    ] {
        let boxed = text(border);
        let square = look("Square", rect, &format!("{paint} {border}"));
        for (at, want) in square.pixels(rect) {
            let deep = (at.0 - rect[0])
                .min(rect[2] - at.0)
                .min(at.1 - rect[1])
                .min(rect[3] - at.1);
            if deep < inside - 0.3 {
                let got = boxed.at(at.0, at.1);
                assert!(
                    near(got, want, 2),
                    "{border}: {at:?} is {got:?}, not {want:?}"
                );
            }
        }
        let within = [
            rect[0] + inside,
            rect[1] + inside,
            rect[2] - inside,
            rect[3] - inside,
        ];
        let letters = boxed.drawn_in(within, bytes(sand)).expect("its text");
        assert!(letters[0] - within[0] < 3.0, "{border}: {letters:?}");
        let poster = look("Movie", rect, &format!("/C [0.9 0.8 0.6] {border}"));
        // The same edge, in a poster's black.
        let edge = |look: &Look| look.at(80.0, 16.5);
        assert_eq!(
            (edge(&boxed), edge(&poster)),
            (bytes(blue), [0; 3]),
            "{border}"
        );
        assert_eq!(
            poster.at(80.0, 15.0 + 9.0),
            boxed.at(80.0, 15.0 + 9.0),
            "{border}: and the same band"
        );
    }
}

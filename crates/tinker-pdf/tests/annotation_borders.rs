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

/// Walks a look's ring and reads the page at every place well inside a dash and
/// well inside a gap of `pattern`, from its start: how many of each there were.
fn dashes(look: &Look, pattern: &[f64]) -> (usize, usize) {
    let whole: f64 = pattern.iter().sum();
    let (mut far, mut found) = (0.0, (0, 0));
    for cubic in ring(look) {
        const STEPS: u32 = 64;
        let mut last = cubic[0];
        for step in 1..=STEPS {
            let at = point(&cubic, f64::from(step) / f64::from(STEPS));
            far += away(last, at);
            last = at;
            // Where in the pattern this is, and how far from the ends of its part.
            let mut into = far % whole;
            let mut part = 0;
            while into > pattern[part] {
                into -= pattern[part];
                part += 1;
            }
            // Where two arcs meet the way turns back, and what is drawn beyond
            // the turn is as near as this side of it.
            let turn = away(at, cubic[0]).min(away(at, cubic[3])) < 2.5;
            if turn || into.min(pattern[part] - into) < 1.2 {
                continue;
            }
            let colour = look.at(at.0, at.1);
            if part % 2 == 0 {
                assert!(near(colour, [0; 3], 40), "a dash at {at:?}: {colour:?}");
                found.0 += 1;
            } else {
                assert!(near(colour, WHITE, 40), "a gap at {at:?}: {colour:?}");
                found.1 += 1;
            }
        }
    }
    found
}

//! The builder's drawing helpers — `Path`, `PathStyle` and
//! `PageBuilder::draw` — as the operators of the page they are drawn on
//! (8.4.3, 8.5).
//!
//! The points of every shape are worked out here from its geometry, in closed
//! form: the angles used are the ones whose sines and tangents are roots of
//! two and of three. They are compared with the operands of the finished
//! document's content.

mod written_support;

use tinker_pdf_cos::{
    pages, ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, DeviceSpace,
    DocumentBuilder, Fill, LineCap, LineJoin, PageBuilder, Path, PathStyle, Stroke, QUARTER_ARC,
};

/// An operator and the numbers before it, as a content stream has them.
type Call = (String, Vec<f64>);
/// The operators a shape is to be, and what goes before each.
type Expected = Vec<(&'static str, Vec<f64>)>;

/// The content of a finished page that `draw` drew on.
fn page_of(label: &str, draw: impl FnOnce(&mut PageBuilder)) -> String {
    let mut builder = DocumentBuilder::new();
    builder.add_page(400.0, 400.0, draw);
    let doc = written_support::authored(label, builder.finish());
    let pages = pages::collect(&doc);
    let content = pages::content_bytes(&doc, pages.first().expect("a page"));
    String::from_utf8(content).expect("numbers and operators")
}

/// The operators of `content`, which has no strings or names in it.
fn calls(content: &str) -> Vec<Call> {
    let mut operands = Vec::new();
    let mut calls = Vec::new();
    for word in content.split_ascii_whitespace() {
        match word.parse::<f64>() {
            Ok(number) => operands.push(number),
            Err(_) => calls.push((word.to_string(), std::mem::take(&mut operands))),
        }
    }
    calls
}

/// The operators that make `path`: what a page paints it with taken off.
fn construction(label: &str, path: &Path) -> Vec<Call> {
    let content = page_of(label, |page| {
        assert!(
            page.draw(path, &PathStyle::filled(Fill::default())),
            "{label}"
        );
    });
    let mut calls = calls(&content);
    let named = |call: Option<Call>| call.map(|(name, _)| name).unwrap_or_default();
    assert_eq!(named(calls.pop()), "Q", "{label}");
    assert_eq!(named(calls.pop()), "f", "{label}");
    assert_eq!(calls.remove(0).0, "q", "{label}");
    calls
}

/// Whether two sequences of operators are one: the names, and the operands to
/// the six decimals a number is written with.
fn same(got: &[Call], expected: &[(&str, Vec<f64>)]) -> bool {
    got.len() == expected.len()
        && got.iter().zip(expected).all(|((name, got), (wanted, on))| {
            name == wanted
                && got.len() == on.len()
                && got.iter().zip(on).all(|(a, b)| (a - b).abs() < 6e-7)
        })
}

/// Each helper's operators are its geometry.
#[test]
fn each_helper_draws_its_geometry() {
    // How far along the tangents a quarter of a circle's control points
    // stand, for a radius of one, and a sixth's: 4/3 tan(θ/4), where the
    // tangent of 22.5° is √2 − 1 and that of 15° is 2 − √3.
    let quarter = 4.0 / 3.0 * (2f64.sqrt() - 1.0);
    let sixth = 4.0 / 3.0 * (2.0 - 3f64.sqrt());
    assert!((QUARTER_ARC - quarter).abs() < 1e-15);
    // The cosine of 30°.
    let c = 3f64.sqrt() / 2.0;

    // An ellipse at (100, 200) with the radii `a` and `b`, from its right and
    // anticlockwise.
    let ellipse = |a: f64, b: f64| -> Expected {
        let (i, j) = (a * quarter, b * quarter);
        let (left, right, low, high) = (100.0 - a, 100.0 + a, 200.0 - b, 200.0 + b);
        vec![
            ("m", vec![right, 200.0]),
            ("c", vec![right, 200.0 + j, 100.0 + i, high, 100.0, high]),
            ("c", vec![100.0 - i, high, left, 200.0 + j, left, 200.0]),
            ("c", vec![left, 200.0 - j, 100.0 - i, low, 100.0, low]),
            ("c", vec![100.0 + i, low, right, 200.0 - j, right, 200.0]),
            ("h", vec![]),
        ]
    };
    let center = [100.0, 200.0];

    let cases: Vec<(&str, Path, Expected)> = vec![
        (
            "a line",
            Path::new().line([10.0, 20.5], [110.25, 70.0]),
            vec![("m", vec![10.0, 20.5]), ("l", vec![110.25, 70.0])],
        ),
        (
            "a polyline",
            Path::new().polyline(&[[10.0, 20.0], [60.0, 90.0], [110.0, 20.0]]),
            vec![
                ("m", vec![10.0, 20.0]),
                ("l", vec![60.0, 90.0]),
                ("l", vec![110.0, 20.0]),
            ],
        ),
        (
            "a polygon",
            Path::new().polygon(&[[10.0, 20.0], [60.0, 90.0], [110.0, 20.0]]),
            vec![
                ("m", vec![10.0, 20.0]),
                ("l", vec![60.0, 90.0]),
                ("l", vec![110.0, 20.0]),
                ("h", vec![]),
            ],
        ),
        (
            "a rectangle",
            Path::new().rectangle(10.0, 20.0, 30.5, 40.0),
            vec![("re", vec![10.0, 20.0, 30.5, 40.0])],
        ),
        (
            "a circle",
            Path::new().circle(center, 50.0),
            ellipse(50.0, 50.0),
        ),
        (
            "an ellipse",
            Path::new().ellipse(center, [60.0, 30.0]),
            ellipse(60.0, 30.0),
        ),
        // From 30° by 120°: two sixths, meeting at the top.
        (
            "an arc",
            Path::new().arc(center, [60.0, 60.0], 30.0, 120.0),
            {
                let r = 60.0;
                let along = r * sixth;
                vec![
                    ("m", vec![100.0 + r * c, 200.0 + r / 2.0]),
                    (
                        "c",
                        vec![
                            100.0 + r * c - along / 2.0,
                            200.0 + r / 2.0 + along * c,
                            100.0 + along,
                            200.0 + r,
                            100.0,
                            200.0 + r,
                        ],
                    ),
                    (
                        "c",
                        vec![
                            100.0 - along,
                            200.0 + r,
                            100.0 - r * c + along / 2.0,
                            200.0 + r / 2.0 + along * c,
                            100.0 - r * c,
                            200.0 + r / 2.0,
                        ],
                    ),
                ]
            },
        ),
        // Clockwise, from the bottom to the left.
        (
            "a sector",
            Path::new().sector(center, [40.0, 20.0], -90.0, -90.0),
            vec![
                ("m", vec![100.0, 200.0]),
                ("l", vec![100.0, 180.0]),
                (
                    "c",
                    vec![
                        100.0 - 40.0 * quarter,
                        180.0,
                        60.0,
                        200.0 - 20.0 * quarter,
                        60.0,
                        200.0,
                    ],
                ),
                ("h", vec![]),
            ],
        ),
        // All the way round there is nothing to cut out.
        (
            "a whole sector",
            Path::new().sector(center, [60.0, 30.0], 0.0, 400.0),
            ellipse(60.0, 30.0),
        ),
        (
            "a curve",
            Path::new().curve([10.0, 20.0], [30.0, 80.0], [70.0, 80.0], [90.0, 20.0]),
            vec![
                ("m", vec![10.0, 20.0]),
                ("c", vec![30.0, 80.0, 70.0, 80.0, 90.0, 20.0]),
            ],
        ),
        // Two thirds of the way from each end to the one control point.
        (
            "a quadratic curve",
            Path::new().quadratic([10.0, 20.0], [40.0, 80.0], [100.0, 20.0]),
            vec![
                ("m", vec![10.0, 20.0]),
                ("c", vec![30.0, 60.0, 60.0, 60.0, 100.0, 20.0]),
            ],
        ),
        // Eighty units by waves of forty are two, up first.
        (
            "a zigzag",
            Path::new().zigzag([10.0, 10.0], [90.0, 10.0], 10.0),
            vec![
                ("m", vec![10.0, 10.0]),
                ("l", vec![20.0, 20.0]),
                ("l", vec![40.0, 0.0]),
                ("l", vec![60.0, 20.0]),
                ("l", vec![80.0, 0.0]),
                ("l", vec![90.0, 10.0]),
            ],
        ),
        // One wave up a line of three to four, its peaks square to it.
        (
            "a slanted zigzag",
            Path::new().zigzag([0.0, 0.0], [30.0, 40.0], 12.5),
            vec![
                ("m", vec![0.0, 0.0]),
                ("l", vec![7.5 - 10.0, 10.0 + 7.5]),
                ("l", vec![22.5 + 10.0, 30.0 - 7.5]),
                ("l", vec![30.0, 40.0]),
            ],
        ),
        (
            "a flat zigzag",
            Path::new().zigzag([0.0, 0.0], [30.0, 40.0], 0.0),
            vec![("m", vec![0.0, 0.0]), ("l", vec![30.0, 40.0])],
        ),
        // Shapes one after the other are one path.
        (
            "a drawing",
            Path::new()
                .rectangle(0.0, 0.0, 10.0, 10.0)
                .move_to([20.0, 0.0])
                .line_to([30.0, 0.0])
                .curve_to([30.0, 5.0], [25.0, 10.0], [20.0, 10.0])
                .close()
                .line([0.0, 20.0], [30.0, 20.0]),
            vec![
                ("re", vec![0.0, 0.0, 10.0, 10.0]),
                ("m", vec![20.0, 0.0]),
                ("l", vec![30.0, 0.0]),
                ("c", vec![30.0, 5.0, 25.0, 10.0, 20.0, 10.0]),
                ("h", vec![]),
                ("m", vec![0.0, 20.0]),
                ("l", vec![30.0, 20.0]),
            ],
        ),
    ];
    for (label, path, expected) in cases {
        let got = construction(label, &path);
        assert!(same(&got, &expected), "{label}: {got:?}, not {expected:?}");
    }
}

/// An arc is on its circle from one end to the other, whatever its angles:
/// no point of its curves is further off than the 0.03% of the radius that
/// four curves for a circle come to.
#[test]
fn an_arc_stays_on_its_circle() {
    let radius = 100.0;
    let point = |curve: &[f64], from: [f64; 2], t: f64| {
        let s = 1.0 - t;
        [0, 1].map(|axis| {
            s * s * s * from[axis]
                + 3.0 * s * s * t * curve[axis]
                + 3.0 * s * t * t * curve[axis + 2]
                + t * t * t * curve[axis + 4]
        })
    };
    for (start, sweep) in [
        (0.0, 360.0),
        (17.0, 200.0),
        (-75.0, -91.0),
        (400.0, 1.0),
        (123.0, -720.0),
    ] {
        let path = Path::new().arc([200.0, 200.0], [radius, radius], start, sweep);
        let calls = construction("an arc", &path);
        let mut from = [calls[0].1[0], calls[0].1[1]];
        let at = |degrees: f64| {
            let angle = tinker_pdf_math::to_radians(degrees);
            [
                200.0 + radius * tinker_pdf_math::cos(angle),
                200.0 + radius * tinker_pdf_math::sin(angle),
            ]
        };
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 2e-6;
        assert!(near(from, at(start)), "{start} by {sweep}: {from:?}");
        let mut turned = 0.0;
        for (name, curve) in &calls[1..] {
            assert_eq!(name, "c");
            let mut last = from;
            for step in 1..=32 {
                let on = point(curve, from, f64::from(step) / 32.0);
                let (x, y) = (on[0] - 200.0, on[1] - 200.0);
                let off = x.hypot(y) - radius;
                assert!(off.abs() < 3e-4 * radius, "{start} by {sweep}: {off}");
                // Which way it turns, by the sign of the cross product.
                turned += (last[0] - 200.0) * y - (last[1] - 200.0) * x;
                last = on;
            }
            from = [curve[4], curve[5]];
        }
        let end = at(start + f64::clamp(sweep, -360.0, 360.0));
        assert!(near(from, end), "{start} by {sweep}: {from:?}, not {end:?}");
        assert!(turned * sweep > 0.0, "{start} by {sweep}: {turned}");
    }
}

/// A path is painted with the operator its style asks for, in a graphics
/// state of its own that says all there is to say of the line.
#[test]
fn a_path_is_painted_as_its_style_says() {
    let square = Path::new().rectangle(10.0, 10.0, 20.0, 20.0);
    let painted = |style: PathStyle| {
        let content = page_of("a square", |page| assert!(page.draw(&square, &style)));
        content.trim_end().to_string()
    };
    let default_line = "1 w 0 J 0 j 10 M [] 0 d";
    let dashed = Stroke {
        width: 2.5,
        color: Some([1.0, 0.0, 0.25]),
        cap: LineCap::Round,
        join: LineJoin::Bevel,
        miter_limit: 4.0,
        dashes: vec![6.0, 0.0, 1.5],
        dash_phase: -2.0,
    };
    let dashed_line = "1 0 0.25 RG\n2.5 w 1 J 2 j 4 M [6 0 1.5] -2 d";
    let hole = Fill {
        color: Some([0.0, 0.5, 2.0]),
        even_odd: true,
    };
    for (style, expected) in [
        (
            PathStyle::stroked(Stroke::default()),
            format!("q\n{default_line}\n10 10 20 20 re\nS\nQ"),
        ),
        (
            PathStyle::stroked(Stroke::of_width(0.0)),
            "q\n0 w 0 J 0 j 10 M [] 0 d\n10 10 20 20 re\nS\nQ".to_string(),
        ),
        (
            PathStyle::filled(Fill::default()),
            "q\n10 10 20 20 re\nf\nQ".to_string(),
        ),
        (
            PathStyle::filled(Fill::of_color([1.0, 0.0, 0.0])),
            "q\n1 0 0 rg\n10 10 20 20 re\nf\nQ".to_string(),
        ),
        // A component is held to its range (8.6.4.3).
        (
            PathStyle::filled(hole),
            "q\n0 0.5 1 rg\n10 10 20 20 re\nf*\nQ".to_string(),
        ),
        (
            PathStyle {
                stroke: Some(dashed.clone()),
                fill: Some(Fill::default()),
            },
            format!("q\n{dashed_line}\n10 10 20 20 re\nB\nQ"),
        ),
        (
            PathStyle {
                stroke: Some(dashed),
                fill: Some(hole),
            },
            format!("q\n0 0.5 1 rg\n{dashed_line}\n10 10 20 20 re\nB*\nQ"),
        ),
    ] {
        assert_eq!(painted(style), expected);
    }
}

/// What cannot be drawn is refused, and leaves nothing on the page.
#[test]
fn what_cannot_be_drawn_writes_nothing() {
    let square = Path::new().rectangle(10.0, 10.0, 20.0, 20.0);
    let line = PathStyle::stroked(Stroke::default());
    let stroke = |stroke: Stroke| PathStyle::stroked(stroke);
    let refused = [
        (Path::new(), line.clone()),
        (Path::new().polyline(&[]), line.clone()),
        (square.clone(), PathStyle::default()),
        (Path::new().circle([0.0, f64::NAN], 1.0), line.clone()),
        (
            Path::new().line([0.0, 0.0], [f64::INFINITY, 0.0]),
            line.clone(),
        ),
        (square.clone(), stroke(Stroke::of_width(-1.0))),
        (square.clone(), stroke(Stroke::of_width(f64::NAN))),
        (
            square.clone(),
            stroke(Stroke {
                miter_limit: 0.5,
                ..Stroke::default()
            }),
        ),
        // Dashes that are all gaps, as they would be written (8.4.3.6).
        (
            square.clone(),
            stroke(Stroke {
                dashes: vec![0.0, 1e-9],
                ..Stroke::default()
            }),
        ),
        (
            square.clone(),
            stroke(Stroke {
                dashes: vec![3.0, -1.0],
                ..Stroke::default()
            }),
        ),
        (
            square.clone(),
            PathStyle::filled(Fill::of_color([0.0, f64::NAN, 0.0])),
        ),
    ];
    let content = page_of("nothing", |page| {
        for (path, style) in &refused {
            assert!(!page.draw(path, style), "{path:?} {style:?}");
        }
    });
    assert_eq!(content.trim(), "");

    // A device colour the output intent does not speak for (ISO 19005-1
    // 6.2.3.3); the colour in force draws all the same.
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::One,
        level: Some(ArchivalLevel::B),
        destination_profile: vec![0; 128],
        destination_space: DeviceSpace::Cmyk,
        output_condition: "press".to_string(),
        language: None,
    });
    builder.add_page(100.0, 100.0, |page| {
        assert!(!page.draw(&square, &PathStyle::filled(Fill::of_color([1.0, 0.0, 0.0]))));
        assert!(page.draw(&square, &PathStyle::filled(Fill::default())));
    });
    let space = DeviceSpace::Rgb;
    assert_eq!(
        builder.refusals(),
        &[ArchivalRefusal::DeviceColour { space }]
    );
}

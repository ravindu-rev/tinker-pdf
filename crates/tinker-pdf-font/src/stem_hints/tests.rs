//! The fitter, held to `docs/design/hinting.md`'s rule table (*CFF and Type 1
//! hint application*).
//!
//! Every expected position is computed in the test from the rule it names, as
//! the table states it, and never read from the fitter: a whole pixel is
//! `floor(v + 1/2)`; a stem is `floor(w · s + 1/2)` pixels wide and at least
//! one (S7), after its width snaps to the nearest standard width less than
//! half a pixel away (S6); its lower edge stands at `round(c − w/2)` for its
//! centre `c` (S9); an edge hint's edge on the nearest whole pixel (S11); an
//! edge a zone captures, within it or `BlueFuzz` outside it, at the zone's
//! flat position where overshoot is suppressed and beyond it where the edge
//! overshoots (Z4 to Z8), the stem's other edge at its width from it (S10);
//! a point between two edges moves linearly between them and one beyond the
//! outermost moves with it (I1); and a point is rounded to 1/64 pixel, half
//! away from zero (I2). Each threshold size is found in the test from the
//! relation that sets it. Sizes are pixels per em over a 1 000-unit em, the
//! `FontMatrix` of 0.001 most Type 1 and CFF fonts state.

use super::*;

/// The rule table's whole pixel: `floor(v + 1/2)`.
fn whole_pixel(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// I2: a position in pixels as 26.6, rounded half away from zero.
fn in_64ths(pixels: f64) -> i32 {
    (pixels * 64.0).round() as i32
}

/// `s` for `ppem` pixels an em over a 1 000-unit em.
fn size(ppem: u32) -> f64 {
    f64::from(ppem) / 1000.0
}

/// S7: a stem `w` units wide is `floor(w · s + 1/2)` pixels, and at least
/// one.
fn pixels(w: f64, s: f64) -> f64 {
    whole_pixel(w * s).max(1.0)
}

/// S9: a stem from `low` to `high`, `w` pixels wide, has its lower edge at
/// `round(c − w/2)` for its centre `c` in pixels and its upper edge `w` above.
fn centred(low: f64, high: f64, w: f64, s: f64) -> (f64, f64) {
    let lower = whole_pixel((low + high) / 2.0 * s - w / 2.0);
    (lower, lower + w)
}

/// I1: a point at `v` between the edges `(d0, f0)` and `(d1, f1)`, design
/// position and fitted pixel, moves linearly between them.
fn between(v: f64, (d0, f0): (f64, f64), (d1, f1): (f64, f64)) -> f64 {
    f0 + (v - d0) * (f1 - f0) / (d1 - d0)
}

/// I1: a point at `v` beyond the outermost edge `(d, f)` moves as that edge
/// moved.
fn beyond(v: f64, (d, f): (f64, f64), s: f64) -> f64 {
    f + (v - d) * s
}

fn hstem(low: f64, high: f64) -> Stem {
    Stem {
        vertical: false,
        low,
        high,
        kind: StemKind::Stem,
    }
}

fn vstem(low: f64, high: f64) -> Stem {
    Stem {
        vertical: true,
        low,
        high,
        kind: StemKind::Stem,
    }
}

/// `points` all in region 0.
fn in_region_0(points: &[(f64, f64)]) -> Vec<(f64, f64, usize)> {
    points.iter().map(|&(x, y)| (x, y, 0)).collect()
}

/// The fitted points, or a failure naming the size.
fn fitted_at(
    points: &[(f64, f64, usize)],
    hints: &GlyphHints,
    font: &FontHints,
    s: f64,
) -> Vec<(i32, i32)> {
    fit(points, hints, font, s).unwrap_or_else(|| panic!("the glyph fits at s = {s}"))
}

#[test]
fn a_stems_edges_land_on_whole_pixels_at_its_rounded_width() {
    // An `l`'s stem, 82 units wide; a crossbar 47 units high; and a hairline
    // 12 units high, which S7's floor holds to a pixel below 42 pixels an em.
    let stems = [
        vstem(100.0, 182.0),
        hstem(300.0, 347.0),
        hstem(500.0, 512.0),
    ];
    let hints = GlyphHints {
        stems: stems.to_vec(),
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points = in_region_0(&[
        (100.0, 0.0),
        (182.0, 0.0),
        (182.0, 700.0),
        (100.0, 700.0),
        (0.0, 300.0),
        (600.0, 300.0),
        (600.0, 347.0),
        (0.0, 347.0),
        (0.0, 500.0),
        (600.0, 500.0),
        (600.0, 512.0),
        (0.0, 512.0),
    ]);
    let mut floored = 0;
    for ppem in 8..=48 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
        for (index, stem) in stems.iter().enumerate() {
            let w = pixels(stem.high - stem.low, s);
            let (lower, upper) = centred(stem.low, stem.high, w, s);
            if whole_pixel((stem.high - stem.low) * s) == 0.0 {
                floored += 1;
                assert_eq!(w, 1.0, "S7's floor at {ppem} px");
            }
            // The rectangle of points 4·index to 4·index + 3: the first two
            // stand on the stem's low edge or, for the `l`, at its left and
            // right; read each edge off the axis the stem fits.
            let at = |i: usize| -> i32 {
                let (x, y) = fitted[4 * index + i];
                if stem.vertical {
                    x
                } else {
                    y
                }
            };
            let (low_edge, high_edge) = if stem.vertical {
                (at(0), at(1))
            } else {
                (at(0), at(2))
            };
            assert_eq!(
                (low_edge, high_edge),
                (in_64ths(lower), in_64ths(upper)),
                "stem {index} at {ppem} px"
            );
            assert_eq!(low_edge % 64, 0, "a whole pixel, stem {index} at {ppem} px");
            assert_eq!(
                high_edge % 64,
                0,
                "a whole pixel, stem {index} at {ppem} px"
            );
            assert_eq!(
                high_edge - low_edge,
                in_64ths(w),
                "the rounded width, stem {index} at {ppem} px"
            );
            assert!(high_edge - low_edge >= 64, "at least a pixel");
        }
    }
    assert!(
        floored >= 30,
        "the hairline meets S7's floor at {floored} sizes"
    );
}

/// S6 transcribed: the nearest of `candidates` to `w`, the smaller of two as
/// near, where it is less than half a pixel from `w` at `s`; `w` otherwise.
fn snapped(w: f64, candidates: &[f64], s: f64) -> f64 {
    let mut nearest: Option<f64> = None;
    for &candidate in candidates {
        nearest = match nearest {
            Some(best)
                if (best - w).abs() < (candidate - w).abs()
                    || ((best - w).abs() == (candidate - w).abs() && best < candidate) =>
            {
                Some(best)
            }
            _ => Some(candidate),
        };
    }
    match nearest {
        Some(standard) if (standard - w).abs() * s < 0.5 => standard,
        _ => w,
    }
}

#[test]
fn a_width_near_a_standard_width_snaps_to_it() {
    let font = FontHints {
        std_vw: Some(130.0),
        stem_snap_h: vec![60.0, 100.0],
        stem_snap_v: vec![70.0],
        ..FontHints::default()
    };
    let s = size(20);
    // Each stem, its candidates, and whether S6 snaps it at 20 px: 24.5
    // units, 0.49 px, inside the half pixel; 25.5 units, 0.51 px, just
    // outside it; a `StemSnapV` value nearer than `StdVW`; and a width as
    // near 60 as 100, which takes the smaller.
    let cases = [
        (vstem(0.0, 105.5), [130.0, 70.0], true),
        (vstem(300.0, 404.5), [130.0, 70.0], false),
        (vstem(600.0, 680.0), [130.0, 70.0], true),
        (hstem(0.0, 80.0), [60.0, 100.0], true),
    ];
    let hints = GlyphHints {
        stems: cases.iter().map(|&(stem, _, _)| stem).collect(),
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points: Vec<(f64, f64, usize)> = cases
        .iter()
        .flat_map(|&(stem, _, _)| {
            if stem.vertical {
                [(stem.low, 400.0, 0), (stem.high, 400.0, 0)]
            } else {
                [(900.0, stem.low, 0), (900.0, stem.high, 0)]
            }
        })
        .collect();
    let fitted = fitted_at(&points, &hints, &font, s);
    for (index, &(stem, candidates, snaps)) in cases.iter().enumerate() {
        let declared = stem.high - stem.low;
        let w = snapped(declared, &candidates, s);
        assert_eq!(w != declared, snaps, "case {index}: S6 snaps it");
        let wide = pixels(w, s);
        if snaps {
            assert_ne!(wide, pixels(declared, s), "case {index}: the snap shows");
        }
        let (lower, upper) = centred(stem.low, stem.high, wide, s);
        let edge = |i: usize| -> i32 {
            let (x, y) = fitted[2 * index + i];
            if stem.vertical {
                x
            } else {
                y
            }
        };
        assert_eq!(
            (edge(0), edge(1)),
            (in_64ths(lower), in_64ths(upper)),
            "case {index}"
        );
    }

    // Across sizes: a stem 100 units wide beside a `StdVW` of 88 snaps while
    // 12 units are under half a pixel, below 41⅔ pixels an em, and not from
    // 42 up.
    let font = FontHints {
        std_vw: Some(88.0),
        ..FontHints::default()
    };
    let hints = GlyphHints {
        stems: vec![vstem(200.0, 300.0)],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points = in_region_0(&[(200.0, 0.0), (300.0, 0.0)]);
    let mut snapped_at = Vec::new();
    for ppem in 8..=48 {
        let s = size(ppem);
        let w = snapped(100.0, &[88.0], s);
        if w == 88.0 {
            snapped_at.push(ppem);
        }
        let (lower, upper) = centred(200.0, 300.0, pixels(w, s), s);
        let fitted = fitted_at(&points, &hints, &font, s);
        assert_eq!(
            (fitted[0].0, fitted[1].0),
            (in_64ths(lower), in_64ths(upper)),
            "{ppem} px"
        );
    }
    assert_eq!(snapped_at, (8..=41).collect::<Vec<_>>());
}

#[test]
fn force_bold_draws_a_one_pixel_stem_wider_than_a_pixel_two() {
    // At 20 px a stem of 65 units is 1.3 px, which S7 makes one pixel, and
    // one of 45 units 0.9 px, also one pixel and no wider than one.
    let s = size(20);
    let hints = GlyphHints {
        stems: vec![vstem(100.0, 165.0), vstem(400.0, 445.0)],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points = in_region_0(&[(100.0, 0.0), (165.0, 0.0), (400.0, 0.0), (445.0, 0.0)]);
    for force_bold in [false, true] {
        let font = FontHints {
            force_bold,
            ..FontHints::default()
        };
        let fitted = fitted_at(&points, &hints, &font, s);
        for (index, (low, high)) in [(100.0, 165.0), (400.0, 445.0)].into_iter().enumerate() {
            let mut w = pixels(high - low, s);
            assert_eq!(w, 1.0);
            if force_bold && (high - low) * s > 1.0 {
                w = 2.0;
            }
            let (lower, upper) = centred(low, high, w, s);
            assert_eq!(
                (fitted[2 * index].0, fitted[2 * index + 1].0),
                (in_64ths(lower), in_64ths(upper)),
                "ForceBold {force_bold}, stem {index}"
            );
        }
        let wide = fitted[1].0 - fitted[0].0;
        assert_eq!(wide, if force_bold { 128 } else { 64 });
    }
}

#[test]
fn an_edge_hint_moves_only_its_edge() {
    // Type 2's `21 -21 500 -20 hstem`, figure 4's form (5177 4.3): a bottom
    // edge at 0 and a top edge at 500; and `300 -20 vstem`, a right edge at
    // 300. 21, 480 and 280, the other numbers of the pairs, are no edges.
    let hints = GlyphHints {
        stems: vec![
            Stem {
                vertical: false,
                low: 0.0,
                high: 21.0,
                kind: StemKind::BottomEdge,
            },
            Stem {
                vertical: false,
                low: 480.0,
                high: 500.0,
                kind: StemKind::TopEdge,
            },
            Stem {
                vertical: true,
                low: 280.0,
                high: 300.0,
                kind: StemKind::TopEdge,
            },
        ],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let ys = [0.0, 21.0, 250.0, 480.0, 500.0, 530.0];
    let xs = [50.0, 280.0, 300.0, 340.0];
    let points: Vec<(f64, f64, usize)> = ys
        .iter()
        .zip(xs.iter().cycle())
        .map(|(&y, &x)| (x, y, 0))
        .collect();
    let mut off_grid = 0;
    for ppem in 8..=48 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
        let bottom = (0.0, whole_pixel(0.0 * s));
        let top = (500.0, whole_pixel(500.0 * s));
        let right = (300.0, whole_pixel(300.0 * s));
        for (&(x, y, _), &(fx, fy)) in points.iter().zip(&fitted) {
            let expected_y = if y == 0.0 {
                bottom.1
            } else if y == 500.0 {
                top.1
            } else if y > 500.0 {
                beyond(y, top, s)
            } else {
                between(y, bottom, top)
            };
            // One vertical edge: every point moves as it moved.
            let expected_x = if x == 300.0 {
                right.1
            } else {
                beyond(x, right, s)
            };
            assert_eq!(
                (fx, fy),
                (in_64ths(expected_x), in_64ths(expected_y)),
                "({x}, {y}) at {ppem} px"
            );
            if (y == 480.0 || y == 21.0) && fy % 64 != 0 {
                off_grid += 1;
            }
        }
        assert_eq!(fitted[0].1 % 64, 0);
        assert_eq!(fitted[4].1 % 64, 0);
    }
    assert!(
        off_grid > 0,
        "the pairs' other numbers are not fitted as edges"
    );
}

#[test]
fn points_between_fitted_edges_are_interpolated() {
    // An `E`'s top and bottom bars, and points on and off the curve between,
    // below and above them; no vertical stem, so `x` is scaled and not moved.
    let hints = GlyphHints {
        stems: vec![hstem(0.0, 60.0), hstem(440.0, 500.0)],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let ys = [
        -15.0, 0.0, 30.0, 60.0, 100.0, 250.0, 333.3, 440.0, 470.0, 500.0, 515.0,
    ];
    let points: Vec<(f64, f64, usize)> = ys
        .iter()
        .enumerate()
        .map(|(i, &y)| (37.0 * i as f64 + 11.5, y, 0))
        .collect();
    let mut interpolated_off_grid = 0;
    for ppem in 8..=48 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
        let (b0, b1) = centred(0.0, 60.0, pixels(60.0, s), s);
        let (t0, t1) = centred(440.0, 500.0, pixels(60.0, s), s);
        let edges = [(0.0, b0), (60.0, b1), (440.0, t0), (500.0, t1)];
        for (&(x, y, _), &(fx, fy)) in points.iter().zip(&fitted) {
            let expected = if let Some(&(_, f)) = edges.iter().find(|&&(d, _)| d == y) {
                f
            } else if y < 0.0 {
                beyond(y, edges[0], s)
            } else if y > 500.0 {
                beyond(y, edges[3], s)
            } else {
                let upper = edges
                    .iter()
                    .position(|&(d, _)| d > y)
                    .expect("an edge above");
                between(y, edges[upper - 1], edges[upper])
            };
            assert_eq!(fy, in_64ths(expected), "y {y} at {ppem} px");
            assert_eq!(fx, in_64ths(x * s), "x {x} is scaled at {ppem} px");
            if y > 60.0 && y < 440.0 && fy % 64 != 0 {
                interpolated_off_grid += 1;
            }
        }
    }
    assert!(
        interpolated_off_grid > 0,
        "points between are moved, not fitted"
    );
}

#[test]
fn each_mask_region_is_fitted_with_its_own_stems() {
    // Two overlapping horizontal stems that hint replacement keeps apart,
    // and a vertical stem in force with the first: region 0 holds stems 0
    // and 2, region 1 stem 1.
    let hints = GlyphHints {
        stems: vec![hstem(100.0, 150.0), hstem(120.0, 200.0), vstem(50.0, 130.0)],
        regions: vec![Region { stems: 0b101 }, Region { stems: 0b010 }],
        counters: Vec::new(),
    };
    let points = [
        (50.0, 100.0, 0),
        (130.0, 150.0, 0),
        (90.0, 170.0, 0),
        (50.0, 120.0, 1),
        (130.0, 200.0, 1),
        (90.0, 170.0, 1),
    ];
    let mut regions_differ = 0;
    for ppem in 8..=48 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
        let (a0, a1) = centred(100.0, 150.0, pixels(50.0, s), s);
        let (b0, b1) = centred(120.0, 200.0, pixels(80.0, s), s);
        let (v0, v1) = centred(50.0, 130.0, pixels(80.0, s), s);
        let region_0 = [
            (v0, a0),
            (v1, a1),
            (
                between(90.0, (50.0, v0), (130.0, v1)),
                beyond(170.0, (150.0, a1), s),
            ),
        ];
        // Region 1 holds no vertical stem: its `x` is scaled.
        let region_1 = [
            (50.0 * s, b0),
            (130.0 * s, b1),
            (90.0 * s, between(170.0, (120.0, b0), (200.0, b1))),
        ];
        for (i, &(x, y)) in region_0.iter().chain(&region_1).enumerate() {
            assert_eq!(
                fitted[i],
                (in_64ths(x), in_64ths(y)),
                "point {i} at {ppem} px"
            );
        }
        if fitted[2].1 != fitted[5].1 {
            regions_differ += 1;
        }
    }
    assert!(
        regions_differ > 0,
        "one design height, two regions, two fits"
    );
}

#[test]
fn a_stem_overlapping_one_kept_before_it_is_dropped_from_its_region() {
    // S5: with both stems active, the second overlaps the first and is
    // dropped; a third, overlapping only the dropped one, is kept; one that
    // only touches the first is kept too, and so is one of no width inside
    // the first, which shares no more than an end with it.
    let hints = GlyphHints {
        stems: vec![
            hstem(100.0, 150.0),
            hstem(120.0, 200.0),
            hstem(180.0, 240.0),
            hstem(50.0, 100.0),
            hstem(125.0, 125.0),
        ],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let ys = [
        50.0, 100.0, 120.0, 125.0, 130.0, 150.0, 170.0, 180.0, 200.0, 240.0,
    ];
    let points: Vec<(f64, f64, usize)> = ys.iter().map(|&y| (0.0, y, 0)).collect();
    for ppem in 8..=48 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
        // The stems S5 keeps: all but the second.
        let mut edges = Vec::new();
        for (low, high) in [
            (100.0, 150.0),
            (180.0, 240.0),
            (50.0, 100.0),
            (125.0, 125.0),
        ] {
            let (lower, upper) = centred(low, high, pixels(high - low, s), s);
            edges.extend([(low, lower), (high, upper)]);
        }
        let edges = held_in_order(edges);
        for (&y, &(_, fy)) in ys.iter().zip(&fitted) {
            assert_eq!(fy, in_64ths(mapped(y, &edges, s)), "y {y} at {ppem} px");
        }
    }
}

/// S12 transcribed: `edges`, each a design position and its fitted pixel, in
/// design order — the lower pixel first where two share a position — each
/// held at the next where it would pass it.
fn held_in_order(mut edges: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    for i in (1..edges.len()).rev() {
        if edges[i - 1].1 > edges[i].1 {
            edges[i - 1].1 = edges[i].1;
        }
    }
    edges
}

/// I1 transcribed over `edges` in design order: a point at an edge's
/// position goes where the first edge there went, one between two edges
/// moves linearly between them, one beyond the outermost moves with it, and
/// with no edge it is scaled.
fn mapped(v: f64, edges: &[(f64, f64)], s: f64) -> f64 {
    if let Some(&(_, fitted)) = edges.iter().find(|&&(design, _)| design == v) {
        return fitted;
    }
    let below = edges.iter().rev().find(|&&(design, _)| design < v);
    let above = edges.iter().find(|&&(design, _)| design > v);
    match (below, above) {
        (Some(&low), Some(&high)) => between(v, low, high),
        (Some(&edge), None) | (None, Some(&edge)) => beyond(v, edge, s),
        (None, None) => v * s,
    }
}

#[test]
fn fitted_edges_keep_their_design_order() {
    // At 20 px a stem from 100 to 130 fits to pixels 2 to 3 and one from 131
    // to 150 to 2 to 3: the first's top would pass the second's bottom, and
    // S12 holds it there.
    let s = size(20);
    let (a0, a1) = centred(100.0, 130.0, pixels(30.0, s), s);
    let (b0, b1) = centred(131.0, 150.0, pixels(19.0, s), s);
    assert_eq!((a0, a1, b0, b1), (2.0, 3.0, 2.0, 3.0));
    let hints = GlyphHints {
        stems: vec![hstem(100.0, 130.0), hstem(131.0, 150.0)],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points = in_region_0(&[(0.0, 100.0), (0.0, 130.0), (0.0, 131.0), (0.0, 150.0)]);
    let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
    let ys: Vec<i32> = fitted.iter().map(|&(_, y)| y).collect();
    assert_eq!(ys, [128, 128, 128, 192]);
    assert!(ys.windows(2).all(|pair| pair[0] <= pair[1]));
}

#[test]
fn with_no_region_every_stem_is_active() {
    // R3: a glyph with no hint mask fits every point with every stem,
    // whatever region it names.
    let stems = vec![hstem(0.0, 50.0), vstem(100.0, 180.0)];
    let points = [(100.0, 0.0, 0), (180.0, 50.0, 7)];
    let s = size(12);
    let unmasked = fitted_at(
        &points,
        &GlyphHints {
            stems: stems.clone(),
            regions: Vec::new(),
            counters: Vec::new(),
        },
        &FontHints::default(),
        s,
    );
    let (h0, h1) = centred(0.0, 50.0, pixels(50.0, s), s);
    let (v0, v1) = centred(100.0, 180.0, pixels(80.0, s), s);
    assert_eq!(
        unmasked,
        [(in_64ths(v0), in_64ths(h0)), (in_64ths(v1), in_64ths(h1))]
    );
    let masked = fitted_at(
        &[(100.0, 0.0, 0), (180.0, 50.0, 0)],
        &GlyphHints {
            stems,
            regions: vec![Region { stems: 0b11 }],
            counters: Vec::new(),
        },
        &FontHints::default(),
        s,
    );
    assert_eq!(masked, unmasked);
}

#[test]
fn stems_past_the_ninety_sixth_and_values_not_finite_are_dropped() {
    // S4: 96 horizontal stems, then a vertical one, which is dropped, so `x`
    // is scaled; a region bit past 96 names nothing.
    let mut stems: Vec<Stem> = (0..96)
        .map(|k| hstem(f64::from(k) * 20.0, f64::from(k) * 20.0 + 10.0))
        .collect();
    stems.push(vstem(0.0, 50.0));
    let s = size(16);
    let points = in_region_0(&[(25.0, 5.0), (50.0, 15.0)]);
    let all = fitted_at(
        &points,
        &GlyphHints {
            stems: stems.clone(),
            regions: Vec::new(),
            counters: Vec::new(),
        },
        &FontHints::default(),
        s,
    );
    assert_eq!(all[0].0, in_64ths(25.0 * s));
    assert_eq!(all[1].0, in_64ths(50.0 * s));
    let masked = fitted_at(
        &points,
        &GlyphHints {
            stems: stems.clone(),
            regions: vec![Region { stems: u128::MAX }],
            counters: Vec::new(),
        },
        &FontHints::default(),
        s,
    );
    assert_eq!(masked, all);

    // A stem holding a value that is not finite, or whose ends are out of
    // order, is dropped; with none left the glyph is not fitted.
    let bad = [
        hstem(f64::NAN, 10.0),
        hstem(0.0, f64::INFINITY),
        vstem(f64::NEG_INFINITY, 0.0),
        hstem(50.0, 40.0),
    ];
    let hints = GlyphHints {
        stems: bad.to_vec(),
        regions: Vec::new(),
        counters: Vec::new(),
    };
    assert_eq!(fit(&points, &hints, &FontHints::default(), s), None);
    let mut kept = bad.to_vec();
    kept.push(vstem(0.0, 50.0));
    let hints = GlyphHints {
        stems: kept,
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let (v0, v1) = centred(0.0, 50.0, pixels(50.0, s), s);
    let fitted = fitted_at(&points, &hints, &FontHints::default(), s);
    assert_eq!(fitted[0].0, in_64ths(between(25.0, (0.0, v0), (50.0, v1))));
    assert_eq!(fitted[0].1, in_64ths(5.0 * s), "no horizontal stem is left");
}

#[test]
fn a_glyph_the_fitter_cannot_fit_answers_none() {
    let hints = GlyphHints {
        stems: vec![hstem(0.0, 50.0)],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let font = FontHints::default();
    let points = in_region_0(&[(0.0, 0.0), (10.0, 50.0)]);
    for s in [0.0, -0.012, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(fit(&points, &hints, &font, s), None, "s = {s}");
    }
    let s = size(12);
    assert!(fit(&points, &hints, &font, s).is_some());
    assert_eq!(
        fit(&points, &GlyphHints::default(), &font, s),
        None,
        "no stem"
    );
    for point in [
        (f64::NAN, 0.0, 0),
        (0.0, f64::INFINITY, 0),
        (1.0e12, 0.0, 0),
    ] {
        assert_eq!(fit(&[point], &hints, &font, s), None, "{point:?}");
    }
    let masked = GlyphHints {
        stems: vec![hstem(0.0, 50.0)],
        regions: vec![Region { stems: 1 }],
        counters: Vec::new(),
    };
    assert!(fit(&[(0.0, 0.0, 0)], &masked, &font, s).is_some());
    assert_eq!(
        fit(&[(0.0, 0.0, 1)], &masked, &font, s),
        None,
        "no region 1"
    );
    assert_eq!(fit(&[], &hints, &font, s), Some(Vec::new()));
}

/// A Latin font's zones: in `BlueValues` the baseline, −15 to 0, the
/// x-height, 500 to 515, and the cap height, 700 to 715; in `OtherBlues` the
/// descender, −250 to −235; with the specifications' `BlueScale`,
/// `BlueShift` and `BlueFuzz`. Every zone is 15 units tall.
fn latin() -> FontHints {
    FontHints {
        blue_values: vec![-15.0, 0.0, 500.0, 515.0, 700.0, 715.0],
        other_blues: vec![-250.0, -235.0],
        ..FontHints::default()
    }
}

/// A zone as Z1 and Z2 read it: its two values, and whether it is a top
/// zone, whose flat position is its lower value; a bottom zone's is its
/// upper.
#[derive(Clone, Copy, Debug)]
struct ZoneAt {
    low: f64,
    high: f64,
    top: bool,
}

impl ZoneAt {
    fn flat(self) -> f64 {
        if self.top {
            self.low
        } else {
            self.high
        }
    }
}

const BASELINE: ZoneAt = ZoneAt {
    low: -15.0,
    high: 0.0,
    top: false,
};
const X_HEIGHT: ZoneAt = ZoneAt {
    low: 500.0,
    high: 515.0,
    top: true,
};
const CAP_HEIGHT: ZoneAt = ZoneAt {
    low: 700.0,
    high: 715.0,
    top: true,
};
const DESCENDER: ZoneAt = ZoneAt {
    low: -250.0,
    high: -235.0,
    top: false,
};

/// Z5 and Z6 transcribed: whether overshoot is suppressed at `s` for a font
/// whose tallest zone in use is `tallest` units tall.
fn suppressed(font: &FontHints, tallest: f64, s: f64) -> bool {
    s < font.blue_scale && (font.blue_scale * tallest < 1.0 || s < 1.0 / tallest)
}

/// Z5 to Z8 transcribed: the whole pixel an edge at `edge` that `zone`
/// captures is placed on at `s` — the zone's flat position where overshoot
/// is suppressed; else, where the edge stands beyond it by `BlueShift` or by
/// half a pixel, that position moved outward by the edge's own pixels and at
/// least one.
fn aligned(edge: f64, zone: ZoneAt, font: &FontHints, tallest: f64, s: f64) -> f64 {
    let flat = whole_pixel(zone.flat() * s);
    if suppressed(font, tallest, s) {
        return flat;
    }
    let beyond = if zone.top {
        edge - zone.flat()
    } else {
        zone.flat() - edge
    };
    if beyond > 0.0 && (beyond >= font.blue_shift || beyond * s >= 0.5) {
        let out = whole_pixel(beyond * s).max(1.0);
        if zone.top {
            flat + out
        } else {
            flat - out
        }
    } else {
        flat
    }
}

/// Z4 transcribed: whether `zone` captures an edge at `edge`, `fuzz` units
/// widening it on either side.
fn captures(zone: ZoneAt, edge: f64, fuzz: f64) -> bool {
    zone.low - fuzz <= edge && edge <= zone.high + fuzz
}

/// A Type 2 top edge hint at `at`: `at -20`.
fn top_edge(at: f64) -> Stem {
    Stem {
        vertical: false,
        low: at - 20.0,
        high: at,
        kind: StemKind::TopEdge,
    }
}

/// A Type 2 bottom edge hint at `at`: `at+21 -21`.
fn bottom_edge(at: f64) -> Stem {
    Stem {
        vertical: false,
        low: at,
        high: at + 21.0,
        kind: StemKind::BottomEdge,
    }
}

/// Where points at `ys`, at `x` 0, are fitted to along `y`.
fn fitted_ys(ys: &[f64], stems: &[Stem], font: &FontHints, s: f64) -> Vec<i32> {
    let points: Vec<(f64, f64, usize)> = ys.iter().map(|&y| (0.0, y, 0)).collect();
    let hints = GlyphHints {
        stems: stems.to_vec(),
        regions: Vec::new(),
        counters: Vec::new(),
    };
    fitted_at(&points, &hints, font, s)
        .into_iter()
        .map(|(_, y)| y)
        .collect()
}

/// The first size from 8 pixels an em at which `holds` stops holding.
fn first_size_without(holds: impl Fn(f64) -> bool) -> u32 {
    (8..).find(|&ppem| !holds(size(ppem))).expect("a size")
}

#[test]
fn an_edge_in_a_zone_aligns_to_its_flat_edge() {
    let font = latin();
    // A bowl overshooting the baseline, a stroke overshooting the x-height, a
    // cap's top edge hint and a descender's bottom edge hint. The stems'
    // other edges, at 40 and 460, are in no zone.
    let stems = [
        hstem(-10.0, 40.0),
        hstem(460.0, 510.0),
        top_edge(708.0),
        bottom_edge(-240.0),
    ];
    let ys = [-10.0, 40.0, 460.0, 510.0, 708.0, -240.0];
    let from = first_size_without(|s| suppressed(&font, 15.0, s));
    assert_eq!(
        from, 40,
        "BlueScale 0.039625 is a unit's pixels at 39.625 px"
    );
    for ppem in 8..from {
        let s = size(ppem);
        let base = whole_pixel(BASELINE.flat() * s);
        let x = whole_pixel(X_HEIGHT.flat() * s);
        // S10: a stem's other edge stands at its fitted width from the
        // captured one.
        let expected = [
            base,
            base + pixels(50.0, s),
            x - pixels(50.0, s),
            x,
            whole_pixel(CAP_HEIGHT.flat() * s),
            whole_pixel(DESCENDER.flat() * s),
        ];
        assert_eq!(
            fitted_ys(&ys, &stems, &font, s),
            expected.map(in_64ths),
            "{ppem} px"
        );
    }
    // An edge at a zone's flat position aligns to it at every size.
    let stems = [
        hstem(0.0, 50.0),
        hstem(450.0, 500.0),
        top_edge(700.0),
        bottom_edge(-235.0),
    ];
    let ys = [0.0, 50.0, 450.0, 500.0, 700.0, -235.0];
    for ppem in 8..=96 {
        let s = size(ppem);
        let base = whole_pixel(BASELINE.flat() * s);
        let x = whole_pixel(X_HEIGHT.flat() * s);
        let expected = [
            base,
            base + pixels(50.0, s),
            x - pixels(50.0, s),
            x,
            whole_pixel(CAP_HEIGHT.flat() * s),
            whole_pixel(DESCENDER.flat() * s),
        ];
        assert_eq!(
            fitted_ys(&ys, &stems, &font, s),
            expected.map(in_64ths),
            "{ppem} px"
        );
    }
}

#[test]
fn blue_fuzz_widens_a_zone_and_no_further() {
    // Top edges against the x-height zone, 500 to 515, under each
    // `BlueFuzz`: one `BlueFuzz` above the overshoot position or below the
    // flat position is captured, and a quarter unit further is not. A
    // `BlueFuzz` that is not a finite number at least zero widens nothing.
    let cases = [
        (1.0, 516.0),
        (1.0, 516.25),
        (1.0, 499.0),
        (1.0, 498.75),
        (0.0, 515.0),
        (0.0, 516.0),
        (3.0, 518.0),
        (3.0, 518.25),
        (f64::NAN, 515.0),
        (f64::NAN, 516.0),
        (-2.0, 515.0),
        (-2.0, 515.25),
    ];
    for (blue_fuzz, edge) in cases {
        let font = FontHints {
            blue_fuzz,
            ..latin()
        };
        let fuzz = if blue_fuzz.is_finite() && blue_fuzz >= 0.0 {
            blue_fuzz
        } else {
            0.0
        };
        let captured = captures(X_HEIGHT, edge, fuzz);
        assert_eq!(
            captured,
            edge <= 515.0 + fuzz && edge >= 500.0 - fuzz,
            "BlueFuzz {blue_fuzz}, {edge}"
        );
        let mut shown = 0;
        for ppem in 8..=48 {
            let s = size(ppem);
            // S11: an edge no zone captures goes to the nearest whole pixel.
            let alone = whole_pixel(edge * s);
            let expected = if captured {
                aligned(edge, X_HEIGHT, &font, 15.0, s)
            } else {
                alone
            };
            assert_eq!(
                fitted_ys(&[edge], &[top_edge(edge)], &font, s),
                [in_64ths(expected)],
                "BlueFuzz {blue_fuzz}, {edge} at {ppem} px"
            );
            if expected != alone {
                shown += 1;
            }
        }
        assert_eq!(
            shown > 0,
            captured,
            "BlueFuzz {blue_fuzz}, {edge}: the capture shows"
        );
    }
}

#[test]
fn overshoot_is_suppressed_below_the_blue_scale_size_and_kept_above_it() {
    // A round top 12 units over the x-height and a round bottom 12 under the
    // baseline: 12 units is past `BlueShift`, so wherever overshoot is not
    // suppressed each stands beyond its zone by its own pixels, at least one.
    let stems = [top_edge(512.0), bottom_edge(-12.0)];
    let ys = [512.0, -12.0];
    // Z5 at the default and a larger `BlueScale`; and Z6: 0.1 times a zone
    // 15 units tall is 1.5, so suppression ends where `s` reaches one over
    // 15, at 66⅔ px, not at `BlueScale`'s 100.
    for (blue_scale, from) in [(0.039625, 40), (0.05, 50), (0.1, 67)] {
        let font = FontHints {
            blue_scale,
            ..latin()
        };
        assert_eq!(
            first_size_without(|s| suppressed(&font, 15.0, s)),
            from,
            "BlueScale {blue_scale}"
        );
        for ppem in 8..=110 {
            let s = size(ppem);
            let x = whole_pixel(X_HEIGHT.flat() * s);
            let base = whole_pixel(BASELINE.flat() * s);
            let out = whole_pixel(12.0 * s).max(1.0);
            let expected = if ppem < from {
                [x, base]
            } else {
                [x + out, base - out]
            };
            assert_eq!(
                fitted_ys(&ys, &stems, &font, s),
                expected.map(in_64ths),
                "BlueScale {blue_scale} at {ppem} px"
            );
        }
    }
}

#[test]
fn blue_shift_decides_an_overshoot_above_that_size() {
    // Above the `BlueScale` size: 6 units over the x-height and under the
    // baseline, and 7 over the cap height. Under `BlueShift` an edge
    // overshoots only from the size at which its distance is half a pixel;
    // at or past it, at every size.
    let stems = [top_edge(506.0), bottom_edge(-6.0), top_edge(707.0)];
    let ys = [506.0, -6.0, 707.0];
    let half_pixel = |d: f64| first_size_without(|s| d * s < 0.5);
    assert_eq!((half_pixel(6.0), half_pixel(7.0)), (84, 72));
    for blue_shift in [7.0, 10.0] {
        let font = FontHints {
            blue_shift,
            ..latin()
        };
        let from = first_size_without(|s| suppressed(&font, 15.0, s));
        // Z8: where it overshoots, outward from its zone's flat position by
        // its own pixels, at least one.
        let placed = |flat: f64, d: f64, top: bool, ppem: u32, over: bool| {
            let s = size(ppem);
            let at = whole_pixel(flat * s);
            let out = whole_pixel(d * s).max(1.0);
            match (over, top) {
                (false, _) => at,
                (true, true) => at + out,
                (true, false) => at - out,
            }
        };
        let mut overshot = [0; 3];
        for ppem in from..=100 {
            let six = 6.0 >= blue_shift || ppem >= half_pixel(6.0);
            let seven = 7.0 >= blue_shift || ppem >= half_pixel(7.0);
            let expected = [
                placed(500.0, 6.0, true, ppem, six),
                placed(0.0, 6.0, false, ppem, six),
                placed(700.0, 7.0, true, ppem, seven),
            ];
            assert_eq!(
                fitted_ys(&ys, &stems, &font, size(ppem)),
                expected.map(in_64ths),
                "BlueShift {blue_shift} at {ppem} px"
            );
            for (count, over) in overshot.iter_mut().zip([six, six, seven]) {
                *count += usize::from(over);
            }
        }
        // From 40 px to 100: the 6-unit edges overshoot from 84 px under
        // either `BlueShift`, and the 7-unit edge from 40 px under 7 and from
        // 72 px under 10.
        assert_eq!(from, 40);
        let seven_from = if blue_shift == 7.0 { 40 } else { 72 };
        assert_eq!(
            overshot,
            [101 - 84, 101 - 84, 101 - seven_from],
            "BlueShift {blue_shift}"
        );
    }
}

#[test]
fn a_family_zone_close_to_the_fonts_replaces_it() {
    // The family's x-height is 490 to 505 against the font's 500 to 515,
    // and its descender −245 to −230 against −250 to −235: each is used in
    // the font's place while their flat positions are less than a pixel
    // apart.
    let font = FontHints {
        blue_values: vec![-15.0, 0.0, 500.0, 515.0],
        family_blues: vec![-15.0, 0.0, 490.0, 505.0],
        other_blues: vec![-250.0, -235.0],
        family_other_blues: vec![-245.0, -230.0],
        ..FontHints::default()
    };
    let family_x = ZoneAt {
        low: 490.0,
        high: 505.0,
        top: true,
    };
    let family_descender = ZoneAt {
        low: -245.0,
        high: -230.0,
        top: false,
    };
    let close =
        |ours: ZoneAt, theirs: ZoneAt, s: f64| ((theirs.flat() - ours.flat()) * s).abs() < 1.0;
    assert_eq!(
        (
            first_size_without(|s| close(X_HEIGHT, family_x, s)),
            first_size_without(|s| close(DESCENDER, family_descender, s)),
        ),
        (100, 200)
    );
    // A top edge both x-height zones capture, and a bottom edge only the
    // family's descender does: the font's, with `BlueFuzz` 1, reaches −234.
    assert!(captures(X_HEIGHT, 502.0, 1.0) && captures(family_x, 502.0, 1.0));
    assert!(!captures(DESCENDER, -233.0, 1.0) && captures(family_descender, -233.0, 1.0));
    let stems = [top_edge(502.0), bottom_edge(-233.0)];
    let ys = [502.0, -233.0];
    let mut replaced = 0;
    for ppem in 8..=220 {
        let s = size(ppem);
        let x = if close(X_HEIGHT, family_x, s) {
            family_x
        } else {
            X_HEIGHT
        };
        let top = aligned(502.0, x, &font, 15.0, s);
        let bottom = if close(DESCENDER, family_descender, s) {
            aligned(-233.0, family_descender, &font, 15.0, s)
        } else {
            whole_pixel(-233.0 * s)
        };
        assert_eq!(
            fitted_ys(&ys, &stems, &font, s),
            [top, bottom].map(in_64ths),
            "{ppem} px"
        );
        if top != aligned(502.0, X_HEIGHT, &font, 15.0, s) {
            replaced += 1;
        }
    }
    assert!(replaced > 0, "the family's zone moves the edge");
}

#[test]
fn an_edge_in_no_zone_is_fitted_as_a_stem_edge() {
    let font = latin();
    // A crossbar between the zones; a top edge hint over the x-height zone;
    // a stem whose bottom lies in the x-height zone, which captures top
    // edges, and whose top lies in none; a bottom edge hint in the
    // cap-height zone, likewise; and a vertical stem across the x-height
    // zone's values, which no zone meets (Z3).
    let stems = [
        hstem(300.0, 350.0),
        top_edge(600.0),
        hstem(505.0, 560.0),
        bottom_edge(710.0),
        vstem(495.0, 520.0),
    ];
    let hints = GlyphHints {
        stems: stems.to_vec(),
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points = in_region_0(&[
        (495.0, 300.0),
        (520.0, 350.0),
        (0.0, 505.0),
        (0.0, 560.0),
        (0.0, 600.0),
        (0.0, 710.0),
    ]);
    let mut apart = [0; 3];
    for ppem in 8..=72 {
        let s = size(ppem);
        let (c0, c1) = centred(300.0, 350.0, pixels(50.0, s), s);
        let (d0, d1) = centred(505.0, 560.0, pixels(55.0, s), s);
        let (v0, v1) = centred(495.0, 520.0, pixels(25.0, s), s);
        let y_edges = held_in_order(vec![
            (300.0, c0),
            (350.0, c1),
            (505.0, d0),
            (560.0, d1),
            (600.0, whole_pixel(600.0 * s)),
            (710.0, whole_pixel(710.0 * s)),
        ]);
        let x_edges = held_in_order(vec![(495.0, v0), (520.0, v1)]);
        let fitted = fitted_at(&points, &hints, &font, s);
        for (&(x, y, _), &(fx, fy)) in points.iter().zip(&fitted) {
            assert_eq!(
                (fx, fy),
                (
                    in_64ths(mapped(x, &x_edges, s)),
                    in_64ths(mapped(y, &y_edges, s))
                ),
                "({x}, {y}) at {ppem} px"
            );
        }
        // Where a zone would have put them.
        let x_flat = whole_pixel(X_HEIGHT.flat() * s);
        for (count, (at, zone)) in apart.iter_mut().zip([
            (d0, x_flat),
            (whole_pixel(710.0 * s), whole_pixel(CAP_HEIGHT.flat() * s)),
            (v0, x_flat),
        ]) {
            *count += usize::from(at != zone);
        }
    }
    assert!(apart.iter().all(|&count| count > 0), "{apart:?}");
}

#[test]
fn a_ghost_stem_is_the_edge_a_zone_captures() {
    // S3: a Type 1 `hstem` 20 or 21 units high, under the x-height's
    // overshoot, is a top edge hint; one on the baseline whose top no zone
    // captures, a bottom edge hint; one between the zones, a stem; and a
    // vertical one, a stem.
    let font = latin();
    let ghost = |low: f64, high: f64, vertical: bool| Stem {
        vertical,
        low,
        high,
        kind: StemKind::Ghost,
    };
    let hints = GlyphHints {
        stems: vec![
            ghost(495.0, 515.0, false),
            ghost(0.0, 21.0, false),
            ghost(300.0, 320.0, false),
            ghost(100.0, 120.0, true),
        ],
        regions: Vec::new(),
        counters: Vec::new(),
    };
    let points = in_region_0(&[
        (100.0, 0.0),
        (120.0, 21.0),
        (0.0, 300.0),
        (0.0, 320.0),
        (0.0, 495.0),
        (0.0, 515.0),
    ]);
    for ppem in 8..=72 {
        let s = size(ppem);
        let (g0, g1) = centred(300.0, 320.0, pixels(20.0, s), s);
        let (v0, v1) = centred(100.0, 120.0, pixels(20.0, s), s);
        // 21 and 495, the ghosts' other numbers, are no edges.
        let y_edges = held_in_order(vec![
            (0.0, aligned(0.0, BASELINE, &font, 15.0, s)),
            (300.0, g0),
            (320.0, g1),
            (515.0, aligned(515.0, X_HEIGHT, &font, 15.0, s)),
        ]);
        let x_edges = held_in_order(vec![(100.0, v0), (120.0, v1)]);
        let fitted = fitted_at(&points, &hints, &font, s);
        for (&(x, y, _), &(fx, fy)) in points.iter().zip(&fitted) {
            assert_eq!(
                (fx, fy),
                (
                    in_64ths(mapped(x, &x_edges, s)),
                    in_64ths(mapped(y, &y_edges, s))
                ),
                "({x}, {y}) at {ppem} px"
            );
        }
    }
}

#[test]
fn zone_pairs_are_read_as_z2_states_and_the_first_to_capture_wins() {
    // Z2: a pair whose first value exceeds its second is dropped, and so is
    // one holding a value that is not finite; the seventh pair is read and
    // the eighth is not, nor an odd last value. Below the `BlueScale` size a
    // captured edge stands at its zone's flat position.
    let font = FontHints {
        blue_values: vec![
            -15.0,
            0.0,
            520.0,
            510.0,
            600.0,
            f64::NAN,
            700.0,
            715.0,
            800.0,
            815.0,
            900.0,
            915.0,
            1000.0,
            1015.0,
            1100.0,
            1115.0,
            1200.0,
        ],
        ..FontHints::default()
    };
    let cases = [
        (515.0, None),
        (605.0, None),
        (708.0, Some(700.0)),
        (1005.0, Some(1000.0)),
        (1105.0, None),
        (1200.0, None),
    ];
    for ppem in 8..40 {
        let s = size(ppem);
        for (edge, flat) in cases {
            let expected = whole_pixel(flat.unwrap_or(edge) * s);
            assert_eq!(
                fitted_ys(&[edge], &[top_edge(edge)], &font, s),
                [in_64ths(expected)],
                "{edge} at {ppem} px"
            );
        }
        // With its first pair dropped, `BlueValues`' second is still a top
        // zone, and no bottom zone is left.
        let font = FontHints {
            blue_values: vec![5.0, -5.0, 500.0, 515.0],
            ..FontHints::default()
        };
        assert_eq!(
            fitted_ys(
                &[510.0, -3.0],
                &[top_edge(510.0), bottom_edge(-3.0)],
                &font,
                s
            ),
            [whole_pixel(500.0 * s), whole_pixel(-3.0 * s)].map(in_64ths),
            "{ppem} px"
        );
    }

    // Z4: the baseline zone of `BlueValues` and an `OtherBlues` zone, −20 to
    // −5, both hold a bottom edge at −10; `BlueValues`', first in reading
    // order, captures it.
    let other = ZoneAt {
        low: -20.0,
        high: -5.0,
        top: false,
    };
    let font = FontHints {
        blue_values: vec![-15.0, 0.0],
        other_blues: vec![-20.0, -5.0],
        ..FontHints::default()
    };
    let mut apart = 0;
    for ppem in 8..=72 {
        let s = size(ppem);
        let first = aligned(-10.0, BASELINE, &font, 15.0, s);
        assert_eq!(
            fitted_ys(&[-10.0], &[bottom_edge(-10.0)], &font, s),
            [in_64ths(first)],
            "{ppem} px"
        );
        if first != aligned(-10.0, other, &font, 15.0, s) {
            apart += 1;
        }
    }
    assert!(apart > 0, "the two zones place the edge apart");
}

/// C7's sharing transcribed: `white` whole pixels among counters `designs`
/// units wide. With at least a pixel a counter, each takes the floor of its
/// share `white · design / total` and the pixels over go one at a time to
/// the largest remainder not yet given one, the leftmost of equal ones
/// first; with fewer, the narrowest close and a pixel each goes to the widest
/// not yet given one, the leftmost of equal ones first.
fn c7_shares(white: f64, designs: &[f64]) -> Vec<f64> {
    let k = designs.len();
    let mut counters = vec![0.0; k];
    let mut given = vec![false; k];
    // The index not yet given a pixel whose `key` is largest, the leftmost
    // of equal keys.
    let largest = |given: &[bool], key: &dyn Fn(usize) -> f64| -> usize {
        let mut best: Option<usize> = None;
        for (i, &taken) in given.iter().enumerate() {
            if !taken && best.is_none_or(|b| key(i) > key(b)) {
                best = Some(i);
            }
        }
        best.expect("a counter not yet given a pixel")
    };
    if white < k as f64 {
        for _ in 0..white.max(0.0) as usize {
            let i = largest(&given, &|i| designs[i]);
            given[i] = true;
            counters[i] = 1.0;
        }
        return counters;
    }
    let total: f64 = designs.iter().sum();
    let shares: Vec<f64> = designs.iter().map(|&d| white * d / total).collect();
    for (counter, share) in counters.iter_mut().zip(&shares) {
        *counter = share.floor();
    }
    let over = white - counters.iter().sum::<f64>();
    for _ in 0..over as usize {
        let i = largest(&given, &|i| shares[i] - shares[i].floor());
        given[i] = true;
        counters[i] += 1.0;
    }
    counters
}

/// Whether counters of one design width came out one number of pixels (C4).
fn even(designs: &[f64], counters: &[f64]) -> bool {
    (0..designs.len()).all(|i| {
        (i + 1..designs.len()).all(|j| designs[i] != designs[j] || counters[i] == counters[j])
    })
}

/// How a group's span may move (C7): by one pixel under `LanguageGroup` 0,
/// and under 1 to within `ExpansionFactor` of its design span at the size.
#[derive(Clone, Copy, Debug)]
enum Moves {
    OnePixel,
    Within(f64),
}

/// C7's span transcribed: the span of a group whose design span is `design`
/// units starts at `round(design · s)`; where its white gives counters of
/// one design width different numbers, it grows or shrinks by the fewest
/// pixels that make them one, growing first, within what `moves` allows and
/// by at most a pixel a counter, and stays where none does. The counters,
/// and the span they stand in.
fn c7_counters(
    design: f64,
    stem_pixels: f64,
    designs: &[f64],
    moves: Moves,
    s: f64,
) -> (Vec<f64>, f64) {
    let start = whole_pixel(design * s);
    let first = c7_shares(start - stem_pixels, designs);
    if even(designs, &first) {
        return (first, start);
    }
    let most = match moves {
        Moves::OnePixel => 1,
        Moves::Within(_) => designs.len(),
    };
    for step in 1..=most {
        for span in [start + step as f64, start - step as f64] {
            if let Moves::Within(factor) = moves {
                if (span - design * s).abs() > factor * design * s {
                    continue;
                }
            }
            let counters = c7_shares(span - stem_pixels, designs);
            if even(designs, &counters) {
                return (counters, span);
            }
        }
    }
    (first, start)
}

/// A group of `stems`, each `(low, high)` and in no zone, placed by C7: its
/// first stem where S9 centres it and each next one its counter on, every
/// stem its S7 width. Each stem's two edges in whole pixels.
fn group_placed(stems: &[(f64, f64)], moves: Moves, s: f64) -> Vec<(f64, f64)> {
    let widths: Vec<f64> = stems
        .iter()
        .map(|&(low, high)| pixels(high - low, s))
        .collect();
    let designs: Vec<f64> = stems.windows(2).map(|pair| pair[1].0 - pair[0].1).collect();
    let design = stems[stems.len() - 1].1 - stems[0].0;
    let (counters, _) = c7_counters(design, widths.iter().sum(), &designs, moves, s);
    let (mut at, _) = centred(stems[0].0, stems[0].1, widths[0], s);
    let mut placed = Vec::new();
    for (i, &w) in widths.iter().enumerate() {
        if i > 0 {
            at += counters[i - 1];
        }
        placed.push((at, at + w));
        at += w;
    }
    placed
}

/// Each stem of `stems` where S9 alone centres it.
fn alone(stems: &[(f64, f64)], s: f64) -> Vec<(f64, f64)> {
    stems
        .iter()
        .map(|&(low, high)| centred(low, high, pixels(high - low, s), s))
        .collect()
}

/// The counters between consecutive placed stems, in pixels.
fn counters_of(placed: &[(f64, f64)]) -> Vec<f64> {
    placed
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].1)
        .collect()
}

/// `stems`, vertical, as a glyph's hints with one counter group naming them
/// all, declared by `source`; with no region.
fn grouped_vertical(stems: &[(f64, f64)], source: CounterSource) -> GlyphHints {
    GlyphHints {
        stems: stems.iter().map(|&(low, high)| vstem(low, high)).collect(),
        regions: Vec::new(),
        counters: vec![CounterGroup {
            stems: (1u128 << stems.len()) - 1,
            source,
        }],
    }
}

/// A point on each edge of each vertical stem, in declaration order.
fn on_vertical_edges(stems: &[(f64, f64)]) -> Vec<(f64, f64, usize)> {
    stems
        .iter()
        .flat_map(|&(low, high)| [(low, 300.0, 0), (high, 300.0, 0)])
        .collect()
}

/// The fitted `x` of each stem's two edges, as `on_vertical_edges` lays the
/// points.
fn fitted_vertical(
    stems: &[(f64, f64)],
    hints: &GlyphHints,
    font: &FontHints,
    s: f64,
) -> Vec<(i32, i32)> {
    let fitted = fitted_at(&on_vertical_edges(stems), hints, font, s);
    fitted
        .chunks_exact(2)
        .map(|pair| (pair[0].0, pair[1].0))
        .collect()
}

/// `placed` in 26.6.
fn in_64ths_each(placed: &[(f64, f64)]) -> Vec<(i32, i32)> {
    placed
        .iter()
        .map(|&(lower, upper)| (in_64ths(lower), in_64ths(upper)))
        .collect()
}

/// Under `LanguageGroup` 0, then 1.
fn latin_then_cjk() -> [(FontHints, Moves); 2] {
    [
        (FontHints::default(), Moves::OnePixel),
        (
            FontHints {
                language_group: 1,
                ..FontHints::default()
            },
            Moves::Within(0.06),
        ),
    ]
}

#[test]
fn a_groups_counters_come_out_as_the_rule_states() {
    // Three vertical stems 80 units wide: an `m`'s, its two counters equal,
    // whose centres S9 rounds apart; and a `ш`'s with counters of 140 and
    // 190 units. Each a `cntrmask` naming exactly three stems, which
    // `LanguageGroup` 0 fits as a stem-three group and 1 as any group.
    let glyphs: [[(f64, f64); 3]; 2] = [
        [(80.0, 160.0), (303.0, 383.0), (526.0, 606.0)],
        [(60.0, 140.0), (280.0, 360.0), (550.0, 630.0)],
    ];
    let mut apart = 0;
    let mut proportioned = 0;
    for (font, moves) in latin_then_cjk() {
        for stems in &glyphs {
            let hints = grouped_vertical(stems, CounterSource::Mask);
            for ppem in 8..=24 {
                let s = size(ppem);
                let placed = group_placed(stems, moves, s);
                assert_eq!(
                    fitted_vertical(stems, &hints, &font, s),
                    in_64ths_each(&placed),
                    "{stems:?}, LanguageGroup {} at {ppem} px",
                    font.language_group
                );
                let counted = counters_of(&placed);
                let centred = counters_of(&alone(stems, s));
                if stems[1].0 - stems[0].1 == stems[2].0 - stems[1].1 {
                    // C4: counters of one design width come out one number of
                    // pixels, where S9 alone rounds them apart — always under
                    // `LanguageGroup` 0, whose span may move a pixel, and
                    // under 1 where `ExpansionFactor` leaves the pixels.
                    if let Moves::OnePixel = moves {
                        assert_eq!(counted[0], counted[1], "{ppem} px");
                    }
                    apart += usize::from(counted[0] == counted[1] && centred[0] != centred[1]);
                } else if counted != centred {
                    proportioned += 1;
                }
            }
        }
    }
    assert!(apart > 0, "S9 alone rounds the m's counters apart");
    assert!(proportioned > 0, "C7 shares the white otherwise than S9");
}

#[test]
fn a_stem3_group_keeps_its_counters_equal() {
    // `hstem3` and `vstem3`: three stems whose outer two are equally wide and
    // whose centres are equally spaced, so the counters between them are one
    // design width (T1 6.4). Under `LanguageGroup` 0, at every size, both
    // counters are one number of pixels, the span moving a pixel where the
    // white would part them.
    let horizontal = [(0.0, 62.0), (318.0, 372.0), (628.0, 690.0)];
    let vertical = [(40.0, 118.0), (264.0, 336.0), (482.0, 560.0)];
    let mut hints = GlyphHints {
        stems: horizontal
            .iter()
            .map(|&(low, high)| hstem(low, high))
            .chain(vertical.iter().map(|&(low, high)| vstem(low, high)))
            .collect(),
        regions: Vec::new(),
        counters: vec![
            CounterGroup {
                stems: 0b000_111,
                source: CounterSource::Stem3,
            },
            CounterGroup {
                stems: 0b111_000,
                source: CounterSource::Stem3,
            },
        ],
    };
    let points: Vec<(f64, f64, usize)> = horizontal
        .iter()
        .flat_map(|&(low, high)| [(700.0, low, 0), (700.0, high, 0)])
        .chain(on_vertical_edges(&vertical))
        .collect();
    let font = FontHints::default();
    let mut moved = 0;
    for ppem in 8..=48 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &font, s);
        for (axis, stems) in [horizontal, vertical].iter().enumerate() {
            let placed = group_placed(stems, Moves::OnePixel, s);
            let at = |i: usize| {
                let (x, y) = fitted[6 * axis + i];
                if axis == 0 {
                    y
                } else {
                    x
                }
            };
            let edges: Vec<(i32, i32)> = (0..3).map(|i| (at(2 * i), at(2 * i + 1))).collect();
            assert_eq!(edges, in_64ths_each(&placed), "axis {axis} at {ppem} px");
            let counters = counters_of(&placed);
            assert_eq!(counters[0], counters[1], "axis {axis} at {ppem} px");
            let design = stems[2].1 - stems[0].0;
            if placed[2].1 - placed[0].0 != whole_pixel(design * s) {
                moved += 1;
            }
        }
    }
    assert!(
        moved > 0,
        "the span moves a pixel to keep the counters equal"
    );

    // The same stems with no group come out apart at some size.
    hints.counters.clear();
    let apart = (8..=48)
        .filter(|&ppem| {
            let s = size(ppem);
            let fitted = fitted_at(&points, &hints, &font, s);
            fitted[2].1 - fitted[1].1 != fitted[4].1 - fitted[3].1
        })
        .count();
    assert!(apart > 0, "unequal without the group");
}

#[test]
fn a_stem_in_no_group_is_fitted_alone() {
    // A group of three vertical stems, then a fourth stem in no group to its
    // right and a horizontal stem: the two outside it stand where S9 puts
    // them, whatever the group does to its own.
    let grouped = [(50.0, 130.0), (287.0, 367.0), (524.0, 604.0)];
    let lone = (790.0, 862.0);
    let crossbar = (300.0, 355.0);
    let hints = GlyphHints {
        stems: grouped
            .iter()
            .chain([&lone])
            .map(|&(low, high)| vstem(low, high))
            .chain([hstem(crossbar.0, crossbar.1)])
            .collect(),
        regions: Vec::new(),
        counters: vec![CounterGroup {
            stems: 0b111,
            source: CounterSource::Mask,
        }],
    };
    let mut points = on_vertical_edges(&grouped);
    points.extend([
        (lone.0, 100.0, 0),
        (lone.1, 100.0, 0),
        (0.0, crossbar.0, 0),
        (0.0, crossbar.1, 0),
    ]);
    let mut grouped_moved = 0;
    for (font, moves) in latin_then_cjk() {
        for ppem in 8..=36 {
            let s = size(ppem);
            let fitted = fitted_at(&points, &hints, &font, s);
            let placed = group_placed(&grouped, moves, s);
            let group: Vec<(i32, i32)> = fitted[..6]
                .chunks_exact(2)
                .map(|pair| (pair[0].0, pair[1].0))
                .collect();
            assert_eq!(group, in_64ths_each(&placed), "{ppem} px");
            let (l0, l1) = centred(lone.0, lone.1, pixels(lone.1 - lone.0, s), s);
            let (c0, c1) = centred(
                crossbar.0,
                crossbar.1,
                pixels(crossbar.1 - crossbar.0, s),
                s,
            );
            assert_eq!(
                (fitted[6].0, fitted[7].0),
                (in_64ths(l0), in_64ths(l1)),
                "the lone stem at {ppem} px"
            );
            assert_eq!(
                (fitted[8].1, fitted[9].1),
                (in_64ths(c0), in_64ths(c1)),
                "the crossbar at {ppem} px"
            );
            if placed != alone(&grouped, s) {
                grouped_moved += 1;
            }
        }
    }
    assert!(grouped_moved > 0, "the group moves its own stems");
}

#[test]
fn language_group_0_fits_only_stem3_groups() {
    // Under `LanguageGroup` 0: a `vstem3` group, and a `cntrmask` naming
    // exactly three stems, are fitted; a `cntrmask` naming four, and a
    // group the supplement's othersubrs pass, are read and not fitted, each
    // stem standing where S9 puts it.
    let three = [(80.0, 160.0), (303.0, 383.0), (526.0, 606.0)];
    let four = [
        (60.0, 130.0),
        (247.0, 317.0),
        (434.0, 504.0),
        (621.0, 691.0),
    ];
    let font = FontHints::default();
    let mut fitted_apart = [0; 2];
    for ppem in 8..=36 {
        let s = size(ppem);
        for (i, source) in [CounterSource::Stem3, CounterSource::Mask]
            .into_iter()
            .enumerate()
        {
            let placed = group_placed(&three, Moves::OnePixel, s);
            assert_eq!(
                fitted_vertical(&three, &grouped_vertical(&three, source), &font, s),
                in_64ths_each(&placed),
                "{source:?} of three at {ppem} px"
            );
            fitted_apart[i] += usize::from(placed != alone(&three, s));
        }
        for (stems, source) in [
            (&four[..], CounterSource::Mask),
            (&three[..], CounterSource::Othersubr),
            (&four[..], CounterSource::Othersubr),
        ] {
            assert_eq!(
                fitted_vertical(stems, &grouped_vertical(stems, source), &font, s),
                in_64ths_each(&alone(stems, s)),
                "{source:?} of {} at {ppem} px",
                stems.len()
            );
        }
    }
    assert!(
        fitted_apart.iter().all(|&count| count > 0),
        "the fitted groups show: {fitted_apart:?}"
    );
    // Under 1 the four are fitted, and come out otherwise.
    let cjk = FontHints {
        language_group: 1,
        ..FontHints::default()
    };
    let shown = (8..=36)
        .filter(|&ppem| {
            let s = size(ppem);
            fitted_vertical(
                &four,
                &grouped_vertical(&four, CounterSource::Mask),
                &cjk,
                s,
            ) != in_64ths_each(&alone(&four, s))
        })
        .count();
    assert!(shown > 0, "LanguageGroup 1 fits the four");
}

#[test]
fn language_group_1_fits_every_group_within_its_expansion_factor() {
    // Four vertical stems whose three counters are one design width, as a
    // `cntrmask` and as the supplement's othersubrs pass them: under
    // `LanguageGroup` 1 both are fitted, and the span moves to keep the
    // counters equal only where it stays within `ExpansionFactor` of the
    // design span at the size; elsewhere the pixels over go to the leftmost.
    let four = [
        (60.0, 130.0),
        (247.0, 317.0),
        (434.0, 504.0),
        (621.0, 691.0),
    ];
    let design = four[3].1 - four[0].0;
    let mut within = 0;
    let mut past = 0;
    let mut held = 0;
    for expansion_factor in [0.06, 0.0, 0.15, -1.0, f64::NAN] {
        let font = FontHints {
            language_group: 1,
            expansion_factor,
            ..FontHints::default()
        };
        // One that is not a finite number at least zero lets no span move.
        let factor = if expansion_factor.is_finite() && expansion_factor >= 0.0 {
            expansion_factor
        } else {
            0.0
        };
        for source in [CounterSource::Mask, CounterSource::Othersubr] {
            let hints = grouped_vertical(&four, source);
            for ppem in 8..=40 {
                let s = size(ppem);
                let placed = group_placed(&four, Moves::Within(factor), s);
                assert_eq!(
                    fitted_vertical(&four, &hints, &font, s),
                    in_64ths_each(&placed),
                    "ExpansionFactor {expansion_factor}, {source:?} at {ppem} px"
                );
                let span = placed[3].1 - placed[0].0;
                let start = whole_pixel(design * s);
                assert!(
                    span == start || (span - design * s).abs() <= factor * design * s,
                    "the span stays within ExpansionFactor at {ppem} px"
                );
                let counters = counters_of(&placed);
                let one = counters.iter().all(|&c| c == counters[0]);
                if span != start {
                    within += 1;
                    assert!(one, "a span moved makes the counters one");
                } else if !one {
                    // No span the factor allows: the pixels over went to the
                    // leftmost counters.
                    past += 1;
                    assert!(
                        counters.windows(2).all(|pair| pair[0] >= pair[1]),
                        "{counters:?} at {ppem} px"
                    );
                    held += usize::from(factor == 0.0);
                }
            }
        }
    }
    assert!(within > 0 && past > 0 && held > 0, "{within} {past} {held}");
}

#[test]
fn an_unrecognised_language_group_is_read_as_0() {
    // C1: a `LanguageGroup` other than 0 or 1 is 0. A `cntrmask` naming four
    // stems is not fitted, and a `vstem3` group is, exactly as under 0.
    let three = [(80.0, 160.0), (303.0, 383.0), (526.0, 606.0)];
    let four = [
        (60.0, 130.0),
        (247.0, 317.0),
        (434.0, 504.0),
        (621.0, 691.0),
    ];
    for language_group in [2, 3, 128, 255] {
        let font = FontHints {
            language_group,
            ..FontHints::default()
        };
        let latin = FontHints::default();
        for ppem in 8..=36 {
            let s = size(ppem);
            for (stems, source) in [
                (&three[..], CounterSource::Stem3),
                (&four[..], CounterSource::Mask),
                (&three[..], CounterSource::Othersubr),
            ] {
                let hints = grouped_vertical(stems, source);
                assert_eq!(
                    fitted_vertical(stems, &hints, &font, s),
                    fitted_vertical(stems, &hints, &latin, s),
                    "LanguageGroup {language_group}, {source:?} at {ppem} px"
                );
            }
            assert_eq!(
                fitted_vertical(
                    &four,
                    &grouped_vertical(&four, CounterSource::Mask),
                    &font,
                    s
                ),
                in_64ths_each(&alone(&four, s)),
                "LanguageGroup {language_group} at {ppem} px"
            );
            assert_eq!(
                fitted_vertical(
                    &three,
                    &grouped_vertical(&three, CounterSource::Stem3),
                    &font,
                    s
                ),
                in_64ths_each(&group_placed(&three, Moves::OnePixel, s)),
                "LanguageGroup {language_group} at {ppem} px"
            );
        }
    }
}

#[test]
fn where_the_white_is_short_the_narrowest_counters_close_first() {
    // Five stems 90 units wide with counters of 30, 60, 30 and 45 units, in
    // `LanguageGroup` 1 with no room to move: at the smallest sizes the
    // white is fewer pixels than the counters, and the 30-unit ones close
    // first, the rightmost of the two before the leftmost.
    let stems = [
        (0.0, 90.0),
        (120.0, 210.0),
        (270.0, 360.0),
        (390.0, 480.0),
        (525.0, 615.0),
    ];
    let font = FontHints {
        language_group: 1,
        expansion_factor: 0.0,
        ..FontHints::default()
    };
    let hints = grouped_vertical(&stems, CounterSource::Mask);
    let mut short = 0;
    for ppem in 4..=30 {
        let s = size(ppem);
        let placed = group_placed(&stems, Moves::Within(0.0), s);
        assert_eq!(
            fitted_vertical(&stems, &hints, &font, s),
            in_64ths_each(&placed),
            "{ppem} px"
        );
        let widths: f64 = stems.iter().map(|&(low, high)| pixels(high - low, s)).sum();
        let white = whole_pixel(615.0 * s) - widths;
        if white < 4.0 {
            short += 1;
            let counters = counters_of(&placed);
            let open = white.max(0.0) as usize;
            // The widest open, a pixel each: 60, then 45, then the leftmost
            // 30, then the other; each counter's place in that order.
            let expected: Vec<f64> = [2, 0, 3, 1]
                .iter()
                .map(|&rank| if rank < open { 1.0 } else { 0.0 })
                .collect();
            assert_eq!(counters, expected, "{white} pixels of white at {ppem} px");
        }
    }
    assert!(short > 0, "the white is short at some size");
}

#[test]
fn a_later_group_keeps_the_stems_a_higher_group_placed() {
    // A `cntrmask` naming stems 0 to 2 first, then one naming 2 to 4: the
    // second group's first stem stands where the first group placed it, and
    // its others follow from there (C5, C7).
    let stems = [
        (0.0, 80.0),
        (230.0, 310.0),
        (460.0, 540.0),
        (650.0, 730.0),
        (840.0, 920.0),
    ];
    let font = FontHints {
        language_group: 1,
        ..FontHints::default()
    };
    let hints = GlyphHints {
        stems: stems.iter().map(|&(low, high)| vstem(low, high)).collect(),
        regions: Vec::new(),
        counters: vec![
            CounterGroup {
                stems: 0b00111,
                source: CounterSource::Mask,
            },
            CounterGroup {
                stems: 0b11100,
                source: CounterSource::Mask,
            },
        ],
    };
    let mut differs = 0;
    for ppem in 8..=40 {
        let s = size(ppem);
        let moves = Moves::Within(0.06);
        let first = group_placed(&stems[..3], moves, s);
        // The second group's run from stem 2, placed, to stem 4: its span
        // starts at stem 2's lower edge and its design from stem 2's.
        let widths: Vec<f64> = stems[2..]
            .iter()
            .map(|&(low, high)| pixels(high - low, s))
            .collect();
        let designs: Vec<f64> = stems[2..].windows(2).map(|p| p[1].0 - p[0].1).collect();
        let (counters, _) = c7_counters(920.0 - 460.0, widths.iter().sum(), &designs, moves, s);
        let mut expected = first.clone();
        let mut at = first[2].1;
        for (counter, &w) in counters.iter().zip(&widths[1..]) {
            at += counter;
            expected.push((at, at + w));
            at += w;
        }
        assert_eq!(
            fitted_vertical(&stems, &hints, &font, s),
            in_64ths_each(&expected),
            "{ppem} px"
        );
        // Fitted alone, the second group would centre stem 2 where S9 does.
        if expected[2..] != group_placed(&stems[2..], moves, s)[..] {
            differs += 1;
        }
    }
    assert!(differs > 0, "the first group's placing shows in the second");
}

#[test]
fn a_group_stands_only_in_a_region_that_holds_all_its_stems() {
    // Three vertical stems in a `vstem3` group and a hint replacement that
    // keeps only two of them: the region holding all three places them by
    // their counters, and the other centres its two by S9.
    let three = [(80.0, 160.0), (303.0, 383.0), (526.0, 606.0)];
    let mut hints = grouped_vertical(&three, CounterSource::Stem3);
    hints.regions = vec![Region { stems: 0b111 }, Region { stems: 0b011 }];
    let points: Vec<(f64, f64, usize)> = three
        .iter()
        .flat_map(|&(low, high)| [(low, 300.0, 0), (high, 300.0, 0)])
        .chain([
            (80.0, 300.0, 1),
            (160.0, 300.0, 1),
            (303.0, 300.0, 1),
            (383.0, 300.0, 1),
        ])
        .collect();
    let font = FontHints::default();
    let mut apart = 0;
    for ppem in 8..=36 {
        let s = size(ppem);
        let fitted = fitted_at(&points, &hints, &font, s);
        let xs: Vec<i32> = fitted.iter().map(|&(x, _)| x).collect();
        let placed = group_placed(&three, Moves::OnePixel, s);
        let centred_ = alone(&three[..2], s);
        let expected: Vec<i32> = placed
            .iter()
            .chain(&centred_)
            .flat_map(|&(lower, upper)| [in_64ths(lower), in_64ths(upper)])
            .collect();
        assert_eq!(xs, expected, "{ppem} px");
        apart += usize::from(placed[..2] != centred_[..]);
    }
    assert!(apart > 0, "the two regions place the stems apart");
}

#[test]
fn a_group_whose_stems_overlap_touch_or_are_out_of_order_is_passed_over() {
    // C7: no counter of some design width stands between each stem and the
    // next. And a group holding an edge hint, a dropped stem or a single
    // stem of a direction has nothing to fit there.
    let font = FontHints {
        language_group: 1,
        ..FontHints::default()
    };
    let cases: [&[(f64, f64)]; 3] = [
        &[(80.0, 160.0), (150.0, 230.0), (526.0, 606.0)],
        &[(80.0, 160.0), (160.0, 240.0), (526.0, 606.0)],
        &[(303.0, 383.0), (80.0, 160.0), (526.0, 606.0)],
    ];
    for ppem in 8..=36 {
        let s = size(ppem);
        for stems in cases {
            let hints = grouped_vertical(stems, CounterSource::Mask);
            let ungrouped = GlyphHints {
                counters: Vec::new(),
                ..hints.clone()
            };
            assert_eq!(
                fitted_vertical(stems, &hints, &font, s),
                fitted_vertical(stems, &ungrouped, &font, s),
                "{stems:?} at {ppem} px"
            );
        }
        let three = [(80.0, 160.0), (303.0, 383.0), (526.0, 606.0)];
        let mut with_edge = grouped_vertical(&three, CounterSource::Mask);
        with_edge.stems[1].kind = StemKind::TopEdge;
        let mut with_dropped = grouped_vertical(&three, CounterSource::Mask);
        with_dropped.stems.push(vstem(f64::NAN, 700.0));
        with_dropped.counters[0].stems = 0b1111;
        let mut lone = grouped_vertical(&three[..1], CounterSource::Mask);
        lone.stems.push(hstem(0.0, 50.0));
        lone.counters[0].stems = 0b11;
        for hints in [with_edge, with_dropped, lone] {
            let ungrouped = GlyphHints {
                counters: Vec::new(),
                ..hints.clone()
            };
            let points = on_vertical_edges(&three);
            assert_eq!(
                fit(&points, &hints, &font, s),
                fit(&points, &ungrouped, &font, s),
                "{hints:?} at {ppem} px"
            );
        }
    }
}

//! The fitter, held to `docs/design/hinting.md`'s rule table (*CFF and Type 1
//! hint application*).
//!
//! Every expected position is computed in the test from the rule it names, as
//! the table states it, and never read from the fitter: a whole pixel is
//! `floor(v + 1/2)`; a stem is `floor(w · s + 1/2)` pixels wide and at least
//! one (S7), after its width snaps to the nearest standard width less than
//! half a pixel away (S6); its lower edge stands at `round(c − w/2)` for its
//! centre `c` (S9); an edge hint's edge on the nearest whole pixel (S11); a
//! point between two edges moves linearly between them and one beyond the
//! outermost moves with it (I1); and a point is rounded to 1/64 pixel, half
//! away from zero (I2). Sizes are pixels per em over a 1 000-unit em, the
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
        std_hw: None,
        std_vw: Some(130.0),
        stem_snap_h: vec![60.0, 100.0],
        stem_snap_v: vec![70.0],
        force_bold: false,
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
    };
    assert_eq!(fit(&points, &hints, &FontHints::default(), s), None);
    let mut kept = bad.to_vec();
    kept.push(vstem(0.0, 50.0));
    let hints = GlyphHints {
        stems: kept,
        regions: Vec::new(),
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
    };
    assert!(fit(&[(0.0, 0.0, 0)], &masked, &font, s).is_some());
    assert_eq!(
        fit(&[(0.0, 0.0, 1)], &masked, &font, s),
        None,
        "no region 1"
    );
    assert_eq!(fit(&[], &hints, &font, s), Some(Vec::new()));
}

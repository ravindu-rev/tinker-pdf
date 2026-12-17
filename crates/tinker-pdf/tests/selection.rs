//! Selection between two points (`docs/design/selection.md`, ROADMAP row
//! FT-23): a point hit-tested to the nearest character, the characters
//! between two hits in reading order snapped to characters, words or lines,
//! and one quad per run of a line contiguous along its baseline.
//!
//! Every page is built as `text_logical_order.rs` builds its pages — a face
//! synthesised to cover exactly what the page draws
//! (`epub_support::typeface`) and `DocumentBuilder::glyph_run`, which places
//! every glyph and states the text it stands for — each run turned by its own
//! matrix, so a turned line is a line the text device reads turned, and a
//! right-to-left run reaches the selection in logical order, as ruling 14
//! puts it. Every expected quad and position is worked out here from the
//! glyph boxes `Page::text` reports, by rules restated in this file. No clock
//! is read here.

mod epub_support;
mod written_support;

use epub_support::typeface::Face;
use tinker_pdf::{Document, Quad, Selection, Snap, TextPage, TextPosition};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PlacedGlyph};

/// Shin, lamed, vav, final mem: `shalom`, as it is read.
const SHALOM: &str = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";

/// Everything any page here draws.
const COVERS: &str = "abcdefghijklmnopqrstuvwxyz' \u{5E9}\u{5DC}\u{5D5}\u{5DD}";

/// The font size, and so the advance of every glyph: the face's 500 units of
/// a 1000-unit em at twenty points is ten.
const SIZE: f64 = 20.0;
const ADVANCE: f64 = 10.0;

/// One run of glyphs: each character and where its origin goes along the
/// baseline from the run's origin, drawn with the text matrix given.
struct Run {
    glyphs: Vec<(char, f64)>,
    matrix: [f64; 6],
}

/// `text` from `origin`, a glyph an advance on from the last, turned by
/// `turn`, the unit vector of its baseline.
fn run(text: &str, origin: (f64, f64), turn: (f64, f64)) -> Run {
    placed(
        text.chars()
            .enumerate()
            .map(|(i, c)| (c, i as f64 * ADVANCE))
            .collect(),
        origin,
        turn,
    )
}

/// Glyphs placed as given, from `origin`, turned by `turn`.
fn placed(glyphs: Vec<(char, f64)>, origin: (f64, f64), (cos, sin): (f64, f64)) -> Run {
    Run {
        glyphs,
        matrix: [cos, sin, -sin, cos, origin.0, origin.1],
    }
}

const UPRIGHT: (f64, f64) = (1.0, 0.0);

/// A one-page document drawing `runs` in the order given.
fn page(label: &str, runs: &[Run]) -> Vec<u8> {
    let face = Face::new("Fixture Selection", COVERS);
    let program = face.build();
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureSelection", &program));
    let mut content = Vec::new();
    for run in runs {
        let texts: Vec<String> = run.glyphs.iter().map(|(c, _)| c.to_string()).collect();
        let glyphs: Vec<PlacedGlyph<'_>> = run
            .glyphs
            .iter()
            .zip(texts.iter())
            .map(|((c, x), text)| PlacedGlyph {
                glyph: Glyph {
                    id: face
                        .glyph_of(*c)
                        .expect("the face covers what the page draws"),
                    text,
                },
                x: *x,
                rise: 0.0,
            })
            .collect();
        assert!(builder.glyph_run(&mut content, b"F0", SIZE, run.matrix, &glyphs));
    }
    builder.add_page(600.0, 600.0, |page| page.raw(&content));
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// The page's text through `Page::text`.
fn text_of(bytes: Vec<u8>) -> TextPage {
    Document::open(bytes)
        .expect("the page opens")
        .page(0)
        .expect("a page")
        .text()
}

fn at(block: usize, line: usize, char: usize) -> TextPosition {
    TextPosition { block, line, char }
}

/// The character at `position`.
fn char_at(text: &TextPage, position: TextPosition) -> &tinker_pdf::TextChar {
    &text.blocks()[position.block].lines[position.line].chars[position.char]
}

/// The centre of a character's quad's enclosing rectangle: a point inside
/// its box.
fn centre(quad: &Quad) -> (f64, f64) {
    let (x0, y0, x1, y1) = quad.bounds();
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

/// The point inside the character at `position`.
fn on(text: &TextPage, position: TextPosition) -> (f64, f64) {
    centre(&char_at(text, position).quad)
}

/// The smallest quad enclosing `quads` whose sides run along and across the
/// first one's baseline: each corner projected onto the baseline's unit
/// vector and the one a quarter turn to its left, and the extremes put back.
fn union(quads: &[Quad]) -> Quad {
    let first = quads[0];
    let (dx, dy) = (first.lr.0 - first.ll.0, first.lr.1 - first.ll.1);
    let length = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / length, dy / length);
    let (vx, vy) = (-uy, ux);
    let (mut s0, mut s1, mut t0, mut t1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for quad in quads {
        for (x, y) in [quad.ll, quad.lr, quad.ul, quad.ur] {
            let (s, t) = (x * ux + y * uy, x * vx + y * vy);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
    }
    let point = |s: f64, t: f64| (s * ux + t * vx, s * uy + t * vy);
    Quad {
        ll: point(s0, t0),
        lr: point(s1, t0),
        ul: point(s0, t1),
        ur: point(s1, t1),
    }
}

/// The union of the quads of characters `chars` of the line at
/// `(block, line)`, in the order given.
fn union_of(text: &TextPage, (block, line): (usize, usize), chars: &[usize]) -> Quad {
    let line = &text.blocks()[block].lines[line];
    let quads: Vec<Quad> = chars.iter().map(|&i| line.chars[i].quad).collect();
    union(&quads)
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

#[track_caller]
fn same_quad(got: Quad, want: Quad, what: &str) {
    assert!(
        near(got.ll, want.ll)
            && near(got.lr, want.lr)
            && near(got.ul, want.ul)
            && near(got.ur, want.ur),
        "{what}: {got:?}, expected {want:?}"
    );
}

/// The selection's quads, each with its line, held to `expected`: a line and
/// the characters of it each quad unites, in the order given.
#[track_caller]
fn holds(text: &TextPage, selection: &Selection, expected: &[((usize, usize), &[usize])]) {
    let lines: Vec<(usize, usize)> = selection.quads.iter().map(|q| (q.block, q.line)).collect();
    let wanted: Vec<(usize, usize)> = expected.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, wanted, "the quads' lines, in reading order");
    for (got, (line, chars)) in selection.quads.iter().zip(expected) {
        same_quad(
            got.quad,
            union_of(text, *line, chars),
            &format!("{line:?} {chars:?}"),
        );
    }
}

/// The one line of a page, with its text checked.
#[track_caller]
fn the_line(text: &TextPage, expected: &str) {
    let lines = text.lines();
    assert_eq!(lines.len(), 1, "{:?}", text.plain_text());
    assert_eq!(lines[0].text, expected);
}

/// **A selection on a turned line is the union of its glyph boxes**, turned
/// with it: on lines at 30, 90 and 135 degrees, a selection from inside one
/// glyph to inside another is one quad, the smallest whose sides run along
/// and across the line's baseline enclosing the boxes of the glyphs from the
/// one to the other — its baseline edge from the first box's lower left to
/// the last's lower right, as long as their advances, turned as the line is.
/// The two points in either order are one selection.
#[test]
fn a_selection_on_a_rotated_line_is_the_union_of_its_glyph_boxes() {
    let half_root_three = 3.0f64.sqrt() / 2.0;
    let half_root_two = 2.0f64.sqrt() / 2.0;
    for (degrees, turn) in [
        (30, (half_root_three, 0.5)),
        (90, (0.0, 1.0)),
        (135, (-half_root_two, half_root_two)),
    ] {
        let text = text_of(page(
            "a turned line",
            &[run("selection", (300.0, 300.0), turn)],
        ));
        the_line(&text, "selection");
        let (from, to) = (at(0, 0, 2), at(0, 0, 6));
        let selection = text
            .select(on(&text, from), on(&text, to), Snap::Character)
            .expect("a selection");
        assert_eq!((selection.start, selection.end), (from, to), "{degrees}");
        assert_eq!(
            text.select(on(&text, to), on(&text, from), Snap::Character),
            Some(selection.clone()),
            "{degrees}: either order"
        );
        holds(&text, &selection, &[((0, 0), &[2, 3, 4, 5, 6])]);
        // The union is the boxes' own corners: they stand on one baseline.
        let quad = selection.quads[0].quad;
        let (first, last) = (&char_at(&text, from).quad, &char_at(&text, to).quad);
        assert!(
            near(quad.ll, first.ll) && near(quad.ul, first.ul),
            "{degrees}: {quad:?}"
        );
        assert!(
            near(quad.lr, last.lr) && near(quad.ur, last.ur),
            "{degrees}: {quad:?}"
        );
        // Turned with the line: along its glyphs' baseline, at the angle the
        // run was drawn at — to the precision the content stream writes its
        // matrix in — and five advances long.
        let (dx, dy) = (quad.lr.0 - quad.ll.0, quad.lr.1 - quad.ll.1);
        let (bx, by) = (first.lr.0 - first.ll.0, first.lr.1 - first.ll.1);
        let length = (dx * dx + dy * dy).sqrt();
        let unit = (bx * bx + by * by).sqrt();
        assert!(
            (dx * by - dy * bx).abs() < 1e-9 * length * unit,
            "{degrees}: {quad:?}"
        );
        assert!((length - 5.0 * ADVANCE).abs() < 0.01, "{degrees}: {length}");
        assert!(
            (dx / length - turn.0).abs() < 1e-3 && (dy / length - turn.1).abs() < 1e-3,
            "{degrees}: {dx} {dy}"
        );
        // The whole line by its line snap is the union of every box.
        let line = text
            .select(on(&text, from), on(&text, from), Snap::Line)
            .expect("a line");
        holds(&text, &line, &[((0, 0), &[0, 1, 2, 3, 4, 5, 6, 7, 8])]);
    }
}

/// `text` drawn in visual order: its characters laid left to right in the
/// order given, each an advance on from the last.
fn visual(text: &str) -> String {
    text.chars().rev().collect()
}

/// **A selection across a right-to-left run gives one quad per visual run.**
/// A left-to-right line holding a Hebrew word reads, by ruling 14, with the
/// word in logical order, so the characters between two points in reading
/// order stand apart along the line where a selection ends inside the word:
/// the Latin text before it and the part of the word read first, its right
/// end, are two runs and two quads, in order along the line; a selection
/// inside the word is one; and one from inside the word into the Latin text
/// after it is two again.
#[test]
fn a_selection_across_a_right_to_left_run_gives_one_quad_per_visual_run() {
    let drawn = format!("ab {} cd", visual(SHALOM));
    let text = text_of(page(
        "a right-to-left run in a left-to-right line",
        &[run(&drawn, (40.0, 300.0), UPRIGHT)],
    ));
    // Logical order: a b space shin lamed vav final-mem space c d, drawn at
    // a b space final-mem vav lamed shin space c d.
    the_line(&text, &format!("ab {SHALOM} cd"));
    let line = &text.lines()[0].chars;
    let x = |i: usize| line[i].quad.bounds().0;
    assert!(
        x(3) > x(4) && x(4) > x(5) && x(5) > x(6),
        "the word reads right to left"
    );

    // From `a` to lamed: `ab ` and lamed–shin, vav and final mem between.
    let selection = text
        .select(
            on(&text, at(0, 0, 0)),
            on(&text, at(0, 0, 4)),
            Snap::Character,
        )
        .expect("a selection");
    assert_eq!((selection.start, selection.end), (at(0, 0, 0), at(0, 0, 4)));
    holds(
        &text,
        &selection,
        &[((0, 0), &[0, 1, 2]), ((0, 0), &[4, 3])],
    );
    // Inside the word: shin, lamed and vav stand together.
    let inside = text
        .select(
            on(&text, at(0, 0, 3)),
            on(&text, at(0, 0, 5)),
            Snap::Character,
        )
        .expect("a selection");
    holds(&text, &inside, &[((0, 0), &[5, 4, 3])]);
    // From vav into the Latin after it: vav and final mem, then the space
    // and `c`, lamed and shin between.
    let out = text
        .select(
            on(&text, at(0, 0, 5)),
            on(&text, at(0, 0, 8)),
            Snap::Character,
        )
        .expect("a selection");
    holds(&text, &out, &[((0, 0), &[6, 5]), ((0, 0), &[7, 8])]);
    // The whole line is one run.
    let whole = text
        .select(
            on(&text, at(0, 0, 9)),
            on(&text, at(0, 0, 0)),
            Snap::Character,
        )
        .expect("a selection");
    holds(&text, &whole, &[((0, 0), &[0, 1, 2, 6, 5, 4, 3, 7, 8, 9])]);
}

/// **Word and line snapping extend to their unit.** A word snap moves the
/// earlier end back and the later end on to the edges of the UAX #29
/// segment holding each — `can't` is one word, a space or a mark of
/// punctuation a unit of its own — and never across a line; a line snap
/// moves them to their lines' ends.
#[test]
fn word_and_line_snapping_extend_to_their_unit() {
    let text = text_of(page(
        "two lines to snap in",
        &[
            run("can't stop now", (40.0, 400.0), UPRIGHT),
            run("the end", (40.0, 370.0), UPRIGHT),
        ],
    ));
    assert_eq!(text.plain_text(), "can't stop now\nthe end\n");
    assert_eq!(text.blocks().len(), 1, "one block of two lines");
    let (a, o) = (at(0, 0, 1), at(0, 0, 8));

    // By character: `an't sto`.
    let by_char = text
        .select(on(&text, a), on(&text, o), Snap::Character)
        .expect("a selection");
    assert_eq!((by_char.start, by_char.end), (a, o));
    holds(&text, &by_char, &[((0, 0), &[1, 2, 3, 4, 5, 6, 7, 8])]);

    // By word: `can't stop`, the apostrophe inside the word.
    let by_word = text
        .select(on(&text, a), on(&text, o), Snap::Word)
        .expect("a selection");
    assert_eq!((by_word.start, by_word.end), (at(0, 0, 0), at(0, 0, 9)));
    holds(
        &text,
        &by_word,
        &[((0, 0), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9])],
    );

    // A space is a unit of its own.
    let space = at(0, 0, 5);
    let on_space = text
        .select(on(&text, space), on(&text, space), Snap::Word)
        .expect("a selection");
    assert_eq!((on_space.start, on_space.end), (space, space));
    holds(&text, &on_space, &[((0, 0), &[5])]);

    // Across two lines, each end reaches out on its own line only: `now`
    // and `the`.
    let across = text
        .select(on(&text, at(0, 0, 12)), on(&text, at(0, 1, 1)), Snap::Word)
        .expect("a selection");
    assert_eq!((across.start, across.end), (at(0, 0, 11), at(0, 1, 2)));
    holds(
        &text,
        &across,
        &[((0, 0), &[11, 12, 13]), ((0, 1), &[0, 1, 2])],
    );

    // By line: both lines whole.
    let by_line = text
        .select(on(&text, a), on(&text, at(0, 1, 5)), Snap::Line)
        .expect("a selection");
    assert_eq!((by_line.start, by_line.end), (at(0, 0, 0), at(0, 1, 6)));
    let first: Vec<usize> = (0..14).collect();
    let second: Vec<usize> = (0..7).collect();
    holds(&text, &by_line, &[((0, 0), &first), ((0, 1), &second)]);

    // A snap answers the same for the same positions handed in directly.
    assert_eq!(text.select_between(o, a, Snap::Word), Some(by_word));
    assert_eq!(text.select_between(a, at(0, 0, 14), Snap::Word), None);
}

/// **A selection across lines and blocks follows reading order**: the
/// page's order of blocks, which is the content stream's, not where they
/// stand — the block drawn first stands at the foot of the page — and every
/// line between the two ends whole, a quad a line in that order.
#[test]
fn a_selection_across_lines_and_blocks_follows_reading_order() {
    let text = text_of(page(
        "two blocks, the first drawn at the foot",
        &[
            run("alpha one", (40.0, 200.0), UPRIGHT),
            run("alpha two", (40.0, 170.0), UPRIGHT),
            run("beta one", (40.0, 500.0), UPRIGHT),
            run("beta two", (40.0, 470.0), UPRIGHT),
        ],
    ));
    assert_eq!(text.blocks().len(), 2, "{:?}", text.plain_text());
    assert_eq!(
        text.plain_text(),
        "alpha one\nalpha two\nbeta one\nbeta two\n"
    );
    // The block read first stands below the one read second.
    assert!(text.blocks()[0].quad.bounds().3 < text.blocks()[1].quad.bounds().1);

    // From the second line's `t` into the next block's first line.
    let (from, to) = (at(0, 1, 6), at(1, 0, 3));
    let selection = text
        .select(on(&text, from), on(&text, to), Snap::Character)
        .expect("a selection");
    assert_eq!((selection.start, selection.end), (from, to));
    holds(
        &text,
        &selection,
        &[((0, 1), &[6, 7, 8]), ((1, 0), &[0, 1, 2, 3])],
    );
    // The points in the other order select the same.
    assert_eq!(
        text.select(on(&text, to), on(&text, from), Snap::Character),
        Some(selection)
    );

    // From the first line to the last: every line between whole.
    let all = text
        .select(
            on(&text, at(0, 0, 2)),
            on(&text, at(1, 1, 1)),
            Snap::Character,
        )
        .expect("a selection");
    let alpha_two: Vec<usize> = (0..9).collect();
    let beta_one: Vec<usize> = (0..8).collect();
    holds(
        &text,
        &all,
        &[
            ((0, 0), &[2, 3, 4, 5, 6, 7, 8]),
            ((0, 1), &alpha_two),
            ((1, 0), &beta_one),
            ((1, 1), &[0, 1]),
        ],
    );
}

/// The squared distance from `point` to `quad` as a convex quadrilateral,
/// restated: zero where the point is on one side of every edge or on one,
/// otherwise to the nearest edge.
fn distance(quad: &Quad, point: (f64, f64)) -> f64 {
    let corners = [quad.ll, quad.lr, quad.ur, quad.ul];
    let crosses: Vec<f64> = (0..4)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            (b.0 - a.0) * (point.1 - a.1) - (b.1 - a.1) * (point.0 - a.0)
        })
        .collect();
    if crosses.iter().all(|&c| c >= 0.0) || crosses.iter().all(|&c| c <= 0.0) {
        return 0.0;
    }
    (0..4)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((point.0 - a.0) * dx + (point.1 - a.1) * dy) / (dx * dx + dy * dy))
                .clamp(0.0, 1.0);
            let (x, y) = (a.0 + t * dx - point.0, a.1 + t * dy - point.1);
            x * x + y * y
        })
        .fold(f64::INFINITY, f64::min)
}

/// The character `point` hits, by the rule restated and every character
/// tried: the nearest box, then the nearer centre, then the earlier.
fn nearest(text: &TextPage, point: (f64, f64)) -> TextPosition {
    let mut best: Option<(f64, f64, TextPosition)> = None;
    for (b, block) in text.blocks().iter().enumerate() {
        for (l, line) in block.lines.iter().enumerate() {
            for (c, ch) in line.chars.iter().enumerate() {
                let d = distance(&ch.quad, point);
                let (cx, cy) = centre(&ch.quad);
                let (kx, ky) = (cx - point.0, cy - point.1);
                let k = kx * kx + ky * ky;
                if best.is_none_or(|(bd, bk, _)| d < bd || (d == bd && k < bk)) {
                    best = Some((d, k, at(b, l, c)));
                }
            }
        }
    }
    best.expect("a character").2
}

/// The text of the character `point` hits.
fn hit_text(text: &TextPage, point: (f64, f64)) -> String {
    let position = text.hit(point).expect("a hit");
    assert_eq!(position, nearest(text, point), "{point:?}");
    char_at(text, position).text.clone()
}

/// **A point beside every line hits the nearest character**: a point in the
/// margin hits its line's first character and a selection from it starts
/// there; a point between two columns hits the nearer column's nearest
/// character; and inside two overlapping glyph boxes, both at distance zero,
/// the nearer centre wins, and of two centres equally near the character
/// read first.
#[test]
fn a_point_beside_every_line_hits_the_nearest_character() {
    // Two columns, the right one's lines drawn after the left one's; and
    // a line whose `b` is kerned half an advance into its `a`.
    let kerned = placed(
        vec![('a', 0.0), ('b', ADVANCE / 2.0)],
        (40.0, 200.0),
        UPRIGHT,
    );
    let text = text_of(page(
        "two columns and a kerned pair",
        &[
            run("left col", (40.0, 500.0), UPRIGHT),
            run("left two", (40.0, 470.0), UPRIGHT),
            run("right col", (320.0, 300.0), UPRIGHT),
            run("right two", (320.0, 270.0), UPRIGHT),
            kerned,
        ],
    ));
    let lines: Vec<String> = text.lines().iter().map(|l| l.text.clone()).collect();
    assert_eq!(
        lines,
        ["left col", "left two", "right col", "right two", "ab"]
    );

    // A point in the left margin, level with the first line.
    let margin = (5.0, 506.0);
    assert_eq!(hit_text(&text, margin), "l");
    let from_margin = text
        .select(margin, on(&text, at(0, 0, 2)), Snap::Character)
        .expect("a selection");
    assert_eq!(from_margin.start, at(0, 0, 0));
    // Past the end of a line, to its right.
    assert_eq!(hit_text(&text, (590.0, 306.0)), "l");
    assert_eq!(text.hit((590.0, 306.0)), Some(at(1, 0, 8)));
    // Between the columns: nearer the right one's first line than the left
    // one's lines, whose last glyph ends 200 units to the left.
    let between = (250.0, 330.0);
    assert_eq!(hit_text(&text, between), "r");
    assert_eq!(text.hit(between), Some(at(1, 0, 0)));

    // The kerned pair: `a`'s box and `b`'s overlap by half an advance.
    let pair = text.blocks().len() - 1;
    let (a, b) = (at(pair, 0, 0), at(pair, 0, 1));
    let (a_box, b_box) = (
        char_at(&text, a).quad.bounds(),
        char_at(&text, b).quad.bounds(),
    );
    assert!(b_box.0 < a_box.2, "the boxes overlap: {a_box:?} {b_box:?}");
    let y = centre(&char_at(&text, a).quad).1;
    let (a_centre, b_centre) = (
        centre(&char_at(&text, a).quad).0,
        centre(&char_at(&text, b).quad).0,
    );
    // Inside both, nearer `b`'s centre.
    let overlap = ((b_box.0 + a_box.2) / 2.0 + 0.5, y);
    assert_eq!(text.hit(overlap), Some(b));
    // Inside both, equally near the two centres: `a`, read first.
    let midway = ((a_centre + b_centre) / 2.0, y);
    assert!(midway.0 > b_box.0 && midway.0 < a_box.2, "{midway:?}");
    assert_eq!(text.hit(midway), Some(a));
    assert_eq!(nearest(&text, midway), a);
    // Inside both, nearer `a`'s centre.
    assert_eq!(text.hit((midway.0 - 1.0, y)), Some(a));
    assert_eq!(hit_text(&text, overlap), "b");
}

/// The characters of `text` whose quads' enclosing rectangles' centres
/// `rect` holds, edges included, by the rectangle rule restated: in reading
/// order, each line's in its order, the lines holding any joined by a line
/// feed.
fn held(text: &TextPage, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let kept: String = line
            .chars
            .iter()
            .filter(|c| {
                let (cx, cy) = centre(&c.quad);
                x0 <= cx && cx <= x1 && y0 <= cy && cy <= y1
            })
            .map(|c| c.text.as_str())
            .collect();
        if !kept.is_empty() {
            lines.push(kept);
        }
    }
    lines.join("\n")
}

/// The texts of the characters from `from` to `to` of `text`, in reading
/// order, each line from the first to the last joined by a line feed: the
/// copy restated from the positions.
fn between(text: &TextPage, from: TextPosition, to: TextPosition) -> String {
    let mut lines = Vec::new();
    for (b, block) in text.blocks().iter().enumerate() {
        for (l, line) in block.lines.iter().enumerate() {
            if (b, l) < (from.block, from.line) || (b, l) > (to.block, to.line) {
                continue;
            }
            let copied: String = line
                .chars
                .iter()
                .enumerate()
                .filter(|&(c, _)| (from..=to).contains(&at(b, l, c)))
                .map(|(_, ch)| ch.text.as_str())
                .collect();
            lines.push(copied);
        }
    }
    lines.join("\n")
}

/// **Copy returns the selected text in logical order.** A selection's text
/// is its characters' texts line by line in reading order, each line's in
/// the order `Page::text` reads it, the lines joined by one line feed with
/// none after the last: across the end of a right-to-left word in a
/// left-to-right line the word's letters come in the order they are read,
/// not the order they are drawn; a turned line copies as an upright one; a
/// selection over two blocks puts no blank line between them; and a whole
/// page copies `plain_text()` less its last line feed.
#[test]
fn copy_returns_the_selected_text_in_logical_order() {
    // A right-to-left word drawn in visual order inside a left-to-right line.
    let drawn = format!("ab {} cd", visual(SHALOM));
    let text = text_of(page(
        "a right-to-left word copied",
        &[run(&drawn, (40.0, 300.0), UPRIGHT)],
    ));
    the_line(&text, &format!("ab {SHALOM} cd"));
    let copy = |text: &TextPage, from: TextPosition, to: TextPosition, snap: Snap| {
        let selection = text
            .select(on(text, from), on(text, to), snap)
            .expect("a selection");
        text.selection_text(&selection)
    };
    // From `a` to lamed: `ab `, then shin and lamed as they are read.
    assert_eq!(
        copy(&text, at(0, 0, 0), at(0, 0, 4), Snap::Character),
        "ab \u{5E9}\u{5DC}"
    );
    assert_eq!(
        copy(&text, at(0, 0, 0), at(0, 0, 4), Snap::Character),
        between(&text, at(0, 0, 0), at(0, 0, 4))
    );
    // From vav into the Latin after it: vav, final mem, the space and `c`.
    assert_eq!(
        copy(&text, at(0, 0, 8), at(0, 0, 5), Snap::Character),
        "\u{5D5}\u{5DD} c"
    );
    // The whole line, by its line snap.
    assert_eq!(
        copy(&text, at(0, 0, 4), at(0, 0, 4), Snap::Line),
        text.lines()[0].text
    );

    // A line turned thirty degrees copies as it reads.
    let turned = text_of(page(
        "a turned line copied",
        &[run("selection", (300.0, 300.0), (3.0f64.sqrt() / 2.0, 0.5))],
    ));
    the_line(&turned, "selection");
    assert_eq!(
        copy(&turned, at(0, 0, 2), at(0, 0, 6), Snap::Character),
        "lecti"
    );
    assert_eq!(
        copy(&turned, at(0, 0, 3), at(0, 0, 3), Snap::Word),
        "selection"
    );

    // Two blocks, the first drawn at the foot of the page.
    let blocks = text_of(page(
        "two blocks copied",
        &[
            run("alpha one", (40.0, 200.0), UPRIGHT),
            run("alpha two", (40.0, 170.0), UPRIGHT),
            run("beta one", (40.0, 500.0), UPRIGHT),
            run("beta two", (40.0, 470.0), UPRIGHT),
        ],
    ));
    assert_eq!(blocks.blocks().len(), 2, "{:?}", blocks.plain_text());
    assert_eq!(
        copy(&blocks, at(0, 1, 6), at(1, 0, 3), Snap::Character),
        "two\nbeta"
    );
    assert_eq!(
        copy(&blocks, at(1, 0, 3), at(0, 0, 2), Snap::Word),
        between(&blocks, at(0, 0, 0), at(1, 0, 3))
    );
    // The whole page: `plain_text()` less its last line feed, by positions
    // and by a drag from the first character to the last.
    let last = at(1, 1, 7);
    let whole = blocks
        .select_between(at(0, 0, 0), last, Snap::Character)
        .expect("the page");
    assert_eq!(
        format!("{}\n", blocks.selection_text(&whole)),
        blocks.plain_text()
    );
    assert_eq!(
        format!("{}\n", copy(&blocks, at(0, 0, 0), last, Snap::Line)),
        blocks.plain_text()
    );
}

/// **A rectangle copies the characters whose centres it holds.** A rectangle
/// from the centre of the `n` of `can't` to the centre of the `s` of `stop`,
/// edges included, copies `n't s`, cutting both words, and one a hair
/// narrower each way copies neither end; and on a page turned a quarter by
/// `/Rotate 90`, a rectangle drawn on its picture around the same glyphs and
/// carried back through `Page::view_to_user` copies the same text. The
/// picture is restated here: a page turned a quarter clockwise, its crop box
/// at the origin, shows the user point `(u, v)` at `(v s, u s)` at `s`
/// pixels a point, which `Page::user_to_view` is held to and
/// `Page::view_to_user` carries back.
#[test]
fn a_rectangle_copies_the_characters_whose_centres_it_holds() {
    let bytes = page(
        "a rectangle across two words",
        &[
            run("can't stop now", (40.0, 400.0), UPRIGHT),
            run("the end", (40.0, 370.0), UPRIGHT),
        ],
    );
    let text = text_of(bytes.clone());
    assert_eq!(text.plain_text(), "can't stop now\nthe end\n");
    let (n, s) = (
        centre(&char_at(&text, at(0, 0, 2)).quad),
        centre(&char_at(&text, at(0, 0, 6)).quad),
    );
    let rect = (n.0, n.1 - 1.0, s.0, s.1 + 1.0);
    assert_eq!(text.rectangle_text(rect), "n't s");
    assert_eq!(text.rectangle_text(rect), held(&text, rect));
    let narrower = (n.0 + 0.5, rect.1, s.0 - 0.5, rect.3);
    assert_eq!(text.rectangle_text(narrower), "'t ");
    // Both lines, cut the same way.
    let both = (n.0, 360.0, s.0, 420.0);
    assert_eq!(text.rectangle_text(both), "n't s\ne end");
    assert_eq!(text.rectangle_text(both), held(&text, both));
    // A rectangle with a coordinate that is not a number holds nothing.
    assert_eq!(text.rectangle_text((f64::NAN, 0.0, 600.0, 600.0)), "");

    // The same page turned a quarter.
    let document = Document::open(bytes.clone()).expect("it opens");
    let mut editor = document.editor();
    assert!(editor.rotate_page(0, 90), "the page turns");
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let turned = written_support::rewritten("a turned page to copy from", &bytes, &saved);
    let page = turned.page(0).expect("a page");
    assert_eq!(page.rotation(), 90);
    let text = page.text();
    assert_eq!(text.plain_text(), "can't stop now\nthe end\n");
    let resolution = 144.0;
    let scale = resolution / 72.0;
    let picture = |(u, v): (f64, f64)| (v * scale, u * scale);
    for line in text.lines() {
        for c in &line.chars {
            let user = centre(&c.quad);
            let shown = picture(user);
            assert!(near(page.user_to_view(user.0, user.1, resolution), shown));
            assert!(near(page.view_to_user(shown.0, shown.1, resolution), user));
        }
    }
    // Drawn on the picture: around the centres of the `n` and the `s`, a
    // pixel wider each way, which reaches no other glyph's centre.
    let (a, b) = (
        picture(centre(&char_at(&text, at(0, 0, 2)).quad)),
        picture(centre(&char_at(&text, at(0, 0, 6)).quad)),
    );
    let drawn = (
        a.0.min(b.0) - 1.0,
        a.1.min(b.1) - 1.0,
        a.0.max(b.0) + 1.0,
        a.1.max(b.1) + 1.0,
    );
    let (u0, v0) = page.view_to_user(drawn.0, drawn.1, resolution);
    let (u1, v1) = page.view_to_user(drawn.2, drawn.3, resolution);
    let carried = (u0.min(u1), v0.min(v1), u0.max(u1), v0.max(v1));
    assert_eq!(text.rectangle_text(carried), "n't s");
    assert_eq!(text.rectangle_text(carried), held(&text, carried));
}

//! Lettering: a name's words drawn as strokes, so that a stamp or a printer's
//! mark reads the same in a reader with no fonts and on a press.
//!
//! The letters are this repository's own, stated in
//! `docs/design/annotation-looks.md`: strokes on a grid six units from the
//! baseline to the cap line, 0.9 of a unit thick with round caps and joins, 1.9
//! units from the last stroke of one letter to the first of the next, 4.6 from
//! one word to the next and nine from one baseline to the next.

use crate::pages::Rect;

use super::paint::{op, QUARTER};

/// The height of a capital, from the middle of a stroke on the baseline to the
/// middle of one on the cap line.
const CAP: f64 = 6.0;
/// How thick a stroke is.
const STROKE: f64 = 0.9;
/// From one letter's last stroke to the next one's first.
const LETTER_GAP: f64 = 1.9;
/// From one word's last stroke to the next one's first.
const WORD_GAP: f64 = 4.6;
/// From one baseline to the next.
const LEADING: f64 = 9.0;
/// The longest name lettered, Annex C's limit on one (ISO 32000-1 Table C.1):
/// what a name costs to draw is then bounded, and a longer one would be too
/// small to read in any stamp.
const LONGEST_NAME: usize = 127;

/// One step of a letter's strokes, on the grid.
#[derive(Clone, Copy)]
enum Step {
    /// A stroke starts here. One that goes nowhere is a dot, under round caps.
    M(f64, f64),
    /// A straight line here.
    L(f64, f64),
    /// A quarter of an ellipse here, leaving across the grid and arriving
    /// along its height.
    H(f64, f64),
    /// A quarter of an ellipse here, leaving along the grid's height and
    /// arriving across it.
    V(f64, f64),
    /// A cubic here, by way of two control points.
    C([f64; 6]),
}

/// A letter: how far its first stroke's middle is from its last's, and its
/// strokes.
struct Letter {
    width: f64,
    strokes: &'static [Step],
}

/// The letterform of `c`, a capital, a figure or another printable character
/// of ASCII; `None` for anything else, a separator ([`words`]) among it.
#[rustfmt::skip]
fn letter(c: u8) -> Option<Letter> {
    use Step::{C, H, L, M, V};
    let (width, strokes): (f64, &'static [Step]) = match c {
        b'A' => (5.0, &[M(0.0, 0.0), L(2.5, 6.0), L(5.0, 0.0), M(0.85, 2.04), L(4.15, 2.04)]),
        b'B' => (4.0, &[
            M(2.3, 3.2), L(0.0, 3.2), M(0.0, 0.0), L(0.0, 6.0), L(2.3, 6.0), H(3.8, 4.6),
            V(2.3, 3.2), H(4.0, 1.6), V(2.3, 0.0), L(0.0, 0.0),
        ]),
        b'C' => (4.4, &[
            M(4.4, 4.5), V(2.4, 6.0), H(0.0, 3.8), L(0.0, 2.2), V(2.4, 0.0), H(4.4, 1.5),
        ]),
        b'D' => (4.4, &[
            M(0.0, 0.0), L(0.0, 6.0), L(1.9, 6.0), H(4.4, 3.5), L(4.4, 2.5), V(1.9, 0.0),
            L(0.0, 0.0),
        ]),
        b'E' => (3.6, &[
            M(3.6, 6.0), L(0.0, 6.0), L(0.0, 0.0), L(3.6, 0.0), M(0.0, 3.1), L(3.0, 3.1),
        ]),
        b'F' => (3.5, &[M(3.5, 6.0), L(0.0, 6.0), L(0.0, 0.0), M(0.0, 3.1), L(2.9, 3.1)]),
        b'G' => (4.5, &[
            M(4.4, 4.6), V(2.4, 6.0), H(0.0, 3.8), L(0.0, 2.2), V(2.4, 0.0), H(4.5, 1.6),
            L(4.5, 2.8), L(2.6, 2.8),
        ]),
        b'H' => (4.4, &[
            M(0.0, 0.0), L(0.0, 6.0), M(4.4, 0.0), L(4.4, 6.0), M(0.0, 3.1), L(4.4, 3.1),
        ]),
        b'I' => (0.0, &[M(0.0, 0.0), L(0.0, 6.0)]),
        b'J' => (3.0, &[M(3.0, 6.0), L(3.0, 1.6), V(1.5, 0.0), H(0.0, 1.5)]),
        b'K' => (4.2, &[
            M(0.0, 0.0), L(0.0, 6.0), M(4.1, 6.0), L(0.0, 2.2), M(1.5, 3.59), L(4.2, 0.0),
        ]),
        b'L' => (3.4, &[M(0.0, 6.0), L(0.0, 0.0), L(3.4, 0.0)]),
        b'M' => (5.4, &[M(0.0, 0.0), L(0.0, 6.0), L(2.7, 2.0), L(5.4, 6.0), L(5.4, 0.0)]),
        b'N' => (4.4, &[M(0.0, 0.0), L(0.0, 6.0), L(4.4, 0.0), L(4.4, 6.0)]),
        b'O' => (4.8, &[
            M(2.4, 6.0), H(4.8, 3.7), L(4.8, 2.3), V(2.4, 0.0), H(0.0, 2.3), L(0.0, 3.7),
            V(2.4, 6.0),
        ]),
        b'P' => (4.0, &[M(0.0, 0.0), L(0.0, 6.0), L(2.4, 6.0), H(4.0, 4.4), V(2.4, 2.8), L(0.0, 2.8)]),
        b'Q' => (4.8, &[
            M(2.4, 6.0), H(4.8, 3.7), L(4.8, 2.3), V(2.4, 0.0), H(0.0, 2.3), L(0.0, 3.7),
            V(2.4, 6.0), M(2.9, 1.9), L(4.8, 0.0),
        ]),
        b'R' => (4.2, &[
            M(0.0, 0.0), L(0.0, 6.0), L(2.4, 6.0), H(4.0, 4.4), V(2.4, 2.8), L(0.0, 2.8),
            M(2.2, 2.8), L(4.2, 0.0),
        ]),
        b'S' => (4.0, &[
            M(3.8, 4.7), V(2.0, 6.0), H(0.2, 4.5), V(2.0, 3.1), H(4.0, 1.5), V(2.0, 0.0),
            H(0.0, 1.3),
        ]),
        b'T' => (4.4, &[M(0.0, 6.0), L(4.4, 6.0), M(2.2, 6.0), L(2.2, 0.0)]),
        b'U' => (4.4, &[M(0.0, 6.0), L(0.0, 2.1), V(2.2, 0.0), H(4.4, 2.1), L(4.4, 6.0)]),
        b'V' => (4.8, &[M(0.0, 6.0), L(2.4, 0.0), L(4.8, 6.0)]),
        b'W' => (6.0, &[M(0.0, 6.0), L(1.5, 0.0), L(3.0, 4.6), L(4.5, 0.0), L(6.0, 6.0)]),
        b'X' => (4.4, &[M(0.0, 0.0), L(4.4, 6.0), M(0.0, 6.0), L(4.4, 0.0)]),
        b'Y' => (4.6, &[M(0.0, 6.0), L(2.3, 2.9), L(4.6, 6.0), M(2.3, 2.9), L(2.3, 0.0)]),
        b'Z' => (4.2, &[M(0.0, 6.0), L(4.2, 6.0), L(0.0, 0.0), L(4.2, 0.0)]),

        b'0' => (4.0, &[
            M(2.0, 6.0), H(4.0, 4.0), L(4.0, 2.0), V(2.0, 0.0), H(0.0, 2.0), L(0.0, 4.0),
            V(2.0, 6.0),
        ]),
        b'1' => (1.6, &[M(0.0, 4.7), L(1.6, 6.0), L(1.6, 0.0)]),
        b'2' => (3.8, &[
            M(0.0, 4.6), V(1.9, 6.0), H(3.7, 4.4), C([3.7, 2.9, 0.8, 1.9, 0.0, 0.0]), L(3.8, 0.0),
        ]),
        b'3' => (3.8, &[
            M(0.1, 4.8), V(1.9, 6.0), H(3.6, 4.6), V(1.9, 3.2), L(1.3, 3.2), M(1.9, 3.2),
            H(3.8, 1.6), V(1.9, 0.0), H(0.0, 1.3),
        ]),
        b'4' => (4.2, &[M(3.2, 0.0), L(3.2, 6.0), L(0.0, 1.7), L(4.2, 1.7)]),
        b'5' => (3.9, &[
            M(3.6, 6.0), L(0.5, 6.0), L(0.2, 3.3), C([0.7, 3.6, 1.3, 3.8, 1.9, 3.8]), H(3.9, 1.9),
            V(1.9, 0.0), H(0.0, 1.2),
        ]),
        b'6' => (4.0, &[
            M(3.6, 5.2), C([3.2, 5.8, 2.7, 6.0, 2.1, 6.0]), H(0.0, 3.2), L(0.0, 1.9), V(2.0, 0.0),
            H(4.0, 1.8), V(2.0, 3.6), H(0.0, 1.9),
        ]),
        b'7' => (3.8, &[M(0.0, 6.0), L(3.8, 6.0), L(1.3, 0.0)]),
        b'8' => (4.0, &[
            M(2.0, 3.2), H(3.7, 4.6), V(2.0, 6.0), H(0.3, 4.6), V(2.0, 3.2), H(4.0, 1.6),
            V(2.0, 0.0), H(0.0, 1.6), V(2.0, 3.2),
        ]),
        b'9' => (4.0, &[
            M(0.4, 0.8), C([0.8, 0.2, 1.3, 0.0, 1.9, 0.0]), H(4.0, 2.8), L(4.0, 4.1), V(2.0, 6.0),
            H(0.0, 4.2), V(2.0, 2.4), H(4.0, 4.1),
        ]),

        b'!' => (0.0, &[M(0.0, 6.0), L(0.0, 2.0), M(0.0, 0.0), L(0.0, 0.0)]),
        b'"' => (1.4, &[M(0.0, 6.0), L(0.0, 4.4), M(1.4, 6.0), L(1.4, 4.4)]),
        b'#' => (4.2, &[
            M(0.9, 0.0), L(1.6, 6.0), M(2.6, 0.0), L(3.3, 6.0), M(0.0, 2.0), L(4.0, 2.0),
            M(0.2, 4.0), L(4.2, 4.0),
        ]),
        b'$' => (4.0, &[
            M(3.8, 4.7), V(2.0, 6.0), H(0.2, 4.5), V(2.0, 3.1), H(4.0, 1.5), V(2.0, 0.0),
            H(0.0, 1.3), M(2.0, 0.0), L(2.0, 6.0),
        ]),
        b'%' => (5.0, &[
            M(0.4, 0.0), L(4.6, 6.0), M(1.1, 6.0), H(2.2, 4.8), V(1.1, 3.6), H(0.0, 4.8),
            V(1.1, 6.0), M(3.9, 2.4), H(5.0, 1.2), V(3.9, 0.0), H(2.8, 1.2), V(3.9, 2.4),
        ]),
        b'&' => (4.8, &[
            M(4.8, 0.0), L(1.1, 4.0), C([0.4, 4.8, 0.9, 6.0, 2.0, 6.0]), H(3.1, 4.9),
            C([3.1, 3.7, 0.0, 3.4, 0.0, 1.6]), V(1.8, 0.0), C([3.2, 0.0, 4.2, 1.2, 4.6, 2.6]),
        ]),
        b'\'' => (0.0, &[M(0.0, 6.0), L(0.0, 4.4)]),
        b'(' => (1.5, &[M(1.5, 6.0), C([-0.5, 4.4, -0.5, 1.6, 1.5, 0.0])]),
        b')' => (1.5, &[M(0.0, 6.0), C([2.0, 4.4, 2.0, 1.6, 0.0, 0.0])]),
        b'*' => (2.8, &[
            M(1.4, 6.0), L(1.4, 2.8), M(0.0, 5.2), L(2.8, 3.6), M(0.0, 3.6), L(2.8, 5.2),
        ]),
        b'+' => (3.6, &[M(0.0, 3.0), L(3.6, 3.0), M(1.8, 1.2), L(1.8, 4.8)]),
        b',' => (0.5, &[M(0.5, 1.0), L(0.0, 0.0)]),
        b'.' => (0.0, &[M(0.0, 0.0), L(0.0, 0.0)]),
        b'/' => (2.8, &[M(0.0, 0.0), L(2.8, 6.0)]),
        b':' => (0.0, &[M(0.0, 0.6), L(0.0, 0.6), M(0.0, 3.4), L(0.0, 3.4)]),
        b';' => (0.5, &[M(0.5, 3.4), L(0.5, 3.4), M(0.5, 1.0), L(0.0, 0.0)]),
        b'<' => (3.2, &[M(3.2, 5.0), L(0.0, 3.0), L(3.2, 1.0)]),
        b'=' => (3.6, &[M(0.0, 3.9), L(3.6, 3.9), M(0.0, 2.1), L(3.6, 2.1)]),
        b'>' => (3.2, &[M(0.0, 5.0), L(3.2, 3.0), L(0.0, 1.0)]),
        b'?' => (3.6, &[
            M(0.0, 4.5), V(1.8, 6.0), H(3.6, 4.5), C([3.6, 3.2, 1.8, 3.4, 1.8, 2.0]), M(1.8, 0.0),
            L(1.8, 0.0),
        ]),
        b'@' => (5.6, &[
            M(4.9, 0.8), C([4.3, 0.3, 3.6, 0.0, 2.8, 0.0]), H(0.0, 3.0), V(2.8, 6.0), H(5.6, 3.4),
            C([5.6, 2.2, 5.2, 1.6, 4.6, 1.6]), H(3.9, 2.5), L(3.9, 4.3), M(3.9, 3.0), V(2.7, 4.3),
            H(1.5, 3.0), V(2.7, 1.7), H(3.9, 3.0),
        ]),
        b'[' => (1.3, &[M(1.3, 6.0), L(0.0, 6.0), L(0.0, 0.0), L(1.3, 0.0)]),
        b'\\' => (2.8, &[M(0.0, 6.0), L(2.8, 0.0)]),
        b']' => (1.3, &[M(0.0, 6.0), L(1.3, 6.0), L(1.3, 0.0), L(0.0, 0.0)]),
        b'^' => (2.8, &[M(0.0, 4.2), L(1.4, 6.0), L(2.8, 4.2)]),
        b'`' => (0.8, &[M(0.0, 6.0), L(0.8, 4.8)]),
        b'{' => (1.8, &[
            M(1.8, 6.0), C([0.4, 6.0, 1.4, 3.0, 0.0, 3.0]), C([1.4, 3.0, 0.4, 0.0, 1.8, 0.0]),
        ]),
        b'|' => (0.0, &[M(0.0, 6.0), L(0.0, 0.0)]),
        b'}' => (1.8, &[
            M(0.0, 6.0), C([1.4, 6.0, 0.4, 3.0, 1.8, 3.0]), C([0.4, 3.0, 1.4, 0.0, 0.0, 0.0]),
        ]),
        b'~' => (3.6, &[M(0.0, 2.6), C([0.9, 4.4, 2.7, 1.6, 3.6, 3.4])]),
        _ => return None,
    };
    Some(Letter { width, strokes })
}

/// The words of a name (7.3.5), in capitals: cut where a small letter or a
/// figure is followed by a capital, before the last of a run of capitals that a
/// small letter follows, and at an underscore, a hyphen or a space, none of
/// which is drawn.
///
/// `None` for a name with no words, one longer than [`LONGEST_NAME`], and one
/// holding a character with no letterform, which is every one past ASCII.
pub(super) fn words(name: &[u8]) -> Option<Vec<Vec<u8>>> {
    if name.len() > LONGEST_NAME {
        return None;
    }
    let mut words: Vec<Vec<u8>> = Vec::new();
    let mut word: Vec<u8> = Vec::new();
    let mut before = None;
    for (index, &c) in name.iter().enumerate() {
        if matches!(c, b'_' | b'-' | b' ') {
            before = None;
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        let begins = c.is_ascii_uppercase()
            && match before {
                None => false,
                Some(b'a'..=b'z' | b'0'..=b'9') => true,
                Some(b'A'..=b'Z') => name.get(index + 1).is_some_and(u8::is_ascii_lowercase),
                Some(_) => false,
            };
        if begins {
            words.push(std::mem::take(&mut word));
        }
        let capital = c.to_ascii_uppercase();
        letter(capital)?;
        word.push(capital);
        before = Some(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    (!words.is_empty()).then_some(words)
}

/// How long a line of words is, from the middle of its first stroke to the
/// middle of its last.
fn length(words: &[Vec<u8>]) -> f64 {
    let word = |word: &Vec<u8>| {
        let letters: f64 = word
            .iter()
            .filter_map(|c| letter(*c))
            .map(|l| l.width)
            .sum();
        letters + LETTER_GAP * (word.len() as f64 - 1.0)
    };
    words.iter().map(word).sum::<f64>() + WORD_GAP * (words.len() as f64 - 1.0)
}

/// How long the longest of `lines` is.
fn longest(lines: &[&[Vec<u8>]]) -> f64 {
    lines.iter().map(|line| length(line)).fold(0.0, f64::max)
}

/// How many units of user space one of the grid's is when `lines` are lettered
/// as large as a box `width` by `height` lets them be.
fn scale(lines: &[&[Vec<u8>]], width: f64, height: f64) -> f64 {
    let high = LEADING * (lines.len() as f64 - 1.0) + CAP;
    (width / (longest(lines) + STROKE)).min(height / (high + STROKE))
}

/// `words` on at most `most` lines — one, two or three — so that a box `width`
/// by `height` holds them at the largest size: on the fewest lines where two
/// ways are as large, and then in the way whose longest line is shortest.
pub(super) fn arranged<'w>(
    words: &'w [Vec<u8>],
    most: usize,
    width: f64,
    height: f64,
) -> Vec<&'w [Vec<u8>]> {
    let mut best = vec![words];
    let mut largest = scale(&best, width, height);
    let mut offer = |lines: &[&'w [Vec<u8>]]| {
        let size = scale(lines, width, height);
        // Two sizes a rounding apart are one size.
        let larger = size > largest * (1.0 + 1e-9);
        let as_large = size >= largest * (1.0 - 1e-9);
        let evener = lines.len() == best.len() && longest(lines) < longest(&best) - 1e-9;
        if larger || (as_large && evener) {
            largest = size;
            best = lines.to_vec();
        }
    };
    if most >= 2 {
        for cut in 1..words.len() {
            let (above, below) = words.split_at(cut);
            offer(&[above, below]);
        }
    }
    if most >= 3 {
        for cut in 1..words.len() {
            let (above, rest) = words.split_at(cut);
            for cut in 1..rest.len() {
                let (middle, below) = rest.split_at(cut);
                offer(&[above, middle, below]);
            }
        }
    }
    best
}

/// Strokes `lines` of words centred in `within`, as large as it lets them be,
/// in the stroking colour that is set. Nothing is written for a box of no
/// size.
pub(super) fn letter_lines(lines: &[&[Vec<u8>]], within: Rect, out: &mut Vec<u8>) {
    let (width, height) = (within.x1 - within.x0, within.y1 - within.y0);
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let size = scale(lines, width, height);
    out.extend_from_slice(b"q\n");
    op(
        out,
        &[
            size,
            0.0,
            0.0,
            size,
            (within.x0 + within.x1) / 2.0,
            (within.y0 + within.y1) / 2.0,
        ],
        b"cm",
    );
    op(out, &[STROKE], b"w");
    out.extend_from_slice(b"1 J\n1 j\n");
    let mut baseline = (LEADING * (lines.len() as f64 - 1.0) + CAP) / 2.0 - CAP;
    for line in lines {
        let mut x = -length(line) / 2.0;
        for word in line.iter() {
            for letter in word.iter().filter_map(|c| letter(*c)) {
                strokes(&letter, x, baseline, out);
                x += letter.width + LETTER_GAP;
            }
            x += WORD_GAP - LETTER_GAP;
        }
        baseline -= LEADING;
    }
    out.extend_from_slice(b"S\nQ\n");
}

/// A letter's strokes, its first at `x` and its foot on `baseline`.
fn strokes(letter: &Letter, x: f64, baseline: f64, out: &mut Vec<u8>) {
    let at = |px: f64, py: f64| (x + px, baseline + py);
    let mut from = (x, baseline);
    for step in letter.strokes {
        from = match *step {
            Step::M(px, py) => {
                let to = at(px, py);
                op(out, &[to.0, to.1], b"m");
                to
            }
            Step::L(px, py) => {
                let to = at(px, py);
                op(out, &[to.0, to.1], b"l");
                to
            }
            Step::H(px, py) => {
                let to = at(px, py);
                let leave = from.0 + (to.0 - from.0) * QUARTER;
                let arrive = to.1 - (to.1 - from.1) * QUARTER;
                op(out, &[leave, from.1, to.0, arrive, to.0, to.1], b"c");
                to
            }
            Step::V(px, py) => {
                let to = at(px, py);
                let leave = from.1 + (to.1 - from.1) * QUARTER;
                let arrive = to.0 - (to.0 - from.0) * QUARTER;
                op(out, &[from.0, leave, arrive, to.1, to.0, to.1], b"c");
                to
            }
            Step::C([ax, ay, bx, by, px, py]) => {
                let (a, b, to) = (at(ax, ay), at(bx, by), at(px, py));
                op(out, &[a.0, a.1, b.0, b.1, to.0, to.1], b"c");
                to
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name's words, a space between them.
    fn read(name: &[u8]) -> Option<String> {
        let words = words(name)?;
        let words: Vec<String> = words
            .iter()
            .map(|word| String::from_utf8_lossy(word).into_owned())
            .collect();
        Some(words.join(" "))
    }

    /// The points a stroke passes through, sixteen to a curve.
    fn traced(strokes: &[Step]) -> Vec<(f64, f64)> {
        let mut points: Vec<(f64, f64)> = Vec::new();
        for step in strokes {
            let from = points.last().copied().unwrap_or_default();
            let (a, b, to) = match *step {
                Step::M(x, y) | Step::L(x, y) => {
                    points.push((x, y));
                    continue;
                }
                Step::H(x, y) => (
                    (from.0 + (x - from.0) * QUARTER, from.1),
                    (x, y - (y - from.1) * QUARTER),
                    (x, y),
                ),
                Step::V(x, y) => (
                    (from.0, from.1 + (y - from.1) * QUARTER),
                    (x - (x - from.0) * QUARTER, y),
                    (x, y),
                ),
                Step::C([ax, ay, bx, by, x, y]) => ((ax, ay), (bx, by), (x, y)),
            };
            points.extend((1..=16).map(|i| {
                let t = f64::from(i) / 16.0;
                let s = 1.0 - t;
                let mix = |p0: f64, p1: f64, p2: f64, p3: f64| {
                    s * s * s * p0 + 3.0 * s * s * t * p1 + 3.0 * s * t * t * p2 + t * t * t * p3
                };
                (mix(from.0, a.0, b.0, to.0), mix(from.1, a.1, b.1, to.1))
            }));
        }
        points
    }

    /// The words a name is cut into: the standard's fourteen stamps, and what a
    /// producer writes of its own.
    #[test]
    fn a_name_is_cut_into_its_words() {
        for (name, want) in [
            ("Approved", "APPROVED"),
            ("AsIs", "AS IS"),
            ("Confidential", "CONFIDENTIAL"),
            ("Departmental", "DEPARTMENTAL"),
            ("Draft", "DRAFT"),
            ("Experimental", "EXPERIMENTAL"),
            ("Expired", "EXPIRED"),
            ("Final", "FINAL"),
            ("ForComment", "FOR COMMENT"),
            ("ForPublicRelease", "FOR PUBLIC RELEASE"),
            ("NotApproved", "NOT APPROVED"),
            ("NotForPublicRelease", "NOT FOR PUBLIC RELEASE"),
            ("Sold", "SOLD"),
            ("TopSecret", "TOP SECRET"),
            ("SBApproved", "SB APPROVED"),
            ("Q3Report", "Q3 REPORT"),
            ("PAID", "PAID"),
            ("paid in full", "PAID IN FULL"),
            ("Not_OK--yet", "NOT OK YET"),
            ("Rev.2/B", "REV.2/B"),
        ] {
            assert_eq!(read(name.as_bytes()).as_deref(), Some(want), "/{name}");
        }
        let longest = [b'A'; LONGEST_NAME];
        assert!(read(&longest).is_some(), "Annex C's longest name");
        for name in [
            b"".as_slice(),
            b"_- ",
            "Approuv\u{e9}".as_bytes(),
            b"tab\there",
            &[b'A'; LONGEST_NAME + 1],
        ] {
            assert_eq!(read(name), None, "{name:?} is not lettered");
        }
    }

    /// Every printable character but the three that part words has a
    /// letterform, inside the width it is given and between the baseline and
    /// the cap line, and no two are alike.
    #[test]
    fn every_printable_character_has_a_letterform() {
        let mut seen: Vec<Vec<(f64, f64)>> = Vec::new();
        for c in b'!'..=b'~' {
            if c.is_ascii_lowercase() || matches!(c, b'_' | b'-') {
                assert!(letter(c).is_none(), "{:?}", c as char);
                continue;
            }
            let letter = letter(c).unwrap_or_else(|| panic!("no {:?}", c as char));
            let points = traced(letter.strokes);
            for (x, y) in &points {
                assert!(
                    (-1e-9..=letter.width + 1e-9).contains(x) && (-1e-9..=CAP + 1e-9).contains(y),
                    "{:?} leaves its place at ({x}, {y})",
                    c as char
                );
            }
            let across = points.iter().map(|p| p.0);
            let widest = across.clone().fold(f64::MIN, f64::max);
            let first = across.fold(f64::MAX, f64::min);
            assert!(
                first < 0.35 && letter.width - widest < 0.35,
                "{:?} is as wide as it says: {first} to {widest} of {}",
                c as char,
                letter.width
            );
            assert!(!seen.contains(&points), "{:?} is another's", c as char);
            seen.push(points);
        }
    }

    /// The lines are the partition that makes the letters largest, the fewest
    /// of those that are as large, and never more than were asked for.
    #[test]
    fn words_are_arranged_as_large_as_they_go() {
        let arranged = |name: &[u8], most, width, height| -> Vec<String> {
            let words = words(name).expect("a name with words");
            arranged(&words, most, width, height)
                .iter()
                .map(|line| {
                    let line: Vec<String> = line
                        .iter()
                        .map(|word| String::from_utf8_lossy(word).into_owned())
                        .collect();
                    line.join(" ")
                })
                .collect()
        };
        assert_eq!(arranged(b"Draft", 3, 10.0, 90.0), ["DRAFT"]);
        assert_eq!(arranged(b"TopSecret", 3, 200.0, 20.0), ["TOP SECRET"]);
        assert_eq!(arranged(b"TopSecret", 3, 60.0, 40.0), ["TOP", "SECRET"]);
        assert_eq!(
            arranged(b"NotForPublicRelease", 3, 160.0, 30.0),
            ["NOT FOR PUBLIC", "RELEASE"]
        );
        assert_eq!(
            arranged(b"NotForPublicRelease", 3, 60.0, 60.0),
            ["NOT FOR", "PUBLIC", "RELEASE"]
        );
        assert_eq!(
            arranged(b"NotForPublicRelease", 1, 60.0, 60.0),
            ["NOT FOR PUBLIC RELEASE"]
        );
        // As large on one line as on two or three: one.
        assert_eq!(arranged(b"AB_CD", 3, 1e9, 1.0), ["AB CD"]);
    }

    /// What is lettered fills its box one way, is centred in it, and stays in
    /// it with the thickness of its strokes.
    #[test]
    fn lettering_fills_its_box_and_stays_in_it() {
        for (name, within) in [
            (b"Hook".as_slice(), [10.0, 20.0, 210.0, 60.0]),
            (b"Hook", [10.0, 20.0, 60.0, 260.0]),
            (b"NotForPublicRelease", [-50.0, -20.0, 10.0, 25.0]),
        ] {
            let [x0, y0, x1, y1] = within;
            let words = words(name).expect("a name with words");
            let lines = arranged(&words, 3, x1 - x0, y1 - y0);
            let mut out = Vec::new();
            letter_lines(&lines, Rect { x0, y0, x1, y1 }, &mut out);
            let text = String::from_utf8(out).expect("operators are ASCII");
            let mut operators = text.lines().map(|line| {
                let mut tokens: Vec<&str> = line.split(' ').collect();
                let operator = tokens.pop().unwrap_or_default();
                let numbers: Vec<f64> = tokens.iter().filter_map(|t| t.parse().ok()).collect();
                (operator, numbers)
            });
            let (_, matrix) = operators
                .find(|(operator, _)| *operator == "cm")
                .expect("a matrix");
            let (scale, cx, cy) = (matrix[0], matrix[4], matrix[5]);
            let mut ends = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for (operator, numbers) in operators {
                if let ("m" | "l" | "c", [.., x, y]) = (operator, numbers.as_slice()) {
                    let (x, y) = (cx + scale * x, cy + scale * y);
                    ends = [
                        ends[0].min(x),
                        ends[1].min(y),
                        ends[2].max(x),
                        ends[3].max(y),
                    ];
                }
            }
            let half = scale * STROKE / 2.0;
            let (left, right) = (ends[0] - half - x0, x1 - ends[2] - half);
            let (below, above) = (ends[1] - half - y0, y1 - ends[3] - half);
            // Four decimals of a matrix over some tens of units.
            let close = |a: f64, b: f64| (a - b).abs() < 0.02;
            assert!(close(left, right) && close(below, above), "it is centred");
            assert!(left > -0.02 && below > -0.02, "it is inside the box");
            assert!(
                close(left.min(below), 0.0),
                "it is as large as goes: {left} and {below} left over"
            );
        }
        let mut out = Vec::new();
        let words = words(b"Draft").expect("a name with words");
        let nowhere = Rect {
            x0: 5.0,
            y0: 5.0,
            x1: 5.0,
            y1: 9.0,
        };
        letter_lines(&arranged(&words, 3, 0.0, 4.0), nowhere, &mut out);
        assert!(out.is_empty(), "a box of no width holds no letters");
    }
}

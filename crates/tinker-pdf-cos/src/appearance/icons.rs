//! The icons a `/Name` asks for and the standard does not draw — a text
//! annotation's (12.5.6.4 Table 172), a file attachment's (12.5.6.15 Table 184)
//! and a sound's (12.5.6.16 Table 185) — a projection's (ISO 32000-2
//! 12.5.6.24), and the marks a poster says what it plays with, each by the
//! design `docs/design/annotation-looks.md` states.
//!
//! An icon is drawn in the largest square `/Rect` has room for, in units of a
//! twenty-fourth of its side from its lower left, which are the numbers here
//! and in the design's tables.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{color_or, name_of};
use super::paint::{contrast, inset, op, trace, Step};
use Step::{C, H, L, M, V, Z};

/// The body of a text annotation's icon without a `/C`: a note's yellow.
pub(super) const NOTE: [f64; 3] = [1.0, 0.82, 0.0];
/// A file attachment's: a steel blue.
const ATTACHMENT: [f64; 3] = [0.55, 0.70, 0.86];
/// A sound's: a soft green.
const SOUND: [f64; 3] = [0.62, 0.80, 0.62];

/// How many units the square is wide and high.
pub(super) const UNITS: f64 = 24.0;

/// A picture while it is drawn, in the square's units: a body in `/C`, an
/// outline in black, and marks on the body in black or in white, whichever
/// shows on it; or all of it in one colour ([`Picture::in_one`]).
pub(super) struct Picture<'o> {
    out: &'o mut Vec<u8>,
    body: Option<[f64; 3]>,
    /// The colour a mark on the body shows in.
    mark: [f64; 3],
}

impl<'o> Picture<'o> {
    /// Begins a picture in the largest square centred in `rect`, `body` its
    /// ground. The outline is a twentieth of the square's side thick, no
    /// thinner than 0.4 of a unit of user space and no thicker than 1.5, with
    /// round joins and caps.
    pub(super) fn begin(rect: Rect, body: Option<[f64; 3]>, out: &'o mut Vec<u8>) -> Self {
        let (width, height) = (rect.x1 - rect.x0, rect.y1 - rect.y0);
        let side = width.min(height);
        let unit = side / UNITS;
        let corner = (
            rect.x0 + (width - side) / 2.0,
            rect.y0 + (height - side) / 2.0,
        );
        let matrix = [unit, 0.0, 0.0, unit, corner.0, corner.1];
        Self::on(matrix, side, body, [0.0; 3], contrast(body), out)
    }

    /// Begins a picture all of one colour, `ink`, its body filled with it where
    /// it is `filled`, in the square `matrix` carries the units to, whose side
    /// is `side`.
    pub(super) fn in_one(
        matrix: [f64; 6],
        side: f64,
        ink: [f64; 3],
        filled: bool,
        out: &'o mut Vec<u8>,
    ) -> Self {
        Self::on(matrix, side, filled.then_some(ink), ink, ink, out)
    }

    fn on(
        matrix: [f64; 6],
        side: f64,
        body: Option<[f64; 3]>,
        outline: [f64; 3],
        mark: [f64; 3],
        out: &'o mut Vec<u8>,
    ) -> Self {
        out.extend_from_slice(b"q\n");
        op(out, &matrix, b"cm");
        if let Some(body) = body {
            op(out, &body, b"rg");
        }
        op(out, &outline, b"RG");
        let unit = side / UNITS;
        op(out, &[(side / 20.0).clamp(0.4, 1.5) / unit], b"w");
        out.extend_from_slice(b"1 J\n1 j\n");
        Self { out, body, mark }
    }

    /// A closed shape: filled with the body's colour, where there is one, by
    /// the even-odd rule, and outlined.
    pub(super) fn shape(&mut self, steps: &[Step]) {
        trace(self.out, steps, (0.0, 0.0));
        let paint: &[u8] = if self.body.is_some() { b"B*\n" } else { b"S\n" };
        self.out.extend_from_slice(paint);
    }

    /// Strokes as thick as the outline and in its colour.
    fn wire(&mut self, steps: &[Step]) {
        trace(self.out, steps, (0.0, 0.0));
        self.out.extend_from_slice(b"S\n");
    }

    /// Horizontal strokes on the body, each from an x to an x at a y, as
    /// thick as the outline.
    fn rules(&mut self, rules: &[(f64, f64, f64)]) {
        op(self.out, &self.mark, b"RG");
        for &(from, to, y) in rules {
            op(self.out, &[from, y], b"m");
            op(self.out, &[to, y], b"l");
        }
        self.out.extend_from_slice(b"S\n");
    }

    /// A shape filled in the colour that shows on the body.
    fn fill(&mut self, steps: &[Step]) {
        op(self.out, &self.mark, b"rg");
        trace(self.out, steps, (0.0, 0.0));
        self.out.extend_from_slice(b"f\n");
    }

    pub(super) fn end(self) {
        self.out.extend_from_slice(b"Q\n");
    }
}

/// A box from `(x0, y0)` to `(x1, y1)` whose corners are quarter circles of
/// radius `r`.
const fn round_box(x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> [Step; 10] {
    [
        M(x0 + r, y0),
        L(x1 - r, y0),
        H(x1, y0 + r),
        L(x1, y1 - r),
        V(x1 - r, y1),
        L(x0 + r, y1),
        H(x0, y1 - r),
        L(x0, y0 + r),
        V(x0 + r, y0),
        Z,
    ]
}

/// A circle of radius `r` about `(x, y)`.
const fn disc(x: f64, y: f64, r: f64) -> [Step; 6] {
    [
        M(x + r, y),
        V(x, y + r),
        H(x - r, y),
        V(x, y - r),
        H(x + r, y),
        Z,
    ]
}

/// An outline with a circular hole in it, for the even-odd rule.
fn holed(outline: &[Step], hole: [Step; 6]) -> Vec<Step> {
    let mut steps = outline.to_vec();
    steps.extend(hole);
    steps
}

/// The sheet two of a text annotation's icons are drawn on.
const SHEET: [Step; 5] = [M(2.0, 2.0), L(22.0, 2.0), L(22.0, 22.0), L(2.0, 22.0), Z];

/// A pilcrow `height` high standing at `(x, y)`, its lower left, in sixteenths
/// of its height: a bowl of radius 3.5 about (3.5, 12.5), on the left of the
/// first of two stems from 3.5 to 4.5 and from 7.5 to 8.5, and a bar from 3.5
/// to 9.5 along their heads. One path, for the non-zero rule.
pub(super) fn pilcrow(x: f64, y: f64, height: f64) -> [Step; 14] {
    let at = |px: f64, py: f64| (x + px * height / 16.0, y + py * height / 16.0);
    let line = |px, py| {
        let (x, y) = at(px, py);
        L(x, y)
    };
    let start = at(3.5, 16.0);
    let bowl = (at(0.0, 12.5), at(3.5, 9.0));
    [
        M(start.0, start.1),
        H(bowl.0 .0, bowl.0 .1),
        V(bowl.1 .0, bowl.1 .1),
        line(3.5, 0.0),
        line(4.5, 0.0),
        line(4.5, 15.0),
        line(7.5, 15.0),
        line(7.5, 0.0),
        line(8.5, 0.0),
        line(8.5, 15.0),
        line(9.5, 15.0),
        line(9.5, 16.0),
        line(3.5, 16.0),
        Z,
    ]
}

/// How wide a [`pilcrow`] is of its height.
pub(super) const PILCROW_WIDTH: f64 = 9.5 / 16.0;

/// A text annotation's icon (12.5.6.4 Table 172): the seven the table names,
/// and the note for any other and for none.
pub(super) fn text(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let body = color_or(doc, annotation, NOTE).ok()?;
    let name = name_of(doc, annotation, b"Name").ok()?;
    let draw: fn(&mut Picture<'_>) = match name.as_deref() {
        Some(b"Comment") => |icon| {
            icon.shape(&[
                M(5.0, 7.0),
                L(7.0, 7.0),
                L(7.0, 2.5),
                L(11.0, 7.0),
                L(19.0, 7.0),
                H(22.0, 10.0),
                L(22.0, 18.0),
                V(19.0, 21.0),
                L(5.0, 21.0),
                H(2.0, 18.0),
                L(2.0, 10.0),
                V(5.0, 7.0),
                Z,
            ]);
            icon.rules(&[(6.0, 18.0, 16.0), (6.0, 14.0, 12.0)]);
        },
        Some(b"Key") => |icon| {
            // The bow meets the blade a unit either side of its middle, so
            // two of its arcs are of 78.46 degrees.
            let outline = [
                M(12.399, 13.0),
                C([11.9238, 15.3278, 9.8758, 17.0, 7.5, 17.0]),
                H(2.5, 12.0),
                V(7.5, 7.0),
                C([9.8758, 7.0, 11.9238, 8.6722, 12.399, 11.0]),
                L(16.5, 11.0),
                L(16.5, 8.0),
                L(18.0, 8.0),
                L(18.0, 11.0),
                L(19.5, 11.0),
                L(19.5, 8.0),
                L(21.0, 8.0),
                L(21.0, 11.0),
                L(22.0, 11.0),
                L(22.0, 13.0),
                Z,
            ];
            icon.shape(&holed(&outline, disc(7.5, 12.0, 2.0)));
        },
        Some(b"Help") => |icon| {
            icon.shape(&disc(12.0, 12.0, 10.0));
            op(icon.out, &icon.mark, b"RG");
            op(icon.out, &[2.0], b"w");
            icon.wire(&[
                M(8.5, 15.5),
                V(12.0, 19.0),
                H(15.5, 15.5),
                C([15.5, 12.9, 12.0, 12.7, 12.0, 9.5]),
                M(12.0, 6.0),
                L(12.0, 6.0),
            ]);
        },
        Some(b"NewParagraph") => |icon| {
            icon.shape(&SHEET);
            icon.rules(&[
                (5.0, 19.0, 18.5),
                (5.0, 13.0, 15.0),
                (11.0, 19.0, 9.5),
                (5.0, 19.0, 5.0),
            ]);
            icon.fill(&[M(5.0, 11.5), L(9.0, 9.5), L(5.0, 7.5), Z]);
        },
        Some(b"Paragraph") => |icon| {
            icon.shape(&SHEET);
            let left = 12.0 - 14.0 * PILCROW_WIDTH / 2.0;
            icon.fill(&pilcrow(left, 5.0, 14.0));
        },
        Some(b"Insert") => |icon| {
            icon.shape(&[
                M(12.0, 21.0),
                L(22.0, 3.0),
                L(16.5, 3.0),
                L(12.0, 11.5),
                L(7.5, 3.0),
                L(2.0, 3.0),
                Z,
            ]);
        },
        _ => return note(body, rect, out),
    };
    let mut icon = Picture::begin(rect, body, out);
    draw(&mut icon);
    icon.end();
    Some(())
}

/// The sticky note, which fills `/Rect` whatever its shape: a sheet with two
/// ruled lines.
fn note(body: Option<[f64; 3]>, rect: Rect, out: &mut Vec<u8>) -> Option<()> {
    let page = inset(rect, 1.0);
    let (w, h) = (page.x1 - page.x0, page.y1 - page.y0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }

    if let Some(body) = body {
        op(out, &body, b"rg");
    }
    op(out, &[0.0, 0.0, 0.0], b"RG");
    op(out, &[(h * 0.05).clamp(0.4, 1.5)], b"w");
    op(out, &[page.x0, page.y0, w, h], b"re");
    out.extend_from_slice(if body.is_some() { b"B\n" } else { b"S\n" });

    for fraction in [0.35, 0.6] {
        let y = page.y0 + h * fraction;
        op(out, &[page.x0 + w * 0.2, y], b"m");
        op(out, &[page.x1 - w * 0.2, y], b"l");
    }
    out.extend_from_slice(b"S\n");
    Some(())
}

/// A file attachment's icon (12.5.6.15 Table 184): the four the table names,
/// and the push pin for any other and for none.
pub(super) fn attachment(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let body = color_or(doc, annotation, ATTACHMENT).ok()?;
    let name = name_of(doc, annotation, b"Name").ok()?;
    let mut icon = Picture::begin(rect, body, out);
    match name.as_deref() {
        Some(b"Graph") => {
            for (x, top) in [(5.5, 8.0), (10.5, 13.0), (15.5, 18.0)] {
                icon.shape(&[M(x, 3.0), L(x + 4.0, 3.0), L(x + 4.0, top), L(x, top), Z]);
            }
            icon.wire(&[M(3.0, 21.0), L(3.0, 3.0), L(21.0, 3.0)]);
        }
        Some(b"Paperclip") => {
            let wire = [
                M(14.0, 15.5),
                L(14.0, 8.0),
                V(11.5, 5.5),
                H(9.0, 8.0),
                L(9.0, 17.0),
                V(13.0, 21.0),
                H(17.0, 17.0),
                L(17.0, 7.0),
                V(11.5, 1.5),
                H(6.0, 7.0),
                L(6.0, 15.0),
            ];
            op(icon.out, &[2.6], b"w");
            icon.wire(&wire);
            if let Some(body) = body {
                op(icon.out, &body, b"RG");
                op(icon.out, &[1.2], b"w");
                icon.wire(&wire);
            }
        }
        Some(b"Tag") => {
            let label = [
                M(2.0, 12.0),
                L(8.0, 5.0),
                L(22.0, 5.0),
                L(22.0, 19.0),
                L(8.0, 19.0),
                Z,
            ];
            icon.shape(&holed(&label, disc(7.5, 12.0, 1.6)));
            icon.rules(&[(12.0, 19.0, 14.0), (12.0, 19.0, 10.0)]);
        }
        _ => {
            icon.wire(&[M(12.0, 9.0), L(12.0, 1.5)]);
            icon.shape(&[M(9.5, 11.5), L(14.5, 11.5), L(15.5, 19.0), L(8.5, 19.0), Z]);
            icon.shape(&round_box(5.0, 9.0, 19.0, 11.5, 1.0));
            icon.shape(&round_box(6.5, 19.0, 17.5, 22.0, 1.0));
        }
    }
    icon.end();
    Some(())
}

/// A sound's icon (12.5.6.16 Table 185): the two the table names, and the
/// speaker for any other and for none.
pub(super) fn sound(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let body = color_or(doc, annotation, SOUND).ok()?;
    let name = name_of(doc, annotation, b"Name").ok()?;
    let mut icon = Picture::begin(rect, body, out);
    match name.as_deref() {
        Some(b"Mic") => {
            icon.shape(&round_box(8.5, 10.0, 15.5, 22.0, 3.5));
            icon.wire(&[
                M(5.0, 13.0),
                V(12.0, 6.0),
                H(19.0, 13.0),
                M(12.0, 6.0),
                L(12.0, 2.5),
                M(8.0, 2.5),
                L(16.0, 2.5),
            ]);
        }
        _ => speaker(&mut icon),
    }
    icon.end();
    Some(())
}

/// A loudspeaker: a cone, and two quarter circles about the middle of its
/// mouth, of radius four and eight.
pub(super) fn speaker(icon: &mut Picture<'_>) {
    icon.shape(&[
        M(2.0, 9.0),
        L(7.0, 9.0),
        L(13.0, 3.5),
        L(13.0, 20.5),
        L(7.0, 15.0),
        L(2.0, 15.0),
        Z,
    ]);
    icon.wire(&[
        M(15.8284, 9.1716),
        C([17.3905, 10.7337, 17.3905, 13.2663, 15.8284, 14.8284]),
        M(18.6569, 6.3431),
        C([21.7811, 9.4673, 21.7811, 14.5327, 18.6569, 17.6569]),
    ]);
}

/// A projection's icon (ISO 32000-2 12.5.6.24): a cube over a dimension line.
pub(super) fn projection(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let body = color_or(doc, annotation, NOTE).ok()?;
    let mut icon = Picture::begin(rect, body, out);
    icon.wire(&[
        M(5.0, 2.5),
        L(19.0, 2.5),
        M(5.0, 1.0),
        L(5.0, 4.0),
        M(19.0, 1.0),
        L(19.0, 4.0),
    ]);
    cube(&mut icon, 0.0);
    icon.end();
    Some(())
}

/// A cube seen on its corner, `down` units below where the projection's icon
/// has it: its outline, and the three edges that meet at its near corner.
pub(super) fn cube(icon: &mut Picture<'_>, down: f64) {
    icon.shape(&[
        M(12.0, 22.0 - down),
        L(19.0, 18.0 - down),
        L(19.0, 10.0 - down),
        L(12.0, 6.0 - down),
        L(5.0, 10.0 - down),
        L(5.0, 18.0 - down),
        Z,
    ]);
    op(icon.out, &icon.mark, b"RG");
    icon.wire(&[
        M(5.0, 18.0 - down),
        L(12.0, 14.0 - down),
        L(19.0, 18.0 - down),
        M(12.0, 14.0 - down),
        L(12.0, 6.0 - down),
    ]);
}

/// What plays: a triangle in a ring.
pub(super) fn play(icon: &mut Picture<'_>) {
    icon.shape(&disc(12.0, 12.0, 10.0));
    icon.fill(&[M(8.5, 6.0), L(8.5, 18.0), L(18.5, 12.0), Z]);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, form_doc};
    use super::*;

    const NAMES: [(&str, &[&str]); 3] = [
        (
            "Text",
            &[
                "Note",
                "Comment",
                "Key",
                "Help",
                "NewParagraph",
                "Paragraph",
                "Insert",
            ],
        ),
        ("FileAttachment", &["PushPin", "Paperclip", "Graph", "Tag"]),
        ("Sound", &["Speaker", "Mic"]),
    ];

    fn icon(subtype: &str, entries: &str) -> Option<String> {
        let doc = form_doc("", &[]);
        let rect = "/Rect [100 200 160 224]";
        content_of(&doc, &format!("<< /Subtype /{subtype} {rect} {entries} >>"))
    }

    /// Tables 172, 184 and 185: each name they list has an icon of its own,
    /// none and any other is the default, and an entry that is not what its
    /// table says is no icon.
    #[test]
    fn a_name_picks_its_icon_and_any_other_the_default() {
        for (subtype, names) in NAMES {
            let drawn: Vec<String> = names
                .iter()
                .map(|name| icon(subtype, &format!("/Name /{name}")).expect("it is drawn"))
                .collect();
            for (index, content) in drawn.iter().enumerate() {
                assert!(
                    !drawn[..index].contains(content),
                    "/{subtype} /{} is an icon of its own",
                    names[index]
                );
            }
            let default = drawn.first().cloned();
            assert_eq!(icon(subtype, ""), default, "/{subtype} with no /Name");
            assert_eq!(icon(subtype, "/Name /Unlisted"), default, "/{subtype}");
            for malformed in ["/Name (Key)", "/C [1 0]", "/C /Red", "/CA (1)"] {
                assert_eq!(icon(subtype, malformed), None, "/{subtype} {malformed}");
            }
        }
    }

    /// A picture's numbers are the square's units: 24 to its side, centred in
    /// `/Rect`, and every point of every icon inside it with the outline's
    /// thickness to spare.
    #[test]
    fn an_icon_stays_in_its_square() {
        for (subtype, names) in NAMES {
            for name in names.iter().filter(|name| **name != "Note") {
                let content = icon(subtype, &format!("/Name /{name}")).expect("it is drawn");
                let mut lines = content.lines();
                assert_eq!(lines.next(), Some("q"), "/{name}");
                assert_eq!(lines.next(), Some("1 0 0 1 118 200 cm"), "/{name}");
                assert_eq!(content.lines().last(), Some("Q"), "/{name}");
                for line in lines {
                    let mut tokens: Vec<&str> = line.split(' ').collect();
                    if !matches!(tokens.pop(), Some("m" | "l" | "c")) {
                        continue;
                    }
                    for token in tokens {
                        let value: f64 = token.parse().expect("a number");
                        assert!((1.4..=22.6).contains(&value), "/{name}: {line}");
                    }
                }
            }
        }
    }

    /// Marks show on the body whichever its colour is, and an empty `/C` fills
    /// nothing.
    #[test]
    fn marks_show_on_the_body() {
        let drawn = |entries: &str| icon("Text", entries).expect("it is drawn");
        let comment = |colour: &str| drawn(&format!("/Name /Comment {colour}"));
        assert!(comment("").contains("\n1 0.82 0 rg\n"));
        assert!(comment("").ends_with("0 0 0 RG\n6 16 m\n18 16 l\n6 12 m\n14 12 l\nS\nQ\n"));
        assert!(comment("/C [0 0 0.5]").contains("1 1 1 RG\n6 16 m\n"));
        let clear = comment("/C []");
        assert!(!clear.contains("rg\n") && !clear.contains("B*"), "{clear}");
        assert!(clear.contains("0 0 0 RG\n6 16 m\n"));
        // The note fills /Rect, a unit in from each side.
        assert!(drawn("/C []").contains("\n101 201 58 22 re\nS\n"));
    }

    /// A projection is a cube over a dimension line, its near edges in the
    /// colour that shows on its body.
    #[test]
    fn a_projection_is_a_cube_and_a_dimension() {
        let light = icon("Projection", "").expect("it is drawn");
        assert!(light.starts_with("q\n1 0 0 1 118 200 cm\n1 0.82 0 rg\n0 0 0 RG\n1.2 w\n"));
        assert!(light.contains("\n5 2.5 m\n19 2.5 l\n5 1 m\n5 4 l\n19 1 m\n19 4 l\nS\n12 22 m\n"));
        assert!(light.contains("h\nB*\n0 0 0 RG\n5 18 m\n12 14 l\n19 18 l\n12 14 m\n12 6 l\nS\n"));
        let dark = icon("Projection", "/C [0 0 0.5]").expect("it is drawn");
        assert!(dark.contains("h\nB*\n1 1 1 RG\n5 18 m\n"));
        assert_eq!(icon("Projection", "/C [1 0]"), None);
    }

    /// The pilcrow is as high as asked and nine and a half sixteenths of that
    /// wide.
    #[test]
    fn a_pilcrow_keeps_to_its_box() {
        let mut out = Vec::new();
        trace(&mut out, &pilcrow(10.0, 20.0, 32.0), (0.0, 0.0));
        let text = String::from_utf8(out).expect("operators are ASCII");
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for line in text.lines() {
            let numbers: Vec<f64> = line.split(' ').filter_map(|t| t.parse().ok()).collect();
            for pair in numbers.chunks_exact(2) {
                xs.push(pair[0]);
                ys.push(pair[1]);
            }
        }
        let ends = |v: &[f64]| {
            (
                v.iter().copied().fold(f64::MAX, f64::min),
                v.iter().copied().fold(f64::MIN, f64::max),
            )
        };
        assert_eq!(ends(&xs), (10.0, 10.0 + 32.0 * PILCROW_WIDTH));
        assert_eq!(ends(&ys), (20.0, 52.0));
    }
}

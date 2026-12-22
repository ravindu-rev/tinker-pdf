//! A printer's mark (12.5.6.20, 14.11.3), by the design
//! `docs/design/annotation-looks.md` states: ink on the sheet for the press, in
//! every colorant or in the process ones, whatever the annotation's `/C`.

use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::name_of;
use super::lettering::{letter_lines, words};
use super::paint::{boxed, circle, op};
use super::Look;

/// The patches of a colour bar, in cyan, magenta, yellow and black: each
/// process colour, each pair of the first three and all of them, and three
/// tints of black.
const PATCHES: [[f64; 4]; 11] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
    [0.0, 1.0, 1.0, 0.0],
    [1.0, 0.0, 1.0, 0.0],
    [1.0, 1.0, 0.0, 0.0],
    [1.0, 1.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 0.75],
    [0.0, 0.0, 0.0, 0.5],
    [0.0, 0.0, 0.0, 0.25],
];

/// The mark `/MN` names: `ColorBar`, `RegistrationTarget`, which is also what
/// one with no `/MN` is, or any other name's words, lettered.
///
/// `None` for a name that is not lettered ([`words`]).
pub(super) fn mark(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let name = name_of(doc, annotation, b"MN").ok()?;
    match name.as_deref() {
        Some(b"ColorBar") => color_bar(rect, &mut look.out),
        None | Some(b"RegistrationTarget") => {
            in_every_ink(doc, look);
            target(rect, &mut look.out);
        }
        Some(name) => {
            let words = words(name)?;
            in_every_ink(doc, look);
            letter_lines(&[words.as_slice()], rect, &mut look.out);
        }
    }
    Some(())
}

/// Selects the `All` colorant for what is stroked (8.6.6.4): ink on every plate
/// there is.
fn in_every_ink(doc: &dyn Resolve, look: &mut Look) {
    let mut tint = Dict::new();
    let numbers = |values: &[i64]| Object::Array(values.iter().copied().map(Object::Int).collect());
    for (key, value) in [
        (&b"FunctionType"[..], Object::Int(2)),
        (b"Domain", numbers(&[0, 1])),
        (b"C0", numbers(&[0; 4])),
        (b"C1", numbers(&[1; 4])),
        (b"N", Object::Int(1)),
    ] {
        tint.insert(doc.intern(key), value);
    }
    let name = |name: &[u8]| Object::Name(doc.intern(name));
    let space = vec![
        name(b"Separation"),
        name(b"All"),
        name(b"DeviceCMYK"),
        Object::Dict(tint),
    ];
    look.out.extend_from_slice(b"/All CS\n");
    op(&mut look.out, &[1.0], b"SCN");
    look.resource(b"ColorSpace", b"All", Object::Array(space));
}

/// A registration target: a ring of a third of the square about its centre, and
/// a cross through that from edge to edge.
fn target(rect: Rect, out: &mut Vec<u8>) {
    let side = (rect.x1 - rect.x0).min(rect.y1 - rect.y0);
    let (cx, cy) = ((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0);
    op(out, &[(side / 100.0).max(0.25)], b"w");
    circle(out, cx, cy, side / 3.0);
    let reach = side / 2.0;
    op(out, &[cx - reach, cy], b"m");
    op(out, &[cx + reach, cy], b"l");
    op(out, &[cx, cy - reach], b"m");
    op(out, &[cx, cy + reach], b"l");
    out.extend_from_slice(b"S\n");
}

/// A colour bar: [`PATCHES`], equal, along the longer side of `rect`, from its
/// left or from its top.
fn color_bar(rect: Rect, out: &mut Vec<u8>) {
    let (width, height) = (rect.x1 - rect.x0, rect.y1 - rect.y0);
    let count = PATCHES.len() as f64;
    for (index, ink) in PATCHES.iter().enumerate() {
        let (from, to) = (index as f64 / count, (index as f64 + 1.0) / count);
        op(out, ink, b"k");
        let patch = if width >= height {
            Rect {
                x0: rect.x0 + width * from,
                x1: rect.x0 + width * to,
                ..rect
            }
        } else {
            Rect {
                y0: rect.y1 - height * to,
                y1: rect.y1 - height * from,
                ..rect
            }
        };
        boxed(out, patch);
        out.extend_from_slice(b"f\n");
    }
}

#[cfg(test)]
mod tests {
    use super::super::synthesize;
    use super::super::tests::{content_of, form_doc, parsed};

    fn mark(rect: &str, entries: &str) -> Option<String> {
        let doc = form_doc("", &[]);
        content_of(
            &doc,
            &format!("<< /Subtype /PrinterMark /Rect [{rect}] {entries} >>"),
        )
    }

    /// A registration target is a ring a third of the square across from its
    /// centre and a cross, in every colorant and in no `/C`.
    #[test]
    fn a_target_is_a_ring_and_a_cross_in_every_ink() {
        let target = mark("0 0 60 30", "/MN /RegistrationTarget").expect("drawn");
        assert!(target.starts_with("/All CS\n1 SCN\n0.3 w\n20 15 m\n"));
        assert!(target.ends_with("h\n15 15 m\n45 15 l\n30 0 m\n30 30 l\nS\n"));
        assert_eq!(mark("0 0 60 30", "/C [1 0 0]"), Some(target));
        let small = mark("0 0 10 10", "").expect("drawn");
        assert!(small.contains("\n0.25 w\n"), "no thinner than that");

        let doc = form_doc("", &[]);
        let dict = parsed(&doc, "<< /Subtype /PrinterMark /Rect [0 0 9 9] >>");
        let form = synthesize(&doc, &dict).expect("drawn").form;
        let mut written = Vec::new();
        let resources = form
            .dict
            .get(crate::name::Name::RESOURCES)
            .expect("its resources");
        crate::write::write_object(&mut written, resources, doc.names_table());
        let written = String::from_utf8(written).expect("ASCII");
        for part in [
            "/All",
            "/Separation",
            "/DeviceCMYK",
            "/C0 [0 0 0 0]",
            "/C1 [1 1 1 1]",
        ] {
            assert!(written.contains(part), "{part} in {written}");
        }
    }

    /// Eleven equal patches along the longer side, from the left or the top.
    #[test]
    fn a_colour_bar_is_eleven_patches() {
        let across = mark("10 10 120 20", "/MN /ColorBar").expect("drawn");
        let lines: Vec<&str> = across.lines().collect();
        assert_eq!(lines.len(), 33);
        assert_eq!(lines[..3], ["1 0 0 0 k", "10 10 10 10 re", "f"]);
        assert_eq!(lines[30..], ["0 0 0 0.25 k", "110 10 10 10 re", "f"]);
        let down = mark("10 10 20 120", "/MN /ColorBar").expect("drawn");
        assert!(down.starts_with("1 0 0 0 k\n10 110 10 10 re\nf\n"));
        assert!(down.ends_with("0 0 0 0.25 k\n10 10 10 10 re\nf\n"));
    }

    /// Any other name is its words, and one that cannot be lettered nothing.
    #[test]
    fn another_mark_is_lettered() {
        let lettered = mark("0 0 200 20", "/MN /CropMarks").expect("drawn");
        assert!(lettered.starts_with("/All CS\n1 SCN\nq\n"));
        assert_ne!(mark("0 0 200 20", "/MN /BleedMarks"), Some(lettered));
        for refused in ["/MN /Caf#C3#A9", "/MN (ColorBar)", "/MN /-"] {
            assert_eq!(mark("0 0 200 20", refused), None, "{refused}");
        }
    }
}

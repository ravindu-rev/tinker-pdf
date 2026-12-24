//! What a redaction draws where it has taken something out.

use std::collections::HashSet;

use tinker_pdf_content::write_number;
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, Rect, Resolve};

use super::Redaction;
use crate::stamps::is_marked;

/// The operators that paint the rectangles of `areas` that are marked black, as far as
/// the page's `media` box goes; `None` where none is there to be seen.
///
/// An artifact (14.8.2.2): no part of what the page says, which a tagged document tells
/// apart from what it does.
pub(super) fn blacked(areas: &[Redaction], media: Rect) -> Option<Vec<u8>> {
    let marked = areas.iter().filter(|area| area.mark);
    let shown = marked.filter_map(|area| area.rect().intersect(&media));
    let mut rectangles = Vec::new();
    for Rect { x0, y0, x1, y1 } in shown {
        for number in [x0, y0, x1 - x0, y1 - y0] {
            write_number(&mut rectangles, number);
            rectangles.push(b' ');
        }
        rectangles.extend_from_slice(b"re f\n");
    }
    if rectangles.is_empty() {
        return None;
    }
    let mut out = b"/Artifact BMC\nq 0 g\n".to_vec();
    out.append(&mut rectangles);
    out.extend_from_slice(b"Q\nEMC\n");
    Some(out)
}

/// The operators that draw `forms` over a page, by the names that `resources` has for them
/// from then on: `Rd` and the number of its object, longer where that is taken.
///
/// What they say the page says, and in a document that marks its content each is an artifact,
/// as everything there is that is in no element of its structure (14.8.2.2).
pub(super) fn drawn_by_name(
    editor: &DocumentEditor,
    resources: &mut Dict,
    forms: &[ObjRef],
) -> Vec<u8> {
    let key = editor.intern(b"XObject");
    let table = Resolve::resolve_key(editor, resources, key);
    let mut table = table.as_dict().cloned().unwrap_or_default();
    let taken: HashSet<Name> = table.iter().map(|(name, _)| *name).collect();
    let (opening, closing) = match is_marked(editor) {
        true => ("/Artifact BMC\n", "EMC\n"),
        false => ("", ""),
    };
    let mut out = Vec::new();
    for form in forms {
        let mut name = format!("Rd{}", form.num);
        while taken.contains(&editor.intern(name.as_bytes())) {
            name.push('x');
        }
        table.insert(editor.intern(name.as_bytes()), Object::Ref(*form));
        out.extend_from_slice(format!("{opening}/{name} Do\n{closing}").as_bytes());
    }
    resources.insert(key, Object::Dict(table));
    out
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::{ink_in, open, redact, render};
    use super::*;

    /// A page 200 by 200 whose content is `content`, with a font, a state that paints
    /// nothing and a layer that is off.
    fn page(content: &str) -> Vec<u8> {
        format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] /D << /OFF [6 0 R] >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources <<\n\
/Font << /F0 5 0 R >> /ExtGState << /None << /ca 0 >> >> /Properties << /Off 6 0 R >> >> >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
6 0 obj\n<< /Type /OCG /Name (Off) >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
            content.len()
        )
        .into_bytes()
    }

    fn marked(x0: f64, y0: f64, x1: f64, y1: f64) -> Redaction {
        Redaction {
            area: Rect { x0, y0, x1, y1 },
            mark: true,
        }
    }

    /// The marks stand where the rectangles do and nowhere else, whatever the page's
    /// content leaves behind it: a space of its own, a clip, a state in which nothing
    /// shows, a save, a text object, a layer that is off, a path that nothing painted, and
    /// a `Q` too many.
    #[test]
    fn marks_are_drawn_whatever_the_content_leaves_behind() {
        let areas = [
            marked(20.0, 20.0, 60.0, 40.0),
            marked(120.0, 150.0, 100.0, 180.0),
        ];
        let contents = [
            "",
            "3 0 0 3 50 0 cm",
            "0 0 5 5 re W n",
            "/None gs",
            "q 3 0 0 3 50 0 cm",
            "3 0 0 3 50 0 cm q",
            "BT /F0 12 Tf 7 Tr 300 300 Td (x) Tj",
            "/OC /Off BDC",
            "0 0 m 200 0 l 200 200 l",
            "0 0 5 5 re W",
            "q Q Q 3 0 0 3 50 0 cm",
            "0 0 5 5 re W n Q Q q",
        ];
        for content in contents {
            let (bytes, _) = redact(open(page(content)), &areas);
            let bitmap = render(bytes);
            let ink = |area: Rect| ink_in(&bitmap, 200.0, area);
            assert_eq!(ink(areas[0].rect()), 40 * 20, "{content:?}");
            assert_eq!(ink(areas[1].rect()), 20 * 30, "{content:?}");
            let page = marked(0.0, 0.0, 200.0, 200.0);
            assert_eq!(ink(page.rect()), 40 * 20 + 20 * 30, "{content:?}");
        }
    }

    /// A rectangle that has no end is marked to the end of the page, and one outside the
    /// page draws nothing.
    #[test]
    fn a_mark_goes_as_far_as_the_page_does() {
        let media = Rect {
            x0: 0.0,
            y0: 10.0,
            x1: 200.0,
            y1: 300.0,
        };
        let text = |area: Redaction| {
            let drawn = blacked(&[area], media)?;
            let text = String::from_utf8(drawn).expect("text");
            let line = text.lines().find(|line| line.ends_with("re f"));
            Some(line.expect("a rectangle").to_owned())
        };
        let endless = marked(f64::NEG_INFINITY, 20.0, f64::INFINITY, 40.5);
        assert_eq!(text(endless).as_deref(), Some("0 20 200 20.5 re f"));
        let unstated = marked(f64::NAN, 40.0, 5.0, 20.0);
        assert_eq!(text(unstated).as_deref(), Some("0 20 200 20 re f"));
        assert_eq!(text(marked(0.0, 0.0, 200.0, 5.0)), None);
        let unmarked = Redaction {
            mark: false,
            ..endless
        };
        assert_eq!(text(unmarked), None);
    }
}

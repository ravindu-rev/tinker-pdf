//! A pop-up's window (12.5.6.14), by the design
//! `docs/design/annotation-looks.md` states.
//!
//! The clause has a pop-up "have no appearance stream", so this is a form for
//! whoever shows one open and never an `/AP`
//! ([`crate::edit::DocumentEditor::add_popup_window`]).

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::text_string::parse_date;

use super::entries::{color_or, name_of, text_in};
use super::icons::NOTE;
use super::paint::{boxed, contrast, inset, op};
use super::rich::RichText;
use super::text::{paragraphs, style_of, Quadding, Setting, CAPITAL, RISE};
use super::typeface::Text;
use super::Look;

/// How high the title bar is, in units of user space, where the window is
/// three times as high.
const BAR: f64 = 16.0;
/// How high the bar's text is, in bars.
const TITLE: f64 = 0.6;
/// How high the note's text is.
const TEXT: f64 = 9.0;
/// How far text stands in from the sides of the window, and from the bar.
const MARGIN: f64 = 4.0;

/// The window: the title bar in `/C` with `/T` at its left and `/M` at its
/// right, and `/Contents` under it, each the parent's (Table 183). `/RC`, which
/// "shall be displayed in the pop-up window" (Table 170), is there in its place,
/// where it is one that can be set.
///
/// `None` for an entry that is malformed, and for text the face has no
/// character for.
pub(super) fn window(doc: &dyn Resolve, popup: &Dict, rect: Rect, look: &mut Look) -> Option<()> {
    let parent = parent_of(doc, popup);
    let note = parent.as_ref().unwrap_or(popup);
    let text = |key: &[u8]| text_in(doc, note, key).map(Option::unwrap_or_default);
    let (title, modified) = (text(b"T").ok()?, text(b"M").ok()?);
    let (contents, date) = (text(b"Contents").ok()?, shown_date(&modified));
    let ground = color_or(doc, note, NOTE).ok()?.unwrap_or([1.0; 3]);
    let face = style_of(doc, popup)?.face;
    let one = |text: &str| face.text(paragraphs(text).next().unwrap_or(""));
    let (title, date) = (one(&title)?, one(&date)?);

    let bar = BAR.min((rect.y1 - rect.y0) / 3.0);
    let foot = rect.y1 - bar;
    let out = &mut look.out;
    op(out, &[1.0; 3], b"rg");
    boxed(out, rect);
    out.extend_from_slice(b"f\n");
    op(out, &ground, b"rg");
    boxed(out, Rect { y0: foot, ..rect });
    out.extend_from_slice(b"f\n");
    op(out, &ground.map(|c| c / 2.0), b"RG");
    op(out, &[1.0], b"w");
    boxed(out, inset(rect, 0.5));
    // The line under the bar is the bar's own lowest unit.
    op(out, &[rect.x0, foot + 0.5], b"m");
    op(out, &[rect.x1, foot + 0.5], b"l");
    out.extend_from_slice(b"S\n");

    // The bar's one line: its capitals stand in the middle of the bar.
    let size = TITLE * bar;
    let baseline = foot + (bar - CAPITAL * size) / 2.0;
    let line = Rect {
        x0: rect.x0 + MARGIN,
        y0: foot,
        x1: rect.x1 - MARGIN,
        y1: baseline + RISE * size,
    };
    let long = |text: &Text| face.line(text, size).map_or(0.0, |line| line.length);
    let (titled, dated) = (long(&title), long(&date));
    let both = if titled > 0.0 {
        titled + size + dated
    } else {
        dated
    };
    if line.x1 > line.x0 {
        out.extend_from_slice(b"q\n");
        boxed(out, line);
        out.extend_from_slice(b"W n\n");
        let mut write = |text: &Text, quadding: Quadding| {
            let setting = Setting {
                face: &face,
                size,
                color: contrast(Some(ground)),
                quadding,
            };
            if let Some(shown) = face.line(text, size).filter(|shown| !shown.text.is_empty()) {
                setting.write(out, line, |each| {
                    each(&shown);
                });
            }
        };
        write(&title, Quadding::Left);
        if both <= line.x1 - line.x0 {
            write(&date, Quadding::Right);
        }
        out.extend_from_slice(b"Q\n");
    }

    let sheet = Rect {
        y1: foot,
        ..inset(rect, 1.0)
    };
    let frame = Rect {
        x0: rect.x0 + MARGIN,
        y0: sheet.y0,
        x1: rect.x1 - MARGIN,
        y1: foot - MARGIN,
    };
    let has_room = frame.x1 > frame.x0 && frame.y1 > frame.y0;
    let setting = Setting {
        face: &face,
        size: TEXT,
        color: [0.0; 3],
        quadding: Quadding::Left,
    };
    let rich = RichText::of(doc, note, b"RC").filter(|rich| !rich.is_plain(&contents, ""));
    let rich = rich.filter(|_| has_room);
    let set = rich.and_then(|rich| rich.in_a_box(&contents, &setting, frame, &mut look.objects));
    if let Some(set) = set {
        set.write_apart(doc, frame, look);
        return face.finish(look);
    }
    let note = face.text(&contents)?;
    if !contents.is_empty() && has_room {
        let out = &mut look.out;
        out.extend_from_slice(b"q\n");
        boxed(out, sheet);
        out.extend_from_slice(b"W n\n");
        setting.write(out, frame, |each| {
            face.wrap(&note, TEXT, frame.x1 - frame.x0, each);
        });
        out.extend_from_slice(b"Q\n");
    }
    face.finish(look)
}

/// The markup annotation a pop-up belongs to, its `/Parent` (Table 183), whose
/// text and colour are the window's. A pop-up is no pop-up's parent.
fn parent_of(doc: &dyn Resolve, popup: &Dict) -> Option<Dict> {
    let parent = doc
        .resolve_key(popup, doc.intern(b"Parent"))
        .as_dict()?
        .clone();
    let is_popup = name_of(doc, &parent, b"Subtype") == Ok(Some(b"Popup".to_vec()));
    (!is_popup).then_some(parent)
}

/// A modification date as the window writes it: a date string (7.9.4) as
/// `2026-01-31 09:30`, as far as it goes, in its own time zone, and anything
/// else as it stands, which 12.5.2 has a reader show.
fn shown_date(text: &str) -> String {
    let stated = text.trim();
    let stated = stated.strip_prefix("D:").unwrap_or(stated);
    let digits = stated.bytes().take_while(u8::is_ascii_digit).count();
    // `YYYYMMDDHHmmSS`, cut after any pair past the year, and a zone only
    // after a time: `2026-01-31` is no date string, and says what it says.
    let zoned = matches!(stated.as_bytes().get(digits), Some(b'+' | b'-' | b'Z'));
    let whole = match digits {
        4 | 6 | 8 => stated.len() == digits,
        10 | 12 | 14 => stated.len() == digits || zoned,
        _ => false,
    };
    let Some(date) = whole.then(|| parse_date(text)).flatten() else {
        return text.to_owned();
    };
    let mut out = format!("{:04}", date.year);
    if digits >= 6 {
        out.push_str(&format!("-{:02}", date.month));
    }
    if digits >= 8 {
        out.push_str(&format!("-{:02}", date.day));
    }
    if digits >= 10 {
        out.push_str(&format!(" {:02}:{:02}", date.hour, date.minute));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, form_doc};
    use super::*;

    /// A date string is written as far as it goes, and what is not one as it
    /// stands.
    #[test]
    fn a_date_is_written_as_far_as_it_goes() {
        for (stated, shown) in [
            ("D:20260131093015+05'30'", "2026-01-31 09:30"),
            ("D:20260131093015Z", "2026-01-31 09:30"),
            ("D:202601310930", "2026-01-31 09:30"),
            ("D:2026013109-08", "2026-01-31 09:00"),
            ("20260131", "2026-01-31"),
            ("D:202601", "2026-01"),
            ("D:2026", "2026"),
            // Not date strings: what they say is what is shown.
            ("2026-01-31", "2026-01-31"),
            ("D:20261", "D:20261"),
            ("2026 (spring)", "2026 (spring)"),
            ("yesterday", "yesterday"),
            ("", ""),
        ] {
            assert_eq!(shown_date(stated), shown, "{stated:?}");
        }
    }

    /// Whose text the window shows: its parent's, its own without one, and its
    /// own where what it calls its parent is itself a pop-up.
    #[test]
    fn a_window_shows_its_parents_note() {
        let doc = form_doc(
            "",
            &[
                "<< /Subtype /Text /T (Ada) /M (D:20260131) /C [0 0 1] /Contents (Hello) >>",
                "<< /Subtype /Popup /T (Eve) /Contents (Not mine) >>",
            ],
        );
        let shown = |entries: &str| {
            content_of(
                &doc,
                &format!("<< /Subtype /Popup /Rect [0 0 200 90] {entries} >>"),
            )
        };
        let own = "/T (Bob) /M (soon) /C [0 1 0] /Contents (My own)";
        let parents = shown(&format!("/Parent 4 0 R {own}")).expect("a window draws");
        assert_eq!(
            parents,
            shown("/T (Ada) /M (D:20260131) /C [0 0 1] /Contents (Hello)").expect("a window"),
            "the parent's entries override the pop-up's own"
        );
        for text in ["(Ada) Tj", "(2026-01-31) Tj", "(Hello) Tj", "0 0 1 rg"] {
            assert!(parents.contains(text), "{text} in {parents}");
        }
        let alone = shown(own).expect("a window draws");
        assert_eq!(shown(&format!("/Parent 5 0 R {own}")), Some(alone));
    }

    /// The date is left out where the title leaves it no room, the title is one
    /// line, and an entry that is not a string, or a character the face has
    /// not, is no window.
    #[test]
    fn a_window_keeps_to_its_bar_or_is_not_drawn() {
        let doc = form_doc("", &[]);
        let shown = |width: u32, entries: &str| {
            content_of(
                &doc,
                &format!("<< /Subtype /Popup /Rect [0 0 {width} 90] {entries} >>"),
            )
        };
        let entries = "/T (A title\\nand more) /M (D:2026) /Contents (Text)";
        let wide = shown(200, entries).expect("a window draws");
        assert!(wide.contains("(A title) Tj") && wide.contains("(2026) Tj"));
        assert!(!wide.contains("and more"));
        let narrow = shown(60, entries).expect("a window draws");
        assert!(narrow.contains("(A title) Tj") && !narrow.contains("(2026)"));
        // The title keeps its own opacity: the clause leaves the window out of
        // the annotation's.
        assert_eq!(shown(200, &format!("{entries} /CA 0.5")), Some(wide));
        for entries in [
            "/T /Name",
            "/M 5",
            "/Contents [(text)]",
            "/C [1 0]",
            "/Contents <FEFF0100>",
        ] {
            assert_eq!(shown(200, entries), None, "{entries} is no window");
        }
        assert!(
            shown(2, entries).is_some() && shown(200, "").is_some(),
            "a window too small for text, and one with none, are still windows"
        );
    }
}

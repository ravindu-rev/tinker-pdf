//! What the pages of a document share of what draws them, for a redaction to write only
//! what the page it is of draws alone.

use std::collections::{HashMap, HashSet};

use tinker_pdf_cos::{DocumentEditor, DrawnItem, Holders, ObjRef};

use crate::drawers::{Drawers, Way};
use crate::page_objects::write::{is_drawn_too, named_streams};

use super::elsewhere::Elsewhere;

/// What the pages of a document share, as its editor has it.
///
/// Worked out of the whole document, and so once for all the pages that are redacted one
/// after another: each leaves it with the editor, brought up to date, for the next
/// ([`DocumentEditor::leave_note`]).
pub(super) struct Shares {
    read: fn(&DocumentEditor) -> Drawers,
    /// How often the pages name each content stream.
    named: HashMap<u32, usize>,
    /// The page objects that stand at more places than one.
    repeated: HashSet<u32>,
    /// What draws each form and each image, read the first time that is asked.
    drawers: Option<Drawers>,
    /// The elements of its structure tree by what they have, read the first time that
    /// anything went that one may.
    pub(super) holders: Option<Holders>,
    /// What the document says beside its pages, once that was asked.
    pub(super) elsewhere: Option<Elsewhere>,
}

impl Shares {
    /// What the pages share as `editor` has them, what draws the rest to be read by `read`.
    pub(super) fn of(editor: &DocumentEditor, read: fn(&DocumentEditor) -> Drawers) -> Shares {
        let mut met = HashSet::new();
        let pages = editor.page_refs().into_iter().map(|page| page.num);
        Shares {
            read,
            named: named_streams(editor),
            repeated: pages.filter(|page| !met.insert(*page)).collect(),
            drawers: None,
            holders: None,
            elsewhere: None,
        }
    }

    /// Reads which elements of the structure tree have what, where that is not known.
    pub(super) fn read_holders(&mut self, editor: &DocumentEditor) {
        self.holders.get_or_insert_with(|| editor.holders());
    }

    /// Whether an element is known to have `item`.
    pub(super) fn holds(&self, item: DrawnItem) -> bool {
        self.holders
            .as_ref()
            .is_some_and(|holders| holders.has(item))
    }

    /// Whether the document has `page` at more places than one.
    pub(super) fn has_twice(&self, page: ObjRef) -> bool {
        self.repeated.contains(&page.num)
    }

    /// Whether something other than what a walk of `page` follows draws `stream`; `None`
    /// where the document asks for more reading than is done to know
    /// ([`Drawers::elsewhere`]).
    ///
    /// The walk does not enter the glyph procedures of the Type 3 faces the page
    /// selects: a procedure is measured rather than cut ([`super::cut_stream`]),
    /// so the forms one draws are drawn, through it, as they are in the file, and
    /// the procedure is another drawer. What one paints with, though, the group of a mask
    /// or the cell of a pattern, is named and not measured whole, and so what the walk
    /// cuts of it, drawing it as `drawn`, is cut for the page's own procedures too.
    pub(super) fn draws(
        &mut self,
        editor: &DocumentEditor,
        stream: ObjRef,
        drawn: Way,
        page: ObjRef,
    ) -> Option<bool> {
        let named = self.names(stream);
        if named > 0 && named > names_in(&editor.page_contents(page), stream) {
            return Some(true);
        }
        let is_form = !matches!(drawn, Way::Masks | Way::Cell);
        let own = |way| way != Way::Glyph || !is_form;
        self.drawers(editor).elsewhere(stream, page, own)
    }

    /// Whether the page whose content names `stream` so many `times` draws it alone, and
    /// only as that; `None` as in [`Shares::draws`].
    pub(super) fn is_own(
        &mut self,
        editor: &DocumentEditor,
        stream: ObjRef,
        times: usize,
    ) -> Option<bool> {
        if self.names(stream) > times {
            return Some(false);
        }
        if !is_drawn_too(editor, stream) {
            return Some(true);
        }
        let is_drawn = self.drawers(editor).beyond(stream, |_| false);
        is_drawn.map(|is_drawn| !is_drawn)
    }

    /// Whether no page draws `stream`, by whatever way.
    pub(super) fn is_undrawn(&mut self, editor: &DocumentEditor, stream: ObjRef) -> bool {
        self.drawers(editor).beyond(stream, |_| false) == Some(false)
    }

    /// Takes in what a redaction of `page` made of it, whose content was `content` before
    /// that and which wrote `written`.
    pub(super) fn update(
        &mut self,
        editor: &DocumentEditor,
        page: ObjRef,
        content: &[ObjRef],
        written: &[ObjRef],
    ) {
        for stream in content {
            if let Some(names) = self.named.get_mut(&stream.num) {
                *names = names.saturating_sub(1);
            }
        }
        for stream in editor.page_contents(page) {
            *self.named.entry(stream.num).or_insert(0) += 1;
        }
        if let Some(drawers) = &mut self.drawers {
            drawers.read_again(editor, page, written);
        }
    }

    fn names(&self, stream: ObjRef) -> usize {
        self.named.get(&stream.num).copied().unwrap_or(0)
    }

    fn drawers(&mut self, editor: &DocumentEditor) -> &mut Drawers {
        let read = self.read;
        self.drawers.get_or_insert_with(|| read(editor))
    }
}

/// How often `content` has `stream`.
fn names_in(content: &[ObjRef], stream: ObjRef) -> usize {
    content.iter().filter(|part| part.num == stream.num).count()
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::{
        all_streams, lines_on, literals, open, saved_whole, stream_object,
    };
    use super::super::{apply, Redaction, RedactionReport, RedactionWarning};
    use super::*;
    use tinker_pdf_cos::Rect;

    /// A document of Helvetica as `/F0`, object 9, and `objects`, whose object 2 is the
    /// page tree and 1 the catalog.
    fn document(objects: &[(u32, &str)], streams: &[(u32, &str)]) -> Vec<u8> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("9 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        for (number, body) in objects {
            out.push_str(&format!("{number} 0 obj\n{body}\nendobj\n"));
        }
        for (number, body) in streams {
            out.push_str(&stream_object(*number, body));
        }
        out.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// A page that draws `contents` with `resources` besides `/F0`.
    fn page(contents: &str, resources: &str) -> String {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400] /Contents {contents}\n\
             /Resources << /Font << /F0 9 0 R >> {resources} >> >>"
        )
    }

    /// A stream of `keys` that draws `body` with `/F0` in its resources.
    fn form(keys: &str, body: &str) -> String {
        format!(
            "<< {keys} /Resources << /Font << /F0 9 0 R >> >> /Length {} >>\n\
             stream\n{body}\nendstream",
            body.len() + 1
        )
    }

    const GROUP: &str = "/Type /XObject /Subtype /Form /BBox [0 0 400 400] \
                         /Group << /S /Transparency /CS /DeviceGray >>";
    const CELL: &str = "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
                        /BBox [0 0 400 400] /XStep 400 /YStep 400";

    fn two_lines(low: &str, high: &str) -> String {
        format!("BT /F0 20 Tf 10 50 Td ({low}) Tj 0 100 Td ({high}) Tj ET")
    }

    /// Everything within 20 points of the line at `y`.
    fn line(y: f64) -> Redaction {
        let area = Rect {
            x0: 0.0,
            y0: y,
            x1: 400.0,
            y1: y + 20.0,
        };
        Redaction { area, mark: false }
    }

    /// `bytes` with each of `cuts`, a page and what is redacted on it, made one after
    /// the other.
    fn redacted(bytes: &[u8], cuts: &[(u32, Redaction)]) -> (Vec<u8>, Vec<RedactionReport>) {
        let mut editor = DocumentEditor::new(open(bytes.to_vec()));
        let made = |&(page, area): &(u32, Redaction)| apply(&mut editor, page, &[area]);
        let reports = cuts.iter().map(made).collect::<Option<_>>();
        (saved_whole(&editor), reports.expect("the pages are there"))
    }

    /// Every word a stream of `bytes` says.
    fn said(bytes: &[u8]) -> String {
        literals(&all_streams(&open(bytes.to_vec())))
    }

    fn texts(bytes: &[u8], page: u32) -> Vec<String> {
        let lines = lines_on(bytes.to_vec(), page).into_iter();
        lines.map(|(_, text)| text).collect()
    }

    /// Two pages name one content stream: what is cut from the first stays on the
    /// second until that is redacted too, and then is in no stream.
    #[test]
    fn a_content_stream_two_pages_name_is_cut_for_the_one_that_is_redacted() {
        let bytes = document(
            &[
                (2, "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"),
                (3, &page("5 0 R", "")),
                (4, &page("5 0 R", "")),
            ],
            &[(5, &two_lines("LOW", "HIGH"))],
        );
        let (once, reports) = redacted(&bytes, &[(0, line(50.0))]);
        assert_eq!((reports[0].glyphs, reports[0].warnings.len()), (3, 0));
        assert_eq!(texts(&once, 0), ["HIGH"]);
        assert_eq!(texts(&once, 1), ["LOW", "HIGH"], "nothing was asked of it");

        for (first, second) in [(0, 1), (1, 0)] {
            let cuts = [(first, line(50.0)), (second, line(50.0))];
            let (both, _) = redacted(&bytes, &cuts);
            assert_eq!(
                (texts(&both, 0), texts(&both, 1)),
                (vec!["HIGH".into()], vec!["HIGH".into()])
            );
            assert_eq!(
                said(&both),
                "HIGHHIGH",
                "each page has a stream, and no other is left"
            );
        }
    }

    /// A page with a stream of its own beside one it shares: all it draws is written in
    /// its own, and the other stays as it was.
    #[test]
    fn a_page_is_written_in_the_stream_that_is_its_own() {
        let bytes = document(
            &[
                (2, "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"),
                (3, &page("[5 0 R 6 0 R 7 0 R 6 0 R]", "")),
                (4, &page("5 0 R", "")),
            ],
            &[
                (5, "BT /F0 20 Tf 10 50 Td (HEAD) Tj ET"),
                (6, "BT /F0 20 Tf 10 150 Td (OWN) Tj ET"),
                (7, "BT /F0 20 Tf 10 250 Td (MORE) Tj ET"),
            ],
        );
        let (after, reports) = redacted(&bytes, &[(0, line(50.0))]);
        assert_eq!(reports[0].glyphs, 4);
        assert_eq!(
            texts(&after, 0),
            ["OWN", "OWN", "MORE"],
            "one is drawn twice"
        );
        assert_eq!(texts(&after, 1), ["HEAD"]);
        let doc = open(after);
        let kept = |number| doc.stream_decoded(ObjRef::new(number, 0)).ok();
        assert!(kept(5).is_some_and(|stream| stream.starts_with(b"BT /F0 20 Tf 10 50 Td")));
        assert!(kept(6).is_some_and(|stream| !stream.windows(4).any(|word| word == b"HEAD")));
        assert_eq!(kept(7), None, "what it said is in the first of its own");
    }

    /// A content stream something draws as a form as well is that form's.
    #[test]
    fn a_content_stream_that_is_a_form_too_stays_what_the_form_is() {
        let words = two_lines("LOW", "HIGH");
        let xobject = "/Type /XObject /Subtype /Form /BBox [0 0 400 400]";
        for (second, resources) in [("6 0 R", "/XObject << /Fm0 5 0 R >>"), ("7 0 R", "")] {
            let bytes = document(
                &[
                    (2, "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"),
                    (3, &page("5 0 R", "")),
                    (4, &page(second, resources)),
                    (5, &form(xobject, &words)),
                ],
                &[(6, "/Fm0 Do"), (7, "")],
            );
            let (after, _) = redacted(&bytes, &[(0, line(50.0))]);
            assert_eq!(texts(&after, 0), ["HIGH"]);
            let is_drawn = second == "6 0 R";
            let left = if is_drawn { "LOWHIGHHIGH" } else { "HIGH" };
            let letters = |text: &str| {
                let mut letters: Vec<char> = text.chars().collect();
                letters.sort_unstable();
                letters
            };
            assert_eq!(letters(&said(&after)), letters(left), "{second}");
            if is_drawn {
                assert_eq!(texts(&after, 1), ["LOW", "HIGH"]);
            }
        }
    }

    /// A form this page draws and another has for its content.
    #[test]
    fn a_form_another_page_has_for_its_content_is_cut_in_a_copy() {
        let xobject = "/Type /XObject /Subtype /Form /BBox [0 0 400 400]";
        let bytes = document(
            &[
                (2, "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"),
                (3, &page("6 0 R", "/XObject << /Fm0 5 0 R >>")),
                (4, &page("5 0 R", "")),
                (5, &form(xobject, &two_lines("LOW", "HIGH"))),
            ],
            &[(6, "/Fm0 Do")],
        );
        let (after, reports) = redacted(&bytes, &[(0, line(50.0))]);
        assert_eq!((reports[0].glyphs, reports[0].warnings.len()), (3, 0));
        assert_eq!(
            (texts(&after, 0), texts(&after, 1)),
            (vec!["HIGH".into()], vec!["LOW".into(), "HIGH".to_string()])
        );
    }

    /// One page object at two places: the place that was asked for is redacted.
    #[test]
    fn a_page_that_stands_twice_is_redacted_at_one_place() {
        let bytes = document(
            &[
                (2, "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 3 0 R] >>"),
                (3, &page("5 0 R", "")),
                (4, &page("6 0 R", "")),
            ],
            &[(5, &two_lines("LOW", "HIGH")), (6, "")],
        );
        for (cut, other) in [(0, 2), (2, 0)] {
            let (after, reports) = redacted(&bytes, &[(cut, line(50.0))]);
            assert_eq!(reports[0].glyphs, 3, "page {cut}");
            assert_eq!(texts(&after, cut), ["HIGH"], "page {cut}");
            assert_eq!(texts(&after, other), ["LOW", "HIGH"], "page {other}");
        }
        let (after, _) = redacted(&bytes, &[(0, line(50.0)), (2, line(50.0))]);
        assert_eq!(said(&after), "HIGHHIGH", "redacted at both, it is nowhere");
    }

    /// The group of a soft mask and the cell of a tiling pattern that another page
    /// draws: the page that is redacted draws a copy, the mask through a copy of the
    /// graphics state that sets it, wherever its content names either. The cell is named
    /// for the three tiles of its lattice the rectangle meets or touches.
    #[test]
    fn a_group_and_a_cell_another_page_draws_are_cut_in_a_copy() {
        for (keys, resources, draws) in [
            (
                GROUP,
                "/ExtGState << /X << /ca 0.5 /SMask << /S /Luminosity /G 5 0 R >> >> >>",
                "q /X gs 0 0 400 400 re f Q q /X gs 0 0 400 400 re f Q",
            ),
            (
                CELL,
                "/Pattern << /X 5 0 R >>",
                "/Pattern cs /X scn 0 0 400 400 re f 0 g /Pattern cs /X scn 9 9 9 9 re f",
            ),
        ] {
            let bytes = document(
                &[
                    (2, "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"),
                    (3, &page("6 0 R", resources)),
                    (4, &page("7 0 R", resources)),
                    (5, &form(keys, &two_lines("LOW", "HIGH"))),
                ],
                &[(6, draws), (7, draws)],
            );
            let (after, reports) = redacted(&bytes, &[(0, line(50.0))]);
            assert_eq!(reports[0].glyphs, 3);
            let named = matches!(
                reports[0].warnings[..],
                [RedactionWarning::RepeatedForm { placements: 3, .. }]
            );
            assert!(
                named == (keys == CELL) || reports[0].warnings.is_empty(),
                "{:?}",
                reports[0]
            );
            let doc = open(after.clone());
            let stream = |number| {
                let stream = doc
                    .stream_decoded(ObjRef::new(number, 0))
                    .expect("a stream");
                String::from_utf8(stream).expect("text")
            };
            assert_eq!(literals(&stream(5)), "LOWHIGH", "what page two draws");
            assert!(stream(7).contains("/X "), "{}", stream(7));
            assert!(!stream(6).contains("/X "), "{}", stream(6));
            assert_eq!(said(&after), "LOWHIGHHIGH", "and a copy");

            let (after, _) = redacted(&bytes, &[(0, line(50.0)), (1, line(50.0))]);
            assert_eq!(said(&after), "HIGHHIGH", "both pages were redacted");
        }
    }

    /// Two pages drawn one after the other leave what the next needs to know of the
    /// document with the editor, and any other edit between makes it void.
    #[test]
    fn what_the_pages_share_is_worked_out_once() {
        let kids: Vec<String> = (10..30).map(|page| format!("{page} 0 R")).collect();
        let tree = format!("<< /Type /Pages /Count 20 /Kids [{}] >>", kids.join(" "));
        let own = page("5 0 R", "");
        let mut objects: Vec<(u32, &str)> = vec![(2, &tree)];
        objects.extend((10..30).map(|number| (number, own.as_str())));
        let bytes = document(&objects, &[(5, &two_lines("LOW", "HIGH"))]);
        let mut editor = DocumentEditor::new(open(bytes));
        for page in 0..19 {
            assert!(apply(&mut editor, page, &[line(50.0)]).is_some());
            let shares: Shares = editor.take_note().expect("it was left");
            let stream = ObjRef::new(5, 0);
            assert_eq!(shares.names(stream), 19 - page as usize);
            editor.leave_note(shares);
        }
        let page = editor.page_ref(3).expect("a page");
        let dict = editor.get(page).expect("a page");
        editor.put(page, dict);
        assert!(
            editor.take_note::<Shares>().is_none(),
            "it was changed since"
        );
        assert!(apply(&mut editor, 19, &[line(50.0)]).is_some());
        let last = editor.page_ref(19).expect("a page");
        assert_eq!(
            editor.page_contents(last),
            [ObjRef::new(5, 0)],
            "its own by now"
        );
    }
}

//! What a stream goes by of the state it begins in, so that two places that draw it are
//! told apart by that alone.
//!
//! A form, the group of a soft mask and a glyph's procedure begin in the graphics state of
//! what draws them (8.10.1): a word of it stands elsewhere where a spacing, a scale or a
//! font was set before the `Do`, and a line is as wide as was set there. Most streams set
//! everything they go by, and are one placement then whatever the state around them is.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::{BitOr, BitOrAssign};
use std::sync::Arc;

use tinker_pdf_content::{LineCap, LineJoin, TextRenderMode, Token, Tokenizer};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Resolve};

use super::{resolve_mask_group, resolve_xobject, LineArtMode, Matrix, Pen, MAX_PLACEMENTS};
use crate::content_filter::paints_path;
use crate::drawers::Way;

/// Some of the parameters of the state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Parts(u16);

impl Parts {
    pub(super) const NONE: Parts = Parts(0);
    /// The text font and its size.
    pub(super) const FONT: Parts = Parts(1);
    pub(super) const CHAR_SPACING: Parts = Parts(1 << 1);
    pub(super) const WORD_SPACING: Parts = Parts(1 << 2);
    pub(super) const SCALE: Parts = Parts(1 << 3);
    pub(super) const LEADING: Parts = Parts(1 << 4);
    pub(super) const RISE: Parts = Parts(1 << 5);
    /// The text matrix.
    pub(super) const TEXT: Parts = Parts(1 << 6);
    /// The text line matrix.
    pub(super) const LINE: Parts = Parts(1 << 7);
    pub(super) const WIDTH: Parts = Parts(1 << 8);
    pub(super) const CAP: Parts = Parts(1 << 9);
    pub(super) const JOIN: Parts = Parts(1 << 10);
    pub(super) const MITER_LIMIT: Parts = Parts(1 << 11);
    /// The clip, of which a stream only ever makes less.
    pub(super) const CLIP: Parts = Parts(1 << 12);
    /// What becomes of line art.
    pub(super) const ART: Parts = Parts(1 << 13);
    /// How glyphs are painted (9.3.6).
    pub(super) const MODE: Parts = Parts(1 << 14);
    pub(super) const ALL: Parts = Parts(u16::MAX);
    /// What a word can go by, where it stands and how it is painted.
    pub(super) const TEXT_STATE: Parts = Parts(0xff | Parts::MODE.0);
    /// What a glyph goes by.
    pub(super) const GLYPH: Parts = Parts(Parts::TEXT_STATE.0 & !Parts::LEADING.0 & !Parts::LINE.0);
    /// What a `q` does not save (9.4.1).
    pub(super) const MATRICES: Parts = Parts(Parts::TEXT.0 | Parts::LINE.0);
    /// What a line is as wide as, and ends and turns by.
    pub(super) const NIB: Parts =
        Parts(Parts::WIDTH.0 | Parts::CAP.0 | Parts::JOIN.0 | Parts::MITER_LIMIT.0);
    /// What the group of a soft mask does not have of where its state is set
    /// (`Walk::behind_mask`).
    pub(super) const NONE_OF_A_MASK: Parts = Parts(Parts::CLIP.0 | Parts::ART.0);

    /// Those that `others` are not.
    pub(super) fn but(self, others: Parts) -> Parts {
        Parts(self.0 & !others.0)
    }

    /// Those that `others` are too.
    pub(super) fn of(self, others: Parts) -> Parts {
        Parts(self.0 & others.0)
    }
}

impl BitOr for Parts {
    type Output = Parts;

    fn bitor(self, other: Parts) -> Parts {
        Parts(self.0 | other.0)
    }
}

impl BitOrAssign for Parts {
    fn bitor_assign(&mut self, other: Parts) {
        *self = *self | other;
    }
}

/// Some of a state, bit for bit, as it is told from another: the name of the font and
/// what that is, then the numbers.
pub(super) type StateKey = (Option<(Vec<u8>, usize)>, Vec<u64>);

/// What `parts` are in `pen`.
pub(super) fn state_key(pen: &Pen, parts: Parts) -> StateKey {
    let has = |part: Parts| parts.of(part) != Parts::NONE;
    let font = has(Parts::FONT).then(|| {
        let known = pen.font.as_ref();
        let known = known.map_or(0, |font| Arc::as_ptr(font).addr());
        (pen.font_name.clone(), known)
    });
    let code =
        |is_first: bool, is_second: bool| f64::from(u8::from(is_first) + 2 * u8::from(is_second));
    let (cap, join) = (pen.nib.cap, pen.nib.join);
    let mode = [
        pen.mode.fills(),
        pen.mode.strokes(),
        pen.mode.clips(),
        pen.mode == TextRenderMode::Invisible,
    ];
    let mode = mode
        .iter()
        .rev()
        .fold(0, |mode, is| mode * 2 + u8::from(*is));
    let single = [
        (Parts::FONT, pen.size),
        (Parts::CHAR_SPACING, pen.char_spacing),
        (Parts::WORD_SPACING, pen.word_spacing),
        (Parts::SCALE, pen.horizontal_scale),
        (Parts::LEADING, pen.leading),
        (Parts::RISE, pen.rise),
        (Parts::MODE, f64::from(mode)),
        (Parts::WIDTH, pen.nib.width),
        (
            Parts::CAP,
            code(cap == LineCap::Round, cap == LineCap::Square),
        ),
        (
            Parts::JOIN,
            code(join == LineJoin::Round, join == LineJoin::Bevel),
        ),
        (Parts::MITER_LIMIT, pen.nib.miter_limit),
        (
            Parts::ART,
            code(
                pen.art == LineArtMode::Keep,
                pen.art == LineArtMode::Touched,
            ),
        ),
    ];
    let single = single.iter().filter(|(part, _)| has(*part));
    let mut numbers: Vec<f64> = single.map(|(_, number)| *number).collect();
    let matrices = [(Parts::TEXT, pen.text_matrix()), (Parts::LINE, pen.line)];
    for (part, Matrix { a, b, c, d, e, f }) in matrices {
        if has(part) {
            numbers.extend([a, b, c, d, e, f]);
        }
    }
    if has(Parts::CLIP) {
        // A box of nothing is none.
        numbers.extend(pen.clip.unwrap_or([0.0; 4]));
        numbers.push(code(pen.clip.is_none(), false));
    }
    // One zero, whatever its sign.
    let bits = numbers.into_iter().map(|number| (number + 0.0).to_bits());
    (font, bits.collect())
}

/// What the streams that something draws can go by of the state they are drawn in, by
/// their object numbers, as far as that was asked.
#[derive(Default)]
pub(super) struct GoneBy(RefCell<HashMap<u32, Parts>>);

impl GoneBy {
    /// What the form or the group `stream` can go by of the state it is drawn in, by what
    /// names things in `scope`: nothing, where neither it nor a form it draws shows text or
    /// paints a path.
    pub(super) fn of(
        &self,
        editor: &DocumentEditor,
        scope: &Dict,
        stream: (ObjRef, &Dict),
    ) -> Parts {
        let mut left = MAX_PLACEMENTS;
        self.within(editor, scope, stream, &mut left)
    }

    /// The group of the soft mask that the graphics state `name` sets in `scope`, as
    /// [`GoneBy::of`] has it, and `None` for a state that sets none.
    ///
    /// Few groups go by anything, and a page that sets one mask at each of its lines draws
    /// one mask, whatever its lines set.
    pub(super) fn of_mask(
        &self,
        editor: &DocumentEditor,
        scope: &Dict,
        name: &[u8],
    ) -> Option<Parts> {
        let (group, dict) = resolve_mask_group(editor, scope, name)?;
        let parts = self.of(editor, scope, (group, &dict));
        Some(parts.but(Parts::NONE_OF_A_MASK))
    }

    /// The same, of at most `left` streams: where there are more, one goes by everything.
    fn within(
        &self,
        editor: &DocumentEditor,
        scope: &Dict,
        (stream, dict): (ObjRef, &Dict),
        left: &mut usize,
    ) -> Parts {
        if let Some(known) = self.0.borrow().get(&stream.num) {
            return *known;
        }
        let Some(rest) = left.checked_sub(1) else {
            return Parts::ALL;
        };
        *left = rest;
        // One that draws itself goes by everything, for all that is asked meanwhile.
        self.0.borrow_mut().insert(stream.num, Parts::ALL);
        let content = editor.stream_bytes(stream).unwrap_or_default();
        let own = Resolve::resolve_key(editor, dict, Name::RESOURCES);
        let drawn = drawn_by(&content);
        let mut parts = drawn.goes_by;
        for (way, name) in &drawn.named {
            if parts == Parts::ALL {
                break;
            }
            let scope = own.as_dict().unwrap_or(scope);
            let found = match way {
                Way::Masks => resolve_mask_group(editor, scope, name),
                _ => resolve_xobject(editor, scope, name).filter(|(_, dict)| {
                    let subtype = Resolve::resolve_key(editor, dict, Name::SUBTYPE).as_name();
                    subtype == Some(editor.intern(b"Form"))
                }),
            };
            if let Some((stream, dict)) = found {
                parts |= self.within(editor, scope, (stream, &dict), left);
            }
        }
        // One that brings no resources names other things where something else draws it.
        let mut known = self.0.borrow_mut();
        if own.as_dict().is_some() || drawn.named.is_empty() || parts == Parts::ALL {
            known.insert(stream.num, parts);
        } else {
            known.remove(&stream.num);
        }
        parts
    }
}

/// What a stream can go by itself, and the names of what it draws.
#[derive(Default)]
struct Drawn {
    goes_by: Parts,
    named: BTreeSet<(Way, Vec<u8>)>,
}

/// What `content` draws, as far as something in it shows text: one that does goes by
/// everything.
fn drawn_by(content: &[u8]) -> Drawn {
    let mut drawn = Drawn::default();
    let mut tokens = Tokenizer::new(content);
    let mut last = None;
    while let Some(token) = tokens.next_token() {
        let Token::Operator(op) = token else {
            last = Some(token);
            continue;
        };
        let way = match op.as_slice() {
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                drawn.goes_by = Parts::ALL;
                break;
            }
            b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" => {
                drawn.goes_by |= Parts::NIB | Parts::CLIP | Parts::ART;
                None
            }
            op if paints_path(op) || op == b"n" || op == b"sh" => {
                drawn.goes_by |= Parts::CLIP | Parts::ART;
                None
            }
            // 8.9.7: the samples are not tokens.
            b"BI" => {
                let samples = tinker_pdf_content::interpret::skip_inline_image(tokens.rest());
                tokens.seek(tokens.position().saturating_add(samples));
                None
            }
            b"Do" => Some(Way::Invoked),
            b"gs" => Some(Way::Masks),
            _ => None,
        };
        if let (Some(way), Some(Token::Name(name))) = (way, last.take()) {
            drawn.named.insert((way, name));
        }
    }
    drawn
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use tinker_pdf_content::MAX_SAVED_STATES;
    use tinker_pdf_cos::{Object, Rect};

    use super::*;
    use crate::redact::tests_support::{
        all_streams, boxed_font, differing_outside, ink_in, literals, open, redact, render,
        stream_object, BOX_PROCEDURE, DEFAULT_FONT_MATRIX,
    };
    use crate::redact::{Redaction, RedactionReport, RedactionWarning};

    /// A page of 300 by 200 points that draws `content`: `/F0` is a face whose every letter
    /// is a black square of its size, `resources` stand beside it, and `objects`, from
    /// number 20 on, are what they name; one numbered 22 is the font `/Fw`, if it is there.
    fn page(content: &str, resources: &str, objects: &str) -> Vec<u8> {
        let other = match objects.contains("22 0 obj") {
            true => "/Fw 22 0 R",
            false => "",
        };
        let mut out =
            String::from("%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        let _ = write!(
            out,
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 7 0 R\n\
             /Resources << /Font << /F0 4 0 R {other} >> {resources} >> >>\nendobj\n"
        );
        out.push_str(&boxed_font(4, DEFAULT_FONT_MATRIX));
        out.push_str(&stream_object(5, BOX_PROCEDURE));
        out.push_str(&stream_object(7, content));
        out.push_str(objects);
        out.push_str("trailer\n<< /Size 200 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// The form, or the group, `number` that draws `content`, with `resources` of its own.
    fn form(number: u32, content: &str, resources: &str) -> String {
        let length = content.len() + 1;
        format!(
            "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 300 200]\n\
             /Group << /S /Transparency >> {resources} /Length {length} >>\n\
             stream\n{content}\nendstream\nendobj\n"
        )
    }

    /// The resources of a form that shows text in the face of the page, by its name there.
    const FACE: &str = "/Resources << /Font << /F0 4 0 R >> >>";

    fn square(x: f64, y: f64) -> Rect {
        let (x1, y1) = (x + 20.0, y + 20.0);
        Rect {
            x0: x,
            y0: y,
            x1,
            y1,
        }
    }

    /// Redacts `area` of `document`, holds it to be black before, white after and the one
    /// part that is changed, and returns the text that is left and the report.
    #[track_caller]
    fn cut(document: &[u8], area: Rect, named: &str) -> (String, RedactionReport) {
        let before = render(document.to_vec());
        let whole = (area.x1 - area.x0) * (area.y1 - area.y0);
        let inked = ink_in(&before, 200.0, area) as f64;
        assert!(
            inked >= whole - 1.0,
            "{named}: a letter stands there, {inked}"
        );
        let areas = [Redaction { area, mark: false }];
        let (bytes, report) = redact(open(document.to_vec()), &areas);
        let after = render(bytes.clone());
        assert_eq!(ink_in(&after, 200.0, area), 0, "{named}: it is gone");
        let elsewhere = differing_outside(&before, &after, 200.0, area);
        assert_eq!(elsewhere, 0, "{named}: and nothing else is");
        (literals(&all_streams(&open(bytes))), report)
    }

    /// 8.10.1: a form is drawn in the state at its `Do`, and the group of a mask in the one
    /// at its `gs`: a letter is cut where a spacing, a scale, a rise, a leading, a font or a
    /// text matrix set there puts it, and only that one is.
    #[test]
    fn what_is_drawn_is_cut_in_the_state_it_is_drawn_in() {
        let (third, words) = ("BT /F0 20 Tf 20 100 Td (ABCD) Tj ET", "(A CD) Tj");
        let spaced = format!("BT /F0 20 Tf 20 100 Td {words} ET");
        let plain = "BT 20 100 Td (ABCD) Tj ET";
        // What is set, what is drawn there shows, and where its `C` stands.
        let rows = [
            ("10 Tc", third, square(80.0, 100.0)),
            ("15 Tw", spaced.as_str(), square(55.0, 100.0)),
            ("200 Tz", third, square(100.0, 100.0)),
            ("30 Ts", third, square(60.0, 130.0)),
            (
                "30 TL",
                "BT /F0 20 Tf 20 160 Td T* (ABCD) Tj ET",
                square(60.0, 130.0),
            ),
            ("/F0 20 Tf", plain, square(60.0, 100.0)),
            ("/Fs gs", plain, square(60.0, 100.0)),
            (
                "/F0 20 Tf 1 0 0 1 20 100 Tm",
                "(ABCD) Tj",
                square(60.0, 100.0),
            ),
            (
                "/F0 20 Tf 20 100 Td (AB) Tj",
                "0 40 Td (ABCD) Tj",
                square(60.0, 140.0),
            ),
        ];
        let resources = "/XObject << /Fm 20 0 R >> /ExtGState << /Fs << /Font [4 0 R 20] >>\n\
             /Gs << /SMask << /S /Alpha /G 20 0 R >> >> >>";
        for (set, shows, mut area) in rows {
            if set == "200 Tz" {
                area.x1 += 20.0;
            }
            for draws in ["/Fm Do", "/Gs gs 0 0 300 200 re f"] {
                let named = format!("{set} {draws}");
                let content = format!("BT {set} ET {draws}");
                let document = page(&content, resources, &form(20, shows, FACE));
                let (left, report) = cut(&document, area, &named);
                assert_eq!(report.warnings, Vec::new(), "{named}");
                assert_eq!(report.glyphs, 1, "{named}");
                assert!(!left.contains('C'), "{named}: {left}");
            }
        }
    }

    /// 9.6.5: a glyph's procedure is drawn in the state that shows the glyph, the spacing
    /// there among it: the word it shows stands where that puts it, and the glyph goes when
    /// a rectangle covers any of that.
    #[test]
    fn a_procedure_is_measured_in_the_state_that_shows_its_glyph() {
        let face = "22 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
             /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /g 23 0 R >>\n\
             /Encoding << /Type /Encoding /Differences [65 /g] >>\n\
             /FirstChar 65 /LastChar 65 /Widths [1000]\n\
             /Resources << /Font << /F0 4 0 R >> >> >>\nendobj\n";
        let procedure = stream_object(23, "1000 0 d0 BT /F0 1000 Tf (BC) Tj ET");
        let content = "BT /Fw 20 Tf 2000 Tc 20 100 Td (A) Tj ET";
        let document = page(content, "", &format!("{face}{procedure}"));

        // `B` is a square at the glyph, and `C` two of its ems past where that ends.
        let area = square(80.0, 100.0);
        assert!(ink_in(&render(document.clone()), 200.0, area) >= 399);
        let (bytes, report) = redact(open(document), &[Redaction { area, mark: false }]);
        assert_eq!(report.glyphs, 1);
        assert_eq!(ink_in(&render(bytes), 200.0, area), 0);
    }

    /// Where a form is drawn twice in one place, once with a spacing that neither it nor
    /// what it draws sets, each is cut where it shows its letters, in a stream of its own.
    #[test]
    fn a_form_drawn_in_two_states_in_one_place_is_cut_in_each() {
        let content = "/Fm Do BT 10 Tc ET /Fm Do";
        let shows = form(20, "BT /F0 20 Tf 20 100 Td (ABCD) Tj ET", FACE);
        let inner = "/Resources << /XObject << /Fm 20 0 R >> >>";
        let objects = format!("{shows}{}", form(21, "/Fm Do", inner));
        for drawn in ["/XObject << /Fm 20 0 R >>", "/XObject << /Fm 21 0 R >>"] {
            let document = page(content, drawn, &objects);
            // The last letter of the second, past the last of the first.
            let (left, report) = cut(&document, square(110.0, 100.0), drawn);
            assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{drawn}");
            assert!(left.contains("ABCD"), "{drawn}: {left}");
            assert_eq!(left.matches("ABC").count(), 2, "{drawn}: {left}");
        }
    }

    /// A form that brings no resources shows its text in the font that its name is in each
    /// scope that draws it (7.8.3), and is cut where that puts it.
    #[test]
    fn a_form_without_resources_is_cut_in_each_scope_that_draws_it() {
        let bare = form(20, "BT /F0 20 Tf 20 100 Td (AB) Tj ET", "");
        // In the other scope each letter is a square of the size, and stands three apart.
        let widths = format!("/Widths [{}]", ["1000"; 26].join(" "));
        let wide = boxed_font(22, DEFAULT_FONT_MATRIX);
        let wide = wide.replace(&widths, &widths.replace("1000", "3000"));
        let scope = "/Resources << /Font << /F0 22 0 R >> /XObject << /Fm 20 0 R >> >>";
        let objects = format!("{bare}{}{wide}", form(21, "/Fm Do", scope));
        for content in ["/Fm Do /Fo Do", "/Fo Do /Fm Do"] {
            let document = page(content, "/XObject << /Fm 20 0 R /Fo 21 0 R >>", &objects);
            let (left, report) = cut(&document, square(80.0, 100.0), content);
            assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{content}");
            assert!(left.contains("AB"), "{content}: {left}");
        }
    }

    /// What the renderer passes over moves nothing here either: an operator short of an
    /// operand, or with one that is none, and a transform that is no number any more. After
    /// each the second letter is cut where it is drawn.
    #[test]
    fn an_operator_that_does_nothing_moves_nothing() {
        let zeros = "0".repeat(200);
        let huge = format!("1{zeros} 0 0 1{zeros} 0 0 cm");
        let tiny = format!("0.{0}1 0 0 0.{0}1 0 0 cm", "0".repeat(199));
        let overflows = format!("{huge} {huge} {tiny}");
        let nothing = [
            "0 0 1 50 50 cm",
            "1 0 0 1 (x) 0 cm",
            overflows.as_str(),
            "/F0 Tf",
            "(x) 7 Tf",
            "/F0 /F0 Tf",
            "Tc",
            "(x) Tw",
            "/x Tz",
            "Ts",
            "TL",
            "50 Td",
            "50 TD",
            "0 0 1 90 90 Tm",
        ];
        let moves = nothing.map(|nothing| format!("{nothing} (ABCD) Tj"));
        let shows = [
            // Both spacings, or neither (9.4.3).
            "14 TL 0 14 Td 9 (x) (ABCD) \"",
            "14 TL 0 14 Td 9 (ABCD) \"",
            // What stands before the array is none of it.
            "(ZZ) 700 [(ABCD)] TJ",
        ];
        for shown in moves.iter().map(String::as_str).chain(shows) {
            let content = format!("BT /F0 20 Tf 20 100 Td {shown} ET");
            let (left, report) = cut(&page(&content, "", ""), square(40.0, 100.0), shown);
            assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{shown}");
            assert!(!left.contains('B'), "{shown}: {left}");
        }
    }

    /// As many states are saved as the renderer saves, and none of them holds the text
    /// matrices (9.4.1).
    #[test]
    fn a_state_is_saved_as_the_renderer_saves_it() {
        let deep = "q ".repeat(MAX_SAVED_STATES);
        let past = format!("{deep} 1 0 0 1 90 0 cm q 1 0 0 1 90 0 cm Q");
        let begins = "BT /F0 20 Tf 20 100 Td";
        for (content, x) in [
            (format!("{past} {begins} (AB) Tj ET"), 40.0),
            (format!("{begins} q (AB) Tj Q (CD) Tj ET"), 80.0),
            (format!("{begins} q 60 0 Td Q (CD) Tj ET"), 100.0),
            (format!("{begins} q 30 Tc Q (CD) Tj ET"), 40.0),
        ] {
            let (_, report) = cut(&page(&content, "", ""), square(x, 100.0), &content);
            assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{content}");
        }
    }

    /// A mask whose group shows no text is one placement in however many states it is set,
    /// and one whose group shows some is another in each: past the cap that is said.
    #[test]
    fn a_group_of_no_text_is_measured_once() {
        let resources = "/ExtGState << /Gs << /SMask << /S /Alpha /G 20 0 R >> >> >>";
        let set = |spacing: usize| format!("{spacing} Tc /Gs gs\n");
        let content: String = (0..=MAX_PLACEMENTS).map(set).collect();
        let inner = "/Resources << /XObject << /Fm 21 0 R >> >>";
        let path = "0 0 300 200 re f";
        let nested = format!("{}{}", form(20, "/Fm Do", inner), form(21, path, FACE));
        let area = square(40.0, 100.0);
        let report_of = |objects: &str| {
            let areas = [Redaction { area, mark: false }];
            redact(open(page(&content, resources, objects)), &areas).1
        };
        for objects in [form(20, path, FACE), nested] {
            assert_eq!(report_of(&objects).warnings, Vec::new());
        }
        let shows = form(20, "BT /F0 20 Tf 20 100 Td (ABCD) Tj ET", FACE);
        let named = RedactionWarning::RepeatedForm {
            form: b"Gs".to_vec(),
            placements: MAX_PLACEMENTS,
        };
        assert_eq!(report_of(&shows).warnings, [named]);
    }

    /// What a stream can go by is asked through what it draws, and one that draws itself, or
    /// more than is read for an answer, goes by everything.
    #[test]
    fn a_stream_goes_by_what_all_it_draws_does() {
        let draws = |named: u32| format!("/Resources << /XObject << /Fm {named} 0 R >> >>");
        let mut objects = [
            form(20, "0 0 9 9 re f", FACE),
            form(21, "/Fm Do", &draws(20)),
            form(22, "/Fm Do", &draws(23)),
            form(23, "(A) Tj", FACE),
            form(24, "/Fm Do", &draws(24)),
            // One that brings no resources draws what its names are where it is drawn.
            form(25, "/Fm Do", ""),
        ]
        .concat();
        let first = 100;
        let last = first + u32::try_from(MAX_PLACEMENTS).expect("it is small");
        for number in first..last {
            objects.push_str(&form(number, "/Fm Do", &draws(number + 1)));
        }
        objects.push_str(&form(last, "0 0 9 9 re f", FACE));
        objects.push_str(&form(26, "0 0 9 9 re S /Fm Do", &draws(20)));
        objects.push_str(&form(27, "0 0 1 rg /None gs", FACE));
        let editor = DocumentEditor::new(open(page("", "", &objects)));
        let scope = |named: u32| {
            let mut forms = Dict::new();
            forms.insert(editor.intern(b"Fm"), Object::Ref(ObjRef::new(named, 0)));
            let mut scope = Dict::new();
            scope.insert(editor.intern(b"XObject"), Object::Dict(forms));
            scope
        };
        let of = |gone_by: &GoneBy, number: u32, scope: &Dict| {
            let stream = ObjRef::new(number, 0);
            let object = editor.get(stream).expect("the test wrote it");
            let dict = object.as_dict().expect("a stream");
            gone_by.of(&editor, scope, (stream, dict))
        };
        let known = GoneBy::default();
        let plain = scope(20);
        let path = Parts::CLIP | Parts::ART;
        for (number, scope, parts) in [
            (20, &plain, path),
            (21, &plain, path),
            (22, &plain, Parts::ALL),
            (24, &plain, Parts::ALL),
            (25, &plain, path),
            (25, &scope(23), Parts::ALL),
            (26, &plain, path | Parts::NIB),
            (27, &plain, Parts::NONE),
            (last - 5, &plain, path),
        ] {
            assert_eq!(of(&known, number, scope), parts, "{number}");
        }
        assert_eq!(of(&GoneBy::default(), first, &plain), Parts::ALL);
    }
}

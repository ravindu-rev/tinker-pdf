//! The constructors of [`Annotation`]: one for each markup subtype of 12.5.6, a pop-up
//! window and a link, with what its own table requires, and everything else at the
//! table's default.

use tinker_pdf_cos::edit::pdf_date;
use tinker_pdf_cos::{Date, ObjRef};

use super::payload::Point;
use super::Linked;
use super::{Annotation, AnnotationFlags, AnnotationKind, AnnotationPayload, Border, FileSpec};

/// The `rect` of an annotation that its own points place, which
/// [`crate::annotate::add`] works out.
pub(super) const PLACED: (f64, f64, f64, f64) = (0.0, 0.0, 0.0, 0.0);

/// Table 164's `none`: no ending at either end of a line.
fn no_endings() -> (String, String) {
    ("None".into(), "None".into())
}

/// An annotation made here has its table's own entries at their defaults, says
/// nothing else, and prints: `/F` 4, without which it would be on the screen alone.
/// Every field is the caller's to set before [`crate::annotate::add`] writes it, and
/// the subtype's own are in [`Annotation::payload`]:
///
/// ```
/// use tinker_pdf::{Annotation, AnnotationPayload, Border};
///
/// let mut line = Annotation::line((72.0, 700.0), (300.0, 700.0));
/// line.colour = Some(vec![0.8, 0.0, 0.0]);
/// line.border = Some(Border::solid(2.0));
/// line.contents = Some("228 mm".into());
/// if let AnnotationPayload::Line { endings, caption, .. } = &mut line.payload {
///     *endings = ("ClosedArrow".into(), "ClosedArrow".into());
///     *caption = true;
/// }
/// ```
///
/// One that its own points place — a line, a polygon, a polyline, ink, a text
/// markup, a redaction over quadrilaterals — is made with a `rect` of zeros, and is
/// written with the one that holds what is drawn of it. A `rect` a caller gives it is
/// written as it is given, and what is drawn outside it is cut off (12.5.5).
impl Annotation {
    /// An annotation of any kind that says nothing but what it is, where, and its
    /// family's own entries: not even that it prints. Every other field is the
    /// caller's to set. The constructors by subtype below are what a new one is
    /// usually begun with.
    #[must_use]
    pub fn new(
        kind: AnnotationKind,
        rect: (f64, f64, f64, f64),
        payload: AnnotationPayload,
    ) -> Annotation {
        Annotation {
            reference: None,
            kind,
            rect,
            turned: None,
            contents: None,
            title: None,
            modified: None,
            modified_date: None,
            flags: AnnotationFlags::default(),
            popup: None,
            parent: None,
            has_appearance: false,
            appearances: Vec::new(),
            appearance_state: None,
            unique_name: None,
            colour: None,
            border: None,
            opacity: None,
            fill_opacity: None,
            blend_mode: None,
            optional_content: None,
            language: None,
            associated_files: Vec::new(),
            struct_parent: None,
            rich_text: None,
            subject: None,
            created: None,
            created_date: None,
            in_reply_to: None,
            reply_type: None,
            intent: None,
            external_data: None,
            payload,
            incomplete: false,
        }
    }

    /// One that is made here: it prints.
    fn made(
        kind: AnnotationKind,
        rect: (f64, f64, f64, f64),
        payload: AnnotationPayload,
    ) -> Annotation {
        Annotation {
            flags: AnnotationFlags::default().with_print(true),
            ..Annotation::new(kind, rect, payload)
        }
    }

    /// A sticky note that says `contents` (12.5.6.4), its icon in `rect`.
    #[must_use]
    pub fn text(rect: (f64, f64, f64, f64), contents: &str) -> Annotation {
        let payload = AnnotationPayload::Text {
            open: false,
            icon: "Note".into(),
            state: None,
            state_model: None,
        };
        Annotation {
            contents: Some(contents.into()),
            ..Annotation::made(AnnotationKind::Text, rect, payload)
        }
    }

    /// A reply that says `contents` to the annotation `to` (12.5.6.2): `/IRT`, and `/RT`
    /// at its default, `/R`.
    ///
    /// A reply is shown with what it answers and not by itself ([`crate::review`]), so this
    /// one has no rectangle, and no look: [`crate::annotate::add`] puts it, with no width and
    /// no height, at the upper left corner of the annotation it answers. One that is given a
    /// [`Annotation::rect`] has the look of a note there, which no render of the page shows
    /// either ([`crate::NotDrawn::Reply`]).
    #[must_use]
    pub fn reply(to: ObjRef, contents: &str) -> Annotation {
        Annotation {
            in_reply_to: Some(to),
            ..Annotation::text(PLACED, contents)
        }
    }

    /// The pop-up window that the markup annotation `parent` is read in (12.5.6.14),
    /// closed: its text, its title, its date and its colour are that annotation's.
    ///
    /// Written, the two name each other. A window has no appearance and is not printed;
    /// [`crate::DocumentEditor::add_popup_window`] draws one for a page that shows it.
    #[must_use]
    pub fn popup_window(parent: ObjRef, rect: (f64, f64, f64, f64)) -> Annotation {
        let payload = AnnotationPayload::Popup { open: false };
        Annotation {
            parent: Some(parent),
            ..Annotation::new(AnnotationKind::Popup, rect, payload)
        }
    }

    /// A link over `rect` (12.5.6.5), or over the quadrilaterals it is given
    /// ([`Annotation::quads_mut`]), with no border: Table 164's default is a box drawn
    /// round it.
    ///
    /// Where it goes is said by [`crate::annotate::add_link`] and
    /// [`crate::annotate::set_link_target`].
    #[must_use]
    pub fn link(rect: (f64, f64, f64, f64)) -> Annotation {
        let payload = AnnotationPayload::Link {
            highlight: "I".into(),
            quads: Vec::new(),
        };
        Annotation {
            border: Some(Border::solid(0.0).with_corner_radii(0.0, 0.0)),
            ..Annotation::made(AnnotationKind::Link, rect, payload)
        }
    }

    /// A text box over `rect` that shows `contents` (12.5.6.6), its text set by
    /// `default_appearance`: a font of the document's form, a size and a colour, as
    /// `/Helv 12 Tf 0 g`.
    #[must_use]
    pub fn free_text(
        rect: (f64, f64, f64, f64),
        contents: &str,
        default_appearance: &str,
    ) -> Annotation {
        let payload = AnnotationPayload::FreeText {
            default_appearance: Some(default_appearance.into()),
            quadding: 0,
            default_style: None,
            callout: Vec::new(),
            border_effect: None,
            rect_differences: None,
            line_ending: "None".into(),
        };
        Annotation {
            contents: Some(contents.into()),
            ..Annotation::made(AnnotationKind::FreeText, rect, payload)
        }
    }

    /// A text box with a line to what it is about: `/IT /FreeTextCallout`.
    ///
    /// `line` is two points or three: what the text is about, the knee where there
    /// is one, and where the line meets the box. `rect` is the box; where the line
    /// goes outside it, the annotation's `/Rect` is written to hold both, with the
    /// box where it was inside it (`/RD`).
    #[must_use]
    pub fn callout(
        rect: (f64, f64, f64, f64),
        contents: &str,
        default_appearance: &str,
        line: &[Point],
    ) -> Annotation {
        let mut annotation = Annotation::free_text(rect, contents, default_appearance);
        annotation.intent = Some("FreeTextCallout".into());
        if let AnnotationPayload::FreeText { callout, .. } = &mut annotation.payload {
            *callout = line.to_vec();
        }
        annotation
    }

    /// Text typed on the page: `/IT /FreeTextTypeWriter`, which has no box round it.
    #[must_use]
    pub fn typewriter(
        rect: (f64, f64, f64, f64),
        contents: &str,
        default_appearance: &str,
    ) -> Annotation {
        Annotation {
            intent: Some("FreeTextTypeWriter".into()),
            ..Annotation::free_text(rect, contents, default_appearance)
        }
    }

    /// A line between two points (12.5.6.7).
    ///
    /// What it measures by is its `/Measure`, [`crate::measure::set_measured`], and one
    /// that shows it is an [`Annotation::dimension`].
    #[must_use]
    pub fn line(from: Point, to: Point) -> Annotation {
        let payload = AnnotationPayload::Line {
            line: Some((from, to)),
            endings: no_endings(),
            interior_colour: None,
            leader_length: 0.0,
            leader_extension: 0.0,
            leader_offset: 0.0,
            caption: false,
            caption_position: "Inline".into(),
            caption_offset: Some((0.0, 0.0)),
        };
        Annotation::made(AnnotationKind::Line, PLACED, payload)
    }

    /// A rectangle (12.5.6.8).
    #[must_use]
    pub fn square(rect: (f64, f64, f64, f64)) -> Annotation {
        Annotation::shape(AnnotationKind::Square, rect)
    }

    /// An ellipse in a rectangle (12.5.6.8).
    #[must_use]
    pub fn circle(rect: (f64, f64, f64, f64)) -> Annotation {
        Annotation::shape(AnnotationKind::Circle, rect)
    }

    fn shape(kind: AnnotationKind, rect: (f64, f64, f64, f64)) -> Annotation {
        let payload = AnnotationPayload::Shape {
            interior_colour: None,
            border_effect: None,
            rect_differences: None,
        };
        Annotation::made(kind, rect, payload)
    }

    /// A polygon through `vertices`, closed from the last to the first (12.5.6.9).
    ///
    /// What it measures by is its `/Measure`, [`crate::measure::set_measured`], and one
    /// that shows it is an [`Annotation::dimension`].
    #[must_use]
    pub fn polygon(vertices: &[Point]) -> Annotation {
        Annotation::vertices(AnnotationKind::Polygon, vertices)
    }

    /// A polyline through `vertices`, open (12.5.6.9).
    ///
    /// What it measures by is its `/Measure`, [`crate::measure::set_measured`], and one
    /// that shows it is an [`Annotation::dimension`].
    #[must_use]
    pub fn polyline(vertices: &[Point]) -> Annotation {
        Annotation::vertices(AnnotationKind::PolyLine, vertices)
    }

    fn vertices(kind: AnnotationKind, vertices: &[Point]) -> Annotation {
        let payload = AnnotationPayload::Polygon {
            vertices: vertices.to_vec(),
            path: Vec::new(),
            endings: no_endings(),
            interior_colour: None,
            border_effect: None,
        };
        Annotation::made(kind, PLACED, payload)
    }

    /// A highlight over `quads` (12.5.6.10), one for each run of marked text: its
    /// upper left, upper right, lower left and lower right corners, the order files
    /// hold them in.
    #[must_use]
    pub fn highlight(quads: &[[f64; 8]]) -> Annotation {
        Annotation::markup(AnnotationKind::Highlight, quads)
    }

    /// An underline under `quads`, given as [`Annotation::highlight`]'s are.
    #[must_use]
    pub fn underline(quads: &[[f64; 8]]) -> Annotation {
        Annotation::markup(AnnotationKind::Underline, quads)
    }

    /// A jagged underline under `quads`, given as [`Annotation::highlight`]'s are.
    #[must_use]
    pub fn squiggly(quads: &[[f64; 8]]) -> Annotation {
        Annotation::markup(AnnotationKind::Squiggly, quads)
    }

    /// A line through `quads`, given as [`Annotation::highlight`]'s are.
    #[must_use]
    pub fn strike_out(quads: &[[f64; 8]]) -> Annotation {
        Annotation::markup(AnnotationKind::StrikeOut, quads)
    }

    fn markup(kind: AnnotationKind, quads: &[[f64; 8]]) -> Annotation {
        let payload = AnnotationPayload::TextMarkup {
            quads: quads.to_vec(),
        };
        Annotation::made(kind, PLACED, payload)
    }

    /// A caret where text is to be put in (12.5.6.11).
    #[must_use]
    pub fn caret(rect: (f64, f64, f64, f64)) -> Annotation {
        let payload = AnnotationPayload::Caret {
            rect_differences: None,
            symbol: "None".into(),
        };
        Annotation::made(AnnotationKind::Caret, rect, payload)
    }

    /// A rubber stamp (12.5.6.12): `icon` is one of Table 181's fourteen names —
    /// `Approved`, `Draft`, `TopSecret` — or one of the caller's own, which is drawn
    /// as its words.
    ///
    /// A stamp that is a picture is
    /// [`crate::DocumentEditor::add_image_stamp`]'s.
    #[must_use]
    pub fn stamp(rect: (f64, f64, f64, f64), icon: &str) -> Annotation {
        let payload = AnnotationPayload::Stamp { icon: icon.into() };
        Annotation::made(AnnotationKind::Stamp, rect, payload)
    }

    /// A freehand scrawl (12.5.6.13): the points each stroke of it goes through.
    #[must_use]
    pub fn ink(strokes: &[Vec<Point>]) -> Annotation {
        let payload = AnnotationPayload::Ink {
            strokes: strokes.to_vec(),
            path: Vec::new(),
        };
        Annotation::made(AnnotationKind::Ink, PLACED, payload)
    }

    /// A file attached to a place on the page (12.5.6.15), its icon in `rect`.
    ///
    /// `file` is one the document carries, which 7.11.4 has a file be that an annotation
    /// attaches: what [`crate::annotate::embed`] answers with for one it does not carry yet.
    /// [`FileSpec::embedded`] is its stream, by which
    /// [`crate::Document::embedded_file_data`] reads it back.
    #[must_use]
    pub fn file_attachment(rect: (f64, f64, f64, f64), file: FileSpec) -> Annotation {
        let payload = AnnotationPayload::FileAttachment {
            file: Some(file),
            icon: "PushPin".into(),
        };
        Annotation::made(AnnotationKind::FileAttachment, rect, payload)
    }

    /// A sound (12.5.6.16), its icon in `rect`: `sound` is a sound object of the
    /// document's, which is a stream (13.3).
    #[must_use]
    pub fn sound(rect: (f64, f64, f64, f64), sound: ObjRef) -> Annotation {
        let payload = AnnotationPayload::Sound {
            sound: Some(Linked::Object(sound)),
            icon: "Speaker".into(),
        };
        Annotation::made(AnnotationKind::Sound, rect, payload)
    }

    /// A mark on what is to be redacted (12.5.6.23): the text `quads` cover, given as
    /// [`Annotation::highlight`]'s are. Nothing is taken away until the redaction is
    /// applied.
    #[must_use]
    pub fn redact(quads: &[[f64; 8]]) -> Annotation {
        Annotation::redaction(PLACED, quads)
    }

    /// A mark on what is to be redacted: everything in `rect`.
    #[must_use]
    pub fn redact_rect(rect: (f64, f64, f64, f64)) -> Annotation {
        Annotation::redaction(rect, &[])
    }

    fn redaction(rect: (f64, f64, f64, f64), quads: &[[f64; 8]]) -> Annotation {
        let payload = AnnotationPayload::Redact {
            quads: quads.to_vec(),
            interior_colour: None,
            overlay: None,
            overlay_text: None,
            repeat: false,
            default_appearance: None,
            quadding: 0,
        };
        Annotation::made(AnnotationKind::Redact, rect, payload)
    }

    /// A projection (ISO 32000-2 12.5.6.24), its icon in `rect`: a comment on what is
    /// only in the document's external data, a measurement of a 3D artwork say, which
    /// [`Annotation::external_data`] names.
    #[must_use]
    pub fn projection(rect: (f64, f64, f64, f64)) -> Annotation {
        Annotation::made(
            AnnotationKind::Projection,
            rect,
            AnnotationPayload::Projection,
        )
    }

    /// Says when the annotation was last changed: [`Annotation::modified`] as 7.9.4
    /// spells it, and [`Annotation::modified_date`].
    ///
    /// False, with nothing changed, for a date the syntax cannot spell: a year of
    /// five figures, a thirteenth month.
    pub fn set_modified(&mut self, date: Date) -> bool {
        let Some(text) = pdf_date(&date, (1, 7)) else {
            return false;
        };
        (self.modified, self.modified_date) = (Some(text), Some(date));
        true
    }

    /// Says when the annotation was made: [`Annotation::created`] as 7.9.4 spells
    /// it, and [`Annotation::created_date`]. False as [`Annotation::set_modified`] is.
    pub fn set_created(&mut self, date: Date) -> bool {
        let Some(text) = pdf_date(&date, (1, 7)) else {
            return false;
        };
        (self.created, self.created_date) = (Some(text), Some(date));
        true
    }
}

/// `/BS /D` where a `/BS` has none: three units drawn and three not (Table 166).
pub(super) const DASHES: f64 = 3.0;

impl Border {
    /// A solid border.
    #[must_use]
    pub fn solid(width: f64) -> Border {
        Border::styled(width, "S")
    }

    /// A dashed border: `dash` is the lengths of its dashes and its gaps in turn.
    #[must_use]
    pub fn dashed(width: f64, dash: &[f64]) -> Border {
        Border {
            dash: dash.to_vec(),
            ..Border::styled(width, "D")
        }
    }

    /// A border of one of Table 166's styles: `S`, `D`, `B`, `I` or `U`.
    #[must_use]
    pub fn styled(width: f64, style: &str) -> Border {
        Border {
            width,
            style: style.into(),
            dash: vec![DASHES],
            corner_radii: None,
        }
    }

    /// The same border with its corners rounded, by `horizontal` along it and
    /// `vertical` up it. It is then written as `/Border` and not as `/BS`, which has
    /// no corners to round, and is solid or dashed: `/Border` has no other style.
    #[must_use]
    pub fn with_corner_radii(mut self, horizontal: f64, vertical: f64) -> Border {
        self.corner_radii = Some((horizontal, vertical));
        if self.style != "D" {
            self.dash = Vec::new();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: (f64, f64, f64, f64) = (10.0, 10.0, 90.0, 40.0);

    /// **What a kind's own entries are before anything is stated is what a file
    /// that states none of them is read as**, for every subtype there is and one
    /// there is not; and one made whole says no more than that.
    #[test]
    fn a_kinds_payload_is_that_of_an_annotation_that_states_nothing() {
        let subtypes = [
            "Text",
            "Link",
            "FreeText",
            "Line",
            "Square",
            "Circle",
            "Polygon",
            "PolyLine",
            "Highlight",
            "Underline",
            "Squiggly",
            "StrikeOut",
            "Caret",
            "Stamp",
            "Ink",
            "Popup",
            "FileAttachment",
            "Sound",
            "Movie",
            "Screen",
            "Widget",
            "PrinterMark",
            "TrapNet",
            "Watermark",
            "Redact",
            "3D",
            "Projection",
            "RichMedia",
            "Nonesuch",
        ];
        let each = subtypes.map(|name| format!("<</Subtype/{name}/Rect[10 10 90 40]>>"));
        let file = format!(
            "%PDF-2.0\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n\
             2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 100]>> endobj\n\
             3 0 obj <</Type/Page/Parent 2 0 R/Annots[{}]>> endobj\n\
             trailer <</Root 1 0 R/Size 4>>\n",
            each.concat()
        );
        let document = crate::Document::open(file.into_bytes()).expect("it is repaired");
        let read = document.page(0).expect("a page").annotations();
        assert_eq!(read.len(), subtypes.len());
        for (name, read) in subtypes.iter().zip(read) {
            assert_eq!(read.kind, AnnotationKind::from_name(name.as_bytes()));
            let made = Annotation::new(read.kind.clone(), RECT, AnnotationPayload::of(&read.kind));
            assert_eq!(made, read, "{name}");
        }
        for kind in [AnnotationKind::Unnamed, AnnotationKind::Unreadable] {
            assert_eq!(AnnotationPayload::of(&kind), AnnotationPayload::None);
        }
    }

    /// A date is said in both ways at once, or, where 7.9.4 cannot spell it, not at
    /// all.
    #[test]
    fn a_date_is_set_as_the_syntax_spells_it() {
        let date = Date {
            year: 2026,
            month: 2,
            day: 3,
            hour: 4,
            minute: 5,
            second: 6,
            utc_offset_minutes: Some(-90),
        };
        let mut square = Annotation::square(RECT);
        assert!(square.set_modified(date));
        assert!(square.set_created(Date {
            utc_offset_minutes: None,
            ..date
        }));
        assert_eq!(square.modified.as_deref(), Some("D:20260203040506-01'30'"));
        assert_eq!(square.modified_date, Some(date));
        assert_eq!(square.created.as_deref(), Some("D:20260203040506"));
        let was = square.clone();
        assert!(!square.set_modified(Date { month: 13, ..date }));
        assert!(!square.set_created(Date {
            year: 10_000,
            ..date
        }));
        assert_eq!(square, was);
    }

    /// One that is made here prints, says nothing it was not told, and has the
    /// entries its own table requires.
    #[test]
    fn what_is_made_prints_and_has_what_its_table_requires() {
        let sound = ObjRef { num: 9, gen: 0 };
        let file = FileSpec {
            name: Some("a.txt".into()),
            description: None,
            embedded: None,
        };
        let quads = [[0.0, 9.0, 9.0, 9.0, 0.0, 0.0, 9.0, 0.0]];
        let points = [(0.0, 0.0), (9.0, 0.0), (9.0, 9.0)];
        let da = "/Helv 0 Tf 0 g";
        let made = [
            Annotation::text(RECT, "A"),
            Annotation::free_text(RECT, "A", da),
            Annotation::callout(RECT, "A", da, &points),
            Annotation::typewriter(RECT, "A", da),
            Annotation::line(points[0], points[1]),
            Annotation::square(RECT),
            Annotation::circle(RECT),
            Annotation::polygon(&points),
            Annotation::polyline(&points),
            Annotation::highlight(&quads),
            Annotation::underline(&quads),
            Annotation::squiggly(&quads),
            Annotation::strike_out(&quads),
            Annotation::caret(RECT),
            Annotation::stamp(RECT, "Sold"),
            Annotation::ink(&[points.to_vec()]),
            Annotation::file_attachment(RECT, file),
            Annotation::sound(RECT, sound),
            Annotation::redact(&quads),
            Annotation::redact_rect(RECT),
            Annotation::projection(RECT),
        ];
        for annotation in made {
            let kind = &annotation.kind;
            assert!(kind.is_markup(), "{kind:?}");
            assert!(annotation.payload.is_of(kind), "{kind:?}");
            assert_ne!(annotation.payload.carries_required(), Some(false));
            assert_eq!(annotation.flags.raw(), 4, "{kind:?}");
            let silent = Annotation {
                contents: annotation.contents.clone(),
                intent: annotation.intent.clone(),
                ..Annotation::made(kind.clone(), annotation.rect, annotation.payload.clone())
            };
            assert_eq!(annotation, silent, "{kind:?}");
        }
    }

    /// A reply is a note that says what it answers and is nowhere, a window says whose it
    /// is and is not printed, and a link has no border and is printed, like a markup.
    #[test]
    fn what_goes_with_others_is_made() {
        let other = ObjRef { num: 9, gen: 0 };
        let reply = Annotation::reply(other, "Yes");
        let mut note = Annotation::text((0.0, 0.0, 0.0, 0.0), "Yes");
        assert_eq!(reply.replies_to(), Some(other));
        note.in_reply_to = Some(other);
        assert_eq!(reply, note);
        note.reply_type = Some("Group".into());
        assert_eq!(note.replies_to(), None);

        let window = Annotation::popup_window(other, RECT);
        assert_eq!((window.parent, window.flags.raw()), (Some(other), 0));
        let link = Annotation::link(RECT);
        let border = link.border.as_ref().expect("a border");
        assert_eq!((border.width, border.corner_radii), (0.0, Some((0.0, 0.0))));
        assert_eq!(link.flags.raw(), 4);
        for made in [window, link] {
            assert!(!made.kind.is_markup() && made.payload.is_of(&made.kind));
        }
    }

    /// A border is what reading one back answers: a `/BS`'s dash is Table 166's
    /// default until it is given, and corners are a `/Border`'s, which has none.
    #[test]
    fn a_border_is_made_as_it_is_read() {
        let solid = Border::solid(2.0);
        assert_eq!((solid.style.as_str(), solid.width), ("S", 2.0));
        assert_eq!(solid.dash, [DASHES]);
        assert_eq!(solid.corner_radii, None);
        let round = solid.with_corner_radii(4.0, 3.0);
        assert_eq!(round.corner_radii, Some((4.0, 3.0)));
        assert!(round.dash.is_empty());
        let dashed = Border::dashed(1.0, &[5.0, 2.0]).with_corner_radii(0.0, 0.0);
        assert_eq!((dashed.style.as_str(), dashed.dash), ("D", vec![5.0, 2.0]));
    }
}

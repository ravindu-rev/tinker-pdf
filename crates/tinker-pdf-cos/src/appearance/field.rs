//! The box a field's widget is drawn in (12.5.6.19): its ground and its border, in the
//! colours `/MK` gives them (Table 189), and how `/R` has it turned on its page. A field's
//! text is set in it by `crate::fill`, a button's mark by `super::widget` and a push
//! button's face by `super::face`, by the design `docs/design/annotation-looks.md` states.

use crate::fill::colour_of;
use crate::form::{acro_form_in, inherited_in, kind_in, FieldKind};
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::border::Border;
use super::entries::{dict_in, numbers_of, rgb_of};
use super::paint::{circle, dash, inset, op};
use super::poster::{quarters_in, Turned};

/// How the box of a field's widget is drawn, and in which colour what is in it. What is read
/// of a widget ([`FieldLook::of`]) and what a field is created with are of the one type, so
/// a look that is written reads back as itself.
///
/// A colour is one number for a grey, three for an RGB one or four for a CMYK one, each from
/// zero to one, as `/MK` has them (12.5.6.19 Table 189).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{FieldBorder, FieldLook};
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // Blue text on a pale ground, in a grey line, that reads up the page.
/// let look = FieldLook {
///     background: Some(vec![0.95, 0.95, 1.0]),
///     border: Some(FieldBorder::new(vec![0.5])),
///     text: vec![0.0, 0.0, 0.6],
///     rotation: 90,
/// };
/// let rect = Rect { x0: 20.0, y0: 10.0, x1: 40.0, y1: 90.0 };
/// let line = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// let made = NewField { look: look.clone(), ..NewField::new("spine", line) };
/// let made = editor.add_field(&made)?;
/// assert_eq!(editor.field_look(made), Some(look));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct FieldLook {
    /// What the box is filled with, `/MK`'s `/BG`: nothing where there is none.
    pub background: Option<Vec<f64>>,
    /// The border just inside the box, none where there is none.
    pub border: Option<FieldBorder>,
    /// The colour of the field's text, or of the mark of a check box or a radio button,
    /// which its `/DA` sets (12.7.3.3): black where it sets none.
    pub text: Vec<f64>,
    /// How far what is in the box is turned on the page, counter-clockwise, in degrees,
    /// `/MK`'s `/R`: 0, 90, 180 or 270. A box that is turned by a quarter is as wide as its
    /// rectangle is high.
    pub rotation: u16,
}

impl Default for FieldLook {
    fn default() -> FieldLook {
        FieldLook {
            background: None,
            border: None,
            text: vec![0.0],
            rotation: 0,
        }
    }
}

/// The border of a field's widget.
///
/// ```
/// # use tinker_pdf_cos::appearance::{FieldBorder, FieldBorderStyle, FieldLook};
/// // A line of the field's own colour under it, and no box.
/// let line = FieldBorder {
///     width: 0.5,
///     style: FieldBorderStyle::Underline,
///     ..FieldBorder::new(vec![0.0, 0.0, 0.6])
/// };
/// let look = FieldLook { text: line.colour.clone(), border: Some(line), ..FieldLook::default() };
/// assert_eq!(look.text, [0.0, 0.0, 0.6]);
/// assert_eq!(FieldBorder::new(vec![0.0]).style, FieldBorderStyle::Solid);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct FieldBorder {
    /// Its colour, `/MK`'s `/BC`, as [`FieldLook`] has colours.
    pub colour: Vec<f64>,
    /// How wide it is in units of user space, `/BS`'s `/W` (12.5.4 Table 166).
    pub width: f64,
    /// How it is drawn, `/BS`'s `/S`.
    pub style: FieldBorderStyle,
}

impl FieldBorder {
    /// A solid one of `colour`, one unit wide, which is Table 166's default.
    #[must_use]
    pub fn new(colour: Vec<f64>) -> FieldBorder {
        FieldBorder {
            colour,
            width: 1.0,
            style: FieldBorderStyle::Solid,
        }
    }
}

/// How the border of a field's widget is drawn (12.5.4 Table 166).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{FieldBorder, FieldBorderStyle, FieldLook};
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Object, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
/// # let line = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// // Three units of a line and two of a gap.
/// let style = FieldBorderStyle::Dashed(vec![3.0, 2.0]);
/// let border = Some(FieldBorder { style, ..FieldBorder::new(vec![0.0]) });
/// let look = FieldLook { border, ..FieldLook::default() };
/// editor.add_field(&NewField { look, ..NewField::new("cut", line) })?;
/// let written = editor.object_at("/Root/AcroForm/Fields/0/BS/S")?;
/// assert_eq!(written, Object::Name(editor.intern(b"D")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum FieldBorderStyle {
    /// `/S`: a line round the box.
    Solid,
    /// `/D`: a dashed one, by how long the dashes and the gaps between them are in turn
    /// (8.4.3.6).
    Dashed(Vec<f64>),
    /// `/B`: a line, and in it a band that has the box stand out of the page.
    Beveled,
    /// `/I`: a line, and in it a band that has the box sunk in the page.
    Inset,
    /// `/U`: a line along the foot of the box and none round it.
    Underline,
}

impl FieldLook {
    /// How `widget`, one of a field's, looks, or `None` where it is no dictionary. An entry
    /// that is not what its table has it be is as one that is not there.
    ///
    /// Plumbing, hidden as [`crate::DocumentEditor::record_copy`] is and for its reason:
    /// a document and an editor each have the call that reads theirs.
    #[doc(hidden)]
    #[must_use]
    pub fn of(doc: &dyn Resolve, widget: ObjRef) -> Option<FieldLook> {
        let object = doc.get(widget).ok()?;
        let dict = object.as_dict()?;
        let looks = dict_in(doc, dict, b"MK").ok().flatten();
        let looks = looks.unwrap_or_default();
        let border = colour_in(doc, &looks, b"BC").map(|colour| {
            let border = Border::or_a_line(doc, dict);
            FieldBorder {
                colour,
                width: border.width,
                style: border.field_style(),
            }
        });
        // The form's own default is that of the fields whose text is their value (12.7.3.3).
        let kind = kind_in(doc, widget);
        let is_mark = matches!(kind, Some(FieldKind::Checkbox | FieldKind::Radio));
        let da = doc.intern(b"DA");
        let own = inherited_in(doc, widget, da, |da| da.as_string().is_some());
        let own = own.or_else(|| {
            let form = acro_form_in(doc).filter(|_| !is_mark);
            form?.get(da).cloned()
        });
        let own = own.map(|own| doc.resolve(&own));
        let own = own.as_deref().and_then(Object::as_string);
        let text = own.and_then(|own| colour_of(&own.bytes));
        Some(FieldLook {
            background: colour_in(doc, &looks, b"BG"),
            border,
            text: text.unwrap_or_else(|| FieldLook::default().text),
            rotation: u16::from(quarters_in(doc, &looks, b"R").unwrap_or(0)) * 90,
        })
    }
}

/// How far in from the edges of its box a field's text is set.
const PAD: f64 = 2.0;

/// The box of a field's widget, its lower left corner at the origin.
pub(crate) struct FieldBox {
    /// The box as what is in it stands, and the matrix that turns that on the page.
    turned: Turned,
    ground: Option<Vec<f64>>,
    /// The colour of its border, `None` where none is drawn.
    edge: Option<Vec<f64>>,
    /// Its border, of no width where none is drawn.
    border: Border,
    /// Whether its widget says neither a ground nor a border, not even one of no width.
    is_unsaid: bool,
}

impl FieldBox {
    /// The box of a widget that says nothing of its look.
    pub(crate) fn plain(rect: Rect) -> FieldBox {
        FieldBox {
            turned: Turned::of(at_the_origin(rect), 0),
            ground: None,
            edge: None,
            border: Border::none(),
            is_unsaid: true,
        }
    }

    /// The box of `widget`, whose `/Rect` is `rect`. A field shows its value whatever its
    /// widget says of the look of it, so an entry that is not what its table has it be
    /// says nothing.
    pub(crate) fn of(doc: &dyn Resolve, widget: &Dict, rect: Rect) -> FieldBox {
        let looks = dict_in(doc, widget, b"MK").ok().flatten();
        let looks = looks.unwrap_or_default();
        let edge = colour_in(doc, &looks, b"BC");
        let border = match edge {
            Some(_) => Border::or_a_line(doc, widget),
            None => Border::none(),
        };
        let quarters = quarters_in(doc, &looks, b"R").unwrap_or(0);
        let ground = colour_in(doc, &looks, b"BG");
        FieldBox {
            turned: Turned::of(at_the_origin(rect), quarters),
            is_unsaid: ground.is_none() && edge.is_none(),
            ground,
            edge: edge.filter(|_| border.width > 0.0),
            border,
        }
    }

    /// How wide and how high it is, as what is in it stands.
    pub(crate) fn size(&self) -> (f64, f64) {
        (self.turned.width, self.turned.height)
    }

    /// The matrix that stands what is in it as its page has it.
    pub(crate) fn matrix(&self) -> [f64; 6] {
        self.turned.matrix
    }

    /// The whole of it, its border too.
    pub(super) fn whole(&self) -> Rect {
        let (x1, y1) = self.size();
        Rect {
            x0: 0.0,
            y0: 0.0,
            x1,
            y1,
        }
    }

    /// Whether its widget says neither a ground nor a border: a button that is off is then
    /// drawn in a frame, which one that is given a border of no width does without.
    pub(super) fn is_unsaid(&self) -> bool {
        self.is_unsaid
    }

    /// What is inside its border.
    pub(crate) fn inside(&self) -> Rect {
        inset(self.whole(), self.border.depth())
    }

    /// Where text is set in it: two units in from its edges, or as far again as its border
    /// goes where that is more, so that a border of one unit leaves text where it would be
    /// with none.
    pub(crate) fn room(&self) -> Rect {
        inset(self.whole(), PAD.max(2.0 * self.border.depth()))
    }

    /// The colour under what is in it, where it has one.
    pub(crate) fn ground(&self) -> Option<[f64; 3]> {
        self.ground.as_deref().and_then(rgb_of)
    }

    /// Draws its ground and its border, to the edges of the box or, `round`, as the largest
    /// circle there is in it.
    pub(crate) fn draw(&self, out: &mut Vec<u8>, round: bool) {
        if self.ground.is_none() && self.edge.is_none() {
            return;
        }
        let whole = self.whole();
        let (w, h) = self.size();
        let half = w.min(h) / 2.0;
        let ring = |out: &mut Vec<u8>| {
            let along = (half - self.border.width / 2.0).max(0.0);
            circle(out, w / 2.0, h / 2.0, along);
        };
        out.extend_from_slice(b"q\n");
        if let Some(ground) = &self.ground {
            op(out, ground, operator(ground, FILLING));
            if round {
                ring(out);
            } else {
                self.border.ground(out, whole);
            }
            out.extend_from_slice(b"f\n");
        }
        if let Some(edge) = &self.edge {
            op(out, edge, operator(edge, STROKING));
            op(out, &[self.border.width], b"w");
            if let Some(pattern) = &self.border.dash {
                dash(out, pattern, 0.0);
            }
            if round && !self.border.is_underline() {
                ring(out);
                out.extend_from_slice(b"S\n");
                let square = Rect {
                    x0: w / 2.0 - half,
                    y0: h / 2.0 - half,
                    x1: w / 2.0 + half,
                    y1: h / 2.0 + half,
                };
                self.border.emboss_ellipse(out, square, self.ground());
            } else {
                self.border.draw(out, whole, self.ground());
            }
        }
        out.extend_from_slice(b"Q\n");
    }
}

fn at_the_origin(rect: Rect) -> Rect {
    Rect {
        x0: 0.0,
        y0: 0.0,
        x1: (rect.x1 - rect.x0).max(0.0),
        y1: (rect.y1 - rect.y0).max(0.0),
    }
}

/// The colour the entry `key` of a widget's `/MK` gives (Table 189): one number for a grey,
/// three for an RGB one or four for a CMYK one. `None` where there is none, which an empty
/// one says too.
pub(crate) fn colour_in(doc: &dyn Resolve, looks: &Dict, key: &[u8]) -> Option<Vec<f64>> {
    let components = numbers_of(doc, looks, key, 4).ok().flatten()?;
    rgb_of(&components)?;
    Some(components.iter().map(|v| v.clamp(0.0, 1.0)).collect())
}

/// The operators that set the colour of what is filled (8.6.8): a grey one, an RGB one and
/// a CMYK one.
pub(crate) const FILLING: [&[u8]; 3] = [b"g", b"rg", b"k"];
/// Those that set the colour of what is stroked.
pub(super) const STROKING: [&[u8]; 3] = [b"G", b"RG", b"K"];

/// Which of `operators` sets `colour`, by how many numbers it is of.
pub(crate) fn operator(colour: &[f64], operators: [&'static [u8]; 3]) -> &'static [u8] {
    let [grey, rgb, cmyk] = operators;
    match colour.len() {
        1 => grey,
        3 => rgb,
        _ => cmyk,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{helvetica_form, parsed};
    use super::*;

    fn box_of(entries: &str) -> FieldBox {
        let doc = helvetica_form();
        let widget = parsed(&doc, &format!("<< /Subtype /Widget {entries} >>"));
        let rect = Rect {
            x0: 10.0,
            y0: 10.0,
            x1: 50.0,
            y1: 30.0,
        };
        FieldBox::of(&doc, &widget, rect)
    }

    fn drawn(entries: &str, round: bool) -> String {
        let mut out = Vec::new();
        box_of(entries).draw(&mut out, round);
        String::from_utf8(out).expect("operators")
    }

    /// The ground is filled to the edges of the box and the border drawn just inside them,
    /// each in the space its colour has numbers for. Nothing is written for a widget that
    /// says neither, or what is no colour.
    #[test]
    fn a_box_is_drawn_in_the_colours_of_its_widget() {
        for (entries, content) in [
            ("", ""),
            ("/MK << /R 90 >> /BS << /W 3 >>", ""),
            ("/MK << /BG [] /BC [] >>", ""),
            ("/MK << /BG [0.1 0.2] /BC (red) >>", ""),
            ("/MK << /BC [1] >> /BS << /W 0 >>", ""),
            ("/MK << /BG [0.9] >>", "q\n0.9 g\n0 0 40 20 re\nf\nQ\n"),
            (
                "/MK << /BC [1 0 0] >>",
                "q\n1 0 0 RG\n1 w\n0.5 0.5 39 19 re\nS\nQ\n",
            ),
            (
                "/MK << /BG [1 1 0] /BC [0 1 1 0.5] >> /BS << /W 2 /S /D /D [4 1] >>",
                "q\n1 1 0 rg\n0 0 40 20 re\nf\n0 1 1 0.5 K\n2 w\n[4 1] 0 d\n1 1 38 18 re\nS\nQ\n",
            ),
            (
                "/MK << /BC [0] >> /BS << /W 2 /S /U >>",
                "q\n0 G\n2 w\n0 1 m\n40 1 l\nS\nQ\n",
            ),
            // What is no border is the line a border is by default.
            (
                "/MK << /BC [0] >> /BS << /W 2 /S /Wavy >>",
                "q\n0 G\n1 w\n0.5 0.5 39 19 re\nS\nQ\n",
            ),
        ] {
            assert_eq!(drawn(entries, false), content, "{entries}");
        }
        let beveled = drawn("/MK << /BG [0.5] /BC [0] >> /BS << /W 2 /S /B >>", false);
        assert!(beveled.contains("0.75 0.75 0.75 rg\n2 2 m\n2 18 l\n38 18 l\n"));
        assert!(beveled.contains("0.25 0.25 0.25 rg\n2 2 m\n38 2 l\n38 18 l\n"));
    }

    /// A round box is the largest circle in the widget's, its line inside it.
    #[test]
    fn a_round_box_is_a_circle() {
        let ground = drawn("/MK << /BG [0.9] >>", true);
        assert!(ground.starts_with("q\n0.9 g\n10 10 m\n10 15.5228 14.4772 20 20 20 c\n"));
        assert!(ground.ends_with("h\nf\nQ\n"));
        let ring = drawn("/MK << /BC [0] >> /BS << /W 2 /S /I >>", true);
        assert!(ring.starts_with("q\n0 G\n2 w\n11 10 m\n"));
        // An inset one's bands are its own line again, in two halves.
        assert_eq!(ring.matches("S\n").count(), 3);
        assert!(ring.contains("0.5 0.5 0.5 RG\n"));
        let foot = drawn("/MK << /BC [0] >> /BS << /S /U >>", true);
        assert_eq!(foot, "q\n0 G\n1 w\n0 0.5 m\n40 0.5 l\nS\nQ\n");
    }

    /// Text is two units in, or twice as far as the border goes where that is more; a mark
    /// or an icon is anywhere inside the border.
    #[test]
    fn what_is_in_a_box_keeps_clear_of_its_border() {
        let border = |width: f64, style: &str| {
            let place = box_of(&format!(
                "/MK << /BC [0] >> /BS << /W {width} /S /{style} >>"
            ));
            (place.room().x0, place.inside().x0)
        };
        assert_eq!(box_of("").room().x0, 2.0);
        assert_eq!(border(1.0, "S"), (2.0, 1.0));
        assert_eq!(border(3.0, "D"), (6.0, 3.0));
        assert_eq!(border(1.0, "B"), (4.0, 2.0));
        // One wider than the box is all of it.
        assert_eq!(border(90.0, "S"), (20.0, 20.0));
    }

    /// `/R` turns what is in the box counterclockwise about its page's: the corner it starts
    /// from is carried to the next one round, and a turn of a quarter has the box as wide as
    /// it was high.
    #[test]
    fn what_is_in_a_box_is_turned_with_it() {
        for (degrees, size, origin, along) in [
            ("0", (40.0, 20.0), (0.0, 0.0), (1.0, 0.0)),
            ("90", (20.0, 40.0), (40.0, 0.0), (0.0, 1.0)),
            ("180", (40.0, 20.0), (40.0, 20.0), (-1.0, 0.0)),
            ("270", (20.0, 40.0), (0.0, 20.0), (0.0, -1.0)),
            ("-90", (20.0, 40.0), (0.0, 20.0), (0.0, -1.0)),
            ("45", (40.0, 20.0), (0.0, 0.0), (1.0, 0.0)),
        ] {
            let place = box_of(&format!("/MK << /R {degrees} >>"));
            assert_eq!(place.size(), size, "{degrees}");
            let [a, b, _, _, e, f] = place.matrix();
            assert_eq!(((e, f), (a, b)), (origin, along), "{degrees}");
        }
    }
}

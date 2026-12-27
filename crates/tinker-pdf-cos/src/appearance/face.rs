//! A push button's face (12.5.6.19 Table 189): its caption, set as its `/DA` says, and its
//! icon, the one beside the other as `/TP` has it. How much room each of the two has is
//! stated in `docs/design/annotation-looks.md`.

use crate::fill::{clip, fitted, FieldLine, FieldText, TextLayout};
use crate::form::{kind_in, FieldKind};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::{integer_at, Resolve};
use crate::write::StreamData;

use super::entries::{dict_in, text_in};
use super::field::FieldBox;
use super::paint::boxed;
use super::poster::{box_of, IconFit, Turned};
use super::stamp::size_of;
use super::text::{paragraphs, CAPITAL, LEADING};
use super::Look;

/// How far a caption is from the icon that is at its left or its right.
const GAP: f64 = 2.0;

/// What a push button shows (12.5.6.19 Table 189): a caption, `/MK`'s `/CA`, an icon, its
/// `/I`, or both, the one beside the other as its `/TP` has it.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{ButtonFace, CaptionPlace};
/// # use tinker_pdf_cos::{
/// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, NewField, NewFieldKind,
/// #     Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let arrow = FormXObject {
/// #     bbox: [0.0, 0.0, 10.0, 10.0],
/// #     matrix: None,
/// #     group: None,
/// #     content: b"0 0 m 10 5 l 0 10 l f",
/// # };
/// let arrow = editor.add_form(&arrow, Dict::new()).ok_or("not a form")?;
/// let face = ButtonFace::Both {
///     caption: "Next".to_string(),
///     icon: arrow,
///     place: CaptionPlace::Left,
/// };
/// let rect = Rect { x0: 20.0, y0: 20.0, x1: 100.0, y1: 44.0 };
/// let button = NewFieldKind::PushButton { page: 0, rect, face };
/// let button = editor.add_field(&NewField::new("next", button))?;
/// let shown = editor.button_face(button).ok_or("no button")?;
/// assert_eq!((shown.caption(), shown.icon()), (Some("Next"), Some(arrow)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonFace {
    /// A caption alone (`/TP 0`). A button with an empty one is its box and nothing in it.
    Caption(String),
    /// An icon alone (`/TP 1`): a form XObject (8.10) of the document's. A button may be
    /// created with an image XObject (8.9) too, which is then drawn by a form of its own.
    Icon(ObjRef),
    /// Both.
    Both {
        /// The caption.
        caption: String,
        /// The icon, as [`ButtonFace::Icon`] has it.
        icon: ObjRef,
        /// Where the caption is.
        place: CaptionPlace,
    },
}

/// Where a push button's caption is beside its icon (Table 189's `/TP`).
///
/// A button for each of the places, to choose among:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{ButtonFace, CaptionPlace};
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, ImageData, NewField, NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 200.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let dot = ImageData::Gray8 { width: 1, height: 1, data: &[90] };
/// # let icon = editor.add_image(&dot).ok_or("not an image")?;
/// for (place, y0) in CaptionPlace::ALL.into_iter().zip([160.0, 125.0, 90.0, 55.0, 20.0]) {
///     let face = ButtonFace::Both { caption: format!("{place:?}"), icon, place };
///     let rect = Rect { x0: 20.0, y0, x1: 120.0, y1: y0 + 30.0 };
///     let button = NewFieldKind::PushButton { page: 0, rect, face };
///     editor.add_field(&NewField::new(format!("place.{place:?}"), button))?;
/// }
/// assert_eq!(editor.fields().len(), 5);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptionPlace {
    /// Below it: `/TP 2`.
    Below,
    /// Above it: `/TP 3`.
    Above,
    /// At the right of it: `/TP 4`.
    Right,
    /// At the left of it: `/TP 5`.
    Left,
    /// On it: `/TP 6`.
    Over,
}

impl CaptionPlace {
    /// Every place, in the order of `/TP`.
    pub const ALL: [CaptionPlace; 5] = [
        CaptionPlace::Below,
        CaptionPlace::Above,
        CaptionPlace::Right,
        CaptionPlace::Left,
        CaptionPlace::Over,
    ];

    /// Its `/TP`.
    fn position(self) -> i64 {
        match self {
            CaptionPlace::Below => 2,
            CaptionPlace::Above => 3,
            CaptionPlace::Right => 4,
            CaptionPlace::Left => 5,
            CaptionPlace::Over => 6,
        }
    }
}

impl ButtonFace {
    /// What `widget` shows, or `None` where it is no push button's. An entry that is not what
    /// the table has it be is as one that is not there.
    ///
    /// Plumbing, hidden as [`crate::DocumentEditor::record_copy`] is and for its reason:
    /// a document and an editor each have the call that reads theirs.
    #[doc(hidden)]
    #[must_use]
    pub fn of(doc: &dyn Resolve, widget: ObjRef) -> Option<ButtonFace> {
        kind_in(doc, widget).filter(|kind| *kind == FieldKind::PushButton)?;
        let object = doc.get(widget).ok()?;
        let looks = dict_in(doc, object.as_dict()?, b"MK").ok().flatten();
        let looks = looks.unwrap_or_default();
        Some(ButtonFace::said_by(doc, &looks, ButtonLook::Normal))
    }

    /// The face that `looks`, a push button's `/MK`, says it has in one of its looks: its own
    /// there, and that of the normal one where it has none.
    fn said_by(doc: &dyn Resolve, looks: &Dict, look: ButtonLook) -> ButtonFace {
        let (captions, icons) = look.faces();
        let mut captions = captions.iter();
        let caption = captions.find_map(|key| text_in(doc, looks, key).ok().flatten());
        let caption = caption.unwrap_or_default();
        let mut icons = icons.iter();
        let icon = icons.find_map(|key| {
            let icon = doc.object_named(looks.get(doc.intern(key))?)?;
            doc.is_stream(icon).then_some(icon)
        });
        let position = integer_at(doc, looks, doc.intern(b"TP")).unwrap_or(0);
        match (position, icon) {
            (1, Some(icon)) => ButtonFace::Icon(icon),
            (1, None) => ButtonFace::Caption(String::new()),
            (_, icon) => {
                let mut places = CaptionPlace::ALL.into_iter();
                let place = places.find(|place| place.position() == position);
                match icon.zip(place) {
                    Some((icon, place)) => ButtonFace::Both {
                        caption,
                        icon,
                        place,
                    },
                    None => ButtonFace::Caption(caption),
                }
            }
        }
    }

    /// Its caption, `None` where it is an icon alone.
    #[must_use]
    pub fn caption(&self) -> Option<&str> {
        match self {
            ButtonFace::Caption(caption) | ButtonFace::Both { caption, .. } => Some(caption),
            ButtonFace::Icon(_) => None,
        }
    }

    /// Its icon, `None` where it is a caption alone.
    #[must_use]
    pub fn icon(&self) -> Option<ObjRef> {
        match self {
            ButtonFace::Icon(icon) | ButtonFace::Both { icon, .. } => Some(*icon),
            ButtonFace::Caption(_) => None,
        }
    }

    /// Its `/TP`.
    pub(crate) fn position(&self) -> i64 {
        match self {
            ButtonFace::Caption(_) => 0,
            ButtonFace::Icon(_) => 1,
            ButtonFace::Both { place, .. } => place.position(),
        }
    }
}

/// One of the looks of a push button (12.5.5 Table 168).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonLook {
    /// The one it has.
    Normal,
    /// The one it has with the cursor on it.
    Rollover,
    /// The one it has while it is pressed.
    Down,
}

impl ButtonLook {
    /// Every one there is.
    pub(crate) const ALL: [ButtonLook; 3] =
        [ButtonLook::Normal, ButtonLook::Rollover, ButtonLook::Down];

    /// The entry of an appearance dictionary that it is.
    pub(crate) fn key(self) -> &'static [u8] {
        match self {
            ButtonLook::Normal => b"N",
            ButtonLook::Rollover => b"R",
            ButtonLook::Down => b"D",
        }
    }

    /// The entries of `/MK` that its caption is, and those that its icon is: the first of
    /// each that is there.
    fn faces(self) -> (&'static [&'static [u8]], &'static [&'static [u8]]) {
        match self {
            ButtonLook::Normal => (&[b"CA"], &[b"I"]),
            ButtonLook::Rollover => (&[b"RC", b"CA"], &[b"RI", b"I"]),
            ButtonLook::Down => (&[b"AC", b"CA"], &[b"IX", b"I"]),
        }
    }
}

/// What an XObject given for an icon is.
pub(crate) enum Icon {
    /// A form, with a box of some size.
    Form,
    /// An image, so many samples wide and so many high.
    Image(f64, f64),
}

impl Icon {
    /// What `icon` is, `None` where nothing is drawn by it.
    pub(crate) fn of(doc: &dyn Resolve, icon: ObjRef) -> Option<Icon> {
        match size_of(doc, icon) {
            Some((width, height)) => Some(Icon::Image(width, height)),
            None => box_of(doc, &Object::Ref(icon)).ok().map(|_| Icon::Form),
        }
    }
}

/// One look of `widget`, a push button's, in `place`: what its `/MK` says it shows there, the
/// caption set as `layout` says and the icon fitted as `/IF` does.
pub(crate) fn push_button(
    doc: &dyn Resolve,
    place: &FieldBox,
    widget: &Dict,
    look: ButtonLook,
    layout: &TextLayout<'_>,
) -> StreamData {
    let looks = dict_in(doc, widget, b"MK").ok().flatten();
    let looks = looks.unwrap_or_default();
    let face = ButtonFace::said_by(doc, &looks, look);
    let texts: Vec<&str> = match face.caption() {
        Some(caption) if !caption.is_empty() => paragraphs(caption).collect(),
        _ => Vec::new(),
    };
    let beside = match face {
        ButtonFace::Both { place, .. } => Some(place),
        ButtonFace::Caption(_) | ButtonFace::Icon(_) => None,
    };
    let icon = face.icon();
    let icon = icon.map(Object::Ref);
    let icon = icon.and_then(|icon| box_of(doc, &icon).ok().map(|own| (icon, own)));
    let fit = IconFit::of(doc, &looks).unwrap_or_default();
    let mut icons = if fit.whole {
        place.whole()
    } else {
        place.inside()
    };
    let mut captions = place.room();
    // One of the two that is alone has all of the box.
    let beside = beside.filter(|_| !texts.is_empty() && icon.is_some());

    let mut text = FieldText::of(doc, layout);
    let lines = set(&mut text, &texts, captions, beside);
    let (wide, high) = extent(&text, &lines);
    match beside {
        None | Some(CaptionPlace::Over) => {}
        Some(CaptionPlace::Below) => {
            captions.y1 = captions.y1.min(captions.y0 + high);
            icons.y0 = captions.y1;
        }
        Some(CaptionPlace::Above) => {
            captions.y0 = captions.y0.max(captions.y1 - high);
            icons.y1 = captions.y0;
        }
        Some(CaptionPlace::Right) => {
            captions.x0 = captions.x0.max(captions.x1 - wide);
            icons.x1 = captions.x0 - GAP;
        }
        Some(CaptionPlace::Left) => {
            captions.x1 = captions.x1.min(captions.x0 + wide);
            icons.x0 = captions.x1 + GAP;
        }
    }

    let mut look = Look::default();
    place.draw(&mut look.out, false);
    if let Some((icon, own)) = icon.filter(|_| !icons.is_empty()) {
        look.out.extend_from_slice(b"q\n");
        boxed(&mut look.out, icons);
        look.out.extend_from_slice(b"W n\n");
        let within = Turned::of(icons, 0);
        let size = (own.x1 - own.x0, own.y1 - own.y0);
        let scale = fit.scale(size, (within.width, within.height));
        within.show(&icon, own, scale, fit.share, &mut look);
        look.out.extend_from_slice(b"Q\n");
    }
    if !lines.is_empty() {
        look.out.extend_from_slice(b"q\n");
        clip(&mut look.out, captions);
        text.begin(&mut look.out);
        centred(&mut text, &lines, captions, &mut look.out);
        look.out.extend_from_slice(b"ET\nQ\n");
    }

    let Look { out, resources, .. } = look;
    let mut form = text.finish(doc, place, out);
    let own = form.dict.get_dict(Name::RESOURCES).cloned();
    let mut own = own.unwrap_or_default();
    for (category, name, object) in resources {
        let table = [(doc.intern(&name), object)].into_iter().collect();
        own.insert(doc.intern(category), Object::Dict(table));
    }
    form.dict.insert(Name::RESOURCES, Object::Dict(own));
    form
}

/// The lines of a caption that has `room`, or beside an icon no more than the half of it.
fn set<'t>(
    text: &mut FieldText<'_>,
    texts: &[&'t str],
    room: Rect,
    beside: Option<CaptionPlace>,
) -> Vec<FieldLine<'t>> {
    let (wide, high) = (room.x1 - room.x0, room.y1 - room.y0);
    let (wide, high) = match beside {
        Some(CaptionPlace::Below | CaptionPlace::Above) => (wide, high / 2.0),
        Some(CaptionPlace::Right | CaptionPlace::Left) => (wide / 2.0, high),
        Some(CaptionPlace::Over) | None => (wide, high),
    };
    let is_vertical = text.is_vertical();
    text.lines(texts, |longest| {
        let (along, across) = if is_vertical {
            (high, wide)
        } else {
            (wide, high)
        };
        let most = match texts.len() {
            0 | 1 if !is_vertical => across * CAPITAL,
            count => across / count.max(1) as f64 / LEADING,
        };
        fitted(most, along, longest)
    })
}

/// How wide and how high `lines` are together.
fn extent(text: &FieldText<'_>, lines: &[FieldLine<'_>]) -> (f64, f64) {
    let breadth = text.size() * LEADING * lines.len() as f64;
    let lengths = lines.iter().map(|line| text.length(line));
    let length = lengths.fold(0.0f64, f64::max);
    if text.is_vertical() {
        (breadth, length)
    } else {
        (length, breadth)
    }
}

/// Writes `lines` in the middle of `room`, each in the middle of its line and one that is
/// longer than the room from its start.
fn centred(text: &mut FieldText<'_>, lines: &[FieldLine<'_>], room: Rect, out: &mut Vec<u8>) {
    let (x, y) = ((room.x0 + room.x1) / 2.0, (room.y0 + room.y1) / 2.0);
    let size = text.size();
    let last = lines.len().saturating_sub(1) as f64;
    for (index, line) in lines.iter().enumerate() {
        // How far it is from the middle one, towards the first.
        let off = (last / 2.0 - index as f64) * size * LEADING;
        let half = text.length(line) / 2.0;
        if text.is_vertical() {
            text.write(out, line, x + off, (y + half).min(room.y1));
        } else {
            let baseline = y + off - size * CAPITAL / 2.0;
            text.write(out, line, (x - half).max(room.x0), baseline);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{form_doc, parsed, HELVETICA};
    use super::*;
    use crate::doc::CosDocument;

    /// A form whose sixth object is a picture ten units square, and its fifth an image.
    fn doc() -> CosDocument {
        let icon = "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 0 >>\n\
                    stream\n\nendstream";
        let image = "<< /Type /XObject /Subtype /Image /Width 40 /Height 10 /Length 0 >>\n\
                     stream\n\nendstream";
        form_doc("/Helv 4 0 R", &[HELVETICA, image, icon])
    }

    /// What a button 100 by 40 with these entries of `/MK` is drawn as, its caption at ten
    /// units, and whether it has an icon to draw it by.
    fn drawn(looks: &str) -> (String, bool) {
        drawn_as(looks, ButtonLook::Normal)
    }

    /// [`drawn`], of one of its looks.
    fn drawn_as(looks: &str, look: ButtonLook) -> (String, bool) {
        let doc = doc();
        let widget = parsed(&doc, &format!("<< /MK << {looks} >> >>"));
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 40.0,
        };
        let place = FieldBox::of(&doc, &widget, rect);
        let resources = crate::form::default_resources_in(&doc);
        let layout = TextLayout {
            da: b"/Helv 10 Tf 0 g",
            quadding: 0,
            multiline: false,
            comb: None,
            resources: resources.as_ref(),
            field: None,
        };
        let form = push_button(&doc, &place, &widget, look, &layout);
        let own = form.dict.get_dict(Name::RESOURCES).expect("resources");
        let icons = own.get_dict(doc.intern(b"XObject"));
        let icon = icons.and_then(|icons| icons.get_ref(doc.intern(b"Im0")));
        let content = String::from_utf8(form.data).expect("operators");
        (content, icon == Some(ObjRef::new(6, 0)))
    }

    /// The caption `(AB)` from `(x, y)`, in a room with these numbers: it is 13.34 wide.
    fn caption(room: &str, at: &str) -> String {
        format!("q\n{room} re W n\nBT\n/Helv 10.00 Tf\n0 g\n1 0 0 1 {at} Tm\n(AB) Tj\nET\nQ\n")
    }

    /// The icon in its room, by the matrix that carries it there.
    fn icon(room: &str, matrix: &str) -> String {
        format!("q\n{room} re\nW n\nq\n{matrix} cm\n/Im0 Do\nQ\nQ\n")
    }

    /// The caption has a strip as high as a line of it at the foot or the head, or a column
    /// as wide as it is at a side, and the icon what is left, as large as it goes there.
    #[test]
    fn a_face_is_laid_out_by_its_position() {
        let whole = "2 2 96.00 36.00";
        for (position, expected) in [
            ("", caption(whole, "43.33 16.40")),
            ("/TP 0", caption(whole, "43.33 16.40")),
            ("/TP 1", icon("0 0 100 40", "4 0 0 4 30 0")),
            (
                "/TP 2",
                icon("0 13.5 100 26.5", "2.65 0 0 2.65 36.75 13.5")
                    + &caption("2 2 96.00 11.50", "43.33 4.15"),
            ),
            (
                "/TP 3",
                icon("0 0 100 26.5", "2.65 0 0 2.65 36.75 0")
                    + &caption("2 26.5 96.00 11.50", "43.33 28.65"),
            ),
            (
                "/TP 4",
                icon("0 0 82.66 40", "4 0 0 4 21.33 0")
                    + &caption("84.66 2 13.34 36.00", "84.66 16.40"),
            ),
            (
                "/TP 5",
                icon("17.34 0 82.66 40", "4 0 0 4 38.67 0")
                    + &caption("2 2 13.34 36.00", "2.00 16.40"),
            ),
            (
                "/TP 6",
                icon("0 0 100 40", "4 0 0 4 30 0") + &caption(whole, "43.33 16.40"),
            ),
            // Not a position there is.
            ("/TP 7", caption(whole, "43.33 16.40")),
        ] {
            let (content, has_icon) = drawn(&format!("/CA (AB) /I 6 0 R {position}"));
            assert_eq!(content, expected, "{position}");
            assert_eq!(has_icon, expected.contains("/Im0"), "{position}");
        }
    }

    /// One of the two that is not there leaves the other all of the box, and so does an icon
    /// that is no form; `/IF` says how the icon fits.
    #[test]
    fn what_is_alone_has_all_of_the_box() {
        let whole = caption("2 2 96.00 36.00", "43.33 16.40");
        for alone in ["", "/I 5 0 R", "/I 99 0 R", "/I << /BBox [0 0 1 1] >>"] {
            let (content, has_icon) = drawn(&format!("/CA (AB) /TP 2 {alone}"));
            assert_eq!((content, has_icon), (whole.clone(), false), "{alone}");
        }
        let alone = icon("0 0 100 40", "4 0 0 4 30 0");
        assert_eq!(drawn("/CA () /TP 2 /I 6 0 R"), (alone.clone(), true));
        assert_eq!(drawn("/TP 3 /I 6 0 R"), (alone, true));
        assert_eq!(drawn("/TP 1 /CA (AB)"), (String::new(), false));

        let bordered = "/BC [0] /BG [1] /TP 1 /I 6 0 R";
        let ends = |looks: &str, room: &str, matrix: &str| {
            let (content, _) = drawn(looks);
            assert!(content.ends_with(&icon(room, matrix)), "{looks}: {content}");
        };
        ends(bordered, "1 1 98 38", "3.8 0 0 3.8 31 1");
        ends(
            &format!("{bordered} /IF << /FB true /SW /N /A [0 1] >>"),
            "0 0 100 40",
            "1 0 0 1 0 30",
        );
    }

    /// A button that is pointed at or pressed has the caption and the icon that are said for
    /// that, and where one is not said the one it always has (12.5.6.19 Table 189).
    #[test]
    fn a_face_is_another_while_the_button_is_used() {
        let whole = "2 2 96.00 36.00";
        let own = caption(whole, "43.33 16.40");
        let single = |text: &str| caption(whole, "46.66 16.40").replace("(AB)", text);
        let captions = "/CA (AB) /RC (A) /AC (B)";
        for (look, said, expected) in [
            (ButtonLook::Normal, captions, own.clone()),
            (ButtonLook::Rollover, captions, single("(A)")),
            (ButtonLook::Down, captions, single("(B)")),
            (ButtonLook::Rollover, "/CA (AB) /AC (B)", own.clone()),
            (ButtonLook::Down, "/CA (AB) /RC (A)", own),
        ] {
            assert_eq!(drawn_as(said, look).0, expected, "{look:?} of {said}");
        }
        for (look, said, has_icon) in [
            (ButtonLook::Normal, "/RI 6 0 R /IX 6 0 R", false),
            (ButtonLook::Rollover, "/RI 6 0 R", true),
            (ButtonLook::Rollover, "/IX 6 0 R", false),
            (ButtonLook::Down, "/IX 6 0 R", true),
            (ButtonLook::Down, "/I 6 0 R", true),
        ] {
            let shown = drawn_as(&format!("/TP 1 {said}"), look).1;
            assert_eq!(shown, has_icon, "{look:?} of {said}");
        }
    }

    /// Lines of a caption stand in the middle together, and one whose size is left open is as
    /// large as its room lets it be, half of the box beside an icon.
    #[test]
    fn a_caption_is_fitted_to_its_room() {
        let (content, _) = drawn("/CA (AB\\rA)");
        let lines = "1 0 0 1 43.33 22.15 Tm\n(AB) Tj\n1 0 0 1 46.66 10.65 Tm\n(A) Tj\n";
        assert!(content.contains(lines), "{content}");
        let doc = doc();
        let resources = crate::form::default_resources_in(&doc);
        let layout = TextLayout {
            da: b"/Helv 0 Tf 0 g",
            quadding: 0,
            multiline: false,
            comb: None,
            resources: resources.as_ref(),
            field: None,
        };
        let room = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 40.0,
            y1: 11.5,
        };
        for (caption, beside, size) in [
            ("AB", None, 11.5 * 0.72),
            ("ABAB", Some(CaptionPlace::Over), 11.5 * 0.72),
            ("ABABABAB", None, 40.0 / 5.336),
            ("AB", Some(CaptionPlace::Below), 11.5 / 2.0 * 0.72),
            ("ABAB", Some(CaptionPlace::Left), 20.0 / 2.668),
            ("A\nB", None, 5.0),
            (
                "ABABABABABABABABABABABABABABABABABABABAB",
                None,
                40.0 / 26.68,
            ),
        ] {
            let mut text = FieldText::of(&doc, &layout);
            let texts: Vec<&str> = paragraphs(caption).collect();
            set(&mut text, &texts, room, beside);
            let found = text.size();
            assert!((found - size).abs() < 1e-4, "{caption}: {found}");
        }
    }

    /// A widget says what it shows, and one of another field shows nothing of the kind.
    #[test]
    fn a_face_is_read_off_a_push_buttons_widget() {
        let face = |field: &str, looks: &str| {
            let picture = "<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Length 0 >>\n\
                           stream\n\nendstream";
            let widget = format!("<< /Subtype /Widget {field} /MK << {looks} >> >>");
            let doc = form_doc("", &[&widget, picture, "5 0 R"]);
            ButtonFace::of(&doc, ObjRef::new(4, 0))
        };
        let icon = ObjRef::new(5, 0);
        let caption = "AB".to_owned();
        let push = "/FT /Btn /Ff 65536";
        for (position, place) in (2..=6).zip(CaptionPlace::ALL) {
            let read = face(push, &format!("/CA (AB) /TP {position} /I 6 0 R"));
            let caption = caption.clone();
            let both = ButtonFace::Both {
                caption,
                icon,
                place,
            };
            assert_eq!(both.position(), position);
            assert_eq!(read, Some(both));
        }
        assert_eq!(
            face(push, "/CA (AB) /TP 1 /I 5 0 R"),
            Some(ButtonFace::Icon(icon))
        );
        let alone = Some(ButtonFace::Caption(caption));
        assert_eq!(face(push, "/CA (AB)"), alone);
        assert_eq!(
            face(push, "/CA (AB) /TP 2 /I 3 0 R"),
            alone,
            "a page is no icon"
        );
        assert_eq!(
            face(push, "/TP (no)"),
            Some(ButtonFace::Caption(String::new()))
        );
        assert_eq!(face("/FT /Btn", "/CA (4)"), None);
        assert_eq!(face("/FT /Tx", "/CA (AB)"), None);
    }
}

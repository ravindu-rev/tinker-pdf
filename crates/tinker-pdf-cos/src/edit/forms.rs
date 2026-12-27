//! Creating, filling, resetting and recalculating interactive form fields
//! (12.7).

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use super::{without, Applied, DocumentEditor};
use crate::appearance::{
    self, operator, ButtonFace, ButtonLook, ButtonStyle, Drawn, FieldBorderStyle, FieldBox,
    FieldLook, Icon, RichText, Rows, FILLING,
};
use crate::build::{number, FormXObject};
use crate::dest::FieldSelection;
use crate::form::flags;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::pages::Rect;
use crate::resolve::{integer_at, Resolve};
use crate::text_string::{decode_text_string, encode_text_string};
use crate::write::{write_own_real, written_real};
use crate::{fill, form};

/// Why a field could not be filled at all (12.7.4.3).
///
/// Every variant means **nothing was written**: the editor is exactly as it
/// was. The value a caller cannot express in a `bool` is the fourth outcome --
/// written, and not wholly drawable -- which is [`SkippedWidget`].
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, FillError, NewField, NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
/// # let code = NewFieldKind::Text { page: 0, rect, value: None, max_len: Some(4) };
/// # editor.add_field(&NewField::new("code", code))?;
/// // A field that takes four characters is left as it was by five.
/// assert_eq!(editor.fill_field("code", "12345"), Err(FillError::ValueRefused));
/// assert_eq!(editor.fill_field("cod", "1234"), Err(FillError::NoSuchField));
/// assert_eq!(editor.fill_field("code", "1234"), Ok(vec![]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FillError {
    /// No field carries that fully qualified name (12.7.3.2).
    ///
    /// Remedy: ask for a field by the name that `DocumentEditor::fields` lists.
    NoSuchField,
    /// The field will not take this value: it is read-only (Table 227), the
    /// value is longer than `/MaxLen`, or a non-editable list does not offer
    /// it. Refusing beats truncating, which hides a data error inside a file
    /// that then looks correctly filled.
    ///
    /// Remedy: give a value that the field takes: shorter, or one of its
    /// options. A field that is read-only is written by
    /// `DocumentEditor::set_field_value`.
    ValueRefused,
    /// The field's own object is not a dictionary, so there is nowhere to put
    /// `/V`.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or remove the
    /// field and add it again.
    FieldUnreadable,
}

impl core::fmt::Display for FillError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            FillError::NoSuchField => "no such field",
            FillError::ValueRefused => "the field does not accept that value",
            FillError::FieldUnreadable => "the field object is not a dictionary",
        })
    }
}

impl std::error::Error for FillError {}

/// Who is writing a field value.
///
/// The distinction exists for exactly one rule — ReadOnly (12.7.4.1 table
/// 227) binds the user and not the document's own calculate action — and it is
/// an enum rather than a `bool` so that the call sites read as what they are
/// rather than as `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Writer {
    /// A caller filling the form, which is what ReadOnly refuses.
    User,
    /// A calculate action the document itself carries.
    Calculation,
}

/// What a field is given ([`DocumentEditor::give`]).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given<'v> {
    /// A text, or the name of a button's state ([`DocumentEditor::fill_field`]).
    Value(Cow<'v, str>),
    /// What a field of rich text says, as [`DocumentEditor::fill_rich_text`] has it.
    Rich {
        /// Its characters alone.
        value: Cow<'v, str>,
        /// The rich text string.
        rich: Cow<'v, str>,
    },
    /// Those of a choice field's options that are at these places
    /// ([`DocumentEditor::select_options`]).
    Options(Vec<usize>),
}

/// The states that the widgets of buttons have looks for, of each field together, and
/// `None` for one with a widget that is no dictionary.
type States = HashMap<ObjRef, Option<HashSet<Name>>>;

/// Which field refused, and why (ruling 10: a warning names its object).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, FieldValue, FillError, FillRejection};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let mut editor = DocumentEditor::new(Arc::new(document));
/// let refused = editor.set_field_values(&[("notes", "By post"), ("colour", "mauve")]);
/// let Err(FillRejection { field, reason }) = refused else {
///     return Err("no button is mauve".into());
/// };
/// assert_eq!((field.as_str(), reason), ("colour", FillError::ValueRefused));
/// // The value before it is not written either.
/// let notes = editor.fields().into_iter().find(|field| field.name == "notes");
/// assert_eq!(notes.map(|notes| notes.value), Some(FieldValue::None));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FillRejection {
    /// The fully qualified name the caller asked for (12.7.3.2).
    pub field: String,
    /// Why it refused.
    pub reason: FillError,
}

impl core::fmt::Display for FillRejection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl std::error::Error for FillRejection {}

/// What is wrong with a widget that could not be given an appearance.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object, WidgetDefect};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// # let mut editor = DocumentEditor::new(Arc::new(document));
/// // A field one of whose widgets does not say where it is, given a place and filled again.
/// for skipped in editor.fill_field("name", "A. Clerk")? {
///     if skipped.reason == WidgetDefect::RectMissing {
///         let place = Object::Array([72, 600, 272, 620].map(Object::Int).to_vec());
///         editor.set_entry(&format!("{}/Rect", skipped.widget), place)?;
///     }
/// }
/// assert_eq!(editor.fill_field("name", "A. Clerk")?, []);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetDefect {
    /// 12.5.2 Table 164: `/Rect` is required for every annotation, and this
    /// one has none, or one that is not a usable rectangle. There is no box to
    /// lay the value out in and nowhere on the page to draw it.
    ///
    /// Remedy: give the widget a `/Rect` with `DocumentEditor::set_entry`, and
    /// fill the field again. Its value is written all the same.
    RectMissing,
}

impl core::fmt::Display for WidgetDefect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            WidgetDefect::RectMissing => "no usable /Rect (12.5.2)",
        })
    }
}

/// A widget whose appearance was **not** regenerated, and which object it is
/// (ruling 10).
///
/// A field that appears on two pages has two widgets. Ruling 2 says degrade
/// rather than fail, so the value is still written and the widgets that can be
/// drawn are drawn -- refusing the whole field because a damaged file lost one
/// `/Rect` would leave the form unfillable. What ruling 2 does not licence is
/// silence: without this, such a field reported success while one widget kept
/// whatever it was showing before, which is a document that looks filled and
/// is wrong.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, SkippedWidget};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// # let mut editor = DocumentEditor::new(Arc::new(document));
/// // The field has two widgets, the second of which does not say where it is.
/// let skipped: Vec<SkippedWidget> = editor.fill_field("name", "A. Clerk")?;
/// let field = editor.fields().into_iter().find(|field| field.name == "name");
/// let field = field.ok_or("no such field")?;
/// assert_eq!(field.value.as_text(), "A. Clerk", "the value is written all the same");
/// assert_eq!(skipped.len(), 1);
/// assert_eq!(skipped[0].widget, field.widgets[1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkippedWidget {
    /// The widget annotation left as it was.
    pub widget: ObjRef,
    /// What is wrong with it.
    pub reason: WidgetDefect,
}

impl core::fmt::Display for SkippedWidget {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.widget, self.reason)
    }
}

/// A widget as it is drawn.
struct WidgetBox {
    at: ObjRef,
    dict: Dict,
    place: FieldBox,
    /// Its `/DA`.
    da: Vec<u8>,
}

/// What a form and one of its fields say of how the field's text is set.
struct FormText {
    resources: Option<Dict>,
    quadding: i64,
    multiline: bool,
    comb: Option<i64>,
    field: ObjRef,
}

impl FormText {
    /// Read through the overlay: a widget, a form or a `/DR` font that `editor`
    /// has changed or added is drawn as it now is.
    fn of(editor: &DocumentEditor, field: &form::Field) -> FormText {
        let comb = field.flags & fill::COMB != 0;
        FormText {
            resources: form::default_resources_in(editor),
            quadding: fill::quadding_in(editor, field),
            multiline: field.flags & fill::MULTILINE != 0,
            comb: field.max_len.filter(|_| comb),
            field: field.reference,
        }
    }

    fn layout<'a>(&'a self, da: &'a [u8]) -> fill::TextLayout<'a> {
        fill::TextLayout {
            da,
            quadding: self.quadding,
            multiline: self.multiline,
            comb: self.comb,
            resources: self.resources.as_ref(),
            // Ruling 10: a character the `/DA` font cannot draw is reported
            // against the field it was written into.
            field: Some(self.field),
        }
    }
}

impl DocumentEditor {
    /// The document's form fields (12.7), **as this editor has them**.
    ///
    /// The tree is walked through the editor itself ([`crate::Resolve`]), so
    /// every object on the way is read overlay first: a field this editor has
    /// put and listed in `/Fields` is found, and a value it has written is
    /// the value read, by the fields that inherit it from a parent as well. A
    /// calculation reads the values it computes from, and one that read them
    /// from under its own writes would compute a total from inputs the file no
    /// longer has. An absent `/V` is read as absent, or as the parent's where
    /// there is one (12.7.3.1), which is what a reader of the saved file sees —
    /// 12.7.5.3's reset removes `/V` rather than blanking it, and "absent" is an
    /// answer.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{fields, CosDocument, DocumentEditor, Field, FieldValue};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// editor.fill_field("notes", "By post")?;
    /// let notes = |fields: Vec<Field>| fields.into_iter().find(|field| field.name == "notes");
    /// let now = notes(editor.fields()).ok_or("no such field")?;
    /// assert_eq!(now.value.as_text(), "By post");
    /// let before = notes(fields(editor.document())).ok_or("no such field")?;
    /// assert_eq!(before.value, FieldValue::None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn fields(&self) -> Vec<form::Field> {
        self.fields_within(&mut form::ScriptBudget::new())
    }

    /// The same field list, spending a script budget the caller owns.
    ///
    /// The recalculation pass uses this so that the field tree's `/AA` and
    /// `/Names /JavaScript` share one [`form::ScriptBudget`] rather than
    /// starting from the total apiece.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     Action, ActionPlace, CosDocument, DocumentEditor, FieldEvent, Script, ScriptBudget,
    /// # };
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(std::fs::read(file)?)?));
    /// # let place = ActionPlace::Field { name: "notes".to_string(), event: FieldEvent::Format };
    /// # let script = r#"AFNumber_Format(2, 0, 0, 0, "", true);"#.to_string();
    /// # editor.set_actions(&place, &[Action::JavaScript(Script::Source(script))])?;
    /// let mut budget = ScriptBudget::new();
    /// let fields = editor.fields_within(&mut budget);
    /// let scripts: usize = fields.iter().map(|field| field.scripts.count()).sum();
    /// assert_eq!(scripts, 1);
    /// assert!(budget.spent() > 0, "the source of it is held, and counted");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn fields_within(&self, budget: &mut form::ScriptBudget) -> Vec<form::Field> {
        form::fields_in(self, budget)
    }

    /// How `widget`, one of a field's, looks as this editor has it:
    /// [`FieldLook::of`].
    ///
    /// A field is added that looks as one the form has does:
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
    /// # let line = |y0| NewFieldKind::Text {
    /// #     page: 0,
    /// #     rect: Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 },
    /// #     value: None,
    /// #     max_len: None,
    /// # };
    /// # let border = Some(FieldBorder::new(vec![0.0, 0.0, 0.6]));
    /// # let look = FieldLook { border, ..FieldLook::default() };
    /// # editor.add_field(&NewField { look, ..NewField::new("from", line(60.0)) })?;
    /// let from = editor.fields().remove(0);
    /// let look = editor.field_look(from.widgets[0]).ok_or("no widget")?;
    /// let to = NewField { look: look.clone(), ..NewField::new("to", line(20.0)) };
    /// let to = editor.add_field(&to)?;
    /// assert_eq!(editor.field_look(to), Some(look));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn field_look(&self, widget: ObjRef) -> Option<FieldLook> {
        FieldLook::of(self, widget)
    }

    /// What `widget`, a push button's, shows as this editor has it:
    /// [`ButtonFace::of`].
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::appearance::ButtonFace;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let send = NewFieldKind::PushButton {
    ///     page: 0,
    ///     rect: Rect { x0: 20.0, y0: 20.0, x1: 100.0, y1: 44.0 },
    ///     face: ButtonFace::Caption("Send".to_string()),
    /// };
    /// editor.add_field(&NewField::new("send", send))?;
    /// let button = editor.fields().remove(0);
    /// let face = editor.button_face(button.widgets[0]).ok_or("no button")?;
    /// assert_eq!(face.caption(), Some("Send"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn button_face(&self, widget: ObjRef) -> Option<ButtonFace> {
        ButtonFace::of(self, widget)
    }

    /// Fills a text or choice field, rebuilding its appearance.
    ///
    /// Returns false when there is no such field, when it is read-only, or
    /// when the value is one the field does not accept — a value over
    /// `/MaxLen`, or one a non-editable list does not offer. Refusing is the
    /// point: writing a truncated value would hide a data error inside a file
    /// that then looks correctly filled.
    ///
    /// It also returns false — **having changed nothing** — when the value
    /// could be written but one of the field's widgets could not be drawn.
    /// A `bool` cannot say "partly", and `true` for a field on two pages, with
    /// one appearance regenerated and one stale, would report a success that is
    /// none. Use [`DocumentEditor::fill_field`] where the difference matters;
    /// it applies what can be applied and names what could not.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// assert!(editor.set_field_value("notes", "By post"));
    /// // One of the widgets of this one cannot be drawn, so nothing of it is changed.
    /// assert!(!editor.set_field_value("name", "A. Clerk"));
    /// let values = editor.fields().into_iter().map(|field| (field.name, field.value.as_text()));
    /// assert!(values.into_iter().any(|(name, value)| name == "name" && value.is_empty()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_field_value(&mut self, name: &str, value: &str) -> bool {
        let _entry = self.enter("set_field_value");
        self.transaction(|tx| match tx.fill_field(name, value) {
            Ok(skipped) if skipped.is_empty() => Ok(()),
            _ => Err(()),
        })
        .is_ok()
    }

    /// Fills a field, saying exactly what happened.
    ///
    /// A text or choice field takes its text. A **check box or radio group**
    /// takes the *name* of the state to show — its export value, such as `On`
    /// or `blue`, or `Off` — which is what an FDF or XFDF file carries for one
    /// and what [`crate::form::FieldValue::State`] reads back (12.7.4.2.3,
    /// 12.7.4.2.4). The state must be one some widget's `/AP /N` offers,
    /// because a `/V` naming a state nothing can draw is a box that reads as
    /// ticked and displays as empty; every widget's `/AS` follows `/V`, all of
    /// them or none, as [`DocumentEditor::set_checkbox`] and
    /// [`DocumentEditor::select_radio`] do.
    ///
    /// - `Err` — nothing was written at all, and [`FillError`] says why.
    /// - `Ok(skipped)` with `skipped` empty — `/V` was written and every
    ///   widget's appearance was regenerated.
    /// - `Ok(skipped)` non-empty — `/V` was written, and those widgets were
    ///   left showing whatever they were showing before, because 12.5.2's
    ///   required `/Rect` is missing from them and there is nowhere to draw.
    ///   Ruling 2 degrades rather than failing; ruling 10 requires that the
    ///   degradation name the object it happened to, which is what the return
    ///   value is for. A caller that wants all-or-nothing checks
    ///   `skipped.is_empty()`, or uses [`DocumentEditor::set_field_value`],
    ///   which does exactly that.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{fields, CosDocument, DocumentEditor, WriteOptions};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// editor.fill_field("notes", "By post")?;
    /// // Buttons take the names of their states.
    /// editor.fill_field("agree", "On")?;
    /// editor.fill_field("colour", "blue")?;
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let values = fields(&saved).into_iter().map(|field| (field.name, field.value.as_text()));
    /// let values: Vec<_> = values.filter(|(_, value)| !value.is_empty()).collect();
    /// assert_eq!(values.len(), 3);
    /// assert!(values.contains(&("notes".to_string(), "By post".to_string())));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn fill_field(&mut self, name: &str, value: &str) -> Result<Vec<SkippedWidget>, FillError> {
        let _entry = self.enter("fill_field");
        self.write_field(name, value, Writer::User)
    }

    /// The one implementation behind every field write.
    ///
    /// For a text or choice field the only thing [`Writer`] changes is whether
    /// ReadOnly applies; every other rule about the value is
    /// [`fill::accepts_value`], shared, so the two doors cannot drift apart.
    ///
    /// A check box or radio group is the **user's** door only: it takes a
    /// state through `write_button`, ReadOnly and all. A calculation is
    /// refused one, as it was before buttons could be filled at all, because
    /// [`fill::accepts_value`] accepts no button — so
    /// [`DocumentEditor::set_calculated_values`] cannot tick a ReadOnly check
    /// box, and the calculation path is what it was.
    fn write_field(
        &mut self,
        name: &str,
        value: &str,
        writer: Writer,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        let field = self.fields().into_iter().find(|f| f.name == name);
        let field = field.ok_or(FillError::NoSuchField)?;
        let skipped = self.write_in(&field, value, None, writer)?;
        self.settle_looks();
        Ok(skipped)
    }

    /// [`DocumentEditor::fill_field`] of `field`, one of [`DocumentEditor::fields`], or
    /// [`DocumentEditor::select_options`] of it, for a caller that has them and fills many:
    /// each is looked for among all of them otherwise. [`DocumentEditor::settle_looks`] is that
    /// caller's to say after the last.
    #[doc(hidden)]
    pub fn give(
        &mut self,
        field: &form::Field,
        given: &Given<'_>,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        let _entry = self.enter("give");
        self.write_given(field, given, Writer::User)
    }

    fn write_given(
        &mut self,
        field: &form::Field,
        given: &Given<'_>,
        writer: Writer,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        match given {
            Given::Value(value) => self.write_in(field, value, None, writer),
            Given::Rich { .. } if !is_rich(field) => Err(FillError::ValueRefused),
            Given::Rich { value, rich } => self.write_in(field, value, Some(rich), writer),
            Given::Options(places) => self.select_in(field, places),
        }
    }

    /// What [`DocumentEditor::write_given`] would refuse, with nothing written and nothing
    /// drawn. `states` has what is read of a button for it, once for all it is asked of one.
    fn check_given(
        &self,
        field: &form::Field,
        given: &Given<'_>,
        writer: Writer,
        states: &mut States,
    ) -> Result<(), FillError> {
        let is_taken = match given {
            Given::Options(places) => is_selectable(field, &in_order(places)),
            Given::Value(value) if writer == Writer::User && is_ticked(field) => {
                if field.is_read_only() || value.is_empty() {
                    return Err(FillError::ValueRefused);
                }
                let read = || self.states_offered(field);
                let offered = states.entry(field.reference).or_insert_with(read);
                let offered = offered.as_ref().ok_or(FillError::FieldUnreadable)?;
                **value == *"Off" || offered.contains(&self.intern(value.as_bytes()))
            }
            Given::Value(value) => takes(field, value, writer),
            Given::Rich { value, .. } => is_rich(field) && takes(field, value, writer),
        };
        if !is_taken {
            return Err(FillError::ValueRefused);
        }
        let is_there = self.reading(field.reference, |_| ());
        is_there.ok_or(FillError::FieldUnreadable)
    }

    /// The states that the widgets of `field`, a button, have looks for, together; `None`
    /// where one of them is no dictionary. Looks that several widgets share are read once.
    fn states_offered(&self, field: &form::Field) -> Option<HashSet<Name>> {
        let (ap, n) = (self.intern(b"AP"), self.intern(b"N"));
        let mut states = HashSet::new();
        let mut read = HashSet::new();
        for widget in &field.widgets {
            self.reading(*widget, |widget| {
                let mut unread = |value: &&Object| value.as_objref().is_none_or(|r| read.insert(r));
                let Some(looks) = widget.get(ap).filter(&mut unread) else {
                    return;
                };
                let looks = self.resolve(looks);
                let normal = looks.as_dict().and_then(|looks| looks.get(n));
                let normal = normal
                    .filter(&mut unread)
                    .map(|normal| self.resolve(normal));
                let offered = normal.as_deref().and_then(Object::as_dict);
                states.extend(offered.into_iter().flatten().map(|(state, _)| *state));
            })?;
        }
        Some(states)
    }

    /// The state that `field`, a check box, has where it is on (12.7.4.2.3): the one of its
    /// first widget. `None` where nothing shows it, or its name is no text.
    #[doc(hidden)]
    #[must_use]
    pub fn on_state(&self, field: &form::Field) -> Option<String> {
        let state = form::on_state_in(self, *field.widgets.first()?)?;
        String::from_utf8(self.doc.name_bytes(state)?.to_vec()).ok()
    }

    /// [`DocumentEditor::write_field`] of a field that is at hand, with `rich` for what it
    /// says richly where that is more than its value.
    fn write_in(
        &mut self,
        field: &form::Field,
        value: &str,
        rich: Option<&str>,
        writer: Writer,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        if writer == Writer::User && is_ticked(field) {
            return self.write_button(field, value);
        }
        if !takes(field, value, writer) {
            return Err(FillError::ValueRefused);
        }
        let option = field.option_of(value).filter(|_| field.kind.is_choice());
        if let Some(option) = option {
            return self.write_selection(field.clone(), vec![option]);
        }
        let Some(Object::Dict(mut dict)) = self.get(field.reference) else {
            return Err(FillError::FieldUnreadable);
        };

        // Every reason to refuse has been checked, so from here nothing can
        // fail and leave the field half written.
        dict.insert(
            self.intern(b"V"),
            fill::value_object_in(value, self.text_version()),
        );
        // What `/I` said was selected is not what is there now.
        let mut dict = without(&dict, self.intern(b"I"));
        match rich {
            Some(rich) => {
                let rich = encode_text_string(rich, self.text_version());
                dict.insert(self.intern(b"RV"), Object::String(rich));
            }
            None => self.say_rich(&mut dict, Some(value), field.flags),
        }
        self.put(field.reference, Object::Dict(dict));
        Ok(self.regenerate_value(field, value))
    }

    /// Fills a rich-text field ([`flags::RICH_TEXT`]) with `rich`, a rich text
    /// string: an XML document whose root is XHTML's `<body>`, of the elements and
    /// the styles that 12.7.3.4 has. `value` is its characters alone, which are the
    /// field's value.
    ///
    /// That `value` is what `rich` says is the caller's. The field is drawn as that has it,
    /// over its default style, by an editor that has somebody to set rich text
    /// ([`DocumentEditor::set_rich_texts`]); by any other, and where it cannot be set, as
    /// [`DocumentEditor::fill_field`] draws it, `value` in the style of its `/DA`.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::form::flags;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 80.0 };
    /// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// # let flags = flags::RICH_TEXT | flags::MULTILINE;
    /// # editor.add_field(&NewField { flags, ..NewField::new("notes", text) })?;
    /// let rich = "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>By <b>post</b></p></body>";
    /// editor.fill_rich_text("notes", "By post", rich)?;
    /// let notes = editor.fields().remove(0);
    /// assert_eq!(notes.value.as_text(), "By post");
    /// assert_eq!(notes.rich_value.as_deref(), Some(rich));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`FillError::ValueRefused`] where the field is not of rich text, or would
    /// refuse `value`; the rest as [`DocumentEditor::fill_field`] answers.
    pub fn fill_rich_text(
        &mut self,
        name: &str,
        value: &str,
        rich: &str,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        let _entry = self.enter("fill_rich_text");
        let field = self.fields().into_iter().find(|field| field.name == name);
        let given = Given::Rich {
            value: Cow::Borrowed(value),
            rich: Cow::Borrowed(rich),
        };
        let field = field.ok_or(FillError::NoSuchField)?;
        let skipped = self.write_given(&field, &given, Writer::User)?;
        self.settle_looks();
        Ok(skipped)
    }

    /// Has `dict`, that of a field of `flags`, say `value` as a rich text string
    /// where the field is of rich text (12.7.3.4), and where it is not, or has no
    /// value, no other than its value.
    fn say_rich(&self, dict: &mut Dict, value: Option<&str>, flags: i64) {
        let key = self.intern(b"RV");
        match value.filter(|_| flags & flags::RICH_TEXT != 0) {
            Some(value) => {
                let version = self.text_version();
                let rich = encode_text_string(&appearance::rich_text_of(value, version), version);
                dict.insert(key, Object::String(rich));
            }
            None => *dict = without(dict, key),
        }
    }

    /// Selects those of a choice field's options that are at `options`, places
    /// among [`form::Field::options`], and none but those: no place selects
    /// none.
    ///
    /// The value is the text of the option, or a list of them where several are
    /// selected, and `/I` says which they are in a field that may have several
    /// (12.7.4.4 Table 231). A list box is scrolled as far as shows the first of
    /// them where it does not already.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::form::flags;
    /// # use tinker_pdf_cos::{
    /// #     ChoiceOption, CosDocument, DocumentBuilder, DocumentEditor, FieldValue, NewField,
    /// #     NewFieldKind, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let colours = NewFieldKind::ListBox {
    /// #     page: 0,
    /// #     rect: Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 80.0 },
    /// #     options: ["Blue", "Green", "Red"].map(ChoiceOption::new).to_vec(),
    /// #     selected: vec![],
    /// #     top: 0,
    /// # };
    /// # let flags = flags::MULTI_SELECT;
    /// # editor.add_field(&NewField { flags, ..NewField::new("colours", colours) })?;
    /// editor.select_options("colours", &[0, 2])?;
    /// let colours = editor.fields().remove(0);
    /// assert_eq!(colours.value, FieldValue::Many(vec!["Blue".to_string(), "Red".to_string()]));
    /// assert_eq!(colours.selected, [0, 2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`FillError::ValueRefused`] where the field is no choice field, is
    /// read-only, has no option at one of the places, or is given several and
    /// takes one (12.7.4.4 Table 230: [`form::flags::MULTI_SELECT`]); the rest as
    /// [`DocumentEditor::fill_field`] answers. Nothing is then written.
    pub fn select_options(
        &mut self,
        name: &str,
        options: &[usize],
    ) -> Result<Vec<SkippedWidget>, FillError> {
        let _entry = self.enter("select_options");
        let field = self.fields().into_iter().find(|field| field.name == name);
        let skipped = self.select_in(&field.ok_or(FillError::NoSuchField)?, options)?;
        self.settle_looks();
        Ok(skipped)
    }

    /// [`DocumentEditor::select_options`] of a field that is at hand.
    fn select_in(
        &mut self,
        field: &form::Field,
        options: &[usize],
    ) -> Result<Vec<SkippedWidget>, FillError> {
        let selected = in_order(options);
        if !is_selectable(field, &selected) {
            return Err(FillError::ValueRefused);
        }
        self.write_selection(field.clone(), selected)
    }

    /// Has `field`, a choice field, say that its options at `selected` are the
    /// ones selected, and show them.
    fn write_selection(
        &mut self,
        mut field: form::Field,
        selected: Vec<usize>,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        let Some(Object::Dict(mut dict)) = self.get(field.reference) else {
            return Err(FillError::FieldUnreadable);
        };
        field.selected = selected;
        let texts = field
            .selected
            .iter()
            .filter_map(|at| field.options.get(*at));
        let value = self.choice_value(texts.map(String::as_str));
        let v = self.intern(b"V");
        match value {
            Some(value) => {
                dict.insert(v, value);
            }
            None => dict = without(&dict, v),
        }
        self.say_places(&mut dict, &field.selected, field.flags);
        self.put(field.reference, Object::Dict(dict));
        if field.selected.is_empty() {
            self.say_no_value(field.reference);
        }
        let shown = field.selected.first().and_then(|at| field.options.get(*at));
        let shown = shown.cloned().unwrap_or_default();
        Ok(self.regenerate_value(&field, &shown))
    }

    /// The value of a choice field whose options of these texts are selected
    /// (12.7.4.4): the text of one, a list of them for several, none for none.
    fn choice_value<'t>(&self, texts: impl Iterator<Item = &'t str>) -> Option<Object> {
        let version = self.text_version();
        let texts = texts.map(|text| fill::value_object_in(text, version));
        let mut texts: Vec<Object> = texts.collect();
        match texts.len() {
            0 | 1 => texts.pop(),
            _ => Some(Object::Array(texts)),
        }
    }

    /// Has `dict`, a choice field's of `flags`, say in `/I` that the options at
    /// `places` are the ones selected, where it is a field that takes several,
    /// and nothing where it is not (12.7.4.4 Table 231).
    pub(super) fn say_places(&self, dict: &mut Dict, places: &[usize], flags: i64) {
        let key = self.intern(b"I");
        if flags & flags::MULTI_SELECT != 0 && !places.is_empty() {
            let places = places.iter().map(|at| place_object(*at));
            dict.insert(key, Object::Array(places.collect()));
        } else {
            *dict = without(dict, key);
        }
    }

    /// Has the field at `reference`, which was given no value, have none where
    /// the one it is under has one for it (12.7.3.1): an empty list.
    fn say_no_value(&mut self, reference: ObjRef) {
        let v = self.intern(b"V");
        let is_there = |value: &Object| !value.is_null();
        if form::inherited_in(self, reference, v, is_there).is_none() {
            return;
        }
        if let Some(Object::Dict(mut dict)) = self.get(reference) {
            dict.insert(v, Object::Array(Vec::new()));
            self.put(reference, Object::Dict(dict));
        }
    }

    /// A check box or radio group, set to the state `value` names.
    ///
    /// Everything that can refuse is checked before anything is written: the
    /// field and every widget must be dictionaries, and the state must be
    /// `Off` or one a widget's normal appearance offers. A state no widget
    /// offers is refused rather than written, for the reason
    /// [`DocumentEditor::set_checkbox`] gives.
    fn write_button(
        &mut self,
        field: &form::Field,
        value: &str,
    ) -> Result<Vec<SkippedWidget>, FillError> {
        if field.is_read_only() {
            return Err(FillError::ValueRefused);
        }
        // 7.3.5: a name is one to 127 bytes, and an empty one names nothing a
        // widget could offer.
        if value.is_empty() {
            return Err(FillError::ValueRefused);
        }
        let off = self.intern(b"Off");
        let wanted = self.intern(value.as_bytes());
        let ap = self.intern(b"AP");
        let n = self.intern(b"N");

        let mut shows = Vec::with_capacity(field.widgets.len());
        for widget in &field.widgets {
            let Some(Object::Dict(dict)) = self.get(*widget) else {
                return Err(FillError::FieldUnreadable);
            };
            let offers = wanted != off
                && self
                    .resolve_key(&dict, ap)
                    .as_dict()
                    .map(|ap| self.resolve_key(ap, n))
                    .is_some_and(|states| {
                        states
                            .as_dict()
                            .is_some_and(|states| states.get(wanted).is_some())
                    });
            shows.push((*widget, offers));
        }
        if wanted != off && !shows.iter().any(|(_, offers)| *offers) {
            return Err(FillError::ValueRefused);
        }
        let Some(Object::Dict(mut dict)) = self.get(field.reference) else {
            return Err(FillError::FieldUnreadable);
        };

        dict.insert(self.intern(b"V"), Object::Name(wanted));
        self.put(field.reference, Object::Dict(dict));
        for (widget, offers) in shows {
            // Checked above to be a dictionary, and nothing since has
            // replaced it with anything else.
            self.set_appearance_state(widget, if offers { wanted } else { off });
        }
        Ok(Vec::new())
    }

    /// Fills several fields as one edit: all of them, or none of them.
    ///
    /// The first field that refuses rolls back every field before it and
    /// returns which one it was (12.7.3.2's fully qualified name) and why.
    /// That is the shape a calculated form needs: a script that sets three
    /// fields and fails on the fourth must not leave a document whose totals
    /// disagree with its inputs, which is the worst outcome a form has.
    ///
    /// Of several values for one field the last stays, and each of the others has
    /// to be one that it takes. The fields are read once for all of the values, and
    /// each is written and drawn once.
    ///
    /// `Ok` carries every widget that could not be drawn, across all the
    /// fields, in the order they were given — see
    /// [`DocumentEditor::fill_field`] for why that is a report rather than a
    /// failure.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// // A row of a table fills a form, or nothing of it does.
    /// editor.set_field_values(&[("notes", "By post"), ("agree", "On"), ("colour", "blue")])?;
    /// let is_filled = |name: &str| {
    ///     let field = editor.fields().into_iter().find(|field| field.name == name);
    ///     field.is_some_and(|field| !field.value.as_text().is_empty())
    /// };
    /// assert!(is_filled("notes") && is_filled("agree") && is_filled("colour"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_field_values(
        &mut self,
        values: &[(&str, &str)],
    ) -> Result<Vec<SkippedWidget>, FillRejection> {
        let _entry = self.enter("set_field_values");
        self.write_fields(values, Writer::User)
    }

    /// The same all-or-nothing apply, for values a calculation produced.
    ///
    /// One difference from [`DocumentEditor::set_field_values`], and it is the
    /// whole reason this exists: a ReadOnly field is written. 12.7.4.1 table
    /// 227 makes ReadOnly a rule about **the user**, and a calculated total is
    /// flagged read-only precisely so that nothing but the document's own
    /// calculate action writes it — refusing here would make every properly
    /// authored calculated form uncomputable. Every other rule about the value
    /// is unchanged, because both paths run [`fill::accepts_value`].
    ///
    /// Not a private helper: a host that reads the scripts as data (which is
    /// what the field model surfaces) and computes them itself needs exactly
    /// this door, and would otherwise have to clear the flag and put it back.
    ///
    /// A host works out what the form would, whose total nobody types:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::form::flags;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, FillError, NewField, NewFieldKind, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 200.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let places = [("price", 120.0, Some("40"), 0), ("total", 20.0, None, flags::READ_ONLY)];
    /// # for (name, y0, value, flags) in places {
    /// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
    /// #     let value = value.map(str::to_string);
    /// #     let text = NewFieldKind::Text { page: 0, rect, value, max_len: None };
    /// #     editor.add_field(&NewField { flags, ..NewField::new(name, text) })?;
    /// # }
    /// let price: f64 = editor.fields()[0].value.as_text().parse()?;
    /// let total = format!("{:.2}", price * 1.25);
    /// assert_eq!(editor.fill_field("total", &total), Err(FillError::ValueRefused));
    /// editor.set_calculated_values(&[("total", &total)])?;
    /// assert_eq!(editor.fields()[1].value.as_text(), "50.00");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_calculated_values(
        &mut self,
        values: &[(&str, &str)],
    ) -> Result<Vec<SkippedWidget>, FillRejection> {
        let _entry = self.enter("set_calculated_values");
        self.write_fields(values, Writer::Calculation)
    }

    fn write_fields(
        &mut self,
        values: &[(&str, &str)],
        writer: Writer,
    ) -> Result<Vec<SkippedWidget>, FillRejection> {
        let given =
            |_: &DocumentEditor, _: &form::Field, value| Ok(Given::Value(Cow::Borrowed(value)));
        self.write_all(values, writer, given)
    }

    /// [`DocumentEditor::set_field_values`] of values that are not all texts: each is what
    /// `given` has for the field it is of.
    #[doc(hidden)]
    pub fn give_all<'v, V: Copy>(
        &mut self,
        values: &[(&str, V)],
        given: impl Fn(&DocumentEditor, &form::Field, V) -> Result<Given<'v>, FillError>,
    ) -> Result<Vec<SkippedWidget>, FillRejection> {
        let _entry = self.enter("give_all");
        self.write_all(values, Writer::User, given)
    }

    /// Gives the fields of these names these values, all of them or none. Of several for one
    /// field the last stays, and each of the others has to be one that it takes.
    ///
    /// The fields are read once for all of the values, and each is written and drawn once.
    fn write_all<'v, V: Copy>(
        &mut self,
        values: &[(&str, V)],
        writer: Writer,
        given: impl Fn(&DocumentEditor, &form::Field, V) -> Result<Given<'v>, FillError>,
    ) -> Result<Vec<SkippedWidget>, FillRejection> {
        let last: HashMap<&str, usize> = values
            .iter()
            .enumerate()
            .map(|(at, (name, _))| (*name, at))
            .collect();
        self.transaction(|tx| {
            let fields = tx.fields();
            let mut named = HashMap::new();
            for field in &fields {
                // The first of a name is the one it addresses.
                named.entry(field.name.as_str()).or_insert(field);
            }
            let mut states = States::new();
            let mut skipped = Vec::new();
            for (at, (name, value)) in values.iter().enumerate() {
                let field = named.get(name).ok_or(FillError::NoSuchField);
                let written = field.and_then(|field| {
                    let given = given(tx, field, *value)?;
                    if last.get(name) == Some(&at) {
                        return tx.write_given(field, &given, writer);
                    }
                    tx.check_given(field, &given, writer, &mut states)?;
                    Ok(Vec::new())
                });
                skipped.extend(written.map_err(|reason| FillRejection {
                    field: (*name).to_string(),
                    reason,
                })?);
            }
            if !values.is_empty() {
                tx.settle_looks();
            }
            Ok(skipped)
        })
    }

    /// Runs the form's calculate actions and applies the result (12.6.3).
    ///
    /// See [`crate::calc::recalculate`], which this delegates to whole: the
    /// pass is long enough to deserve its own module, and putting it there
    /// keeps the interpreter's only entry point next to the ordering rule it
    /// depends on.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, FieldEvent,
    /// #     NewField, NewFieldKind, Rect, Script,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 200.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # for (name, y0) in [("chairs", 120.0), ("tables", 70.0), ("total", 20.0)] {
    /// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
    /// #     let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// #     editor.add_field(&NewField::new(name, text))?;
    /// # }
    /// let sum = r#"AFSimple_Calculate("SUM", ["chairs", "tables"]);"#.to_string();
    /// let total = ActionPlace::Field { name: "total".to_string(), event: FieldEvent::Calculate };
    /// editor.set_actions(&total, &[Action::JavaScript(Script::Source(sum))])?;
    ///
    /// editor.set_field_values(&[("chairs", "340"), ("tables", "1200")])?;
    /// let done = editor.recalculate()?;
    /// assert_eq!(done.changed, [("total".to_string(), "1540".to_string())]);
    /// assert_eq!(editor.fields()[2].value.as_text(), "1540");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Any script that cannot be run refuses the **whole** pass, and nothing
    /// is written.
    pub fn recalculate(&mut self) -> Result<crate::calc::Recalculation, crate::calc::CalcError> {
        let _entry = self.enter("recalculate");
        crate::calc::recalculate(self)
    }

    /// The same pass, under a [`crate::script::ScriptPolicy`] the host chose.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     Action, ActionPlace, CalcError, CosDocument, DocumentBuilder, DocumentEditor,
    /// #     FieldEvent, NewField, NewFieldKind, Rect, Script, ScriptPolicy, Trigger,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
    /// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// # editor.add_field(&NewField::new("total", text))?;
    /// # let name = "total".to_string();
    /// # let total = ActionPlace::Field { name, event: FieldEvent::Calculate };
    /// # let script = Script::Source("event.value = 6 * 7;".to_string());
    /// # editor.set_actions(&total, &[Action::JavaScript(script)])?;
    /// // A host that runs nothing is told that there was something to run.
    /// let refused = editor.recalculate_under(ScriptPolicy::nothing());
    /// let subject = "total".to_string();
    /// assert_eq!(refused, Err(CalcError::Refused { trigger: Trigger::Calculate, subject }));
    ///
    /// let done = editor.recalculate_under(ScriptPolicy::default())?;
    /// assert_eq!(done.changed, [("total".to_string(), "42".to_string())]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// `CalcError::Refused` when the policy denies a trigger class this form
    /// carries; otherwise exactly what [`DocumentEditor::recalculate`]
    /// returns. Nothing is written in either case.
    pub fn recalculate_under(
        &mut self,
        policy: crate::script::ScriptPolicy,
    ) -> Result<crate::calc::Recalculation, crate::calc::CalcError> {
        let _entry = self.enter("recalculate_under");
        crate::calc::recalculate_under(self, policy)
    }

    /// The text a field's format action would display (12.7.3.3).
    ///
    /// `Ok(None)` for a field with no format action, which is most fields.
    /// The answer is a [`crate::calc::DisplayString`] and not a `String`,
    /// because a display string that reached `/V` would give a form whose
    /// export reads "GBP 1,234.00" where a consumer expects 1234 — see the
    /// type, and the compile-refusal proof beside it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, FieldEvent,
    /// #     NewField, NewFieldKind, Rect, Script, ScriptPolicy,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
    /// # let value = Some("1234.5".to_string());
    /// # let text = NewFieldKind::Text { page: 0, rect, value, max_len: None };
    /// # editor.add_field(&NewField::new("total", text))?;
    /// let two_places = r#"AFNumber_Format(2, 0, 0, 0, "GBP ", true);"#.to_string();
    /// let total = ActionPlace::Field { name: "total".to_string(), event: FieldEvent::Format };
    /// editor.set_actions(&total, &[Action::JavaScript(Script::Source(two_places))])?;
    ///
    /// let shown = editor.formatted_value("total", ScriptPolicy::default())?;
    /// assert_eq!(shown.as_ref().map(|shown| shown.text()), Some("GBP 1,234.50"));
    /// assert_eq!(editor.fields()[0].value.as_text(), "1234.5", "its value is the number");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// See [`crate::calc::formatted_value_under`].
    pub fn formatted_value(
        &self,
        name: &str,
        policy: crate::script::ScriptPolicy,
    ) -> Result<Option<crate::calc::DisplayString>, crate::calc::CalcError> {
        crate::calc::formatted_value_under(self, name, policy)
    }

    /// Offers a keystroke to a field's `/AA /K` action (12.6.4.16 table 196).
    ///
    /// It takes an event because it has to: what is being typed, where, and
    /// whether this is the commit are facts a host has and a reader does not,
    /// which is exactly why keystroke actions could never run implicitly.
    /// Nothing in a recalculation reaches this.
    ///
    /// Under the default [`crate::script::ScriptPolicy`] a field that carries
    /// a keystroke action answers `CalcError::Refused`; one that carries none
    /// accepts the keystroke as offered.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, EventVerdict,
    /// #     FieldEvent, Keystroke, NewField, NewFieldKind, Rect, Script, ScriptPolicy,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
    /// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// # editor.add_field(&NewField::new("code", text))?;
    /// let no_dashes = r#"if (event.change == "-") { event.rc = false; }"#.to_string();
    /// let code = ActionPlace::Field { name: "code".to_string(), event: FieldEvent::Keystroke };
    /// editor.set_actions(&code, &[Action::JavaScript(Script::Source(no_dashes))])?;
    ///
    /// let typed = |change: &str| {
    ///     let key = Keystroke { change: change.to_string(), ..Keystroke::default() };
    ///     editor.keystroke("code", &key, ScriptPolicy::everything())
    /// };
    /// assert_eq!(typed("7")?, EventVerdict::Accepted("7".to_string()));
    /// assert_eq!(typed("-")?, EventVerdict::Refused);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// See [`crate::calc::keystroke`]. A script that refuses the keystroke is
    /// not an error — that is `EventVerdict::Refused`.
    pub fn keystroke(
        &self,
        name: &str,
        event: &crate::calc::Keystroke,
        policy: crate::script::ScriptPolicy,
    ) -> Result<crate::calc::EventVerdict, crate::calc::CalcError> {
        crate::calc::keystroke(self, name, event, policy)
    }

    /// Offers a committed value to a field's `/AA /V` action (12.6.4.16
    /// table 196).
    ///
    /// Nothing is written either way: this answers whether the form would
    /// take the value, and applying it is still
    /// [`DocumentEditor::fill_field`]'s job.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, FieldEvent,
    /// #     NewField, NewFieldKind, Rect, Script, ScriptPolicy,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
    /// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// # editor.add_field(&NewField::new("copies", text))?;
    /// let few = "if (event.value > 10) { event.rc = false; }".to_string();
    /// let copies = ActionPlace::Field { name: "copies".to_string(), event: FieldEvent::Validate };
    /// editor.set_actions(&copies, &[Action::JavaScript(Script::Source(few))])?;
    ///
    /// for (value, is_taken) in [("50", false), ("5", true)] {
    ///     let verdict = editor.validate("copies", value, ScriptPolicy::everything())?;
    ///     assert_eq!(verdict.is_accepted(), is_taken);
    ///     if verdict.is_accepted() {
    ///         editor.fill_field("copies", value)?;
    ///     }
    /// }
    /// assert_eq!(editor.fields()[0].value.as_text(), "5");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// See [`crate::calc::validate`].
    pub fn validate(
        &self,
        name: &str,
        value: &str,
        policy: crate::script::ScriptPolicy,
    ) -> Result<crate::calc::EventVerdict, crate::calc::CalcError> {
        crate::calc::validate(self, name, value, policy)
    }

    /// Turns a checkbox on or off.
    ///
    /// The on state is whatever the widget's appearance dictionary calls it,
    /// which is `/Yes` by convention and something else often enough that
    /// assuming `/Yes` ticks a box the file cannot draw.
    ///
    /// All of the field's widgets or none: a box that shows ticked on one page
    /// and clear on another is worse than one that refuses to be ticked.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor, FieldValue};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// assert!(editor.set_checkbox("agree", true));
    /// let agree = editor.fields().into_iter().find(|field| field.name == "agree");
    /// // The box of this form is drawn ticked under this name.
    /// assert_eq!(agree.map(|agree| agree.value), Some(FieldValue::State("On".to_string())));
    /// assert!(!editor.set_checkbox("notes", true), "that is no check box");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_checkbox(&mut self, name: &str, on: bool) -> bool {
        let _entry = self.enter("set_checkbox");
        self.transaction(|tx| {
            let Some(field) = tx
                .fields()
                .into_iter()
                .find(|f| f.name == name && f.kind == form::FieldKind::Checkbox)
            else {
                return Err(());
            };
            if field.is_read_only() {
                return Err(());
            }

            let off = tx.intern(b"Off");
            let state = if on {
                let Some(widget) = field.widgets.first() else {
                    return Err(());
                };
                match form::on_state_in(&*tx, *widget) {
                    Some(state) => state,
                    // Without an appearance for the on state there is nothing
                    // to draw, and setting /V alone would leave a box that
                    // reads as ticked and displays as empty.
                    None => return Err(()),
                }
            } else {
                off
            };

            let Some(Object::Dict(mut dict)) = tx.get(field.reference) else {
                return Err(());
            };
            dict.insert(tx.intern(b"V"), Object::Name(state));
            tx.put(field.reference, Object::Dict(dict));

            for widget in &field.widgets {
                if !tx.set_appearance_state(*widget, state) {
                    return Err(());
                }
            }
            tx.settle_looks();
            Ok(())
        })
        .is_ok()
    }

    /// Selects one button of a radio group.
    ///
    /// 12.7.4.2: the group holds one value, and every widget's `/AS` follows
    /// it — the one whose appearance offers that state shows on, the rest show
    /// off. Setting only the chosen widget leaves the previous one still
    /// drawn, which is how two options end up looking selected at once.
    ///
    /// So this is all of the group's widgets or none of them.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// assert!(editor.select_radio("colour", "blue"));
    /// let colour = editor.fields().into_iter().find(|field| field.name == "colour");
    /// let buttons = colour.ok_or("no such field")?.widgets;
    /// // One of the two shows that it is on, and the other that it is not.
    /// let blue = Object::Name(editor.intern(b"blue"));
    /// let state = |button| editor.object_at(&format!("{button}/AS"));
    /// let on = buttons.into_iter().filter(|button| state(*button).is_ok_and(|now| now == blue));
    /// assert_eq!(on.count(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn select_radio(&mut self, name: &str, option: &str) -> bool {
        let _entry = self.enter("select_radio");
        self.transaction(|tx| {
            let Some(field) = tx
                .fields()
                .into_iter()
                .find(|f| f.name == name && f.kind == form::FieldKind::Radio)
            else {
                return Err(());
            };
            if field.is_read_only() {
                return Err(());
            }

            let wanted = tx.intern(option.as_bytes());
            let off = tx.intern(b"Off");
            let offers = |editor: &DocumentEditor, widget: ObjRef| -> bool {
                form::states_in(editor, widget).contains(&wanted)
            };

            if !field.widgets.iter().any(|w| offers(tx, *w)) {
                return Err(());
            }

            let Some(Object::Dict(mut dict)) = tx.get(field.reference) else {
                return Err(());
            };
            dict.insert(tx.intern(b"V"), Object::Name(wanted));
            tx.put(field.reference, Object::Dict(dict));

            for widget in &field.widgets {
                let state = if offers(tx, *widget) { wanted } else { off };
                if !tx.set_appearance_state(*widget, state) {
                    return Err(());
                }
            }
            tx.settle_looks();
            Ok(())
        })
        .is_ok()
    }

    /// Restores every field to its default value (12.7.5.3): [`DocumentEditor::reset_fields`]
    /// for all of them.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor, FieldValue};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// editor.set_field_values(&[("notes", "By post"), ("agree", "On")])?;
    /// editor.reset_form();
    /// let notes = editor.fields().into_iter().find(|field| field.name == "notes");
    /// assert_eq!(notes.map(|notes| notes.value), Some(FieldValue::None));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn reset_form(&mut self) -> Vec<SkippedWidget> {
        let _entry = self.enter("reset_form");
        self.reset_fields(&FieldSelection::All)
    }

    /// Restores the fields that `fields` is of to their default values (12.7.5.3), with
    /// those beneath the ones it lists. What it lists that is no field is passed over:
    /// [`DocumentEditor::perform`] says which that is.
    ///
    /// A field with no `/DV` loses its `/V` entirely rather than gaining an
    /// empty one, because "never filled" and "filled with nothing" are
    /// different states and a submitted form distinguishes them.
    ///
    /// Returns the widgets whose appearance could not be rebuilt, for the same
    /// reason [`DocumentEditor::fill_field`] does: a reset that silently left
    /// one widget showing the old value is the same defect as a fill that did.
    /// A reset is not all-or-nothing — it restores every field it can, which
    /// is what 12.7.5.3's action does — so wrap it in
    /// [`DocumentEditor::transaction`] if a partial one is unacceptable.
    ///
    /// A field that has no value is left as it is, its look with it: a push
    /// button never has one, a signature field has none until it is signed,
    /// and of a field whose `/FT` is no type of 12.7.4 there is no telling. A
    /// signature that is there goes, and with it what shows it and what says of
    /// the document that it is there, a certification of it (12.8.4) among that.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::dest::{ActionTarget, FieldSelection};
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// let mut editor = DocumentEditor::new(Arc::new(document));
    /// editor.set_field_values(&[("notes", "By post"), ("colour", "blue")])?;
    /// // All of the form but the notes.
    /// let notes = ActionTarget::Field("notes".to_string());
    /// editor.reset_fields(&FieldSelection::AllBut(vec![notes]));
    /// let filled = editor.fields().into_iter().filter(|field| !field.value.as_text().is_empty());
    /// assert!(filled.map(|field| field.name).any(|name| name == "notes"));
    /// # let colour = editor.fields().into_iter().find(|field| field.name == "colour");
    /// # assert!(!colour.ok_or("no such field")?.value.is_on());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn reset_fields(&mut self, fields: &FieldSelection) -> Vec<SkippedWidget> {
        let _entry = self.enter("reset_fields");
        self.reset(fields).skipped
    }

    /// [`DocumentEditor::reset_fields`], and what it has done.
    pub(super) fn reset(&mut self, fields: &FieldSelection) -> Applied {
        let all = self.fields();
        let selected = fields.among(self, &all);
        let mut applied = Applied {
            missing: selected.missing,
            ..Applied::default()
        };
        let skipped = &mut applied.skipped;
        let mut is_reset = false;
        let signs = |field: &form::Field| field.kind == form::FieldKind::Signature;
        let mut signed = all.iter().any(signs).then(|| self.signed(&all));
        let selected = all.into_iter().zip(selected.fields);
        for (mut field, _) in selected.filter(|(_, is_selected)| *is_selected) {
            let v = self.intern(b"V");
            let dv = self.intern(b"DV");
            let is_there = |value: &Object| !value.is_null();
            let has_a_value = match field.kind {
                form::FieldKind::PushButton | form::FieldKind::Unknown => false,
                form::FieldKind::Signature => {
                    self.signature_in(&field).is_some()
                        || form::inherited_in(self, field.reference, v, is_there).is_some()
                }
                _ => true,
            };
            let Some(Object::Dict(mut dict)) = self.get(field.reference).filter(|_| has_a_value)
            else {
                continue;
            };
            is_reset = true;
            let default = form::inherited_in(self, field.reference, dv, is_there);
            if let Some(signed) = signed.as_mut().filter(|_| default.is_none()) {
                if self.take_signature(&field, signed) {
                    applied.changed.push(field.reference);
                    continue;
                }
            }
            let rv = self.intern(b"RV");
            let before = (field.selected.clone(), dict.get(rv).cloned());

            match default {
                Some(default) => {
                    dict.insert(v, default);
                }
                None => {
                    dict = without(&dict, v);
                }
            }
            if field.kind == form::FieldKind::Text {
                let default = match &field.default {
                    form::FieldValue::Text(text) => Some(text.as_str()),
                    _ => None,
                };
                self.say_rich(&mut dict, default, field.flags);
            }
            if field.kind.is_choice() {
                field.selected = form::places_of(&field, &field.default, Vec::new());
                self.say_places(&mut dict, &field.selected, field.flags);
            }
            // A button with no value is off (12.7.4.2.4).
            let is_off = matches!(
                field.kind,
                form::FieldKind::Checkbox | form::FieldKind::Radio
            ) && !field.value.is_on()
                && !field.default.is_on();
            let is_as_it_was = (is_off || field.value == field.default)
                && before == (field.selected.clone(), dict.get(rv).cloned());
            if !is_as_it_was {
                applied.changed.push(field.reference);
            }
            self.put(field.reference, Object::Dict(dict));

            match field.kind {
                form::FieldKind::Checkbox | form::FieldKind::Radio => {
                    let off = self.intern(b"Off");
                    let state = self
                        .get(field.reference)
                        .and_then(|o| Some(self.resolve_key(o.as_dict()?, v)))
                        .and_then(|value| value.as_name());
                    for widget in &field.widgets {
                        // The buttons the default is not of are off.
                        let offered = form::states_in(self, *widget);
                        let is_offered =
                            |state: &Name| offered.is_empty() || offered.contains(state);
                        let state = state.filter(is_offered);
                        self.set_appearance_state(*widget, state.unwrap_or(off));
                    }
                }
                form::FieldKind::Signature => {
                    // One that is not to be seen has a box of no size (12.7.4.5).
                    let rect = self.intern(b"Rect");
                    field.widgets.retain(|widget| {
                        let object = self.get(*widget);
                        let dict = object.as_ref().and_then(Object::as_dict);
                        let place = dict.and_then(|dict| Rect::read(self, dict, rect));
                        !place.is_some_and(|place| place.is_empty())
                    });
                    skipped.extend(self.regenerate_box(&field));
                }
                _ => {
                    let shown = shown_by(&field, &field.default).to_owned();
                    skipped.extend(self.regenerate_value(&field, &shown));
                }
            }
        }
        if let Some(signed) = signed {
            self.settle_signature_flags(&signed);
        }
        if is_reset {
            self.settle_looks();
        }
        applied
    }

    /// Rewrites a text field's appearance for a value already stored,
    /// returning the widgets it could not draw. A password is as many asterisks
    /// (12.7.4.3 Table 228), and what a field of rich text says is as that says it.
    fn regenerate_text(&mut self, field: &form::Field, value: &str) -> Vec<SkippedWidget> {
        let has = |flag| field.kind == form::FieldKind::Text && field.flags & flag != 0;
        let is_secret = has(flags::PASSWORD);
        let masked = is_secret.then(|| "*".repeat(value.chars().count()));
        let value = masked.as_deref().unwrap_or(value);
        let own = self.get(field.reference);
        let own = own.filter(|_| has(flags::RICH_TEXT) && !is_secret);
        let rich = own.and_then(|own| RichText::of(self, own.as_dict()?, b"RV"));
        self.draw_widgets(field, |editor, widget, place, layout| {
            let rich = rich.as_ref();
            rich.and_then(|rich| rich.in_field(editor, widget, place, value, layout))
                .unwrap_or_else(|| fill::text_appearance_in(editor, place, value, layout).into())
        })
    }

    /// Rewrites the appearance of a field whose value is a text, or that of a
    /// choice field, for a value already stored, returning the widgets it could
    /// not draw. A list box is redrawn with the options of `field` that are
    /// selected, scrolled to the first of them.
    pub(super) fn regenerate_value(
        &mut self,
        field: &form::Field,
        value: &str,
    ) -> Vec<SkippedWidget> {
        if field.kind != form::FieldKind::ListBox {
            return self.regenerate_text(field, value);
        }
        let mut first = field.top_index;
        if let Some(selected) = field.selected.first().copied() {
            let rows = self.rows_of(field);
            if selected < first {
                first = selected;
            } else if selected >= first.saturating_add(rows) {
                first = selected + 1 - rows;
            }
        }
        if first != field.top_index {
            if let Some(Object::Dict(mut dict)) = self.get(field.reference) {
                dict.insert(self.intern(b"TI"), place_object(first));
                self.put(field.reference, Object::Dict(dict));
            }
        }
        self.regenerate_list(field, first)
    }

    /// How many options of `field`, a list box, each of its widgets has room for.
    fn rows_of(&self, field: &form::Field) -> usize {
        let (boxes, _) = self.boxes_of(field);
        let form = FormText::of(self, field);
        let rows = boxes.iter().map(|widget| {
            let layout = form.layout(&widget.da);
            Rows::of(self, &widget.place, &field.options, &layout).whole()
        });
        rows.min().unwrap_or(1)
    }

    /// Rewrites a list box's appearance with the option at `first` at its head,
    /// returning the widgets it could not draw.
    fn regenerate_list(&mut self, field: &form::Field, first: usize) -> Vec<SkippedWidget> {
        self.draw_widgets(field, |editor, _, place, layout| {
            let rows = Rows::of(editor, place, &field.options, layout);
            let stream = rows.draw(editor, &field.options, &field.selected, first);
            stream.into()
        })
    }

    /// Rewrites the appearance of a field that has nothing to say, returning the
    /// widgets it could not draw.
    pub(super) fn regenerate_box(&mut self, field: &form::Field) -> Vec<SkippedWidget> {
        self.draw_widgets(field, |editor, _, place, _| {
            fill::empty_appearance_in(editor, place).into()
        })
    }

    /// Rewrites the looks of a push button for the faces its widgets state, the
    /// normal one of each and those it has beside that, returning the widgets it
    /// could not draw.
    pub(super) fn regenerate_face(&mut self, field: &form::Field) -> Vec<SkippedWidget> {
        let form = FormText::of(self, field);
        let (boxes, skipped) = self.boxes_of(field);
        for widget in boxes {
            let layout = form.layout(&widget.da);
            let there = self.appearances_of(&widget.dict);
            let mut looks = Vec::with_capacity(ButtonLook::ALL.len());
            for look in ButtonLook::ALL {
                let key = self.intern(look.key());
                if look != ButtonLook::Normal && !there.contains_key(key) {
                    continue;
                }
                let (place, dict) = (&widget.place, &widget.dict);
                let drawn = appearance::push_button(self, place, dict, look, &layout);
                looks.push((key, drawn.into()));
            }
            self.show_widget(widget.at, looks);
        }
        skipped
    }

    /// Gives each widget of `field` the appearance `drawn` makes of it in its
    /// box, returning those that have none to draw in.
    fn draw_widgets(
        &mut self,
        field: &form::Field,
        drawn: impl Fn(&DocumentEditor, &Dict, &FieldBox, &fill::TextLayout<'_>) -> Drawn,
    ) -> Vec<SkippedWidget> {
        let form = FormText::of(self, field);
        let (boxes, skipped) = self.boxes_of(field);
        for widget in boxes {
            let layout = form.layout(&widget.da);
            let drawn = drawn(self, &widget.dict, &widget.place, &layout);
            self.show_widget(widget.at, vec![(self.intern(b"N"), drawn)]);
        }
        skipped
    }

    /// The box of each widget of `field` that has one to draw in, and those
    /// that have none.
    fn boxes_of(&self, field: &form::Field) -> (Vec<WidgetBox>, Vec<SkippedWidget>) {
        let mut boxes = Vec::with_capacity(field.widgets.len());
        let mut skipped = Vec::new();
        for widget in &field.widgets {
            let Some(rect) = fill::widget_rect_in(self, *widget) else {
                // 12.5.2 Table 164 makes /Rect required, so this is a damaged
                // file rather than a widget with nothing to draw. It used to
                // be a bare `continue` and the field still reported success.
                skipped.push(SkippedWidget {
                    widget: *widget,
                    reason: WidgetDefect::RectMissing,
                });
                continue;
            };
            let object = self.get(*widget);
            let dict = object.as_ref().and_then(Object::as_dict);
            let dict = dict.cloned().unwrap_or_default();
            boxes.push(WidgetBox {
                at: *widget,
                place: FieldBox::of(self, &dict, rect),
                da: fill::appearance_string_in(self, field, *widget),
                dict,
            });
        }
        (boxes, skipped)
    }

    /// Selects which of a widget's appearance states is shown.
    ///
    /// False when the widget is not a dictionary, which is a file that cannot
    /// be filled correctly rather than one with nothing to show: 12.7.4.2 has
    /// every widget of a button follow the group's value, and one left behind
    /// is how two radio options end up looking selected at once.
    pub(super) fn set_appearance_state(&mut self, widget: ObjRef, state: Name) -> bool {
        let Some(Object::Dict(mut dict)) = self.get(widget) else {
            return false;
        };
        dict.insert(self.intern(b"AS"), Object::Name(state));
        self.put(widget, Object::Dict(dict));
        true
    }

    /// Drops `/NeedAppearances` (12.7.2 Table 218) now that what was written is
    /// drawn, once for all that a caller has written.
    ///
    /// Leaving it set asks every viewer to throw away what was just written
    /// and rebuild it from its own idea of the field, which is how a correctly
    /// filled form comes out looking different in each one.
    ///
    /// It also asks for the look of every widget that has none, which nobody
    /// is asked for once it is gone. So those get theirs first: the ones of a
    /// field of text or of choice for its value, a push button's for its face.
    /// A look that is there stays, and a widget that has no place to be drawn
    /// in is as it was.
    ///
    /// The form is the one that this editor has, whichever edit wrote it, and
    /// is left alone where it does not say so.
    #[doc(hidden)]
    pub fn settle_looks(&mut self) {
        let _entry = self.enter("settle_looks");
        let flag = self.intern(b"NeedAppearances");
        let Some((home, form)) = self.acroform() else {
            return;
        };
        if !form.contains_key(flag) {
            return;
        }
        if self.resolve_key(&form, flag).as_bool() == Some(true) {
            self.draw_missing_looks();
        }
        self.put_acroform(home, without(&form, flag));
    }

    /// Draws the widgets that have no look, of the fields that show a value or a
    /// face. What else a button shows is one of the looks that it has.
    fn draw_missing_looks(&mut self) {
        let normal = self.intern(b"N");
        for field in self.fields() {
            if matches!(
                field.kind,
                form::FieldKind::Checkbox | form::FieldKind::Radio
            ) {
                continue;
            }
            let has_none = |widget: &ObjRef| {
                let widget = self.get(*widget);
                let widget = widget.as_ref().and_then(Object::as_dict);
                let looks = widget.map(|widget| self.appearances_of(widget));
                looks.is_some_and(|looks| self.resolve_key(&looks, normal).is_null())
            };
            let widgets = field.widgets.iter().copied().filter(has_none);
            let widgets: Vec<ObjRef> = widgets.collect();
            if !widgets.is_empty() {
                self.show_value(&form::Field { widgets, ..field });
            }
        }
    }

    /// Has the widgets of `field` show its value, or a push button its face. Those that could
    /// not be drawn.
    pub(super) fn show_value(&mut self, field: &form::Field) -> Vec<SkippedWidget> {
        match field.kind {
            form::FieldKind::Text | form::FieldKind::ComboBox | form::FieldKind::ListBox => {
                let shown = shown_by(field, &field.value).to_owned();
                return self.regenerate_value(field, &shown);
            }
            form::FieldKind::PushButton => return self.regenerate_face(field),
            form::FieldKind::Checkbox | form::FieldKind::Radio => {
                let off = self.intern(b"Off");
                let state = match &field.value {
                    form::FieldValue::State(state) => self.intern(state.as_bytes()),
                    _ => off,
                };
                for widget in &field.widgets {
                    let is_on = form::states_in(self, *widget).contains(&state);
                    self.set_appearance_state(*widget, if is_on { state } else { off });
                }
            }
            form::FieldKind::Signature | form::FieldKind::Unknown => {}
        }
        Vec::new()
    }

    /// The interactive form, read **through this editor's own changes**, and
    /// where writing it back has to go.
    ///
    /// Reading it from `self.doc` instead is a trap worth naming: two edits to
    /// the form in one save then each start from the file's original catalog,
    /// so the second silently discards the first. That is exactly what
    /// happened when adding a field and setting `/SigFlags` were two passes —
    /// the file came out structurally valid, strict-clean, and carrying a
    /// signature dictionary no field pointed at.
    pub(super) fn acroform(&mut self) -> Option<(FormHome, Dict)> {
        let catalog = self.catalog()?;
        let (form, at) = self.dictionary_in(catalog.get(self.intern(b"AcroForm")));
        // A document with no `/AcroForm` gets one, written into the
        // catalog: an indirect form would need an object number for a
        // dictionary with two entries in it.
        Some((at.map_or(FormHome::InCatalog, FormHome::Indirect), form))
    }

    pub(super) fn put_acroform(&mut self, home: FormHome, form: Dict) {
        match home {
            FormHome::Indirect(form_ref) => self.put(form_ref, Object::Dict(form)),
            FormHome::InCatalog => {
                let key = self.intern(b"AcroForm");
                self.update_catalog(|catalog| {
                    catalog.insert(key, Object::Dict(form));
                });
            }
        }
    }

    pub(super) fn append_to_page_annots(&mut self, page: ObjRef, widget: ObjRef) {
        let Some(Object::Dict(mut dict)) = self.get(page) else {
            return;
        };
        // `/Annots` may be the array itself or a reference to one, and the two
        // are written back to different objects.
        if self.push_to_list(&mut dict, self.intern(b"Annots"), Object::Ref(widget)) {
            self.put(page, Object::Dict(dict));
        }
    }

    /// Has the form say that it has a signature field, bit 1 of `/SigFlags` (12.7.2
    /// Table 219).
    pub(super) fn say_signature_fields(&mut self) {
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let key = self.intern(b"SigFlags");
        let flags = integer_at(self, &form, key).unwrap_or(0);
        if flags & 1 == 0 {
            form.insert(key, Object::Int(flags | 1));
            self.put_acroform(home, form);
        }
    }
}

// ---- creating fields (12.7.3, 12.7.4) --------------------------------------

/// The `/Ff` bits that decide what a field *is* rather than how it behaves.
/// [`NewFieldKind`] says that, so a caller's own flags may not.
const KIND_BITS: i64 = flags::RADIO | flags::PUSH_BUTTON | flags::COMBO | flags::EDIT;

/// The resource name a created field's `/DA` names in the form's `/DR`.
const DEFAULT_FONT: &[u8] = b"Helv";

/// Annex C's limit on a name's length, which an export value becomes.
pub(super) const MAX_NAME_BYTES: usize = 127;

/// One button of a radio group [`DocumentEditor::add_field`] creates.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, RadioButton, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // A button a line, by the name that each choice is exported as.
/// let choices = ["letter", "parcel", "courier"];
/// let buttons = choices.iter().zip([70.0, 45.0, 20.0]).map(|(export, y0)| RadioButton {
///     export: export.to_string(),
///     page: 0,
///     rect: Rect { x0: 20.0, y0, x1: 35.0, y1: y0 + 15.0 },
/// });
/// let post = NewFieldKind::Radio { buttons: buttons.collect(), selected: None };
/// editor.add_field(&NewField::new("post", post))?;
/// assert!(editor.select_radio("post", "parcel"));
/// assert_eq!(editor.fields()[0].widgets.len(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct RadioButton {
    /// The button's on state — its export value, and the name `/V` holds
    /// while this button is the one selected (12.7.4.2.4). Not `Off`, which
    /// 12.7.4.2.3 reserves for the state every button also has.
    pub export: String,
    /// The zero-based page the button is drawn on.
    pub page: u32,
    /// Where on that page, in default user space.
    pub rect: Rect,
}

/// An option of a choice field (12.7.4.4 Table 231).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     ChoiceOption, CosDocument, DocumentBuilder, DocumentEditor, FieldValue, NewField,
/// #     NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // Two that are exported by their codes, and one by its own text.
/// let options = vec![
///     ChoiceOption::new("Norway").exported_as("NO"),
///     ChoiceOption::new("Sweden").exported_as("SE"),
///     ChoiceOption::new("Elsewhere"),
/// ];
/// let country = NewFieldKind::ComboBox {
///     page: 0,
///     rect: Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 },
///     options,
///     editable: false,
///     value: Some("SE".to_string()),
/// };
/// editor.add_field(&NewField::new("country", country))?;
/// let country = editor.fields().remove(0);
/// assert_eq!(country.value, FieldValue::Text("Sweden".to_string()));
/// assert_eq!(country.export_of(2), Some("Elsewhere"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceOption {
    /// What a user sees of it, and what the field's value is while it is the
    /// one selected.
    pub text: String,
    /// What it is in data exported of the form, its text where this is `None`.
    pub export: Option<String>,
}

impl ChoiceOption {
    /// An option that is exported as its text.
    #[must_use]
    pub fn new(text: impl Into<String>) -> ChoiceOption {
        ChoiceOption {
            text: text.into(),
            export: None,
        }
    }

    /// The same option, with the export value `export`.
    #[must_use]
    pub fn exported_as(self, export: impl Into<String>) -> ChoiceOption {
        ChoiceOption {
            export: Some(export.into()),
            ..self
        }
    }
}

/// What [`DocumentEditor::add_field`] creates, and where its widgets go.
///
/// Every initial value is written as both `/V` and `/DV`, so a reset
/// (12.7.5.3) comes back to the value the field was created with.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, FieldKind, NewField, NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let line = |y0, x1| Rect { x0: 20.0, y0, x1, y1: y0 + 15.0 };
/// let name = NewFieldKind::Text { page: 0, rect: line(70.0, 180.0), value: None, max_len: None };
/// let agree = NewFieldKind::Checkbox {
///     page: 0,
///     rect: line(45.0, 35.0),
///     export: "Yes".to_string(),
///     checked: false,
/// };
/// let sign = NewFieldKind::Signature { page: 0, rect: line(20.0, 180.0) };
/// for (called, kind) in [("name", name), ("agree", agree), ("signature", sign)] {
///     editor.add_field(&NewField::new(called, kind))?;
/// }
/// let kinds = editor.fields().into_iter().map(|field| field.kind);
/// assert!(kinds.eq([FieldKind::Text, FieldKind::Checkbox, FieldKind::Signature]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum NewFieldKind {
    /// A text field (12.7.4.3), merged with its one widget (12.7.3.3). What it
    /// takes is said by its flags: [`flags::MULTILINE`], [`flags::PASSWORD`],
    /// [`flags::FILE_SELECT`], [`flags::RICH_TEXT`], and [`flags::COMB`] for one
    /// with a `max_len` and none of the first three.
    Text {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space.
        rect: Rect,
        /// The initial value, if any.
        value: Option<String>,
        /// `/MaxLen`, the most characters the field takes, and how many cells
        /// one that is a comb is divided into.
        max_len: Option<u32>,
    },
    /// A check box (12.7.4.2.3), merged with its one widget.
    Checkbox {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space.
        rect: Rect,
        /// The on state's name — `Yes` by convention, and anything but `Off`.
        export: String,
        /// Whether it starts ticked.
        checked: bool,
    },
    /// A radio group (12.7.4.2.4): one field, and one widget per button.
    Radio {
        /// The buttons, at least one, with export values all different.
        buttons: Vec<RadioButton>,
        /// The export value of the button that starts selected, if any.
        selected: Option<String>,
    },
    /// A push button (12.7.4.2.2), merged with its one widget. It has no value:
    /// what pressing it does is its widget's `/A` to say (12.6.4), and it is
    /// made without one.
    PushButton {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space.
        rect: Rect,
        /// What it shows. An icon is an XObject of this editor's or of the
        /// document's: a form, such as [`DocumentEditor::add_form`] writes, or
        /// an image, such as [`DocumentEditor::add_image`] does.
        face: ButtonFace,
    },
    /// A list box (12.7.4.4), merged with its one widget: its options in a
    /// column, as many as its box has room for. [`flags::MULTI_SELECT`] has it
    /// take any number of them at once.
    ListBox {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space.
        rect: Rect,
        /// `/Opt`: what there is to choose from.
        options: Vec<ChoiceOption>,
        /// Which of `options` start selected, by their places among them.
        selected: Vec<usize>,
        /// The place of the option that is shown first, `/TI`.
        top: usize,
    },
    /// A combo box (12.7.4.4), merged with its one widget: the text of the
    /// option that is chosen.
    ComboBox {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space.
        rect: Rect,
        /// `/Opt`: what there is to choose from.
        options: Vec<ChoiceOption>,
        /// Whether its text may be typed as well as chosen.
        editable: bool,
        /// The initial selection, if any: the text of one of `options`, or its
        /// export value, unless the text may be typed.
        value: Option<String>,
    },
    /// A choice field (12.7.4.4) whose options have no export values of their
    /// own, merged with its one widget: a combo box or a list box.
    Choice {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space.
        rect: Rect,
        /// `/Opt`: each option is its own export value and display text.
        options: Vec<String>,
        /// A combo box (a drop-down) rather than a list box.
        combo: bool,
        /// A combo box whose text may be typed as well as picked. Refused on
        /// a list box, where 12.7.4.4 gives the flag no meaning.
        editable: bool,
        /// The initial selection, if any. One of `options` unless the field
        /// is an editable combo box.
        value: Option<String>,
    },
    /// A signature field (12.7.4.5), merged with its one widget and not signed:
    /// a place for [`SigningTarget::Field`](crate::sign::SigningTarget::Field) to sign.
    Signature {
        /// The zero-based page the widget is drawn on.
        page: u32,
        /// Where on that page, in default user space. One of no height and no
        /// width is of a signature that is not to be seen.
        rect: Rect,
    },
}

/// A field for [`DocumentEditor::add_field`] to create.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{FieldBorder, FieldLook};
/// # use tinker_pdf_cos::form::flags;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // Several lines in ten points, on a pale ground with a thin line round it.
/// let rect = Rect { x0: 20.0, y0: 10.0, x1: 180.0, y1: 90.0 };
/// let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// let notes = NewField {
///     flags: flags::MULTILINE,
///     font_size: 10.0,
///     look: FieldLook {
///         background: Some(vec![0.95]),
///         border: Some(FieldBorder::new(vec![0.5])),
///         ..FieldLook::default()
///     },
///     ..NewField::new("order.notes", kind)
/// };
/// editor.add_field(&notes)?;
/// let made = editor.fields().remove(0);
/// assert_eq!(made.name, "order.notes");
/// assert_eq!(editor.field_look(made.widgets[0]), Some(notes.look));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct NewField {
    /// The fully qualified name (12.7.3.2): the partial names of the field
    /// and its ancestors, joined by periods. An ancestor the form already has
    /// is joined; one it does not is created as a non-terminal field.
    pub name: String,
    /// What kind of field, and where its widgets go.
    pub kind: NewFieldKind,
    /// `/Ff` bits the caller adds, those that [`flags`] names. The four that
    /// decide the kind — Radio, Pushbutton, Combo and Edit — are
    /// [`NewFieldKind`]'s to set and are refused here.
    pub flags: i64,
    /// The `/DA` font size of a text or choice field, or of a push button's
    /// caption; `0` auto-sizes (12.7.4.3).
    pub font_size: f64,
    /// How each of its widgets looks. A check box or a radio button that is
    /// given neither a background nor a border is drawn in a black frame; one
    /// that is given a border of no width is drawn in none, as one that is to
    /// stand in a box the page has.
    pub look: FieldLook,
}

impl NewField {
    /// A field of `kind` named `name`, with no flags of the caller's, an
    /// auto-sized font and the look a field has that says nothing of one.
    #[must_use]
    pub fn new(name: impl Into<String>, kind: NewFieldKind) -> NewField {
        NewField {
            name: name.into(),
            kind,
            flags: 0,
            font_size: 0.0,
            look: FieldLook::default(),
        }
    }

    /// Whether it can be divided into cells where it says it is (12.7.4.3 Table 228): a
    /// text field of so many characters, on one line, that is no password and no file's.
    fn is_divided_as_it_says(&self) -> bool {
        const NOT_DIVIDED: i64 = flags::MULTILINE | flags::PASSWORD | flags::FILE_SELECT;
        match &self.kind {
            NewFieldKind::Text { max_len, .. } if self.flags & flags::COMB != 0 => {
                max_len.is_some_and(|cells| cells > 0) && self.flags & NOT_DIVIDED == 0
            }
            _ => true,
        }
    }

    /// Its `/DS`, the style a rich text string of it has by default (12.7.3.4 Table 225):
    /// what its `/DA` says of the font, the size and the colour.
    fn default_style(&self) -> String {
        appearance::default_style("Helvetica", self.font_size, &self.look.text)
    }

    /// Its `/DA` (12.7.3.3), in the form's default font.
    fn default_appearance(&self) -> Object {
        let font = String::from_utf8_lossy(DEFAULT_FONT);
        let mut out = format!("/{font} {} Tf", number(self.font_size)).into_bytes();
        for component in &self.look.text {
            out.push(b' ');
            write_own_real(&mut out, *component);
        }
        out.push(b' ');
        out.extend_from_slice(operator(&self.look.text, FILLING));
        Object::String(PdfString::literal(out))
    }
}

/// Why [`DocumentEditor::add_field`] created nothing.
///
/// Every variant means the editor is exactly as it was: the field is built
/// inside a transaction, and everything that can refuse is checked before
/// anything is written.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AddFieldError, CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
/// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// let mut field = NewField::new("date", text);
/// editor.add_field(&field)?;
/// // Another of that name is called something that nothing is.
/// if let Err(AddFieldError::NameTaken(name)) = editor.add_field(&field) {
///     field.name = editor.unique_field_name(&name)?;
///     editor.add_field(&field)?;
/// }
/// let names = editor.fields().into_iter().map(|field| field.name);
/// assert!(names.eq(["date", "date1"]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AddFieldError {
    /// The name is empty, or one of its partial names is — a leading,
    /// trailing or doubled period (12.7.3.2).
    ///
    /// Remedy: give the field a name, its parts with one full stop between two
    /// of them.
    NameMalformed,
    /// A field of that fully qualified name exists already, or a group of
    /// them; two fields answering to one name are one field a filler cannot
    /// address.
    ///
    /// Remedy: give the field a name that `DocumentEditor::fields` does not
    /// list. `DocumentEditor::unique_field_name` makes one.
    NameTaken(String),
    /// A field on the way down the name is a terminal field, which has
    /// widgets rather than kids (12.7.3.1).
    ///
    /// Remedy: put the field under another name: the one before the full stop
    /// is a field itself.
    AncestorIsTerminal(String),
    /// There is no page at that index.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage(u32),
    /// A rectangle with no area, or with a coordinate that is not a number:
    /// 12.5.2 Table 164 requires a real box to draw in.
    ///
    /// Remedy: give a rectangle whose sides are finite numbers and not alike.
    RectUnusable,
    /// A button's export value is empty, is `Off`, repeats another button's,
    /// or cannot be a name (7.3.5: no NUL byte, and Annex C's 127 bytes).
    ///
    /// Remedy: give each button a value of its own that is a name of at most
    /// 127 bytes and not `Off`.
    ExportUnusable(String),
    /// A radio group with no buttons.
    ///
    /// Remedy: give the group one button at least.
    NoButtons,
    /// An initial value the field would refuse from a user: longer than
    /// `/MaxLen`, not among a list's options, or not one of the radio
    /// group's export values.
    ///
    /// Remedy: give a value that the field would take from a person, or widen
    /// what it takes.
    ValueRefused,
    /// An option that is to start selected or be shown first and that a list box
    /// does not have, or several to start selected in one that takes one.
    ///
    /// Remedy: choose among the options that the list has, and one alone where
    /// it takes one.
    SelectionUnusable,
    /// Flags that contradict the kind: one of the four bits the kind decides,
    /// Edit on a list box, or Comb on a text field that has no greatest length or
    /// is multiline, a password or a file's name (12.7.4.3 Table 228).
    ///
    /// Remedy: leave out the flags that the kind of field decides, and those it
    /// does not have (12.7.4.3 Table 228).
    FlagsContradictKind,
    /// A font size that is negative or not a number.
    ///
    /// Remedy: give a size of 0, which is as large as fits, or more.
    FontSizeUnusable,
    /// A colour that is not one, three or four numbers from zero to one.
    ///
    /// Remedy: give one, three or four numbers from 0 to 1.
    ColourUnusable,
    /// A border with a width that is negative or not a number, or with dashes
    /// that are none, or negative, or all of no length (8.4.3.6).
    ///
    /// Remedy: give a width of 0 or more, and dashes that have some length.
    BorderUnusable,
    /// A look that is turned by what is not 0, 90, 180 or 270 degrees
    /// (12.5.6.19 Table 189).
    ///
    /// Remedy: give 0, 90, 180 or 270 degrees.
    RotationUnusable,
    /// A push button's icon that is no form XObject with a box of some size,
    /// and no image XObject.
    ///
    /// Remedy: give the number of a form or an image that the document has, as
    /// `DocumentEditor::import_page_as_form` or `DocumentEditor::add_image`
    /// makes one.
    IconUnusable(ObjRef),
    /// The document has no catalog to hang a form on.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoCatalog,
}

impl core::fmt::Display for AddFieldError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AddFieldError::NameMalformed => f.write_str("the field name has an empty part"),
            AddFieldError::NameTaken(name) => write!(f, "a field named {name:?} exists"),
            AddFieldError::AncestorIsTerminal(name) => {
                write!(f, "{name:?} is a terminal field and cannot have kids")
            }
            AddFieldError::NoSuchPage(page) => write!(f, "no page {page}"),
            AddFieldError::RectUnusable => f.write_str("the rectangle has no area"),
            AddFieldError::ExportUnusable(export) => {
                write!(f, "{export:?} cannot be a button's export value")
            }
            AddFieldError::NoButtons => f.write_str("a radio group needs a button"),
            AddFieldError::ValueRefused => f.write_str("the field would refuse that value"),
            AddFieldError::SelectionUnusable => {
                f.write_str("the list has no such option, or takes one and not several")
            }
            AddFieldError::FlagsContradictKind => {
                f.write_str("the flags contradict the kind of field")
            }
            AddFieldError::FontSizeUnusable => f.write_str("the font size is not usable"),
            AddFieldError::ColourUnusable => {
                f.write_str("a colour is not one, three or four numbers from 0 to 1")
            }
            AddFieldError::BorderUnusable => {
                f.write_str("the border's width or dash is not usable")
            }
            AddFieldError::RotationUnusable => {
                f.write_str("a field is turned by 0, 90, 180 or 270 degrees")
            }
            AddFieldError::IconUnusable(icon) => {
                write!(
                    f,
                    "{icon} is no form and no image XObject to draw an icon by"
                )
            }
            AddFieldError::NoCatalog => f.write_str("the document has no catalog"),
        }
    }
}

impl std::error::Error for AddFieldError {}

/// Which of several fields was refused, and why ([`DocumentEditor::add_fields`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AddFieldError, AddFieldRejection, CosDocument, DocumentBuilder, DocumentEditor, NewField,
/// #     NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let on = |page| NewFieldKind::Text {
///     page,
///     rect: Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 },
///     value: None,
///     max_len: None,
/// };
/// // The document has one page.
/// let refused = editor.add_fields(&[NewField::new("from", on(0)), NewField::new("to", on(1))]);
/// let Err(AddFieldRejection { field, reason }) = refused else {
///     return Err("there is a second page".into());
/// };
/// assert_eq!((field.as_str(), reason), ("to", AddFieldError::NoSuchPage(1)));
/// assert!(editor.fields().is_empty(), "and the first is not there either");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddFieldRejection {
    /// The name it was to have.
    pub field: String,
    /// Why it was refused.
    pub reason: AddFieldError,
}

impl core::fmt::Display for AddFieldRejection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl std::error::Error for AddFieldRejection {}

/// The partial names in use beneath each group of fields that one was put in, by the name of
/// the group with the full stop after it: a form is read for them once, and not for each of a
/// thousand fields.
#[derive(Default)]
struct NamesInUse<'s>(HashMap<&'s str, HashSet<String>>);

impl<'s> NamesInUse<'s> {
    /// Those beneath the group that `name` is in, which `read` reads.
    fn beside(
        &mut self,
        name: &'s str,
        read: impl FnOnce() -> Result<HashSet<String>, AddFieldError>,
    ) -> Result<&HashSet<String>, AddFieldError> {
        let group = name.rfind('.').map_or(0, |at| at + 1);
        let group = name.get(..group).unwrap_or_default();
        Ok(match self.0.entry(group) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(unknown) => unknown.insert(read()?),
        })
    }

    /// Has `name` be in use, with the groups that it is in.
    fn takes(&mut self, name: &str) {
        let mut from = 0;
        for part in name.split('.') {
            let group = name.get(..from).unwrap_or_default();
            if let Some(names) = self.0.get_mut(group) {
                names.insert(part.to_owned());
            }
            from += part.len() + 1;
        }
    }
}

/// The partial names of a fully qualified one, each non-empty (12.7.3.2).
fn partial_names(name: &str) -> Result<Vec<&str>, AddFieldError> {
    let parts: Vec<&str> = name.split('.').collect();
    if parts.iter().any(|part| part.is_empty()) {
        return Err(AddFieldError::NameMalformed);
    }
    Ok(parts)
}

/// `rect` ordered, or `None` when it has no area or is not finite.
pub(super) fn usable_rect(rect: Rect) -> Option<Rect> {
    let values = [rect.x0, rect.y0, rect.x1, rect.y1];
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let ordered = Rect {
        x0: rect.x0.min(rect.x1),
        y0: rect.y0.min(rect.y1),
        x1: rect.x0.max(rect.x1),
        y1: rect.y0.max(rect.y1),
    };
    (ordered.x1 - ordered.x0 > 0.0 && ordered.y1 - ordered.y0 > 0.0).then_some(ordered)
}

/// Whether `export` can be a button's on state: a name (7.3.5) that is not
/// `Off`.
fn usable_export(export: &str) -> Result<(), AddFieldError> {
    if export.is_empty()
        || export == "Off"
        || export.contains('\0')
        || export.len() > MAX_NAME_BYTES
    {
        return Err(AddFieldError::ExportUnusable(export.to_string()));
    }
    Ok(())
}

/// Whether all `look` says can be written, and read back as it was.
fn usable_look(look: &FieldLook) -> Result<(), AddFieldError> {
    let is_colour = |colour: &Vec<f64>| {
        matches!(colour.len(), 1 | 3 | 4) && colour.iter().all(|v| (0.0..=1.0).contains(v))
    };
    let border = look.border.as_ref();
    let edge = border.map(|border| &border.colour);
    let colours = [Some(&look.text), look.background.as_ref(), edge];
    if !colours.into_iter().flatten().all(is_colour) {
        return Err(AddFieldError::ColourUnusable);
    }
    if !matches!(look.rotation, 0 | 90 | 180 | 270) {
        return Err(AddFieldError::RotationUnusable);
    }
    let Some(border) = border else {
        return Ok(());
    };
    let is_length = |v: &f64| v.is_finite() && *v >= 0.0;
    let is_drawn = match &border.style {
        FieldBorderStyle::Dashed(dashes) => {
            dashes.iter().all(is_length) && dashes.iter().any(|v| written_real(*v) > 0.0)
        }
        _ => true,
    };
    if is_drawn && is_length(&border.width) {
        Ok(())
    } else {
        Err(AddFieldError::BorderUnusable)
    }
}

/// One widget a new field places: its page, its rectangle and, for a button,
/// the state it turns on.
struct Placement<'a> {
    page: ObjRef,
    rect: Rect,
    export: Option<&'a str>,
}

/// A place among the options of a choice field, as its dictionary has it.
fn place_object(at: usize) -> Object {
    Object::Int(i64::try_from(at).unwrap_or(i64::MAX))
}

/// Whether `field` is a check box or a radio group, which a user gives a state.
fn is_ticked(field: &form::Field) -> bool {
    matches!(
        field.kind,
        form::FieldKind::Checkbox | form::FieldKind::Radio
    )
}

/// The text that `field`, of text or of choice, shows where `value` is its value: one that is
/// an option's export value shows as the option, unless the field takes any text, which is
/// then what was typed.
pub(super) fn shown_by<'f>(field: &'f form::Field, value: &'f form::FieldValue) -> &'f str {
    let is_typed = field.flags & flags::EDIT != 0;
    let chosen = field.selected.first().filter(|_| !is_typed);
    let chosen = chosen.and_then(|at| field.options.get(*at));
    let value = match value {
        form::FieldValue::Text(text) => text.as_str(),
        _ => "",
    };
    chosen.map_or(value, String::as_str)
}

/// Whether what `field` says is rich text (12.7.3.4).
fn is_rich(field: &form::Field) -> bool {
    field.kind == form::FieldKind::Text && field.flags & flags::RICH_TEXT != 0
}

/// Whether `field` takes the text `value` from `writer`.
fn takes(field: &form::Field, value: &str, writer: Writer) -> bool {
    match writer {
        Writer::User => fill::accepts(field, value),
        Writer::Calculation => fill::accepts_value(field, value),
    }
}

/// Whether a user may select the options of `field` that are at `places`, each once in
/// ascending order.
fn is_selectable(field: &form::Field, places: &[usize]) -> bool {
    let most = if field.flags & flags::MULTI_SELECT != 0 {
        field.options.len()
    } else {
        1
    };
    let are_there = places.iter().all(|at| *at < field.options.len());
    field.kind.is_choice() && !field.is_read_only() && are_there && places.len() <= most
}

/// `places` in ascending order, each once.
fn in_order(places: &[usize]) -> Vec<usize> {
    let mut places = places.to_vec();
    places.sort_unstable();
    places.dedup();
    places
}

/// A choice field to create, whichever kind it is given as.
struct NewChoice<'a> {
    /// The text of each option, and its export value where it has one.
    options: Vec<(&'a str, Option<&'a str>)>,
    /// Those that are selected, in ascending order.
    selected: Vec<usize>,
    /// The text of a combo box that is none of its options'.
    typed: Option<&'a str>,
    top: usize,
    /// The flags the kind has besides the caller's.
    flags: i64,
}

impl<'a> NewChoice<'a> {
    /// The choice field that `spec` is of, `None` where it is of another type.
    fn of(spec: &'a NewField) -> Result<Option<NewChoice<'a>>, AddFieldError> {
        let own = |options: &'a [ChoiceOption]| -> Vec<(&'a str, Option<&'a str>)> {
            let options = options.iter();
            let options = options.map(|option| (option.text.as_str(), option.export.as_deref()));
            options.collect()
        };
        let (options, value, is_combo, is_editable) = match &spec.kind {
            NewFieldKind::ListBox {
                options,
                selected,
                top,
                ..
            } => {
                let selected = in_order(selected);
                let is_there = |at: &usize| *at < options.len();
                let is_multiple = spec.flags & flags::MULTI_SELECT != 0;
                if !selected.iter().all(is_there)
                    || (*top > 0 && !is_there(top))
                    || (selected.len() > 1 && !is_multiple)
                {
                    return Err(AddFieldError::SelectionUnusable);
                }
                return Ok(Some(NewChoice {
                    options: own(options),
                    selected,
                    typed: None,
                    top: *top,
                    flags: 0,
                }));
            }
            NewFieldKind::ComboBox {
                options,
                editable,
                value,
                ..
            } => (own(options), value, true, *editable),
            NewFieldKind::Choice {
                options,
                combo,
                editable,
                value,
                ..
            } => {
                let options = options.iter().map(|option| (option.as_str(), None));
                (options.collect(), value, *combo, *editable)
            }
            _ => return Ok(None),
        };
        if is_editable && !is_combo {
            return Err(AddFieldError::FlagsContradictKind);
        }
        let mut choice = NewChoice {
            options,
            selected: Vec::new(),
            typed: None,
            top: 0,
            flags: 0,
        };
        for (is_set, flag) in [(is_combo, flags::COMBO), (is_editable, flags::EDIT)] {
            choice.flags |= if is_set { flag } else { 0 };
        }
        if let Some(value) = value.as_deref() {
            let mut options = choice.options.iter();
            let place = options.position(|(text, _)| *text == value);
            let mut options = choice.options.iter();
            let place = place.or_else(|| options.position(|(_, export)| *export == Some(value)));
            match place {
                Some(place) => choice.selected.push(place),
                None if is_editable => choice.typed = Some(value),
                None => return Err(AddFieldError::ValueRefused),
            }
        }
        Ok(Some(choice))
    }

    /// The text of the option that is selected, or the one that was typed.
    fn text(&self) -> &'a str {
        let selected = self.selected.first().and_then(|at| self.options.get(*at));
        let selected = selected.map(|(text, _)| *text);
        selected.or(self.typed).unwrap_or_default()
    }
}

/// What a new field is drawn with, once it is in the tree.
enum Shown {
    /// The text of its value.
    Value(String),
    /// The options of a list box, from the one it says is the first.
    List,
    /// A push button's face.
    Face,
    /// Its box alone.
    Box,
}

impl DocumentEditor {
    /// Creates an interactive form field (12.7.3), with a widget on the page
    /// and an appearance for every state the field can be in.
    ///
    /// A text or choice field is drawn by the same layout a fill uses, from
    /// a `/DA` naming `/Helv` in the form's `/DR` — which is added, as
    /// Helvetica, to a form that has no `/Helv` — so creating a field and
    /// filling it produce the same appearance for the same value. A check box
    /// and every radio button get an `/Off` appearance and one for their on
    /// state, keyed by the export value, and `/AS` selects between them
    /// (12.7.4.2). Nothing asks a viewer to draw them: `/NeedAppearances` is
    /// neither set nor needed.
    ///
    /// The field is found by [`DocumentEditor::fields`] at once, and filled
    /// by [`DocumentEditor::fill_field`] like any field the file already had.
    /// Returns the terminal field's object — for a radio group, the field
    /// whose kids are the buttons' widgets.
    ///
    /// A dotted name creates the hierarchy it describes (12.7.3.2): `a.b.c`
    /// joins or creates the non-terminal fields `a` and `a.b`, and puts `c`
    /// beneath them.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     fields, CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
    /// #     WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
    /// let line = NewFieldKind::Text { page: 0, rect, value: None, max_len: Some(40) };
    /// let name = editor.add_field(&NewField::new("applicant.name", line))?;
    /// editor.fill_field("applicant.name", "A. Clerk")?;
    ///
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let field = fields(&saved).remove(0);
    /// assert_eq!((field.reference, field.value.as_text()), (name, "A. Clerk".to_string()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AddFieldError`], and then nothing was written.
    pub fn add_field(&mut self, spec: &NewField) -> Result<ObjRef, AddFieldError> {
        let _entry = self.enter("add_field");
        self.transaction(|tx| tx.create_field(spec, &mut NamesInUse::default()))
    }

    /// Creates several fields, each as [`DocumentEditor::add_field`] does after the one
    /// before it, or none of them.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // A line for each day of a time sheet.
    /// let days = ["mon", "tue", "wed"].iter().zip(1..).map(|(day, line)| {
    ///     let y1 = 100.0 - 25.0 * f64::from(line);
    ///     let rect = Rect { x0: 60.0, y0: y1 - 18.0, x1: 180.0, y1 };
    ///     let hours = NewFieldKind::Text { page: 0, rect, value: None, max_len: Some(2) };
    ///     NewField::new(format!("hours.{day}"), hours)
    /// });
    /// let made = editor.add_fields(&days.collect::<Vec<_>>())?;
    /// assert_eq!(made.len(), 3);
    /// assert_eq!(editor.fields()[1].name, "hours.tue");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AddFieldRejection`] for the first that is refused, and then nothing was written.
    pub fn add_fields(&mut self, specs: &[NewField]) -> Result<Vec<ObjRef>, AddFieldRejection> {
        let _entry = self.enter("add_fields");
        self.transaction(|tx| {
            let mut names = NamesInUse::default();
            let created = specs.iter().map(|spec| {
                let refused = |reason| AddFieldRejection {
                    field: spec.name.clone(),
                    reason,
                };
                tx.create_field(spec, &mut names).map_err(refused)
            });
            created.collect()
        })
    }

    /// A name that no field has yet: `prefix` and the smallest number, from 1, with which it
    /// is the name of no field and of no group of them.
    ///
    /// A dotted prefix is taken as [`DocumentEditor::add_field`] takes a name: `a.b.c` is
    /// numbered among what the group `a.b` has, whatever is in use outside it. `add_field`
    /// does not refuse the answer for its name until something else has it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
    /// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// for _ in 0..2 {
    ///     let name = editor.unique_field_name("guest.name")?;
    ///     editor.add_field(&NewField::new(name, text.clone()))?;
    /// }
    /// let names = editor.fields().into_iter().map(|field| field.name);
    /// assert!(names.eq(["guest.name1", "guest.name2"]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AddFieldError::NameMalformed`] for a prefix with an empty part, and
    /// [`AddFieldError::AncestorIsTerminal`] for one beneath a field.
    pub fn unique_field_name(&self, prefix: &str) -> Result<String, AddFieldError> {
        let partials = partial_names(prefix)?;
        let Some((last, ancestors)) = partials.split_last() else {
            return Err(AddFieldError::NameMalformed);
        };
        let names = self.names_beneath(ancestors)?;
        // Among one number more than there are names, one is free.
        let free = (1..=names.len() + 1).find(|n| !names.contains(&format!("{last}{n}")));
        Ok(format!("{prefix}{}", free.unwrap_or(names.len() + 1)))
    }

    /// The partial names in use directly beneath `group`, a name with the full stop after it,
    /// or at the root of the form where that is empty, for a caller that names many fields.
    /// None where `group` is no name of one, or a field's.
    #[doc(hidden)]
    #[must_use]
    pub fn names_in_use(&self, group: &str) -> HashSet<String> {
        let ancestors: Vec<&str> = group.split_terminator('.').collect();
        self.names_beneath(&ancestors).unwrap_or_default()
    }

    /// The partial names in use directly beneath the group that `ancestors` name, or at the
    /// root of the form where they are none: those of fields and of the groups of them, and
    /// of what [`DocumentEditor::fields`] does not list, a group with no field in it and a
    /// field that has no type.
    ///
    /// # Errors
    ///
    /// [`AddFieldError::AncestorIsTerminal`] where a field is one of `ancestors`.
    fn names_beneath(&self, ancestors: &[&str]) -> Result<HashSet<String>, AddFieldError> {
        let group: String = ancestors.iter().flat_map(|name| [*name, "."]).collect();
        let mut names = HashSet::new();
        for field in self.fields() {
            if let Some(rest) = field.name.strip_prefix(&group) {
                names.extend(rest.split('.').next().map(str::to_owned));
            } else if group
                .strip_prefix(&field.name)
                .is_some_and(|rest| rest.starts_with('.'))
            {
                return Err(AddFieldError::AncestorIsTerminal(field.name));
            }
        }
        let named = |node: Option<ObjRef>| {
            let kids = self.field_kids(node).into_iter();
            kids.filter_map(|kid| {
                let name = self.resolve_key(self.get(kid)?.as_dict()?, self.intern(b"T"));
                Some((kid, decode_text_string(&name.as_string()?.bytes)))
            })
        };
        // Two groups may have one name in a file, and a field goes into the first of them.
        let mut groups = vec![None];
        for ancestor in ancestors {
            let mut seen = HashSet::new();
            let kids = groups.into_iter().flat_map(named);
            let of_name = kids.filter(|(kid, name)| name == ancestor && seen.insert(*kid));
            groups = of_name.map(|(kid, _)| Some(kid)).collect();
        }
        names.extend(groups.into_iter().flat_map(named).map(|(_, name)| name));
        names.remove("");
        Ok(names)
    }

    fn create_field<'s>(
        &mut self,
        spec: &'s NewField,
        names: &mut NamesInUse<'s>,
    ) -> Result<ObjRef, AddFieldError> {
        let partials = partial_names(&spec.name)?;
        let Some((last, ancestors)) = partials.split_last() else {
            return Err(AddFieldError::NameMalformed);
        };
        if spec.flags & KIND_BITS != 0 || !spec.is_divided_as_it_says() {
            return Err(AddFieldError::FlagsContradictKind);
        }
        if !spec.font_size.is_finite() || spec.font_size < 0.0 {
            return Err(AddFieldError::FontSizeUnusable);
        }
        usable_look(&spec.look)?;
        let placements = self.placements(&spec.kind)?;
        let choice = NewChoice::of(spec)?;

        let in_use = names.beside(&spec.name, || self.names_beneath(ancestors))?;
        if in_use.contains(*last) {
            return Err(AddFieldError::NameTaken(spec.name.clone()));
        }
        if self.catalog().is_none() {
            return Err(AddFieldError::NoCatalog);
        }

        // Everything that can refuse has been checked; from here on the
        // field is built.
        self.ensure_default_font();
        let above = self.field_ancestors(ancestors);
        let above = above.map_err(AddFieldError::AncestorIsTerminal)?;
        let parent = above.last().copied();
        let field_ref = self.allocate();
        let da = spec.default_appearance();
        // A mark is black without one, and its size its box's.
        let mark_da = (spec.look.text != FieldLook::default().text).then(|| da.clone());
        let version = self.text_version();

        let mut widgets: Vec<(ObjRef, ObjRef)> = Vec::new();
        let mut shown: Option<Shown> = None;
        match &spec.kind {
            NewFieldKind::Text { value, max_len, .. } => {
                let place = placements.first().ok_or(AddFieldError::RectUnusable)?;
                let mut dict = self.widget_dict(place, &spec.look);
                self.field_entries(&mut dict, b"Tx", last, parent, spec.flags);
                dict.insert(self.intern(b"DA"), da);
                if let Some(max) = max_len {
                    dict.insert(self.intern(b"MaxLen"), Object::Int(i64::from(*max)));
                }
                if let Some(value) = value {
                    let v = fill::value_object_in(value, version);
                    dict.insert(self.intern(b"V"), v.clone());
                    dict.insert(self.intern(b"DV"), v);
                }
                self.say_rich(&mut dict, value.as_deref(), spec.flags);
                if spec.flags & flags::RICH_TEXT != 0 {
                    let style = encode_text_string(&spec.default_style(), version);
                    dict.insert(self.intern(b"DS"), Object::String(style));
                }
                self.put(field_ref, Object::Dict(dict));
                widgets.push((field_ref, place.page));
                shown = Some(Shown::Value(value.clone().unwrap_or_default()));
            }
            NewFieldKind::ListBox { .. }
            | NewFieldKind::ComboBox { .. }
            | NewFieldKind::Choice { .. } => {
                let place = placements.first().ok_or(AddFieldError::RectUnusable)?;
                let choice = choice.ok_or(AddFieldError::ValueRefused)?;
                let mut dict = self.widget_dict(place, &spec.look);
                let flags = spec.flags | choice.flags;
                self.field_entries(&mut dict, b"Ch", last, parent, flags);
                dict.insert(self.intern(b"DA"), da);
                self.choice_entries(&mut dict, &choice, flags);
                self.put(field_ref, Object::Dict(dict));
                widgets.push((field_ref, place.page));
                shown = Some(match &spec.kind {
                    NewFieldKind::ListBox { .. } => Shown::List,
                    _ => Shown::Value(choice.text().to_owned()),
                });
            }
            NewFieldKind::Checkbox { checked, .. } => {
                let place = placements.first().ok_or(AddFieldError::RectUnusable)?;
                let export = self.intern(place.export.unwrap_or("Yes").as_bytes());
                let state = if *checked {
                    export
                } else {
                    self.intern(b"Off")
                };
                let mut dict = self.widget_dict(place, &spec.look);
                self.field_entries(&mut dict, b"Btn", last, parent, spec.flags);
                if let Some(da) = mark_da {
                    dict.insert(self.intern(b"DA"), da);
                }
                dict.insert(self.intern(b"V"), Object::Name(state));
                dict.insert(self.intern(b"DV"), Object::Name(state));
                dict.insert(self.intern(b"AS"), Object::Name(state));
                self.button_states(&mut dict, place, ButtonStyle::Check, &spec.look);
                self.put(field_ref, Object::Dict(dict));
                widgets.push((field_ref, place.page));
            }
            NewFieldKind::Radio { selected, .. } => {
                let off = self.intern(b"Off");
                let state = selected
                    .as_deref()
                    .map_or(off, |s| self.intern(s.as_bytes()));
                let mut kids = Vec::with_capacity(placements.len());
                for place in &placements {
                    let widget = self.allocate();
                    let export = self.intern(place.export.unwrap_or("Off").as_bytes());
                    let mut dict = self.widget_dict(place, &spec.look);
                    dict.insert(self.intern(b"Parent"), Object::Ref(field_ref));
                    let shown = if export == state { export } else { off };
                    dict.insert(self.intern(b"AS"), Object::Name(shown));
                    self.button_states(&mut dict, place, ButtonStyle::Radio, &spec.look);
                    self.put(widget, Object::Dict(dict));
                    kids.push(Object::Ref(widget));
                    widgets.push((widget, place.page));
                }
                let mut dict = Dict::new();
                self.field_entries(&mut dict, b"Btn", last, parent, spec.flags | flags::RADIO);
                if let Some(da) = mark_da {
                    dict.insert(self.intern(b"DA"), da);
                }
                dict.insert(self.intern(b"V"), Object::Name(state));
                dict.insert(self.intern(b"DV"), Object::Name(state));
                dict.insert(Name::KIDS, Object::Array(kids));
                self.put(field_ref, Object::Dict(dict));
            }
            NewFieldKind::Signature { .. } => {
                let place = placements.first().ok_or(AddFieldError::RectUnusable)?;
                let mut dict = self.widget_dict(place, &spec.look);
                self.field_entries(&mut dict, b"Sig", last, parent, spec.flags);
                self.put(field_ref, Object::Dict(dict));
                widgets.push((field_ref, place.page));
                shown = (!place.rect.is_empty()).then_some(Shown::Box);
                self.say_signature_fields();
            }
            NewFieldKind::PushButton { face, .. } => {
                let place = placements.first().ok_or(AddFieldError::RectUnusable)?;
                let mut dict = self.widget_dict(place, &spec.look);
                self.field_entries(
                    &mut dict,
                    b"Btn",
                    last,
                    parent,
                    spec.flags | flags::PUSH_BUTTON,
                );
                dict.insert(self.intern(b"DA"), da);
                self.face_entries(&mut dict, face)?;
                self.put(field_ref, Object::Dict(dict));
                widgets.push((field_ref, place.page));
                shown = Some(Shown::Face);
            }
        }

        self.attach_field(parent, field_ref);
        for (widget, page) in widgets {
            self.append_to_page_annots(page, widget);
        }
        if let Some(shown) = shown {
            // Drawn by the fill layer's own path, from the field as the tree
            // walk reads it back: what `fields()` says about the field is what
            // the appearance was laid out from.
            if let Some(field) = form::field_beneath(self, &above, field_ref) {
                match shown {
                    Shown::Value(value) => self.regenerate_value(&field, &value),
                    Shown::List => self.regenerate_list(&field, field.top_index),
                    Shown::Face => self.regenerate_face(&field),
                    Shown::Box => self.regenerate_box(&field),
                };
            }
        }
        names.takes(&spec.name);
        Ok(field_ref)
    }

    /// Every widget `kind` places, after checking everything about the kind
    /// that could refuse.
    fn placements<'a>(&self, kind: &'a NewFieldKind) -> Result<Vec<Placement<'a>>, AddFieldError> {
        let place = |page: u32, rect: Rect, export: Option<&'a str>| {
            let page_ref = self.page_ref(page).ok_or(AddFieldError::NoSuchPage(page))?;
            let rect = usable_rect(rect).ok_or(AddFieldError::RectUnusable)?;
            Ok::<_, AddFieldError>(Placement {
                page: page_ref,
                rect,
                export,
            })
        };
        match kind {
            NewFieldKind::Text {
                page,
                rect,
                value,
                max_len,
            } => {
                if let (Some(value), Some(max)) = (value, max_len) {
                    // `/MaxLen 0` caps nothing, which is how the fill layer
                    // reads it too.
                    if *max > 0 && value.chars().count() > *max as usize {
                        return Err(AddFieldError::ValueRefused);
                    }
                }
                Ok(vec![place(*page, *rect, None)?])
            }
            NewFieldKind::Signature { page, rect } => {
                let is_unseen = rect.x0 == rect.x1 && rect.y0 == rect.y1;
                if !is_unseen || !(rect.x0.is_finite() && rect.y0.is_finite()) {
                    return Ok(vec![place(*page, *rect, None)?]);
                }
                let page = self
                    .page_ref(*page)
                    .ok_or(AddFieldError::NoSuchPage(*page))?;
                Ok(vec![Placement {
                    page,
                    rect: *rect,
                    export: None,
                }])
            }
            NewFieldKind::Checkbox {
                page, rect, export, ..
            } => {
                usable_export(export)?;
                Ok(vec![place(*page, *rect, Some(export.as_str()))?])
            }
            NewFieldKind::PushButton { page, rect, face } => {
                if let Some(icon) = face.icon() {
                    Icon::of(self, icon).ok_or(AddFieldError::IconUnusable(icon))?;
                }
                Ok(vec![place(*page, *rect, None)?])
            }
            NewFieldKind::Radio { buttons, selected } => {
                if buttons.is_empty() {
                    return Err(AddFieldError::NoButtons);
                }
                let mut out = Vec::with_capacity(buttons.len());
                for (index, button) in buttons.iter().enumerate() {
                    usable_export(&button.export)?;
                    if buttons[..index].iter().any(|b| b.export == button.export) {
                        return Err(AddFieldError::ExportUnusable(button.export.clone()));
                    }
                    out.push(place(
                        button.page,
                        button.rect,
                        Some(button.export.as_str()),
                    )?);
                }
                if let Some(selected) = selected {
                    if !buttons.iter().any(|b| &b.export == selected) {
                        return Err(AddFieldError::ValueRefused);
                    }
                }
                Ok(out)
            }
            NewFieldKind::ListBox { page, rect, .. }
            | NewFieldKind::ComboBox { page, rect, .. }
            | NewFieldKind::Choice { page, rect, .. } => Ok(vec![place(*page, *rect, None)?]),
        }
    }

    /// A widget annotation's own entries (12.5.2, 12.5.6.19), with those of
    /// `look` where it has any.
    fn widget_dict(&self, place: &Placement<'_>, look: &FieldLook) -> Dict {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.intern(b"Annot")));
        dict.insert(
            self.intern(b"Subtype"),
            Object::Name(self.intern(b"Widget")),
        );
        dict.insert(
            self.intern(b"Rect"),
            Object::Array(vec![
                Object::Real(place.rect.x0),
                Object::Real(place.rect.y0),
                Object::Real(place.rect.x1),
                Object::Real(place.rect.y1),
            ]),
        );
        // 12.5.3 Table 165: Print, so the field is on paper as well as on
        // screen.
        dict.insert(self.intern(b"F"), Object::Int(4));
        dict.insert(self.intern(b"P"), Object::Ref(place.page));

        let numbers = |of: &[f64]| Object::Array(of.iter().copied().map(Object::Real).collect());
        let mut looks = Dict::new();
        if let Some(border) = &look.border {
            looks.insert(self.intern(b"BC"), numbers(&border.colour));
            let (name, dashes) = match &border.style {
                FieldBorderStyle::Solid => (b"S", None),
                FieldBorderStyle::Dashed(dashes) => (b"D", Some(dashes)),
                FieldBorderStyle::Beveled => (b"B", None),
                FieldBorderStyle::Inset => (b"I", None),
                FieldBorderStyle::Underline => (b"U", None),
            };
            let mut style = Dict::new();
            style.insert(self.intern(b"W"), Object::Real(border.width));
            style.insert(self.intern(b"S"), Object::Name(self.intern(name)));
            if let Some(dashes) = dashes {
                style.insert(self.intern(b"D"), numbers(dashes));
            }
            dict.insert(self.intern(b"BS"), Object::Dict(style));
        }
        if let Some(background) = &look.background {
            looks.insert(self.intern(b"BG"), numbers(background));
        }
        if look.rotation != 0 {
            looks.insert(self.intern(b"R"), Object::Int(i64::from(look.rotation)));
        }
        if !looks.is_empty() {
            dict.insert(self.intern(b"MK"), Object::Dict(looks));
        }
        dict
    }

    /// What the field dictionary of `choice` says of its options and of those that
    /// are selected (12.7.4.4 Table 231), its flags being `flags`.
    fn choice_entries(&self, dict: &mut Dict, choice: &NewChoice<'_>, flags: i64) {
        let version = self.text_version();
        let text = |text: &str| Object::String(encode_text_string(text, version));
        let options = choice.options.iter().map(|(shown, export)| match export {
            Some(export) => Object::Array(vec![text(export), text(shown)]),
            None => text(shown),
        });
        dict.insert(self.intern(b"Opt"), Object::Array(options.collect()));
        let options = choice.selected.iter();
        let options = options.filter_map(|at| choice.options.get(*at));
        let options = options.map(|(shown, _)| *shown);
        if let Some(value) = self.choice_value(options.chain(choice.typed)) {
            dict.insert(self.intern(b"V"), value.clone());
            dict.insert(self.intern(b"DV"), value);
        }
        self.say_places(dict, &choice.selected, flags);
        if choice.top > 0 {
            dict.insert(self.intern(b"TI"), place_object(choice.top));
        }
    }

    /// Has `widget`, a push button's, show `face` (Table 189): its caption, its
    /// icon and where the one is beside the other. An image is drawn by a form
    /// of its own, as large as it has samples.
    fn face_entries(&mut self, widget: &mut Dict, face: &ButtonFace) -> Result<(), AddFieldError> {
        let key = self.intern(b"MK");
        let mut looks = widget.get_dict(key).cloned().unwrap_or_default();
        if let Some(caption) = face.caption() {
            let caption = encode_text_string(caption, self.text_version());
            looks.insert(self.intern(b"CA"), Object::String(caption));
        }
        if let Some(icon) = face.icon() {
            let drawn = Icon::of(self, icon).and_then(|kind| match kind {
                Icon::Form => Some(icon),
                Icon::Image(width, height) => {
                    let (w, h) = (number(width), number(height));
                    let content = format!("q\n{w} 0 0 {h} 0 0 cm\n/Im0 Do\nQ\n");
                    let mut images = Dict::new();
                    images.insert(self.intern(b"Im0"), Object::Ref(icon));
                    let mut resources = Dict::new();
                    resources.insert(self.intern(b"XObject"), Object::Dict(images));
                    let form = FormXObject {
                        bbox: [0.0, 0.0, width, height],
                        matrix: None,
                        group: None,
                        content: content.as_bytes(),
                    };
                    self.add_form(&form, resources)
                }
            });
            let drawn = drawn.ok_or(AddFieldError::IconUnusable(icon))?;
            looks.insert(self.intern(b"I"), Object::Ref(drawn));
        }
        looks.insert(self.intern(b"TP"), Object::Int(face.position()));
        widget.insert(key, Object::Dict(looks));
        Ok(())
    }

    /// A field dictionary's own entries (12.7.3.1 Table 226).
    ///
    /// `/Ff` is written even when it is zero: it is inheritable, and a field
    /// created under an existing parent would otherwise take the parent's —
    /// a check box under a node carrying the Radio bit would read back as a
    /// radio group.
    fn field_entries(
        &self,
        dict: &mut Dict,
        kind: &[u8],
        partial: &str,
        parent: Option<ObjRef>,
        flags: i64,
    ) {
        dict.insert(self.intern(b"FT"), Object::Name(self.intern(kind)));
        dict.insert(
            self.intern(b"T"),
            Object::String(encode_text_string(partial, self.text_version())),
        );
        dict.insert(self.intern(b"Ff"), Object::Int(flags));
        if let Some(parent) = parent {
            dict.insert(self.intern(b"Parent"), Object::Ref(parent));
        }
    }

    /// Gives `widget`, a check box's or a radio button's in `place`, its `/AP`:
    /// an `/N` dictionary with the on state under its export value and `/Off`
    /// beside it (12.7.4.2.3).
    fn button_states(
        &mut self,
        widget: &mut Dict,
        place: &Placement<'_>,
        style: ButtonStyle,
        look: &FieldLook,
    ) {
        let drawn = FieldBox::of(self, widget, place.rect);
        let mut states = Dict::new();
        let export = place.export.unwrap_or("Off");
        for (state, is_on) in [(export, true), ("Off", false)] {
            let form = self.allocate();
            let stream = appearance::button(&self.doc, &drawn, style, &look.text, is_on);
            self.put_stream(form, stream);
            states.insert(self.intern(state.as_bytes()), Object::Ref(form));
        }
        let mut ap = Dict::new();
        ap.insert(self.intern(b"N"), Object::Dict(states));
        widget.insert(self.intern(b"AP"), Object::Dict(ap));
    }

    /// The fields directly beneath `parent`, or the form's `/Fields` when
    /// there is none.
    fn field_kids(&self, parent: Option<ObjRef>) -> Vec<ObjRef> {
        let list = match parent {
            Some(parent) => self
                .get(parent)
                .and_then(|o| o.as_dict().map(|d| self.resolve_key(d, Name::KIDS))),
            None => form::acro_form_in(self).map(|f| self.resolve_key(&f, self.intern(b"Fields"))),
        };
        list.and_then(|l| {
            l.as_array()
                .map(|items| items.iter().filter_map(Object::as_objref).collect())
        })
        .unwrap_or_default()
    }

    /// Joins or creates the non-terminal fields `ancestors` names, and returns
    /// them from the root down.
    /// The error is the name of the first of them that is a terminal field.
    pub(super) fn field_ancestors(&mut self, ancestors: &[&str]) -> Result<Vec<ObjRef>, String> {
        let t = self.intern(b"T");
        let widget = self.intern(b"Widget");
        let subtype = self.intern(b"Subtype");
        let mut above: Vec<ObjRef> = Vec::with_capacity(ancestors.len());
        for (depth, partial) in ancestors.iter().enumerate() {
            let parent = above.last().copied();
            let found = self.field_kids(parent).into_iter().find_map(|kid| {
                let dict = self.get(kid)?.as_dict()?.clone();
                let name = Resolve::resolve_key(self, &dict, t);
                let name = name.as_string().map(|s| decode_text_string(&s.bytes))?;
                (name == *partial).then_some((kid, dict))
            });
            let node = match found {
                // A widget is a terminal field's own drawing, and cannot hold
                // fields. The name check has already refused every terminal
                // field `fields()` reports; this is the one that reports none
                // because it has no type.
                Some((_, dict))
                    if Resolve::resolve_key(self, &dict, subtype).as_name() == Some(widget) =>
                {
                    return Err(ancestors[..=depth].join("."));
                }
                Some((kid, _)) => kid,
                None => {
                    let node = self.allocate();
                    let mut dict = Dict::new();
                    dict.insert(
                        t,
                        Object::String(encode_text_string(partial, self.text_version())),
                    );
                    dict.insert(Name::KIDS, Object::Array(Vec::new()));
                    if let Some(parent) = parent {
                        dict.insert(self.intern(b"Parent"), Object::Ref(parent));
                    }
                    self.put(node, Object::Dict(dict));
                    self.attach_field(parent, node);
                    node
                }
            };
            above.push(node);
        }
        Ok(above)
    }

    /// Appends `child` to `parent`'s `/Kids`, or to the form's `/Fields`
    /// when there is no parent — through the array's own object where it
    /// is one.
    pub(super) fn attach_field(&mut self, parent: Option<ObjRef>, child: ObjRef) {
        match parent {
            Some(parent) => {
                let Some(Object::Dict(mut dict)) = self.get(parent) else {
                    return;
                };
                if self.push_to_list(&mut dict, Name::KIDS, Object::Ref(child)) {
                    self.put(parent, Object::Dict(dict));
                }
            }
            None => {
                let Some((home, mut form)) = self.acroform() else {
                    return;
                };
                let key = self.intern(b"Fields");
                if self.push_to_list(&mut form, key, Object::Ref(child)) {
                    self.put_acroform(home, form);
                }
            }
        }
    }

    /// Appends `item` to the array at `holder[key]`, making one if there is
    /// none. True when `holder` itself changed; an array that is its own
    /// object is written there instead.
    pub(super) fn push_to_list(&mut self, holder: &mut Dict, key: Name, item: Object) -> bool {
        self.extend_list(holder, key, vec![item])
    }

    /// [`DocumentEditor::push_to_list`] of several, in their order.
    pub(super) fn extend_list(&mut self, holder: &mut Dict, key: Name, more: Vec<Object>) -> bool {
        let (mut list, at) = self.list_in(holder.get(key));
        list.extend(more);
        if let Some(at) = at {
            self.put(at, Object::Array(list));
            return false;
        }
        holder.insert(key, Object::Array(list));
        true
    }

    /// Gives the form's `/DR` a `/Helv` where it has none (12.7.3.3).
    ///
    /// Helvetica, because it is one of 9.6.2.2's standard fonts: nothing is
    /// embedded, and every reader has its metrics. An existing `/Helv` is
    /// left as it is and used, whatever it names — which is what a fill of
    /// any field naming `/Helv` in that form already does.
    fn ensure_default_font(&mut self) {
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let dr_key = self.intern(b"DR");
        let (mut dr, at) = self.dictionary_in(form.get(dr_key));
        if !self.add_default_font(&mut dr) {
            return;
        }
        if let Some(at) = at {
            self.put(at, Object::Dict(dr));
            return;
        }
        form.insert(dr_key, Object::Dict(dr));
        self.put_acroform(home, form);
    }

    /// Adds `/Font /Helv` to `dr` when it has none. True when `dr` itself
    /// changed; a `/Font` that is its own object is written there instead.
    fn add_default_font(&mut self, dr: &mut Dict) -> bool {
        let font_key = self.intern(b"Font");
        let helv = self.intern(DEFAULT_FONT);
        let (mut fonts, at) = self.dictionary_in(dr.get(font_key));
        if fonts.contains_key(helv) {
            return false;
        }
        let font = self.helvetica();
        fonts.insert(helv, font);
        if let Some(at) = at {
            self.put(at, Object::Dict(fonts));
            return false;
        }
        dr.insert(font_key, Object::Dict(fonts));
        true
    }

    /// A new Helvetica font object (9.6.2.2), in `WinAnsiEncoding` so a
    /// value's Latin-1 characters draw as themselves.
    fn helvetica(&mut self) -> Object {
        let r = self.allocate();
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.intern(b"Font")));
        dict.insert(self.intern(b"Subtype"), Object::Name(self.intern(b"Type1")));
        dict.insert(
            self.intern(b"BaseFont"),
            Object::Name(self.intern(b"Helvetica")),
        );
        dict.insert(
            self.intern(b"Encoding"),
            Object::Name(self.intern(b"WinAnsiEncoding")),
        );
        self.put(r, Object::Dict(dict));
        Object::Ref(r)
    }
}

/// Where a document's `/AcroForm` lives, and therefore where an edit to it
/// has to be written.
#[derive(Clone, Copy)]
pub(super) enum FormHome {
    /// Its own object.
    Indirect(ObjRef),
    /// Directly inside the catalog, which is written back through
    /// [`DocumentEditor::update_catalog`].
    InCatalog,
}

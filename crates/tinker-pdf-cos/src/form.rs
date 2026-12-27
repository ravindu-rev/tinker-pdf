//! Interactive forms: reading the field tree (12.7).
//!
//! A form is a tree whose interior nodes group and whose leaves are fields,
//! and the two are not distinguished by any type entry — a node is a field
//! because it has a field type, inherited from an ancestor if it does not say
//! so itself. A node can also be its own widget, which is why a leaf's `/Kids`
//! may hold widgets rather than more fields, and why counting kids is not a
//! way to tell a leaf from a branch.
//!
//! Filling lives in [`crate::edit`]; this module only reads.

pub mod flags;
mod selection;

pub use selection::Selected;

use std::collections::HashMap;
use std::mem::size_of;

use crate::doc::CosDocument;
use crate::kids::Walked;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::{array_at, behind, text_stream, Resolve};
use crate::text_string::decode_text_string;
use crate::warn::WarningKind;

/// What a field does (12.7.4).
///
/// What a program shows of a form in place of each of its fields:
///
/// ```
/// # use tinker_pdf_cos::{fields, CosDocument, FieldKind};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let control = |kind| match kind {
///     FieldKind::Text => "a line to type in",
///     FieldKind::Checkbox | FieldKind::Radio => "a box to tick",
///     FieldKind::ComboBox | FieldKind::ListBox => "a list to choose from",
///     FieldKind::PushButton => "a button",
///     FieldKind::Signature | FieldKind::Unknown => "nothing",
/// };
/// let shown: Vec<_> = fields(&document).iter().map(|field| control(field.kind)).collect();
/// assert_eq!(shown[..2], ["a line to type in", "a box to tick"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Free text.
    Text,
    /// An on/off box.
    Checkbox,
    /// One of a set, where turning one on turns its siblings off.
    Radio,
    /// A button that only acts.
    PushButton,
    /// A drop-down list, optionally editable.
    ComboBox,
    /// A scrolling list.
    ListBox,
    /// A signature field.
    Signature,
    /// A `/FT` this build does not know.
    Unknown,
}

impl FieldKind {
    /// Whether it is chosen from options (12.7.4.4).
    pub(crate) fn is_choice(self) -> bool {
        matches!(self, FieldKind::ComboBox | FieldKind::ListBox)
    }
}

/// A field's value.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, FieldValue};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let mut editor = DocumentEditor::new(Arc::new(document));
/// editor.fill_field("notes", "By post")?;
/// editor.set_checkbox("agree", true);
/// let value = |name: &str| editor.fields().into_iter().find(|field| field.name == name);
/// let notes = value("notes").ok_or("no such field")?.value;
/// assert_eq!(notes, FieldValue::Text("By post".to_string()));
/// assert_eq!(notes.as_text(), "By post");
/// // A button has the name of a state, which is this one's own for being on.
/// let agree = value("agree").ok_or("no such field")?.value;
/// assert_eq!(agree, FieldValue::State("On".to_string()));
/// assert!(agree.is_on());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// A text value, already decoded from whichever string encoding it used.
    Text(String),
    /// A name, which is how a button records which state it is in.
    State(String),
    /// Several values, from a list box with multiple selection.
    Many(Vec<String>),
    /// No value at all, which is different from an empty one: a field that has
    /// never been filled has no `/V`, and resetting restores that.
    None,
}

impl FieldValue {
    /// The value as text, for the common case of reading one out.
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            FieldValue::Text(text) | FieldValue::State(text) => text.clone(),
            FieldValue::Many(values) => values.join(", "),
            FieldValue::None => String::new(),
        }
    }

    /// Whether a button in this state is on.
    #[must_use]
    pub fn is_on(&self) -> bool {
        match self {
            FieldValue::State(name) => name != "Off",
            _ => false,
        }
    }
}

/// One `/AA` script, as the file carries it (12.6.4.16).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     document_scripts, CosDocument, DocumentBuilder, DocumentEditor, Script, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_document_script("rates", "function rate() { return 0.25; }")?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// // What a document runs, for somebody to look through before it is run.
/// let scripts = document_scripts(&document).into_iter().map(|own| own.script);
/// let scripts: Vec<Script> = scripts.collect();
/// assert!(!scripts.iter().any(|script| script.is_oversize()), "all of them can be shown");
/// assert_eq!(scripts[0].source(), Some("function rate() { return 0.25; }"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Script {
    /// The source text, decoded from whichever string encoding it used.
    Source(String),
    /// There is a script and it is this many decoded bytes, which is past
    /// [`limits::MAX_SCRIPT_LEN`] or past what the document had left of
    /// [`limits::MAX_SCRIPT_TOTAL`].
    ///
    /// Surfacing a truncated script would hand a reader source text that means
    /// something different from what the file says — and hand an interpreter
    /// something it would run. The length is what there is to report
    /// (ruling 10).
    Oversize(usize),
}

/// How much script source **one read of a document** may surface, in decoded
/// bytes ([`limits::MAX_SCRIPT_TOTAL`]).
///
/// It is a value the caller carries rather than a constant each walk helps
/// itself to, and that is the whole point. A document's scripts live in three
/// places — the field tree's `/AA`, `/Names /JavaScript` (7.7.4) and the
/// catalog's `/AA` (12.6.3 table 200) — and each of the three used to start
/// from the full total, so a file that filled all three surfaced three times
/// what the cap says. A per-item cap is not a total cap when the item count is
/// document-controlled, and neither is a total that is handed out once per
/// walk.
///
/// Bytes are taken in the order the walks run: fields, then document-level,
/// then catalog. The order is fixed because the answer depends on it — which
/// scripts came back as source and which as [`Script::Oversize`] would
/// otherwise vary run to run, and determinism is a contract (ruling 4).
///
/// Everything that a document runs is read within one allowance:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     catalog_scripts_within, document_scripts_within, fields_within, CosDocument,
/// #     DocumentBuilder, DocumentEditor, ScriptBudget, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_document_script("rates", "function rate() { return 0.25; }")?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// let mut budget = ScriptBudget::new();
/// let whole = budget.left();
/// let fields = fields_within(&document, &mut budget);
/// let scripts = document_scripts_within(&document, &mut budget);
/// let actions = catalog_scripts_within(&document, &mut budget);
/// assert_eq!((fields.len(), scripts.len(), actions.len()), (0, 1, 0));
/// assert_eq!(budget.spent(), "function rate() { return 0.25; }".len());
/// assert_eq!(budget.left(), whole - budget.spent());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptBudget {
    /// All there was at first.
    total: usize,
    left: usize,
    /// The most there may be of one script.
    longest: usize,
}

impl Default for ScriptBudget {
    fn default() -> ScriptBudget {
        ScriptBudget {
            total: limits::MAX_SCRIPT_TOTAL,
            left: limits::MAX_SCRIPT_TOTAL,
            longest: limits::MAX_SCRIPT_LEN,
        }
    }
}

impl ScriptBudget {
    /// A document's whole allowance, unspent.
    #[must_use]
    pub fn new() -> ScriptBudget {
        ScriptBudget::default()
    }

    /// The whole allowance of `doc`, unspent.
    pub(crate) fn of(doc: &CosDocument) -> ScriptBudget {
        let mut budget = ScriptBudget::new();
        budget.hold_to(doc);
        budget
    }

    /// The same for a read of `doc`, as what that is held to has it: as many bytes less
    /// than a script may have there, and all of them, as have been surfaced so far.
    fn hold_to(&mut self, doc: &CosDocument) {
        let (limits, spent) = (&doc.limits().scripts, self.spent());
        *self = ScriptBudget {
            total: limits.max_script_total,
            left: limits.max_script_total.saturating_sub(spent),
            longest: limits.max_script_len,
        };
    }

    /// How many bytes are left to surface.
    #[must_use]
    pub fn left(self) -> usize {
        self.left
    }

    /// How many bytes have been surfaced so far.
    #[must_use]
    pub fn spent(self) -> usize {
        self.total.saturating_sub(self.left)
    }

    /// Whether a script of `len` bytes may be surfaced: no longer than any may
    /// be, and no longer than what is left.
    fn has(self, len: usize) -> bool {
        len <= self.longest && len <= self.left
    }

    /// The script whose text string is `source`, which takes its length of the
    /// budget where there is room for it.
    ///
    /// All or nothing: taking part of a script's length would leave the
    /// budget claiming to have surfaced source that was reported as
    /// [`Script::Oversize`] instead.
    fn script(&mut self, source: &[u8]) -> Script {
        if !self.has(source.len()) {
            return Script::Oversize(source.len());
        }
        self.left -= source.len();
        Script::Source(decode_text_string(source))
    }
}

impl Script {
    /// The source, when there is all of it.
    #[must_use]
    pub fn source(&self) -> Option<&str> {
        match self {
            Script::Source(text) => Some(text),
            Script::Oversize(_) => None,
        }
    }

    /// Whether the script was too large to surface.
    #[must_use]
    pub fn is_oversize(&self) -> bool {
        matches!(self, Script::Oversize(_))
    }
}

/// The scripts a field's `/AA` additional-actions dictionary carries
/// (12.6.3, table 198).
///
/// Data, not behaviour: these are the source texts the file holds, and reading
/// them runs nothing.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, FieldEvent, NewField,
/// #     NewFieldKind, Rect, Script,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # for (name, y0) in [("price", 60.0), ("total", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, text))?;
/// # }
/// # let place = ActionPlace::Field { name: "total".to_string(), event: FieldEvent::Calculate };
/// # let sum = "AFSimple_Calculate(\"SUM\", [\"price\"]);".to_string();
/// # editor.set_actions(&place, &[Action::JavaScript(Script::Source(sum))])?;
/// let fields = editor.fields();
/// assert!(fields[0].scripts.is_empty());
/// // The second is worked out from the first, and nothing else is done to it.
/// let scripts = &fields[1].scripts;
/// assert_eq!(scripts.count(), 1);
/// let calculate = scripts.calculate.as_ref().and_then(|script| script.source());
/// assert_eq!(calculate, Some("AFSimple_Calculate(\"SUM\", [\"price\"]);"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldScripts {
    /// `/C` — recalculate the field's value when another field changes.
    pub calculate: Option<Script>,
    /// `/F` — format the value for display, without changing `/V`.
    pub format: Option<Script>,
    /// `/K` — a keystroke as the user types, and the paste and commit events.
    pub keystroke: Option<Script>,
    /// `/V` — validate a value the user committed.
    pub validate: Option<Script>,
}

impl FieldScripts {
    /// Whether the field carries no script at all, which is the common case.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.calculate.is_none()
            && self.format.is_none()
            && self.keystroke.is_none()
            && self.validate.is_none()
    }

    /// How many of the four are present.
    #[must_use]
    pub fn count(&self) -> usize {
        [
            &self.calculate,
            &self.format,
            &self.keystroke,
            &self.validate,
        ]
        .iter()
        .filter(|script| script.is_some())
        .count()
    }
}

/// One terminal field.
///
/// The fields that are still to be filled in before a form can be sent:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::form::flags;
/// # use tinker_pdf_cos::{
/// #     fields, CosDocument, DocumentBuilder, DocumentEditor, Field, FieldValue, NewField,
/// #     NewFieldKind, Rect, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 200.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let places = [
/// #     ("name", 160.0, flags::REQUIRED, Some("A. Clerk")),
/// #     ("email", 120.0, flags::REQUIRED, None),
/// #     ("notes", 80.0, 0, None),
/// #     ("number", 40.0, flags::REQUIRED | flags::READ_ONLY, None),
/// # ];
/// # for (name, y0, flags, value) in places {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let value = value.map(str::to_string);
/// #     let text = NewFieldKind::Text { page: 0, rect, value, max_len: None };
/// #     editor.add_field(&NewField { flags, ..NewField::new(name, text) })?;
/// # }
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// let is_open = |field: &Field| {
///     field.is_required() && !field.is_read_only() && field.value == FieldValue::None
/// };
/// let open = fields(&document).into_iter().filter(is_open).map(|field| field.name);
/// assert!(open.eq(["email"]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A country is chosen by its name, and is in what is exported of the form by its code:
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
/// # let options = [("Finland", "FI"), ("Norway", "NO"), ("Sweden", "SE")];
/// # let options = options.map(|(name, code)| ChoiceOption::new(name).exported_as(code));
/// # let country = NewFieldKind::ComboBox {
/// #     page: 0,
/// #     rect: Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 },
/// #     options: options.to_vec(),
/// #     editable: false,
/// #     value: Some("Sweden".to_string()),
/// # };
/// # editor.add_field(&NewField::new("country", country))?;
/// editor.fill_field("country", "Norway")?;
/// let country = editor.fields().remove(0);
/// assert_eq!(country.exported_value(), FieldValue::Text("NO".to_string()));
/// assert_eq!(country.exported_default(), FieldValue::Text("SE".to_string()));
/// // The way back, of what a user means and of what a file of data has.
/// assert_eq!(country.option_of("Finland"), Some(0));
/// assert_eq!(country.option_exported_as("FI"), Some(0));
/// assert_eq!(country.export_of(0), Some("FI"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct Field {
    /// The field's own object.
    pub reference: ObjRef,
    /// The fully qualified name: ancestors' `/T` joined with dots (12.7.3.2).
    pub name: String,
    /// What kind of control it is.
    pub kind: FieldKind,
    /// Its current value.
    pub value: FieldValue,
    /// Its default value, which is what a reset restores.
    pub default: FieldValue,
    /// The raw `/Ff` flags.
    pub flags: i64,
    /// The widget annotations that draw it. A field that is its own widget
    /// lists itself here, so this is never empty for a visible field.
    pub widgets: Vec<ObjRef>,
    /// A choice field's options, as the text a user sees.
    pub options: Vec<String>,
    /// The export value of each of the options (12.7.4.4 Table 231) that has one
    /// of its own, as far as the last that does: [`Field::export_of`].
    pub(crate) exports: Vec<Option<String>>,
    /// Which of the options are selected, by their places among them, in
    /// ascending order: those that the value names. `/I` tells options of one
    /// name apart, and says nothing where the value is not of those it lists.
    pub selected: Vec<usize>,
    /// The place of the option that a list box shows first, its `/TI`.
    pub top_index: usize,
    /// The value of a text field as a rich text string (12.7.3.4), its `/RV`:
    /// an XHTML body, whose characters alone the value is.
    pub rich_value: Option<String>,
    /// The style that a rich text string's own is over, its `/DS`.
    pub default_style: Option<String>,
    /// `/MaxLen`, when a text field caps its length.
    pub max_len: Option<i64>,
    /// The default appearance string, inherited if the field does not carry
    /// one — `/Helv 12 Tf 0 g` and the like.
    pub default_appearance: Option<Vec<u8>>,
    /// The `/AA` scripts, as source text. Not inherited: 12.7.3.1 makes
    /// `/FT`, `/Ff`, `/V` and `/DV` inheritable and stops there, so a parent's
    /// additional actions are the parent's.
    pub scripts: FieldScripts,
}

impl Field {
    /// Whether the field refuses to be filled.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.flags & flags::READ_ONLY != 0
    }

    /// Whether the field must be filled before submitting.
    #[must_use]
    pub fn is_required(&self) -> bool {
        self.flags & flags::REQUIRED != 0
    }

    /// The place, among the options of a choice field, of the one that a user
    /// means by `value`: the one it is the text of, or, where it is no option's,
    /// the export value of. What is typed into a combo box that takes any text
    /// ([`flags::EDIT`]) is that text, and no export value.
    #[must_use]
    pub fn option_of(&self, value: &str) -> Option<usize> {
        let shown = self.options.iter().position(|option| option == value);
        let is_typed = self.kind == FieldKind::ComboBox && self.flags & flags::EDIT != 0;
        shown.or_else(|| self.exported(value).filter(|_| !is_typed))
    }

    /// The place of the option that `value` stands for in data exported of the
    /// form (12.7.4.4 Table 231): the one it is the export value of, or, where it
    /// is none's, the text of.
    #[must_use]
    pub fn option_exported_as(&self, value: &str) -> Option<usize> {
        let exported = self.exported(value);
        exported.or_else(|| self.options.iter().position(|option| option == value))
    }

    /// [`Field::option_exported_as`] of each of `values`, and `None` where one of them is of no
    /// option.
    #[doc(hidden)]
    #[must_use]
    pub fn options_exported_as(&self, values: &[String]) -> Option<Vec<usize>> {
        if let [value] = values {
            return Some(vec![self.option_exported_as(value)?]);
        }
        let exports = self.exports.iter().map(Option::as_deref);
        let texts = self.options.iter().map(|text| Some(text.as_str()));
        let mut places: HashMap<&str, usize> = HashMap::new();
        for (at, text) in exports.enumerate().chain(texts.enumerate()) {
            if let Some(text) = text {
                places.entry(text).or_insert(at);
            }
        }
        let places = values.iter().map(|value| places.get(value.as_str()));
        places.map(Option::<&usize>::copied).collect()
    }

    fn exported(&self, value: &str) -> Option<usize> {
        let mut exports = self.exports.iter();
        exports.position(|export| export.as_deref() == Some(value))
    }

    /// What the option at `place` is in data exported of the form: its export
    /// value, or its text where it has none.
    #[must_use]
    pub fn export_of(&self, place: usize) -> Option<&str> {
        let export = self.exports.get(place).and_then(Option::as_deref);
        export.or_else(|| self.options.get(place).map(String::as_str))
    }

    /// The field's value as data exported of the form has it: of a choice field,
    /// what each option that is selected is exported as.
    #[must_use]
    pub fn exported_value(&self) -> FieldValue {
        self.as_exported(&self.value, &self.selected)
    }

    /// The field's default value, which is what a reset restores, as data exported of the
    /// form has a value: [`Field::exported_value`] of it.
    #[must_use]
    pub fn exported_default(&self) -> FieldValue {
        let selected = places_of(self, &self.default, Vec::new());
        self.as_exported(&self.default, &selected)
    }

    /// `value`, which names the options at `selected`, by what they are exported as.
    fn as_exported(&self, value: &FieldValue, selected: &[usize]) -> FieldValue {
        let count = match value {
            FieldValue::Text(_) => 1,
            FieldValue::Many(values) => values.len(),
            FieldValue::State(_) | FieldValue::None => 0,
        };
        if selected.is_empty() || selected.len() != count {
            return value.clone();
        }
        let exports = selected.iter().filter_map(|at| self.export_of(*at));
        let mut exports: Vec<String> = exports.map(str::to_owned).collect();
        match (value, exports.pop()) {
            (FieldValue::Text(_), Some(export)) => FieldValue::Text(export),
            (_, last) => {
                exports.extend(last);
                FieldValue::Many(exports)
            }
        }
    }
}

/// The document's `/AcroForm` dictionary.
#[must_use]
pub fn acro_form(doc: &CosDocument) -> Option<Dict> {
    acro_form_in(doc)
}

/// The `/AcroForm` dictionary as a [`Resolve`] view has it — an editor's own
/// catalog, when it has changed one.
#[must_use]
pub fn acro_form_in<R: Resolve + ?Sized>(doc: &R) -> Option<Dict> {
    let catalog = doc.catalog()?;
    doc.resolve_key(&catalog, doc.intern(b"AcroForm"))
        .as_dict()
        .cloned()
}

/// Whether the document asks viewers to rebuild every appearance (12.7.2).
///
/// It is set by producers that wrote values without appearances, and it is a
/// request rather than a guarantee: viewers that honour it are why such files
/// look filled, and viewers that do not are why they sometimes look blank.
#[must_use]
pub fn needs_appearances(doc: &CosDocument) -> bool {
    acro_form(doc)
        .and_then(|form| {
            doc.resolve_key(&form, doc.intern(b"NeedAppearances"))
                .as_bool()
        })
        .unwrap_or(false)
}

/// The form's default resources, which is where a field's `/DA` finds its
/// font.
#[must_use]
pub fn default_resources(doc: &CosDocument) -> Option<Dict> {
    default_resources_in(doc)
}

/// [`default_resources`] through a view.
pub(crate) fn default_resources_in<R: Resolve + ?Sized>(doc: &R) -> Option<Dict> {
    let form = acro_form_in(doc)?;
    doc.resolve_key(&form, doc.intern(b"DR")).as_dict().cloned()
}

/// Every terminal field, in the order the form declares them.
///
/// Reads the field tree under a [`ScriptBudget`] of its own. A caller that
/// also reads [`document_scripts`] or [`catalog_scripts`] wants
/// [`fields_within`] and its siblings, which share one.
#[must_use]
pub fn fields(doc: &CosDocument) -> Vec<Field> {
    fields_within(doc, &mut ScriptBudget::new())
}

/// The same walk, spending a budget the caller owns.
#[must_use]
pub fn fields_within(doc: &CosDocument, budget: &mut ScriptBudget) -> Vec<Field> {
    fields_in(doc, budget)
}

/// The same walk through a [`Resolve`] view: every object the tree reaches is
/// read as the view has it.
///
/// Over a [`crate::edit::DocumentEditor`] that means a field the editor has
/// put and listed in `/Fields` is found, and a value it has written is the
/// value read — including one inherited from a parent it has changed, which
/// is what a reader of the saved file would see.
///
/// Where the walk stops short of what the file states, the document says so
/// ([`WarningKind::FieldTreeTruncated`]): past [`limits::MAX_NEST_DEPTH`]
/// levels, [`limits::MAX_PAGES`] fields or [`limits::MAX_FIELD_BYTES`] of what they
/// say, or where fields list each other in more ways than it follows
/// ([`limits::MAX_KIDS_FOLLOWED_AGAIN`]).
#[must_use]
pub fn fields_in<R: Resolve + ?Sized>(doc: &R, budget: &mut ScriptBudget) -> Vec<Field> {
    read_fields(doc, budget, Room::of(doc.document()))
}

/// [`fields`], and whether that is not every field the form has
/// ([`WarningKind::FieldTreeTruncated`]).
///
/// Plumbing, for a report that has to say so of itself.
#[doc(hidden)]
#[must_use]
pub fn fields_and_cut(doc: &CosDocument) -> (Vec<Field>, bool) {
    let mut budget = ScriptBudget::new();
    let mut reading = Reading::new(doc, &mut budget, Room::of(doc.document()));
    read_form(doc, &mut reading);
    (reading.fields, reading.walked.is_cut())
}

/// [`fields_in`], as far as there is `room` for what the fields say.
fn read_fields<R: Resolve + ?Sized>(doc: &R, budget: &mut ScriptBudget, room: Room) -> Vec<Field> {
    let mut reading = Reading::new(doc, budget, room);
    read_form(doc, &mut reading);
    reading.fields
}

/// The same with as many bytes of `room` left after as the fields have not taken.
pub(crate) fn fields_in_room<R: Resolve + ?Sized>(doc: &R, room: &mut usize) -> Vec<Field> {
    let most = doc.document().limits().model.max_field_bytes.min(*room);
    let mut budget = ScriptBudget::new();
    let mut reading = Reading::new(doc, &mut budget, Room(most));
    read_form(doc, &mut reading);
    *room -= most.saturating_sub(reading.room.0);
    reading.fields
}

/// A field that others are beneath (12.7.3.1), which has no value and no widget of its own:
/// what it says of a field is for them.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct FieldGroup {
    /// Its own object.
    pub reference: ObjRef,
    /// Its fully qualified name, as [`Field::name`] is a field's.
    pub name: String,
    /// The flags, `/Ff`, that those beneath it have where they say none.
    pub flags: i64,
}

/// [`fields_in`], and the fields that others are beneath, each before those.
pub(crate) fn fields_and_groups_in<R: Resolve + ?Sized>(doc: &R) -> (Vec<Field>, Vec<FieldGroup>) {
    let named = named_in(doc);
    (named.fields, named.groups)
}

/// All that a form has under a name.
#[derive(Default)]
pub(crate) struct NamedNodes {
    /// The fields to fill in.
    pub(crate) fields: Vec<Field>,
    /// Those that others are beneath, each before those.
    pub(crate) groups: Vec<FieldGroup>,
    /// Those of no type that none is beneath, so that they are neither: each with its name, and
    /// whether it has a widget, or is one, and so can have none beneath it.
    pub(crate) others: Vec<(ObjRef, String, bool)>,
}

/// All that the form of `doc` has under a name, as [`fields_in`] reads it.
pub(crate) fn named_in<R: Resolve + ?Sized>(doc: &R) -> NamedNodes {
    let mut budget = ScriptBudget::new();
    let mut reading = Reading::new(doc, &mut budget, Room::of(doc.document()));
    reading.named = Some(NamedNodes::default());
    read_form(doc, &mut reading);
    NamedNodes {
        fields: reading.fields,
        ..reading.named.unwrap_or_default()
    }
}

/// The walk of all that the form lists.
fn read_form<R: Resolve + ?Sized>(doc: &R, reading: &mut Reading<'_>) {
    let Some(form) = acro_form_in(doc) else {
        return;
    };
    let roots = doc.resolve_key(&form, doc.intern(b"Fields"));
    let Some(roots) = roots.as_array() else {
        return;
    };

    let inherited = Inherited::of(doc, &form);
    for entry in roots {
        if let Some(reference) = entry.as_objref() {
            walk(doc, reference, "", inherited, 0, reading);
        }
    }
    if reading.walked.is_cut() {
        doc.document()
            .warn_once(None, WarningKind::FieldTreeTruncated);
    }
}

/// The field at `field`, to which the nodes `above` lead from the form's `/Fields`, as
/// [`fields_in`] has it: one of a form of thousands, read without the others. `None` where
/// nothing there is a terminal field.
pub(crate) fn field_beneath<R: Resolve + ?Sized>(
    doc: &R,
    above: &[ObjRef],
    field: ObjRef,
) -> Option<Field> {
    let form = acro_form_in(doc)?;
    let above = above.iter().map(|node| doc.get(*node).ok());
    let above: Vec<_> = above.collect::<Option<_>>()?;
    let mut inherited = Inherited::of(doc, &form);
    let mut name = String::new();
    for node in &above {
        let dict = node.as_dict()?;
        inherited = inherited.beneath(doc, dict);
        name = name_beneath(doc, &name, dict);
    }
    let mut budget = ScriptBudget::new();
    let mut reading = Reading::new(doc, &mut budget, Room::of(doc.document()));
    read_field(doc, field, &name, inherited, 0, &mut reading);
    reading.fields.pop()
}

/// Attributes a field takes from its ancestors when it does not say (12.7.3.1), each as
/// the nearest that says it has it: any number of fields may take one.
#[derive(Clone, Copy, Default)]
struct Inherited<'n> {
    kind: Option<Name>,
    flags: i64,
    value: Option<&'n Object>,
    default: Option<&'n Object>,
    max_len: Option<i64>,
    appearance: Option<&'n Object>,
}

impl<'n> Inherited<'n> {
    /// What the form itself has for all of its fields: `/DA` is documented as a default of
    /// the whole form (12.7.2 Table 218).
    fn of<R: Resolve + ?Sized>(doc: &R, form: &'n Dict) -> Inherited<'n> {
        Inherited {
            appearance: form.get(doc.intern(b"DA")),
            ..Inherited::default()
        }
    }

    /// What a node of the tree has, `dict`, and those beneath it take: its own of each, and
    /// this where it says nothing.
    fn beneath<R: Resolve + ?Sized>(self, doc: &R, dict: &'n Dict) -> Inherited<'n> {
        let entry = |key: &[u8]| dict.get(doc.intern(key));
        let integer = |key: &[u8]| behind(doc, entry(key)?, Object::as_int);
        let kind = entry(b"FT").and_then(|kind| behind(doc, kind, Object::as_name));
        let is_text = |value: &&Object| behind(doc, value, |value| value.as_string().is_some());
        Inherited {
            kind: kind.or(self.kind),
            flags: integer(b"Ff").unwrap_or(self.flags),
            max_len: integer(b"MaxLen").or(self.max_len),
            value: entry(b"V").or(self.value),
            default: entry(b"DV").or(self.default),
            appearance: entry(b"DA").filter(is_text).or(self.appearance),
        }
    }
}

/// The fully qualified name of a node, `dict`, that is beneath those of `prefix`: the `/T` of
/// every one of them that has one, joined (12.7.3.2). A node without one adds nothing, and no
/// full stop.
fn name_beneath<R: Resolve + ?Sized>(doc: &R, prefix: &str, dict: &Dict) -> String {
    let own = dict.get(doc.intern(b"T"));
    let own = own.and_then(|own| {
        behind(doc, own, |own| {
            own.as_string().map(|own| decode_text_string(&own.bytes))
        })
    });
    match own {
        Some(own) if prefix.is_empty() => own,
        Some(own) => format!("{prefix}.{own}"),
        None => prefix.to_string(),
    }
}

/// A walk of the field tree, and what it has read.
struct Reading<'b> {
    walked: Walked,
    room: Room,
    streams: TextStreams,
    scripts: Scripts<'b>,
    fields: Vec<Field>,
    /// What has a name and is none of those, where that is asked for.
    named: Option<NamedNodes>,
}

impl<'b> Reading<'b> {
    fn new<R: Resolve + ?Sized>(doc: &R, budget: &'b mut ScriptBudget, room: Room) -> Reading<'b> {
        Reading {
            walked: Walked::of(doc.document()),
            room,
            streams: TextStreams::default(),
            scripts: Scripts::new(doc, budget),
            fields: Vec::new(),
            named: None,
        }
    }
}

/// What is left of the bytes that a form's fields may come to
/// ([`limits::MAX_FIELD_BYTES`]), and nothing once something was more than that.
struct Room(usize);

impl Room {
    /// All there is for the form of `doc`.
    fn of(doc: &CosDocument) -> Room {
        Room(doc.limits().model.max_field_bytes)
    }

    /// Takes `bytes` of it: `false` where they are not left.
    fn takes(&mut self, bytes: usize) -> bool {
        let left = self.0.checked_sub(bytes);
        self.0 = left.unwrap_or(0);
        left.is_some()
    }

    fn is_spent(&self) -> bool {
        self.0 == 0
    }

    /// `text`, decoded, where there is room for it.
    fn text(&mut self, text: &PdfString) -> Option<String> {
        let text = decode_text_string(&text.bytes);
        self.takes(text.len()).then_some(text)
    }

    /// The name `name`, where there is room for it.
    fn state<R: Resolve + ?Sized>(&mut self, doc: &R, name: Name) -> Option<String> {
        let name = doc.name_bytes(name)?;
        let name = String::from_utf8_lossy(&name).into_owned();
        self.takes(name.len()).then_some(name)
    }
}

/// What the field at `field` has under `key`, an attribute it takes from its
/// ancestors where it does not say (12.7.3.1): its own, or that of the nearest
/// that has one that `is` one.
pub(crate) fn inherited_in<R: Resolve + ?Sized>(
    doc: &R,
    field: ObjRef,
    key: Name,
    is: impl Fn(&Object) -> bool,
) -> Option<Object> {
    let mut at = field;
    // As deep as a tree is walked, which ends a `/Parent` that comes round.
    for _ in 0..=doc.document().limits().objects.max_nest_depth {
        let node = doc.get(at).ok()?;
        let node = node.as_dict()?;
        let value = node.get(key);
        if let Some(value) = value.filter(|value| is(&doc.resolve(value))) {
            return Some(value.clone());
        }
        at = node.get_ref(Name::PARENT)?;
    }
    None
}

/// What kind of field `at` is, or is a widget of. `None` for one of no type.
pub(crate) fn kind_in<R: Resolve + ?Sized>(doc: &R, at: ObjRef) -> Option<FieldKind> {
    let [kind, flags] = [&b"FT"[..], b"Ff"].map(|key| doc.intern(key));
    let kind = inherited_in(doc, at, kind, |kind| kind.as_name().is_some())?;
    let flags = inherited_in(doc, at, flags, |flags| flags.as_int().is_some());
    let flags = flags.and_then(|flags| doc.resolve(&flags).as_int());
    let kind = doc.resolve(&kind).as_name()?;
    Some(classify(doc, kind, flags.unwrap_or(0)))
}

/// Reads the field at `reference` and those under it, unless it is under
/// itself, where following it again would never end.
fn walk<R: Resolve + ?Sized>(
    doc: &R,
    reference: ObjRef,
    prefix: &str,
    inherited: Inherited<'_>,
    depth: u32,
    reading: &mut Reading<'_>,
) {
    let limits = doc.document().limits();
    let is_full = reading.fields.len() >= limits.model.max_pages || reading.room.is_spent();
    if depth > limits.objects.max_nest_depth || is_full {
        reading.walked.cut();
        return;
    }
    if reading.walked.enter(reference) {
        read_field(doc, reference, prefix, inherited, depth, reading);
        reading.walked.leave(reference);
    }
}

/// [`walk`] of a field that is on the way.
fn read_field<R: Resolve + ?Sized>(
    doc: &R,
    reference: ObjRef,
    prefix: &str,
    inherited: Inherited<'_>,
    depth: u32,
    reading: &mut Reading<'_>,
) {
    let Ok(object) = doc.get(reference) else {
        return;
    };
    let Some(dict) = object.as_dict() else {
        return;
    };

    let inherited = inherited.beneath(doc, dict);
    let name = name_beneath(doc, prefix, dict);
    if !reading.room.takes(name.len()) {
        reading.walked.cut();
        return;
    }

    // Kids that are themselves fields, as opposed to the widgets that draw
    // this one. A widget has no /T and no /FT of its own; anything with
    // either is a field in its own right.
    let mut held = None;
    let (list, kids) = array_at(doc, dict, Name::KIDS, &mut held).unwrap_or_default();
    // Followed for each field that lists it, within a bound.
    let list = list.unwrap_or(reference);
    if !reading.walked.follow(list, kids.len()) {
        return;
    }

    let (t, ft) = (doc.intern(b"T"), doc.intern(b"FT"));
    let mut field_kids = Vec::new();
    let mut widget_kids = Vec::new();
    for kid in kids.iter().filter_map(Object::as_objref) {
        let is_field = doc.get(kid).is_ok_and(|kid| {
            kid.as_dict()
                .is_some_and(|kid| kid.contains_key(t) || kid.contains_key(ft))
        });
        if is_field {
            field_kids.push(kid);
        } else {
            widget_kids.push(kid);
        }
    }

    if !field_kids.is_empty() {
        if let Some(named) = &mut reading.named {
            named.groups.push(FieldGroup {
                reference,
                name: name.clone(),
                flags: inherited.flags,
            });
        }
        for kid in field_kids {
            walk(doc, kid, &name, inherited, depth + 1, reading);
        }
        return;
    }

    // A leaf. Without a field type there is nothing to fill, so it is a
    // grouping node that happened to have no field children.
    let Some(kind) = inherited.kind else {
        if let Some(named) = &mut reading.named {
            let is_widget = doc.resolve_key(dict, Name::SUBTYPE).as_name();
            let is_widget = is_widget == Some(doc.intern(b"Widget"));
            let is_drawn = is_widget || !widget_kids.is_empty();
            named.others.push((reference, name, is_drawn));
        }
        return;
    };

    let widgets = if widget_kids.is_empty() {
        // 12.7.3.3: a field with a single widget may be merged with it, in
        // which case the field's own object is the widget.
        vec![reference]
    } else {
        widget_kids
    };

    let kind = classify(doc, kind, inherited.flags);
    let (room, streams) = (&mut reading.room, &mut reading.streams);
    let appearance = |room: &mut Room, value: &Object| {
        behind(doc, value, |value| {
            let bytes = &value.as_string()?.bytes;
            room.takes(bytes.len()).then(|| bytes.clone())
        })
    };
    let value = read_value(doc, inherited.value, kind, streams, room);
    let (options, exports) = options(doc, dict, room);
    let mut field = Field {
        reference,
        name,
        kind,
        value,
        default: read_value(doc, inherited.default, kind, streams, room),
        flags: inherited.flags,
        widgets,
        options,
        exports,
        selected: Vec::new(),
        top_index: 0,
        rich_value: None,
        default_style: None,
        max_len: inherited.max_len,
        default_appearance: inherited.appearance.and_then(|it| appearance(room, it)),
        scripts: field_scripts(doc, dict, &mut reading.scripts),
    };
    if kind == FieldKind::Text {
        let rich = dict.get(doc.intern(b"RV"));
        let rich = rich.map(|rich| read_value(doc, Some(rich), kind, streams, room));
        if let Some(FieldValue::Text(rich)) = rich {
            field.rich_value = Some(rich);
        }
        let style = dict.get(doc.intern(b"DS"));
        let style = style.map(|style| behind(doc, style, |style| room.text(style.as_string()?)));
        field.default_style = style.flatten();
    }
    if kind.is_choice() {
        // Places that are as many as the values are read, and no others: any
        // number of fields may name one array of them.
        let count = match &field.value {
            FieldValue::Text(_) => 1,
            FieldValue::Many(values) => values.len(),
            FieldValue::State(_) | FieldValue::None => 0,
        };
        let mut held = None;
        let stated = array_at(doc, dict, doc.intern(b"I"), &mut held);
        let stated = stated.map(|(_, places)| places);
        let stated = stated.filter(|places| places.len() == count);
        let stated = stated.unwrap_or_default().iter();
        let stated = stated.filter_map(|at| place(doc, at)).collect();
        field.selected = places_of(&field, &field.value, stated);
        let top = doc.resolve_key(dict, doc.intern(b"TI"));
        field.top_index = place(doc, &top).unwrap_or(0);
    }
    if reading.room.is_spent() {
        reading.walked.cut();
        return;
    }
    reading.fields.push(field);
}

/// What the field is whose `/FT` is `kind` and whose `/Ff` is `flags` (12.7.4).
pub(crate) fn classify<R: Resolve + ?Sized>(doc: &R, kind: Name, flags: i64) -> FieldKind {
    let Some(bytes) = doc.name_bytes(kind) else {
        return FieldKind::Unknown;
    };
    match bytes.as_ref() {
        b"Tx" => FieldKind::Text,
        b"Sig" => FieldKind::Signature,
        b"Btn" => {
            // The flags decide, and their order matters: a push button is
            // never a radio, whatever else is set.
            if flags & flags::PUSH_BUTTON != 0 {
                FieldKind::PushButton
            } else if flags & flags::RADIO != 0 {
                FieldKind::Radio
            } else {
                FieldKind::Checkbox
            }
        }
        b"Ch" => {
            if flags & flags::COMBO != 0 {
                FieldKind::ComboBox
            } else {
                FieldKind::ListBox
            }
        }
        _ => FieldKind::Unknown,
    }
}

/// Decodes a `/V` or `/DV` entry into a typed value, a list of values as far as
/// [`limits::MAX_FIELD_BYTES`] go.
///
/// Public because an editor holding a changed `/V` in its overlay has to
/// decode it the same way the tree walk did, and a second decoder is a second
/// answer to give.
#[must_use]
pub fn field_value(doc: &CosDocument, value: Option<&Object>, kind: FieldKind) -> FieldValue {
    let mut streams = TextStreams::default();
    read_value(doc, value, kind, &mut streams, &mut Room::of(doc))
}

/// The text streams (7.9.3) that fields name, each decoded for the first of
/// them: any number may name one.
#[derive(Default)]
struct TextStreams(HashMap<u32, Option<String>>);

impl TextStreams {
    /// The text that `stream` holds, where there is `room` for it.
    fn text<R: Resolve + ?Sized>(
        &mut self,
        doc: &R,
        stream: ObjRef,
        room: &mut Room,
    ) -> Option<String> {
        let held = self.0.entry(stream.num).or_insert_with(|| {
            let text = text_stream(doc, stream).ok()?;
            Some(decode_text_string(&text))
        });
        let text = held.as_ref()?;
        room.takes(text.len()).then(|| text.clone())
    }
}

/// What `value` says, as far as there is `room` for it. A text field's may be a
/// text stream (12.7.4.3).
fn read_value<R: Resolve + ?Sized>(
    doc: &R,
    value: Option<&Object>,
    kind: FieldKind,
    streams: &mut TextStreams,
    room: &mut Room,
) -> FieldValue {
    let Some(value) = value else {
        return FieldValue::None;
    };
    let stream = doc.stream_named(value);
    if let Some(stream) = stream.filter(|_| kind == FieldKind::Text) {
        let text = streams.text(doc, stream, room);
        return text.map_or(FieldValue::None, FieldValue::Text);
    }
    behind(doc, value, |value| match value {
        Object::String(text) => FieldValue::Text(room.text(text).unwrap_or_default()),
        Object::Name(name) => FieldValue::State(room.state(doc, *name).unwrap_or_default()),
        Object::Array(items) => {
            let values = texts(items, room, |item, room| {
                behind(doc, item, |item| match item {
                    Object::String(text) => room.text(text),
                    Object::Name(name) => room.state(doc, *name),
                    _ => None,
                })
            });
            if values.is_empty() {
                FieldValue::None
            } else {
                FieldValue::Many(values)
            }
        }
        // A button with no /V is off, which is a state rather than an absence.
        Object::Null if matches!(kind, FieldKind::Checkbox | FieldKind::Radio) => {
            FieldValue::State("Off".to_string())
        }
        _ => FieldValue::None,
    })
}

/// A choice field's `/Opt`, which is either strings or `[export, display]`
/// pairs (12.7.4.4), as far as there is `room` for it: the text of each, and
/// the export values as far as the last that has one.
fn options<R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    room: &mut Room,
) -> (Vec<String>, Vec<Option<String>>) {
    let (mut texts, mut exports) = (Vec::new(), Vec::new());
    let Some(value) = dict.get(doc.intern(b"Opt")) else {
        return (texts, exports);
    };
    let text =
        |value: &Object, room: &mut Room| behind(doc, value, |value| room.text(value.as_string()?));
    let option = |item: &Object, room: &mut Room| {
        behind(doc, item, |item| match item {
            Object::String(own) => Some((room.text(own)?, None)),
            // The display text is the second entry when there is one,
            // because that is what a user picks by.
            Object::Array(pair) => {
                let mut pair = pair.iter().rev().take(2);
                let display = pair.find_map(|item| text(item, room))?;
                Some((display, pair.next().and_then(|item| text(item, room))))
            }
            _ => None,
        })
    };
    behind(doc, value, |value| {
        for item in value.as_array().unwrap_or_default() {
            if !room.takes(size_of::<String>()) {
                break;
            }
            let (text, export) = option(item, room).unwrap_or_default();
            // One takes a place for itself and for each before it that has none.
            let places = texts.len() + 1 - exports.len();
            if export.is_some() && room.takes(places * size_of::<Option<String>>()) {
                exports.resize(texts.len(), None);
                exports.push(export);
            }
            texts.push(text);
        }
        Some(())
    });
    (texts, exports)
}

/// What `read` makes of each of `items`, as many as there is `room` for: a list that many
/// fields name is read for each of them, and an entry of it costs what a text does that
/// is empty.
fn texts(
    items: &[Object],
    room: &mut Room,
    read: impl Fn(&Object, &mut Room) -> Option<String>,
) -> Vec<String> {
    let mut texts = Vec::new();
    for item in items {
        if !room.takes(size_of::<String>()) {
            break;
        }
        texts.extend(read(item, room));
    }
    texts
}

/// A place in an array, `None` for what is none.
fn place<R: Resolve + ?Sized>(doc: &R, at: &Object) -> Option<usize> {
    behind(doc, at, |at| usize::try_from(at.as_int()?).ok())
}

/// The places, in ascending order, of the options of `field` that `value` names: those that
/// are `stated` where the value is of them, and otherwise the first option that has each
/// name, or, where none has it, that is exported as it.
pub(crate) fn places_of(field: &Field, value: &FieldValue, mut stated: Vec<usize>) -> Vec<usize> {
    fn sorted(mut names: Vec<&str>) -> Vec<&str> {
        names.sort_unstable();
        names
    }
    let values = sorted(match value {
        FieldValue::Text(text) => vec![text],
        FieldValue::Many(values) => values.iter().map(String::as_str).collect(),
        FieldValue::State(_) | FieldValue::None => return Vec::new(),
    });
    stated.sort_unstable();
    stated.dedup();
    let texts = stated.iter().filter_map(|at| field.options.get(*at));
    let exports = stated.iter().filter_map(|at| field.export_of(*at));
    if sorted(texts.map(String::as_str).collect()) == values || sorted(exports.collect()) == values
    {
        return stated;
    }
    let mut found = vec![None; values.len()];
    let texts = field.options.iter().map(|text| Some(text.as_str()));
    let exports = field.exports.iter().map(Option::as_deref);
    for (at, name) in texts.enumerate().chain(exports.enumerate()) {
        let value = name.and_then(|name| values.binary_search(&name).ok());
        if let Some(place) = value.and_then(|value| found.get_mut(value)) {
            place.get_or_insert(at);
        }
    }
    let mut found: Vec<usize> = found.into_iter().flatten().collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The scripts of one walk.
struct Scripts<'b> {
    budget: &'b mut ScriptBudget,
    streams: ScriptStreams,
}

/// What the streams hold that actions name for their scripts, by the streams' numbers. Any
/// number of actions may name one, which is decoded for the first of them.
#[derive(Default)]
pub(crate) struct ScriptStreams(HashMap<u32, Held>);

/// What a stream holds that an action names for its script.
enum Held {
    Source(Vec<u8>),
    /// So many bytes, for which there was no room and is none later.
    Oversize(usize),
    /// Nothing that can be read.
    Unread,
}

impl<'b> Scripts<'b> {
    fn new<R: Resolve + ?Sized>(doc: &R, budget: &'b mut ScriptBudget) -> Scripts<'b> {
        budget.hold_to(doc.document());
        let streams = ScriptStreams::default();
        Scripts { budget, streams }
    }
}

impl ScriptStreams {
    /// The script that `stream` holds.
    fn held<R: Resolve + ?Sized>(
        &mut self,
        doc: &R,
        stream: ObjRef,
        budget: &mut ScriptBudget,
    ) -> Option<Script> {
        let held = self.0.entry(stream.num).or_insert_with(|| {
            match text_stream(doc, stream) {
                // What is kept is within the budget, too.
                Ok(source) if budget.has(source.len()) => Held::Source(source),
                Ok(source) => Held::Oversize(source.len()),
                Err(_) => Held::Unread,
            }
        });
        match held {
            Held::Source(source) => Some(budget.script(source)),
            Held::Oversize(len) => Some(Script::Oversize(*len)),
            Held::Unread => None,
        }
    }

    /// The `/JS` of one action dictionary (12.6.4.16, table 217), within `budget`.
    ///
    /// `/JS` is a text string or a stream holding one — a producer writes the
    /// stream form as soon as the script is longer than a line, so reading only
    /// the string form finds almost none of the scripts that matter.
    pub(crate) fn of_action<R: Resolve + ?Sized>(
        &mut self,
        doc: &R,
        action: &Dict,
        budget: &mut ScriptBudget,
    ) -> Option<Script> {
        let js = action.get(doc.intern(b"JS"))?;
        if let Some(stream) = doc.stream_named(js) {
            return self.held(doc, stream, budget);
        }
        behind(doc, js, |js| Some(budget.script(&js.as_string()?.bytes)))
    }
}

/// The script of one action dictionary.
fn read_js<R: Resolve + ?Sized>(doc: &R, action: &Dict, scripts: &mut Scripts) -> Option<Script> {
    scripts.streams.of_action(doc, action, scripts.budget)
}

/// One entry of an additional-actions dictionary.
fn action_js<R: Resolve + ?Sized>(
    doc: &R,
    aa: &Dict,
    key: &[u8],
    scripts: &mut Scripts,
) -> Option<Script> {
    let action = aa.get(doc.intern(key))?;
    behind(doc, action, |action| {
        read_js(doc, action.as_dict()?, scripts)
    })
}

/// A field's `/AA` scripts (12.6.3, table 198).
fn field_scripts<R: Resolve + ?Sized>(doc: &R, dict: &Dict, scripts: &mut Scripts) -> FieldScripts {
    let Some(aa) = dict.get(doc.intern(b"AA")) else {
        return FieldScripts::default();
    };
    behind(doc, aa, |aa| {
        let mut script = |key: &[u8]| action_js(doc, aa.as_dict()?, key, scripts);
        FieldScripts {
            calculate: script(b"C"),
            format: script(b"F"),
            keystroke: script(b"K"),
            validate: script(b"V"),
        }
    })
}

/// A script that belongs to the document rather than to a field.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     document_scripts, CosDocument, DocumentBuilder, DocumentEditor, DocumentScript,
/// #     WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_document_script("rates", "function rate() { return 0.25; }")?;
/// # editor.set_document_script("names", "function full(a, b) { return a + b; }")?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// // Which of the scripts of a document defines a function that a field calls.
/// let scripts = document_scripts(&document);
/// let defines = |script: &&DocumentScript| {
///     script.script.source().is_some_and(|source| source.contains("function rate("))
/// };
/// assert_eq!(scripts.iter().find(defines).map(|script| &*script.name), Some("rates"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentScript {
    /// Where it came from: the name-tree key for a `/Names /JavaScript`
    /// entry, or the trigger key (`WC`, `WS`, `DS`, `WP`, `DP`) for one of
    /// the catalog's additional actions.
    pub name: String,
    /// Its source.
    pub script: Script,
}

/// The order the form's calculations are meant to run in (12.7.2, table 218).
///
/// `/CO` is an array of references to the field dictionaries that have a
/// calculate action, and the order **is** the semantics: a total that depends
/// on a subtotal has to be computed after it, and the file is where that
/// dependency is recorded because nothing in the scripts states it.
///
/// Empty when the form declares none, which is also the answer for a form
/// whose fields calculate but whose producer left `/CO` out.
#[must_use]
pub fn calculation_order(doc: &CosDocument) -> Vec<ObjRef> {
    calculation_order_in(doc)
}

/// [`calculation_order`] through a view.
pub(crate) fn calculation_order_in<R: Resolve + ?Sized>(doc: &R) -> Vec<ObjRef> {
    let Some(form) = acro_form_in(doc) else {
        return Vec::new();
    };
    doc.resolve_key(&form, doc.intern(b"CO"))
        .as_array()
        .map(|entries| entries.iter().filter_map(Object::as_objref).collect())
        .unwrap_or_default()
}

/// The document-level scripts, from `/Names /JavaScript` (7.7.4, table 31).
///
/// These run once when the document opens and are where a form keeps the
/// functions its field scripts call. Surfaced as source, and never run: a
/// document-level script is arbitrary program text with no field to write,
/// which is a different problem from a calculation.
#[must_use]
pub fn document_scripts(doc: &CosDocument) -> Vec<DocumentScript> {
    document_scripts_within(doc, &mut ScriptBudget::new())
}

/// The same tree, spending a budget the caller owns.
#[must_use]
pub fn document_scripts_within(
    doc: &CosDocument,
    budget: &mut ScriptBudget,
) -> Vec<DocumentScript> {
    document_scripts_in(doc, budget)
}

/// [`document_scripts_within`] through a view.
pub(crate) fn document_scripts_in<R: Resolve + ?Sized>(
    doc: &R,
    budget: &mut ScriptBudget,
) -> Vec<DocumentScript> {
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let names = doc.resolve_key(&catalog, doc.intern(b"Names"));
    let Some(names) = names.as_dict() else {
        return Vec::new();
    };
    let Some(tree) = names.get(doc.intern(b"JavaScript")) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut scripts = Scripts::new(doc, budget);
    for (name, value) in crate::trees::name_tree_of(doc, tree) {
        let script = behind(doc, &value, |action| {
            read_js(doc, action.as_dict()?, &mut scripts)
        });
        if let Some(script) = script {
            out.push(DocumentScript {
                name: decode_text_string(&name),
                script,
            });
        }
    }
    out
}

/// 12.6.3 table 200: the catalog's additional actions, by trigger.
const CATALOG_TRIGGERS: [&[u8]; 5] = [b"WC", b"WS", b"DS", b"WP", b"DP"];

/// The document catalog's `/AA` scripts (12.6.3, table 200).
#[must_use]
pub fn catalog_scripts(doc: &CosDocument) -> Vec<DocumentScript> {
    catalog_scripts_within(doc, &mut ScriptBudget::new())
}

/// The same five triggers, spending a budget the caller owns.
#[must_use]
pub fn catalog_scripts_within(doc: &CosDocument, budget: &mut ScriptBudget) -> Vec<DocumentScript> {
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let aa = doc.resolve_key(&catalog, doc.intern(b"AA"));
    let Some(aa) = aa.as_dict() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut scripts = Scripts::new(doc, budget);
    for key in CATALOG_TRIGGERS {
        if let Some(script) = action_js(doc, aa, key, &mut scripts) {
            out.push(DocumentScript {
                name: String::from_utf8_lossy(key).into_owned(),
                script,
            });
        }
    }
    out
}

/// How much script a document carries, for a caller that has to say so.
///
/// This is deliberately not a [`crate::warn::Warning`]: that set is closed and
/// describes repairs the lexer and object parser performed on bytes, collected
/// while parsing. A script is neither a repair nor something the parser sees,
/// and walking the field tree on every open would charge every document for
/// the few that have one. So the report is a value a caller asks for, and
/// [`ScriptSummary::describe`] is the sentence to put in front of a user.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     script_summary, CosDocument, DocumentBuilder, DocumentEditor, ScriptSummary,
/// #     WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # assert!(script_summary(editor.document()).is_empty());
/// # editor.set_document_script("rates", "function rate() { return 0.25; }")?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// // A line for whoever opens the document, where there is something to say.
/// let summary: ScriptSummary = script_summary(&document);
/// let line = (!summary.is_empty()).then(|| summary.describe());
/// assert!(line.is_some_and(|line| line.contains("1 document-level")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScriptSummary {
    /// Fields carrying at least one `/AA` script.
    pub fields_with_scripts: usize,
    /// Fields carrying a calculate action specifically.
    pub calculate_actions: usize,
    /// Entries in `/CO`.
    pub calculation_order: usize,
    /// Entries in `/Names /JavaScript`.
    pub document_scripts: usize,
    /// Entries in the catalog's `/AA`.
    pub catalog_actions: usize,
    /// Scripts present but past [`limits::MAX_SCRIPT_LEN`] or the document's
    /// [`limits::MAX_SCRIPT_TOTAL`], so surfaced as
    /// [`Script::Oversize`] rather than as source.
    pub oversize: usize,
}

impl ScriptSummary {
    /// Whether [`script_summary`] found no script on the surfaces it reads —
    /// not that the document carries none anywhere (see there).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == ScriptSummary::default()
    }

    /// One sentence naming what is there, for a caller that warns once per
    /// document.
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "{} field(s) carry scripts ({} calculate), {} in the calculation order, \
             {} document-level and {} catalog action(s); {} too large to read",
            self.fields_with_scripts,
            self.calculate_actions,
            self.calculation_order,
            self.document_scripts,
            self.catalog_actions,
            self.oversize,
        )
    }
}

/// Counts the scripts a form carries and a filler should warn about: the
/// fields' `/AA` (12.7.2), `/CO`, `/Names /JavaScript` (7.7.4) and the
/// catalog's `/AA` (12.6.3).
///
/// **Not every script a document carries.** `/OpenAction`, a page's `/AA`, an
/// annotation's `/AA` or `/A`, an outline item's `/A` and an action's `/Next`
/// chain are run by a viewer and not looked at here;
/// [`crate::edit::DocumentEditor::sanitise`] sweeps every object for that
/// reason.
#[must_use]
pub fn script_summary(doc: &CosDocument) -> ScriptSummary {
    // One budget across all three, which is the whole reason `ScriptBudget`
    // is a value: this is the call that reads all three surfaces a form
    // has, and three separate totals would let one document surface three
    // times the cap.
    let mut budget = ScriptBudget::new();
    let fields = fields_within(doc, &mut budget);
    let document = document_scripts_within(doc, &mut budget);
    let catalog = catalog_scripts_within(doc, &mut budget);

    let mut summary = ScriptSummary {
        calculation_order: calculation_order(doc).len(),
        document_scripts: document.len(),
        catalog_actions: catalog.len(),
        ..ScriptSummary::default()
    };
    for field in &fields {
        if !field.scripts.is_empty() {
            summary.fields_with_scripts += 1;
        }
        if field.scripts.calculate.is_some() {
            summary.calculate_actions += 1;
        }
        for script in [
            &field.scripts.calculate,
            &field.scripts.format,
            &field.scripts.keystroke,
            &field.scripts.validate,
        ]
        .into_iter()
        .flatten()
        {
            if script.is_oversize() {
                summary.oversize += 1;
            }
        }
    }
    for script in document.iter().chain(catalog.iter()) {
        if script.script.is_oversize() {
            summary.oversize += 1;
        }
    }
    summary
}

/// The states a button's widget can be in, other than off.
///
/// A checkbox's on state is whatever its appearance dictionary calls it — it
/// is `/Yes` by convention and something else often enough that assuming
/// `/Yes` ticks the wrong box.
#[must_use]
pub fn on_state(doc: &CosDocument, widget: ObjRef) -> Option<Name> {
    on_state_in(doc, widget)
}

/// [`on_state`] through a view.
pub(crate) fn on_state_in<R: Resolve + ?Sized>(doc: &R, widget: ObjRef) -> Option<Name> {
    let off = doc.intern(b"Off");
    let first = |states: &[(Name, Object)]| {
        let mut names = states.iter().map(|(name, _)| *name);
        names.find(|name| *name != off)
    };
    of_states(doc, widget, first)?
}

/// The states a button's widget has a normal appearance for (12.5.5): the keys of the
/// dictionary its `/AP` has under `/N`, and none where that is one appearance.
pub(crate) fn states_in<R: Resolve + ?Sized>(doc: &R, widget: ObjRef) -> Vec<Name> {
    let all = |states: &[(Name, Object)]| states.iter().map(|(name, _)| *name).collect();
    of_states(doc, widget, all).unwrap_or_default()
}

/// What `read` makes of the entries whose names [`states_in`] has: any number of widgets may
/// have one dictionary, so no more of it is read than is asked for.
fn of_states<R: Resolve + ?Sized, T>(
    doc: &R,
    widget: ObjRef,
    read: impl FnOnce(&[(Name, Object)]) -> T,
) -> Option<T> {
    let object = doc.get(widget).ok()?;
    let appearances = doc.resolve_key(object.as_dict()?, doc.intern(b"AP"));
    let normal = appearances.as_dict()?.get(doc.intern(b"N"))?;
    if doc.stream_named(normal).is_some() {
        return None;
    }
    Some(read(doc.resolve(normal).as_dict()?.entries()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(bytes: &[u8]) -> CosDocument {
        CosDocument::open(bytes).expect("it opens")
    }

    /// A form with one text field, one checkbox whose on state is not /Yes,
    /// and a radio group of two — written by hand because the builder cannot
    /// make forms and the point is to read what other producers write.
    fn form_document() -> CosDocument {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 20 0 R 30 0 R]\n\
   /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
   /Annots [10 0 R 20 0 R 31 0 R 32 0 R] >>\nendobj\n\
5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
10 0 obj\n<< /FT /Tx /T (name) /V (Ada) /Rect [10 150 190 170] /Subtype /Widget\n\
   /Type /Annot /MaxLen 40 >>\nendobj\n\
20 0 obj\n<< /FT /Btn /T (agree) /V /On /AS /On /Rect [10 120 30 140]\n\
   /Subtype /Widget /Type /Annot\n\
   /AP << /N << /On 21 0 R /Off 22 0 R >> >> >>\nendobj\n\
21 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream\nendobj\n\
22 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream\nendobj\n\
30 0 obj\n<< /FT /Btn /Ff 32768 /T (colour) /V /red /Kids [31 0 R 32 0 R] >>\nendobj\n\
31 0 obj\n<< /Parent 30 0 R /Subtype /Widget /Type /Annot /Rect [10 90 30 110] /AS /red\n\
   /AP << /N << /red 21 0 R /Off 22 0 R >> >> >>\nendobj\n\
32 0 obj\n<< /Parent 30 0 R /Subtype /Widget /Type /Annot /Rect [40 90 60 110] /AS /Off\n\
   /AP << /N << /blue 21 0 R /Off 22 0 R >> >> >>\nendobj\n\
trailer\n<< /Size 33 /Root 1 0 R >>\n%%EOF\n";
        CosDocument::open(bytes).expect("the form opens")
    }

    #[test]
    fn every_terminal_field_is_found() {
        let doc = form_document();
        let found = fields(&doc);
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["name", "agree", "colour"]);
    }

    #[test]
    fn field_kinds_come_from_the_type_and_the_flags() {
        let doc = form_document();
        let found = fields(&doc);
        assert_eq!(found[0].kind, FieldKind::Text);
        assert_eq!(found[1].kind, FieldKind::Checkbox);
        assert_eq!(
            found[2].kind,
            FieldKind::Radio,
            "the radio flag makes a button a radio, not the name"
        );
    }

    #[test]
    fn values_are_read_in_their_own_form() {
        let doc = form_document();
        let found = fields(&doc);
        assert_eq!(found[0].value, FieldValue::Text("Ada".to_string()));
        assert_eq!(found[1].value, FieldValue::State("On".to_string()));
        assert!(found[1].value.is_on());
        assert_eq!(found[0].max_len, Some(40));
    }

    /// A field merged with its widget is its own widget; a radio group's
    /// widgets are its kids.
    #[test]
    fn widgets_are_found_whether_merged_or_separate() {
        let doc = form_document();
        let found = fields(&doc);
        assert_eq!(found[0].widgets, vec![ObjRef::new(10, 0)], "merged");
        assert_eq!(
            found[2].widgets,
            vec![ObjRef::new(31, 0), ObjRef::new(32, 0)],
            "a radio group's kids are widgets, not fields"
        );
    }

    /// The convention is `/Yes`, and the files that use something else are
    /// exactly the ones a naive filler ticks wrongly.
    #[test]
    fn a_buttons_on_state_is_read_from_its_appearances() {
        let doc = form_document();
        let state = on_state(&doc, ObjRef::new(20, 0)).expect("an on state");
        assert_eq!(doc.name_bytes(state).as_deref(), Some(b"On".as_slice()));

        let blue = on_state(&doc, ObjRef::new(32, 0)).expect("an on state");
        assert_eq!(doc.name_bytes(blue).as_deref(), Some(b"blue".as_slice()));
    }

    /// 12.5.5: `/N` is the look itself or a dictionary of one for each state, and either may
    /// be an object of its own, as may the `/AP` it is in (7.3.10).
    #[test]
    fn a_buttons_states_are_those_of_a_dictionary_of_looks() {
        let doc = open(
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /Subtype /Widget /AP 6 0 R >>\nendobj\n\
4 0 obj\n<< /Subtype /Widget /AP << /N 8 0 R >> >>\nendobj\n\
5 0 obj\n<< /Subtype /Widget >>\nendobj\n\
6 0 obj\n<< /N 7 0 R >>\nendobj\n\
7 0 obj\n<< /Off 8 0 R /On 8 0 R >>\nendobj\n\
8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 0 >>\n\
stream\n\nendstream\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n",
        );
        let named = |name: &Name| String::from_utf8(doc.name_bytes(*name)?.to_vec()).ok();
        let states = |num: u32| -> Vec<String> {
            let states = states_in(&doc, ObjRef::new(num, 0));
            states.iter().filter_map(named).collect()
        };
        assert_eq!(states(3), ["Off", "On"]);
        assert_eq!(on_state(&doc, ObjRef::new(3, 0)), Some(doc.intern(b"On")));
        for num in [4, 5] {
            assert!(states(num).is_empty(), "{num}: one look, or none");
            assert_eq!(on_state(&doc, ObjRef::new(num, 0)), None, "{num}");
        }
    }

    #[test]
    fn the_default_appearance_is_inherited_from_the_form() {
        let doc = form_document();
        let found = fields(&doc);
        assert_eq!(
            found[0].default_appearance.as_deref(),
            Some(b"/Helv 0 Tf 0 g".as_slice()),
            "the form's /DA reaches a field that has none"
        );
    }

    /// 12.7.3.1 and 7.3.10: what a field does not say it takes from the field
    /// it is in, and any of it may be an object of its own.
    #[test]
    fn attributes_come_from_the_ancestors_and_through_references() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] /DA 5 0 R >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
4 0 obj\n(group)\nendobj\n\
5 0 obj\n(/Helv 9 Tf)\nendobj\n\
6 0 obj\n/Ch\nendobj\n\
7 0 obj\n131072\nendobj\n\
8 0 obj\n5\nendobj\n\
9 0 obj\n(shown)\nendobj\n\
10 0 obj\n<< /T 4 0 R /FT 6 0 R /Ff 7 0 R /MaxLen 8 0 R /Kids [11 0 R 12 0 R] >>\nendobj\n\
11 0 obj\n<< /T (a) /Parent 10 0 R /Opt [[(export) 9 0 R]] >>\nendobj\n\
12 0 obj\n<< /T (b) /Parent 10 0 R /FT /Tx /MaxLen 2 /DA (/Cour 7 Tf) >>\nendobj\n\
trailer\n<< /Size 13 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let found = fields(&doc);
        let [a, b] = found.as_slice() else {
            panic!("two fields, not {found:?}");
        };
        assert_eq!((a.name.as_str(), a.kind), ("group.a", FieldKind::ComboBox));
        assert_eq!(a.max_len, Some(5));
        assert_eq!(a.default_appearance.as_deref(), Some(&b"/Helv 9 Tf"[..]));
        assert_eq!(a.options, ["shown"]);
        assert_eq!((b.name.as_str(), b.kind), ("group.b", FieldKind::Text));
        assert_eq!(b.max_len, Some(2), "its own before its parent's");
        assert_eq!(b.default_appearance.as_deref(), Some(&b"/Cour 7 Tf"[..]));
    }

    #[test]
    fn a_document_with_no_form_has_no_fields() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        assert!(fields(&doc).is_empty());
        assert!(!needs_appearances(&doc));
    }

    /// A `/Parent` chain that loops must not hang the walk.
    #[test]
    fn a_cyclic_field_tree_terminates() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /FT /Tx /T (a) /Kids [11 0 R] >>\nendobj\n\
11 0 obj\n<< /T (b) /Kids [10 0 R] >>\nendobj\n\
trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let found = fields(&doc);
        assert!(found.len() <= 2, "the cycle is cut, not followed");
    }

    /// A document whose form has `fields` as its roots, and `objects`,
    /// numbered from three.
    fn a_form(fields: &str, objects: &[String]) -> CosDocument {
        let mut bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] >> >>\n\
             endobj\n2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
        );
        for (number, object) in (3..).zip(objects) {
            bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        let size = objects.len() + 3;
        bytes.push_str(&format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n"));
        CosDocument::open(bytes.into_bytes()).expect("it opens")
    }

    /// The one field of a form whose first object after the page is `field`.
    fn choice(field: &str) -> Field {
        let doc = a_form("3 0 R", &[field.to_owned()]);
        fields(&doc).pop().expect("a field")
    }

    /// An option has a text and may have an export value; those that are selected are found by
    /// the one or the other, and by `/I` where the value is of those it lists.
    #[test]
    fn the_options_of_a_choice_field_and_which_are_selected() {
        let options =
            "/FT /Ch /T (c) /Opt [(red) [(b) (blue)] [(r) (red)] [(g) (green)] [(only)] 4]";
        let field = choice(&format!("<< {options} /TI 2 >>"));
        assert_eq!(field.options, ["red", "blue", "red", "green", "only", ""]);
        let exports = [None, Some("b"), Some("r"), Some("g")];
        assert_eq!(
            field.exports,
            exports.map(|export| export.map(str::to_owned))
        );
        assert_eq!((field.top_index, field.selected.len()), (2, 0));
        assert_eq!(field.option_of("blue"), Some(1));
        assert_eq!(field.option_of("b"), Some(1));
        assert_eq!(field.option_of("grey"), None);
        assert_eq!(field.export_of(0), Some("red"));
        assert_eq!(field.export_of(3), Some("g"));
        assert_eq!(field.export_of(9), None);

        for (value, selected, exported) in [
            ("/V (green)", vec![3], FieldValue::Text("g".to_owned())),
            ("/V (g)", vec![3], FieldValue::Text("g".to_owned())),
            // The first of that name, but for `/I`, which is not read for another name.
            ("/V (red)", vec![0], FieldValue::Text("red".to_owned())),
            ("/V (red) /I [2]", vec![2], FieldValue::Text("r".to_owned())),
            (
                "/V (red) /I [1]",
                vec![0],
                FieldValue::Text("red".to_owned()),
            ),
            (
                "/V (red) /I [0 2]",
                vec![0],
                FieldValue::Text("red".to_owned()),
            ),
            (
                "/V (red) /I [77]",
                vec![0],
                FieldValue::Text("red".to_owned()),
            ),
            (
                "/V [(red) (blue)] /I [1 2]",
                vec![1, 2],
                FieldValue::Many(vec!["b".to_owned(), "r".to_owned()]),
            ),
            (
                "/V [(green) (red)] /I [0 1]",
                vec![0, 3],
                FieldValue::Many(vec!["red".to_owned(), "g".to_owned()]),
            ),
            // One that is no option's is said as it is.
            ("/V (grey)", vec![], FieldValue::Text("grey".to_owned())),
            (
                "/V [(blue) (grey)]",
                vec![1],
                FieldValue::Many(vec!["blue".to_owned(), "grey".to_owned()]),
            ),
            ("/I [1]", vec![], FieldValue::None),
        ] {
            let field = choice(&format!("<< {options} {value} >>"));
            assert_eq!(field.selected, selected, "{value}");
            assert_eq!(field.exported_value(), exported, "{value}");
        }

        // What a reset gives says the options by their names alone.
        for (default, exported) in [
            (
                "/DV (red) /V (blue) /I [1]",
                FieldValue::Text("red".to_owned()),
            ),
            ("/DV (blue)", FieldValue::Text("b".to_owned())),
            (
                "/DV [(green) (blue)]",
                FieldValue::Many(vec!["b".to_owned(), "g".to_owned()]),
            ),
            ("/DV (grey)", FieldValue::Text("grey".to_owned())),
            ("/V (blue)", FieldValue::None),
        ] {
            let field = choice(&format!("<< {options} {default} >>"));
            assert_eq!(field.exported_default(), exported, "{default}");
        }
    }

    /// A value that is the text of one option and the export value of another is the first's
    /// where a user gives it, and the other's in what was exported.
    #[test]
    fn a_value_is_an_options_text_or_its_export_value() {
        let field = choice("<< /FT /Ch /T (c) /Opt [[(1) (2)] [(2) (1)]] >>");
        assert_eq!(field.option_of("1"), Some(1));
        assert_eq!(field.option_exported_as("1"), Some(0));
        // Of several each is found as one of them is, and all of them or none.
        let options = "[[(1) (2)] [(2) (1)] (3) (3) [(4) (2)]]";
        let field = choice(&format!("<< /FT /Ch /T (c) /Opt {options} >>"));
        let places = |values: &[&str]| {
            let values: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
            let one: Option<Vec<usize>> = values
                .iter()
                .map(|value| field.option_exported_as(value))
                .collect();
            assert_eq!(field.options_exported_as(&values), one, "{values:?}");
            one
        };
        assert_eq!(
            places(&["2", "1", "3", "4", "2"]),
            Some(vec![1, 0, 2, 4, 1])
        );
        assert_eq!(places(&["4"]), Some(vec![4]));
        assert_eq!(places(&["1", "5"]), None);
        assert_eq!(places(&[]), Some(Vec::new()));
        // No other type of field has options to select.
        let text = choice("<< /FT /Tx /T (c) /V (a) /I [0] /TI 3 /Opt [(a)] >>");
        assert_eq!((text.selected.len(), text.top_index), (0, 0));
        assert_eq!(text.exported_value(), FieldValue::Text("a".to_owned()));
    }

    /// How often the document says that some of its field tree is left out.
    fn told(doc: &CosDocument) -> usize {
        let warnings = doc.warnings();
        let kinds = warnings.iter().map(|warning| warning.kind);
        kinds
            .filter(|kind| *kind == WarningKind::FieldTreeTruncated)
            .count()
    }

    /// **Fields that list each other cost what the file states and a bound**
    /// ([`limits::MAX_KIDS_FOLLOWED_AGAIN`]): ten groups that each list all ten
    /// and a field of their own have close to a million ways down from the
    /// first. Every field is found, and the document says that not every way to
    /// one was followed, once however often it is read.
    #[test]
    fn fields_that_list_each_other_are_followed_up_to_a_bound() {
        let all: Vec<String> = (3..13).map(|group| format!("{group} 0 R")).collect();
        let all = all.join(" ");
        let groups = (3..13).map(|group| format!("<< /T (g) /Kids [{all} {} 0 R] >>", group + 10));
        let own = (3..13).map(|group| format!("<< /T (f{group}) /FT /Tx >>"));
        let doc = a_form("3 0 R", &groups.chain(own).collect::<Vec<_>>());
        let found = fields(&doc);
        // One each time a group's eleven kids are followed.
        let most = 10 + limits::MAX_KIDS_FOLLOWED_AGAIN / 11;
        assert!(found.len() <= most, "{} fields, over {most}", found.len());
        for group in 3..13 {
            let own = ObjRef::new(group + 10, 0);
            assert!(found.iter().any(|field| field.reference == own), "{own:?}");
        }
        assert_eq!((fields(&doc).len(), told(&doc)), (found.len(), 1));
        assert!(fields_and_cut(&doc).1);
    }

    /// Fields whose `/Kids` are one array, each by a reference of its own to
    /// it, list the same kids, and are bounded as fields that write them out
    /// are.
    #[test]
    fn a_list_of_kids_that_many_fields_name_is_followed_up_to_a_bound() {
        // The fields, a reference for each, and the list all of those name.
        let count: usize = 600;
        let (names, list) = (3 + count, 3 + 2 * count);
        let mut objects: Vec<String> = (names..list)
            .map(|name| format!("<< /T (f) /FT /Btn /Kids {name} 0 R >>"))
            .collect();
        objects.extend((names..list).map(|_| format!("{list} 0 R")));
        objects.push(format!("[{}]", vec!["9999 0 R"; count].join(" ")));
        let roots: Vec<String> = (3..names).map(|field| format!("{field} 0 R")).collect();
        let doc = a_form(&roots.join(" "), &objects);
        let found = fields(&doc);
        let widgets: usize = found.iter().map(|field| field.widgets.len()).sum();
        assert!(
            widgets <= count + limits::MAX_KIDS_FOLLOWED_AGAIN,
            "{widgets} widgets"
        );
        assert_eq!(found[0].widgets.len(), count, "each has all of them");
        assert_eq!(told(&doc), 1);
    }

    /// A tree deeper than it is read says so, and one that is read whole does
    /// not.
    #[test]
    fn a_field_tree_deeper_than_it_is_read_says_so() {
        let chain = |levels: usize| {
            let mut nodes: Vec<String> = (4..3 + levels)
                .map(|kid| format!("<< /T (g) /Kids [{kid} 0 R] >>"))
                .collect();
            nodes.push("<< /T (last) /FT /Tx >>".to_string());
            a_form("3 0 R", &nodes)
        };
        let deepest = limits::MAX_NEST_DEPTH as usize + 1;
        for (levels, found, cuts) in [(deepest, 1, 0), (deepest + 1, 0, 1)] {
            let doc = chain(levels);
            assert_eq!((fields(&doc).len(), told(&doc)), (found, cuts), "{levels}");
            assert_eq!(fields_and_cut(&doc).1, cuts > 0, "{levels}");
        }
    }

    /// **What fields share is read for each of them within a bound**: the name of
    /// the group they are in, the value, the default and the appearance they
    /// take from it, and the options they name, each of a thousand bytes here
    /// for two hundred fields. Where a form comes to more than there is room
    /// for, the fields read are whole and the document says that there are
    /// others.
    #[test]
    fn what_fields_share_is_read_for_each_within_a_bound() {
        let long = "x".repeat(1000);
        let options = "(four)".repeat(36);
        let shared = [
            (format!("/T ({long})"), ""),
            (format!("/T (g) /V ({long})"), ""),
            (format!("/T (g) /V /{long}"), ""),
            (format!("/T (g) /DV [({long})]"), ""),
            (format!("/T (g) /DA ({long})"), ""),
            ("/T (g)".to_string(), options.as_str()),
        ];
        for (group, list) in shared {
            let kids: Vec<String> = (5..205).map(|kid| format!("{kid} 0 R")).collect();
            let kids = kids.join(" ");
            let mut objects = vec![format!("<< {group} /Kids [{kids}] >>"), format!("[{list}]")];
            objects.extend((0..200).map(|kid| format!("<< /T (f{kid}) /FT /Ch /Opt 4 0 R >>")));
            let doc = a_form("3 0 R", &objects);
            let whole = fields(&doc);
            assert_eq!((whole.len(), told(&doc)), (200, 0), "{group}");
            let read = read_fields(&doc, &mut ScriptBudget::new(), Room(20_000));
            assert!((15..20).contains(&read.len()), "{} of {group}", read.len());
            assert_eq!(told(&doc), 1);
            for (read, whole) in read.iter().zip(&whole) {
                assert_eq!((&read.name, &read.value), (&whole.name, &whole.value));
                assert_eq!(
                    (&read.default, &read.options),
                    (&whole.default, &whole.options)
                );
            }
        }
    }

    /// 12.7.4.3: a text field's value may be a text stream, which is decoded once for all
    /// the fields that name it, each of which has a text of its own as far as there is room.
    /// No other field's value is one.
    #[test]
    fn the_value_of_a_text_field_may_be_a_stream() {
        use crate::resolve::Counting;
        use crate::work::Work;

        let long = "x".repeat(1000);
        let mut objects = vec![
            format!("<< /Length 1000 >>\nstream\n{long}\nendstream"),
            "<< /Length 6 >>\nstream\n\u{FEFF}a\nb\nendstream".to_owned(),
            "4 0 R".to_owned(),
            "<< /FT /Tx /T (short) /V 4 0 R /DV 5 0 R >>".to_owned(),
            "<< /FT /Ch /T (choice) /V 4 0 R >>".to_owned(),
        ];
        objects.extend((0..50).map(|at| format!("<< /FT /Tx /T (f{at}) /V 3 0 R >>")));
        let roots: Vec<String> = (6..58).map(|field| format!("{field} 0 R")).collect();
        let doc = a_form(&roots.join(" "), &objects);
        let work = Work::new();
        let found = fields_in(&Counting::new(&doc, &work), &mut ScriptBudget::new());
        assert_eq!((found.len(), told(&doc)), (52, 0));
        assert_eq!(work.stats().most_decodes_of_one_stream, 1);
        let text = |text: &str| FieldValue::Text(text.to_owned());
        assert_eq!(
            (&found[0].value, &found[0].default),
            (&text("a\nb"), &text("a\nb"))
        );
        assert_eq!(found[1].value, FieldValue::None);
        assert!(found[2..].iter().all(|field| field.value == text(&long)));

        let read = read_fields(&doc, &mut ScriptBudget::new(), Room(20_000));
        assert!((20..23).contains(&read.len()), "{}", read.len());
        assert_eq!(told(&doc), 1);

        let stream = Object::Ref(ObjRef::new(4, 0));
        let value = field_value(&doc, Some(&stream), FieldKind::Text);
        assert_eq!(value, text("a\nb"));
    }

    /// A script in a stream is decoded once, however many fields name it, and
    /// so is one that is too long, or that cannot be read.
    #[test]
    fn a_stream_of_a_script_is_decoded_once_for_all_that_name_it() {
        use crate::resolve::Counting;
        use crate::work::Work;

        let field = |kid: usize| {
            let action = |stream: usize| format!("<< /S /JavaScript /JS {stream} 0 R >>");
            let (format, validate) = (action(4), action(5));
            format!(
                "<< /T (f{kid}) /FT /Tx /AA << /C {} /F {format} /V {validate} >> >>",
                action(3)
            )
        };
        let stream = |filter: &str, text: &str| {
            format!(
                "<< /Length {} {filter} >>\nstream\n{text}\nendstream",
                text.len()
            )
        };
        let mut objects = vec![
            stream("", "event.value = 1;"),
            stream("", &"x".repeat(limits::MAX_SCRIPT_LEN + 1)),
            stream(
                "/Filter /FlateDecode /DecodeParms << /Predictor 9 >>",
                "event.value = 2;",
            ),
        ];
        objects.extend((0..20).map(field));
        let roots: Vec<String> = (6..26).map(|field| format!("{field} 0 R")).collect();
        let doc = a_form(&roots.join(" "), &objects);
        let work = Work::new();
        let found = fields_in(&Counting::new(&doc, &work), &mut ScriptBudget::new());
        assert_eq!(found.len(), 20);
        for field in &found {
            let scripts = &field.scripts;
            let source = scripts.calculate.as_ref().and_then(Script::source);
            assert_eq!(source, Some("event.value = 1;"));
            let long = Script::Oversize(limits::MAX_SCRIPT_LEN + 1);
            assert_eq!((&scripts.format, &scripts.validate), (&Some(long), &None));
        }
        assert_eq!(work.stats().most_decodes_of_one_stream, 1);
    }

    /// A form whose total is calculated: two inputs, one total with an `/AA`
    /// `/C` script and a `/F` format script, `/CO` naming the order, and a
    /// document-level script in `/Names /JavaScript`.
    fn calculated_document() -> CosDocument {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /JavaScript 40 0 R >>\n\
   /AA << /WC << /S /JavaScript /JS (app.alert\\('bye'\\);) >> >>\n\
   /AcroForm << /Fields [10 0 R 11 0 R 12 0 R] /CO [12 0 R 11 0 R] >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [10 0 R 11 0 R 12 0 R] >>\nendobj\n\
10 0 obj\n<< /FT /Tx /T (net) /V (100) /Rect [10 150 190 170] /Subtype /Widget /Type /Annot >>\nendobj\n\
11 0 obj\n<< /FT /Tx /T (vat) /V (0) /Rect [10 120 190 140] /Subtype /Widget /Type /Annot\n\
   /AA << /C << /S /JavaScript /JS 41 0 R >> >> >>\nendobj\n\
12 0 obj\n<< /FT /Tx /T (total) /V (0) /Rect [10 90 190 110] /Subtype /Widget /Type /Annot\n\
   /AA << /C << /S /JavaScript /JS (event.value = 1;) >>\n\
          /F << /S /JavaScript /JS (AFNumber_Format\\(2, 0, 0, 0, \"\", true\\);) >> >> >>\nendobj\n\
40 0 obj\n<< /Names [(helper) 42 0 R] >>\nendobj\n\
41 0 obj\n<< /Length 34 >>\nstream\n\
event.value = this.getField('x');\n\
endstream\nendobj\n\
42 0 obj\n<< /S /JavaScript /JS (function sum\\(a, b\\) { return a + b; }) >>\nendobj\n\
trailer\n<< /Size 43 /Root 1 0 R >>\n%%EOF\n";
        CosDocument::open(bytes).expect("the calculated form opens")
    }

    #[test]
    fn a_fields_additional_actions_are_read_as_source() {
        let doc = calculated_document();
        let found = fields(&doc);
        let total = found.iter().find(|f| f.name == "total").expect("total");
        assert_eq!(
            total.scripts.calculate.as_ref().and_then(Script::source),
            Some("event.value = 1;")
        );
        assert_eq!(
            total.scripts.format.as_ref().and_then(Script::source),
            Some("AFNumber_Format(2, 0, 0, 0, \"\", true);")
        );
        assert!(total.scripts.keystroke.is_none());
        assert_eq!(total.scripts.count(), 2);
    }

    /// 12.6.4.16 allows `/JS` to be a stream, and a producer writes that form
    /// as soon as the script is longer than a line — so reading only the
    /// string form finds almost none of the scripts that matter.
    #[test]
    fn a_script_held_in_a_stream_is_read_too() {
        let doc = calculated_document();
        let found = fields(&doc);
        let vat = found.iter().find(|f| f.name == "vat").expect("vat");
        assert_eq!(
            vat.scripts.calculate.as_ref().and_then(Script::source),
            Some("event.value = this.getField('x');\n")
        );
    }

    #[test]
    fn a_field_with_no_actions_carries_no_scripts() {
        let doc = calculated_document();
        let found = fields(&doc);
        let net = found.iter().find(|f| f.name == "net").expect("net");
        assert!(net.scripts.is_empty());
        assert_eq!(net.scripts.count(), 0);
    }

    /// The order is the semantics: the file says the total comes before the
    /// VAT here, and reading it in array order is the only way to honour that.
    #[test]
    fn the_calculation_order_is_read_in_the_order_declared() {
        let doc = calculated_document();
        assert_eq!(
            calculation_order(&doc),
            vec![ObjRef::new(12, 0), ObjRef::new(11, 0)]
        );
    }

    #[test]
    fn document_and_catalog_scripts_are_read() {
        let doc = calculated_document();
        let document = document_scripts(&doc);
        assert_eq!(document.len(), 1);
        assert_eq!(document[0].name, "helper");
        assert_eq!(
            document[0].script.source(),
            Some("function sum(a, b) { return a + b; }")
        );

        let catalog = catalog_scripts(&doc);
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].name, "WC");
        assert_eq!(catalog[0].script.source(), Some("app.alert('bye');"));
    }

    #[test]
    fn the_summary_counts_what_is_there() {
        let doc = calculated_document();
        let summary = script_summary(&doc);
        assert!(!summary.is_empty());
        assert_eq!(summary.fields_with_scripts, 2);
        assert_eq!(summary.calculate_actions, 2);
        assert_eq!(summary.calculation_order, 2);
        assert_eq!(summary.document_scripts, 1);
        assert_eq!(summary.catalog_actions, 1);
        assert_eq!(summary.oversize, 0);
        assert!(summary.describe().contains("2 field(s) carry scripts"));
    }

    #[test]
    fn a_document_without_scripts_summarises_to_nothing() {
        let doc = form_document();
        let summary = script_summary(&doc);
        assert!(summary.is_empty(), "{summary:?}");
        assert!(calculation_order(&doc).is_empty());
        assert!(document_scripts(&doc).is_empty());
        assert!(catalog_scripts(&doc).is_empty());
    }

    /// A script past the cap is reported as present and too big, never
    /// truncated: truncated source means something different from what the
    /// file says, and the difference is silent.
    #[test]
    fn an_oversized_script_is_named_rather_than_truncated() {
        let huge = "x".repeat(limits::MAX_SCRIPT_LEN + 1);
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /FT /Tx /T (a) /AA << /C << /JS ({huge}) >> >> >>\nendobj\n\
trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n"
        );
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        let found = fields(&doc);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].scripts.calculate,
            Some(Script::Oversize(limits::MAX_SCRIPT_LEN + 1))
        );
        assert!(found[0].scripts.calculate.as_ref().unwrap().is_oversize());
        assert_eq!(script_summary(&doc).oversize, 1);
    }

    #[test]
    fn qualified_names_join_the_ancestors_that_have_one() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /T (address) /Kids [11 0 R] >>\nendobj\n\
11 0 obj\n<< /T (city) /FT /Tx /V (Bath) >>\nendobj\n\
trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(bytes).expect("it opens");
        let found = fields(&doc);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "address.city");
        assert_eq!(found[0].value, FieldValue::Text("Bath".to_string()));
    }
}

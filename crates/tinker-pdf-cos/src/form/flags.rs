//! The flags of a form's fields, the bits of `/Ff`: those any field may have (12.7.3.1
//! Table 221), and those of a button (12.7.4.2.1 Table 226), of a text field (12.7.4.3
//! Table 228) and of a choice field (12.7.4.4 Table 230).
//!
//! Four of them say what a field is, not how it behaves: [`RADIO`], [`PUSH_BUTTON`],
//! [`COMBO`] and [`EDIT`]. A field is created as what they say by its
//! [`NewFieldKind`](crate::edit::NewFieldKind).
//!
//! The text fields of an order, each with what is asked of what is typed in it:
//!
//! ```
//! # use std::sync::Arc;
//! # use tinker_pdf_cos::form::flags;
//! # use tinker_pdf_cos::{
//! #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
//! # };
//! # let mut builder = DocumentBuilder::new();
//! # builder.add_page(300.0, 300.0, |_| {});
//! # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
//! # let mut place = 280.0;
//! # let mut text = |max_len| {
//! #     place -= 30.0;
//! #     let rect = Rect { x0: 20.0, y0: place, x1: 280.0, y1: place + 20.0 };
//! #     NewFieldKind::Text { page: 0, rect, value: None, max_len }
//! # };
//! let fields = [
//!     // Four digits in four cells, and one that nobody gets past.
//!     ("customer", text(Some(4)), flags::COMB | flags::REQUIRED),
//!     ("code", text(None), flags::PASSWORD | flags::NO_EXPORT),
//!     ("letter", text(None), flags::MULTILINE | flags::RICH_TEXT),
//!     ("part", text(None), flags::DO_NOT_SCROLL | flags::DO_NOT_SPELL_CHECK),
//!     ("drawing", text(None), flags::FILE_SELECT),
//!     ("total", text(None), flags::READ_ONLY),
//! ];
//! let fields = fields.map(|(name, kind, flags)| NewField { flags, ..NewField::new(name, kind) });
//! editor.add_fields(&fields)?;
//! let asked = editor.fields().into_iter().filter(|field| field.flags & flags::REQUIRED != 0);
//! assert!(asked.map(|field| field.name).eq(["customer"]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Its lists and its buttons:
//!
//! ```
//! # use std::sync::Arc;
//! # use tinker_pdf_cos::form::flags;
//! # use tinker_pdf_cos::appearance::ButtonFace;
//! # use tinker_pdf_cos::{
//! #     ChoiceOption, CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind,
//! #     RadioButton, Rect,
//! # };
//! # let mut builder = DocumentBuilder::new();
//! # builder.add_page(300.0, 300.0, |_| {});
//! # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
//! # let rect = |y0| Rect { x0: 20.0, y0, x1: 40.0, y1: y0 + 20.0 };
//! # let colours = NewFieldKind::ListBox {
//! #     page: 0,
//! #     rect: Rect { x0: 20.0, y0: 100.0, x1: 280.0, y1: 160.0 },
//! #     options: ["Blue", "Green", "Red"].map(ChoiceOption::new).to_vec(),
//! #     selected: vec![],
//! #     top: 0,
//! # };
//! # let button = |export: &str, y0| {
//! #     let export = export.to_string();
//! #     RadioButton { export, page: 0, rect: rect(y0) }
//! # };
//! # let post = NewFieldKind::Radio {
//! #     buttons: vec![button("letter", 60.0), button("parcel", 20.0)],
//! #     selected: Some("letter".to_string()),
//! # };
//! # let face = ButtonFace::Caption("Send".to_string());
//! # let send = NewFieldKind::PushButton { page: 0, rect: rect(180.0), face };
//! # let send = NewField::new("send", send);
//! // Any number of colours, in the order of their names, and one way to send them, which is
//! // changed and never left out.
//! let colours = NewField {
//!     flags: flags::MULTI_SELECT | flags::SORT | flags::COMMIT_ON_SELECTION,
//!     ..NewField::new("colours", colours)
//! };
//! let post = NewField {
//!     flags: flags::NO_TOGGLE_TO_OFF | flags::RADIOS_IN_UNISON,
//!     ..NewField::new("post", post)
//! };
//! editor.add_fields(&[colours, post, send])?;
//! assert_eq!(editor.select_options("colours", &[0, 2])?, []);
//!
//! // Which buttons are of a group and which are pushed, two flags say: a check box has neither.
//! let with = |flag| editor.fields().into_iter().filter(move |field| field.flags & flag != 0);
//! assert!(with(flags::RADIO).map(|field| field.name).eq(["post"]));
//! assert!(with(flags::PUSH_BUTTON).map(|field| field.name).eq(["send"]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a field's flags say, by the names that the standard has for them, and what it is:
//!
//! ```
//! # use std::sync::Arc;
//! # use tinker_pdf_cos::form::{flags, FieldKind};
//! # use tinker_pdf_cos::{
//! #     ChoiceOption, CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
//! # };
//! # let mut builder = DocumentBuilder::new();
//! # builder.add_page(300.0, 300.0, |_| {});
//! # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
//! # let city = NewFieldKind::ComboBox {
//! #     page: 0,
//! #     rect: Rect { x0: 20.0, y0: 100.0, x1: 280.0, y1: 120.0 },
//! #     options: ["Oslo", "Turku"].map(ChoiceOption::new).to_vec(),
//! #     editable: true,
//! #     value: None,
//! # };
//! # let city = NewField { flags: flags::SORT, ..NewField::new("city", city) };
//! # editor.add_field(&city)?;
//! let city = editor.fields().remove(0);
//! let set = flags::named(city.kind).filter(|(_, flag)| city.flags & flag != 0);
//! assert!(set.map(|(name, _)| name).eq(["Edit", "Sort"]));
//! // A choice field is a combo box by one flag, and takes what is typed by another.
//! assert_eq!(city.kind, FieldKind::ComboBox);
//! assert_eq!(city.flags, flags::COMBO | flags::EDIT | flags::SORT);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use super::FieldKind;

/// A user does not change the value.
pub const READ_ONLY: i64 = 1;
/// There is a value by the time the form is submitted.
pub const REQUIRED: i64 = 1 << 1;
/// The field is not submitted.
pub const NO_EXPORT: i64 = 1 << 2;

/// Of a text field: its text is of any number of lines.
pub const MULTILINE: i64 = 1 << 12;
/// Of a text field: its text is a password, which is shown as as many asterisks. 12.7.4.3
/// would not have a password kept in a file, so a value is written only where one is given.
pub const PASSWORD: i64 = 1 << 13;
/// Of a radio group: the button that is on is turned off only by turning on another.
pub const NO_TOGGLE_TO_OFF: i64 = 1 << 14;
/// A button that is one of a radio group.
pub const RADIO: i64 = 1 << 15;
/// A button that is a push button.
pub const PUSH_BUTTON: i64 = 1 << 16;
/// A choice field that is a combo box.
pub const COMBO: i64 = 1 << 17;
/// A combo box whose text is typed as well as chosen.
pub const EDIT: i64 = 1 << 18;
/// Of a choice field: whoever writes its options has them in alphabetical order. They are
/// shown in the order they are written in, whether or not this is set.
pub const SORT: i64 = 1 << 19;
/// Of a text field: its text is the path of a file, and the file is what is submitted.
pub const FILE_SELECT: i64 = 1 << 20;
/// Of a list box: any number of its options are selected, not one at most.
pub const MULTI_SELECT: i64 = 1 << 21;
/// Of a text field, or a combo box whose text is typed: its text is not spell-checked.
pub const DO_NOT_SPELL_CHECK: i64 = 1 << 22;
/// Of a text field: it takes no more text than its box shows.
pub const DO_NOT_SCROLL: i64 = 1 << 23;
/// Of a text field with a greatest length: its box is divided into as many cells, and each
/// character has one. Not with [`MULTILINE`], [`PASSWORD`] or [`FILE_SELECT`].
pub const COMB: i64 = 1 << 24;
/// Of a text field: its text is rich, as its `/RV` has it.
pub const RICH_TEXT: i64 = 1 << 25;
/// Of a radio group: buttons that turn on the same state are on together.
pub const RADIOS_IN_UNISON: i64 = 1 << 25;
/// Of a choice field: a value is taken as soon as it is chosen, not when the field is left.
pub const COMMIT_ON_SELECTION: i64 = 1 << 26;

/// The flags that Table 221 and the table of a field like `kind` have, each with the name it
/// has there. Those that make it one of `kind` are not among them: Radio, Pushbutton and
/// Combo.
pub fn named(kind: FieldKind) -> impl Iterator<Item = (&'static str, i64)> {
    const OF_ANY: &[(&str, i64)] = &[
        ("ReadOnly", READ_ONLY),
        ("Required", REQUIRED),
        ("NoExport", NO_EXPORT),
    ];
    const OF_A_BUTTON: &[(&str, i64)] = &[
        ("NoToggleToOff", NO_TOGGLE_TO_OFF),
        ("RadiosInUnison", RADIOS_IN_UNISON),
    ];
    const OF_A_TEXT: &[(&str, i64)] = &[
        ("Multiline", MULTILINE),
        ("Password", PASSWORD),
        ("FileSelect", FILE_SELECT),
        ("DoNotSpellCheck", DO_NOT_SPELL_CHECK),
        ("DoNotScroll", DO_NOT_SCROLL),
        ("Comb", COMB),
        ("RichText", RICH_TEXT),
    ];
    const OF_A_CHOICE: &[(&str, i64)] = &[
        ("Edit", EDIT),
        ("Sort", SORT),
        ("MultiSelect", MULTI_SELECT),
        ("DoNotSpellCheck", DO_NOT_SPELL_CHECK),
        ("CommitOnSelChange", COMMIT_ON_SELECTION),
    ];
    let own = match kind {
        FieldKind::Text => OF_A_TEXT,
        FieldKind::Checkbox | FieldKind::Radio | FieldKind::PushButton => OF_A_BUTTON,
        FieldKind::ComboBox | FieldKind::ListBox => OF_A_CHOICE,
        FieldKind::Signature | FieldKind::Unknown => &[],
    };
    OF_ANY.iter().chain(own).copied()
}

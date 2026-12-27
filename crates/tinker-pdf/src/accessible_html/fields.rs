//! What an element is that stands for a field of a form (14.8.4.5), or for an
//! annotation (14.8.4.4.3).
//!
//! What a field shows is drawn by its widget and is no content of the page, so it is
//! said from the form: its value, or whether it is marked. In a form that is printed it
//! is the content of the element, and its attributes say what that is (14.8.5.6).

use std::collections::BTreeMap;

use tinker_pdf_cos::form::flags;
use tinker_pdf_cos::{CosDocument, Dict, Field, FieldKind, FieldValue, ObjRef};

use super::attributes::{Key, Stated};
use super::Tag;
use crate::copies::{value, Copies};
use crate::{ButtonFace, Document};

/// A field as a reader of the HTML is told of it: one that has a state and takes none.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Control {
    role: &'static str,
    /// What it is called.
    name: Option<String>,
    /// Whether it is marked, where it is one that may be: `true`, `false` or `mixed`.
    checked: Option<&'static str>,
    has_lines: bool,
    /// What it shows, where no content of the page does.
    pub(super) shows: Option<String>,
}

impl Control {
    /// The field of a form that is printed, as its element's attributes have it.
    pub(super) fn printed(stated: Option<&Stated>, copies: &mut Copies) -> Option<Control> {
        let stated = stated?;
        let role = stated.word(Key::Role)?;
        let name = stated.text(Key::Desc);
        let checked = stated.word(Key::Checked);
        Some(Control {
            role,
            name: name
                .filter(|name| copies.charge(name.len()))
                .map(|name| name.to_string()),
            // One that is not said to be marked is not.
            checked: matches!(role, "radio" | "checkbox").then(|| checked.unwrap_or("false")),
            ..Control::default()
        })
    }

    pub(super) fn dress(&self, tag: &mut Tag) {
        tag.set("role", self.role);
        if let Some(name) = &self.name {
            tag.set("aria-label", name);
        }
        if let Some(checked) = self.checked {
            tag.set("aria-checked", checked);
        }
        if self.has_lines {
            tag.set("aria-multiline", "true");
        }
        match self.role {
            "textbox" | "listbox" => tag.set("aria-readonly", "true"),
            _ => tag.set("aria-disabled", "true"),
        }
    }
}

/// The fields of a document's form.
pub(super) struct Fields {
    fields: Vec<Field>,
    /// The field of each widget, by its place among them.
    widgets: BTreeMap<ObjRef, usize>,
}

impl Fields {
    pub(super) fn of(document: &Document) -> Fields {
        let fields = document.form_fields();
        let mut widgets = BTreeMap::new();
        for (at, field) in fields.iter().enumerate() {
            for widget in &field.widgets {
                widgets.entry(*widget).or_insert(at);
            }
        }
        Fields { fields, widgets }
    }

    /// The field that `widget` is of.
    pub(super) fn control(
        &self,
        document: &Document,
        widget: ObjRef,
        copies: &mut Copies,
    ) -> Option<Control> {
        let field = self.fields.get(*self.widgets.get(&widget)?)?;
        let doc = document.inner.as_ref();
        let text = |own: ObjRef, copies: &mut Copies| {
            let held = doc.get(own).ok()?;
            let name = copies.text(doc, held.as_dict()?, b"TU")?;
            Some(name).filter(|name| !name.trim().is_empty())
        };
        // 12.7.3.1: the alternate name is what a reader is told, and the field's own, as
        // the form's fields are told apart by it, where it has none.
        let name = text(field.reference, copies).or_else(|| text(widget, copies));
        let name = name.or_else(|| copies.charge(field.name.len()).then(|| field.name.clone()));
        let mut control = Control {
            name: name.filter(|name| !name.is_empty()),
            ..Control::default()
        };
        match field.kind {
            FieldKind::Checkbox | FieldKind::Radio => {
                let (role, on, off) = match field.kind {
                    FieldKind::Radio => ("radio", "\u{25C9}", "\u{25CB}"),
                    _ => ("checkbox", "\u{2611}", "\u{2610}"),
                };
                let held = doc.get(widget).ok();
                let state = held.and_then(|held| is_on(doc, held.as_dict()?));
                let is_on = state.unwrap_or_else(|| field.value.is_on());
                control.role = role;
                control.checked = Some(if is_on { "true" } else { "false" });
                control.shows = Some(if is_on { on } else { off }.to_owned());
            }
            FieldKind::PushButton => {
                control.role = "button";
                let caption = match document.button_face(widget) {
                    Some(ButtonFace::Caption(caption) | ButtonFace::Both { caption, .. }) => {
                        Some(caption).filter(|caption| copies.charge(caption.len()))
                    }
                    _ => None,
                };
                control.shows = Some(caption.unwrap_or_default());
            }
            FieldKind::Text
            | FieldKind::ComboBox
            | FieldKind::ListBox
            | FieldKind::Signature
            | FieldKind::Unknown => {
                control.role = "textbox";
                control.has_lines =
                    field.kind == FieldKind::Text && field.flags & flags::MULTILINE != 0;
                // What is typed into one for a password is shown to nobody (12.7.4.3).
                let is_secret = field.kind == FieldKind::Text && field.flags & flags::PASSWORD != 0;
                control.shows = Some(if is_secret {
                    String::new()
                } else {
                    shown(field, copies)
                });
            }
        }
        Some(control)
    }
}

/// Whether the appearance state of a button's widget is one in which it is marked
/// (12.7.4.2.3); `None` where it has none.
fn is_on(doc: &CosDocument, widget: &Dict) -> Option<bool> {
    let mut held = None;
    let state = value(doc, widget, b"AS", &mut held)?.as_name()?;
    Some(&*doc.name_bytes(state)? != b"Off")
}

/// The value of a field as it shows it: of a choice, the options that are chosen.
fn shown(field: &Field, copies: &mut Copies) -> String {
    let options = field
        .selected
        .iter()
        .filter_map(|at| field.options.get(*at));
    let options: Vec<&str> = options.map(String::as_str).collect();
    let values: Vec<&str> = match &field.value {
        _ if !options.is_empty() => options,
        FieldValue::Text(text) => vec![text],
        FieldValue::Many(texts) => texts.iter().map(String::as_str).collect(),
        FieldValue::State(_) | FieldValue::None => Vec::new(),
    };
    let bytes = values.iter().map(|value| value.len() + 2).sum();
    if copies.charge(bytes) {
        values.join(", ")
    } else {
        String::new()
    }
}

/// What the annotation `object` says in words (12.5.2, `/Contents`), where it is one that
/// a reader is shown and that says any.
pub(super) fn contents(document: &Document, object: ObjRef, copies: &mut Copies) -> Option<String> {
    let doc = document.inner.as_ref();
    let held = doc.get(object).ok()?;
    let dict = held.as_dict()?;
    let mut flag = None;
    let flags = value(doc, dict, b"F", &mut flag).and_then(|flags| flags.as_int());
    // Table 165: hidden, and shown on no screen.
    if flags.is_some_and(|flags| flags & (1 << 1 | 1 << 5) != 0) {
        return None;
    }
    let text = copies.text(doc, dict, b"Contents")?;
    Some(text).filter(|text| !text.trim().is_empty())
}

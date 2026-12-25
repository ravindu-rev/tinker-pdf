//! What the fields of a form are called, for pages that bring fields of their own.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::mem::size_of;
use std::ops::Bound;

use crate::edit::fields::Fields;
use crate::edit::DocumentEditor;
use crate::form::{self, FieldKind, FieldValue};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef};
use crate::resolve::Resolve;
use crate::text_string::decode_text_string;

/// How many of the parts of a template's name are fields one beneath the other: a form is read
/// no deeper than [`crate::limits::MAX_NEST_DEPTH`].
const MOST_PARTS: usize = 64;

/// Where a field is that has a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum At {
    Here(ObjRef),
    /// It is made for the first page that has a widget of it: its place among those that are.
    New(usize),
}

/// What a form has under a name.
#[derive(Clone, Copy, Debug)]
pub(super) enum Named {
    /// A field to fill in.
    Field {
        at: At,
        kind: FieldKind,
        /// Whether it is its own widget (12.7.3.1).
        is_merged: bool,
        /// How many bytes are read of it for one more widget to show its value.
        size: usize,
    },
    /// One of no type that has a widget, which can have no field beneath it.
    Untyped,
    /// One that others are beneath, or can be.
    Group(ObjRef),
}

/// All that a form has under a name.
#[derive(Default)]
pub(super) struct Names {
    all: BTreeMap<String, Named>,
    /// The least number that can be free yet to tell the fields of one more template of a page
    /// from those there are, by what stands before that number.
    next: HashMap<String, u64>,
}

impl Names {
    /// What the form has that lists its fields as `form` has them: the first of each name.
    pub(super) fn of(editor: &DocumentEditor, form: &Fields) -> Names {
        let named = form::named_in(editor);
        let mut all = BTreeMap::new();
        for field in named.fields {
            if let Entry::Vacant(name) = all.entry(field.name) {
                // Several are one field where what has the name is above them, and none of them
                // says it (12.7.3.2).
                let at = editor.titled(field.reference, form);
                let is_merged = field.widgets.first() == Some(&at);
                name.insert(Named::Field {
                    at: At::Here(at),
                    kind: field.kind,
                    is_merged,
                    size: size_to_show(&field.value, &field.options, field.kind),
                });
            }
        }
        for group in named.groups {
            let at = Named::Group(group.reference);
            all.entry(group.name).or_insert(at);
        }
        for (at, name, has_a_widget) in named.others {
            let other = match has_a_widget {
                true => Named::Untyped,
                false => Named::Group(at),
            };
            all.entry(name).or_insert(other);
        }
        all.remove("");
        let next = HashMap::new();
        Names { all, next }
    }

    pub(super) fn get(&self, name: &str) -> Option<&Named> {
        self.all.get(name)
    }

    pub(super) fn insert(&mut self, name: String, named: Named) {
        self.all.insert(name, named);
    }

    /// Says of the field called `name` that it is no longer its own widget.
    pub(super) fn part(&mut self, name: &str) {
        if let Some(Named::Field { is_merged, .. }) = self.all.get_mut(name) {
            *is_merged = false;
        }
    }

    /// Whether there is anything beneath `name`.
    pub(super) fn is_above(&self, name: &str) -> bool {
        let beneath = format!("{name}.");
        let from = (Bound::Included(beneath.as_str()), Bound::Unbounded);
        let next = self.all.range::<str, _>(from).next();
        next.is_some_and(|(next, _)| next.starts_with(&beneath))
    }

    /// Whether `name` is that of one that can have none beneath it.
    pub(super) fn is_closed(&self, name: &str) -> bool {
        let named = self.all.get(name);
        matches!(named, Some(Named::Field { .. } | Named::Untyped))
    }

    /// The parts of the name that the fields of a template are under on the page of this
    /// `number`: the page's, the template's, and to the last of those the least number from
    /// `ordinal` on that has no field under it.
    ///
    /// The error is what one is called that they would be under and that can have none.
    pub(super) fn apart(
        &mut self,
        number: u64,
        template: &[u8],
        ordinal: u64,
    ) -> Result<Vec<String>, String> {
        let template = decode_text_string(template);
        let mut parts = vec![format!("P{number}")];
        for part in template.split('.').filter(|part| !part.is_empty()) {
            let is_full = parts.len() > MOST_PARTS;
            match parts.last_mut().filter(|_| is_full) {
                Some(last) => {
                    last.push('_');
                    last.push_str(part);
                }
                None => parts.push(part.to_owned()),
            }
        }
        if parts.len() == 1 {
            parts.push(String::new());
        }
        let title = parts.join(".");
        let ends = title.match_indices('.').map(|(end, _)| end);
        let mut above = ends.filter_map(|end| title.get(..end));
        if let Some(closed) = above.find(|above| self.is_closed(above)) {
            return Err(closed.to_owned());
        }
        // A page asks for them in their order, so what one found is none for those after it.
        let least = self.next.get(&title).copied().unwrap_or(0).max(ordinal);
        let is_free = |ordinal: &u64| {
            let title = format!("{title}_{ordinal}");
            !self.is_closed(&title) && !self.is_above(&title)
        };
        let ordinal = (least..).find(is_free).unwrap_or(u64::MAX);
        if let Some(last) = parts.last_mut() {
            last.push_str(&format!("_{ordinal}"));
        }
        self.next.insert(title, ordinal.saturating_add(1));
        Ok(parts)
    }

    /// Forgets what [`Names::apart`] found, for the next page.
    pub(super) fn next_page(&mut self) {
        self.next.clear();
    }
}

impl DocumentEditor {
    /// What `field`, a field or a widget of one, says that it is called itself (12.7.3.2).
    pub(super) fn title_of(&self, field: &Dict) -> Option<String> {
        let title = Resolve::resolve_key(self, field, self.intern(b"T"));
        let title = decode_text_string(&title.as_string()?.bytes);
        (!title.is_empty()).then_some(title)
    }

    /// The nearest to say what it is called of `field` and those above it, or `field` where none
    /// does.
    fn titled(&self, field: ObjRef, form: &Fields) -> ObjRef {
        let mut at = field;
        for _ in 0..=limits::MAX_NEST_DEPTH {
            let above = self.reading(at, |dict| match self.title_of(dict) {
                Some(_) => Err(at),
                None => Ok(dict.get_ref(Name::PARENT)),
            });
            match above {
                Some(Err(titled)) => return titled,
                Some(Ok(above)) => match above.or_else(|| form.above(at)) {
                    Some(above) => at = above,
                    None => break,
                },
                None => break,
            }
        }
        field
    }
}

/// How many bytes are read of a field for one widget of it to show its value.
pub(super) fn size_to_show(value: &FieldValue, options: &[String], kind: FieldKind) -> usize {
    let size = |texts: &[String]| {
        let texts = texts.iter().map(|text| size_of::<String>() + text.len());
        texts.fold(0, usize::saturating_add)
    };
    let value = match value {
        FieldValue::Text(text) | FieldValue::State(text) => text.len(),
        FieldValue::Many(values) => size(values),
        FieldValue::None => 0,
    };
    match kind {
        // Its text is as large as the longest of them fits.
        FieldKind::ListBox => value.saturating_add(size(options)),
        _ => value,
    }
}

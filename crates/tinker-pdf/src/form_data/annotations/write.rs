//! Writing annotations into a file of form data, with all that they reach (12.7.7.3.4).
//!
//! Each is an object of its own there, its page a number (Table 251), and what it answers a
//! name (Table 170). What else it says is what it said, but for what is of the document that
//! it is taken out of ([`Source`]).

use std::collections::BTreeMap;

use tinker_pdf_cos::{encode_text_string, Dict, Object};

use super::gather::{Gathered, Item};
use super::source::{acts, type_of, Source, ACTIONS};
use crate::form_data::{Beside, FormDataError};

/// What was written of annotations, by the numbers of the objects that it is in its file.
#[derive(Default)]
pub(super) struct Written {
    /// Of each annotation, in their order.
    pub(super) items: Vec<WrittenItem>,
    /// What leads to a page of the document by its number, and the place of the first annotation
    /// that reaches it.
    pub(super) paged: BTreeMap<u32, usize>,
    pub(super) layers: Vec<u32>,
}

pub(super) struct WrittenItem {
    pub(super) number: u32,
    /// Whether anything that is written names it.
    pub(super) is_named: bool,
    /// Whether it named something that nothing is said of.
    pub(super) is_cut: bool,
    /// Whether it does something ([`acts`]).
    pub(super) acts: bool,
}

/// Writes those that `gathered` has into `beside`, and the entry of the FDF dictionary that
/// lists them (Table 243).
pub(super) fn write(
    source: &mut Source<'_>,
    gathered: &Gathered,
    beside: &mut Beside,
) -> Result<Written, FormDataError> {
    let (doc, editor) = (source.doc(), source.editor);
    source.along = (gathered.items.iter())
        .filter_map(|item| Some(item.own?.num))
        .collect();
    let mut written = Written::default();
    for item in &gathered.items {
        written.items.push(WrittenItem {
            number: beside.number_for(editor, item.own),
            is_named: false,
            is_cut: item.is_untied,
            acts: false,
        });
    }

    beside.entries.extend_from_slice(b" /Annots [");
    for (at, (item, to)) in gathered.items.iter().zip(&mut written.items).enumerate() {
        let cut = source.cut;
        source.is_paged = false;
        let annotation = said_of(source, item);
        to.acts = !source.is_idle && acts(doc, &annotation);
        if std::mem::take(&mut source.is_paged) {
            written.paged.insert(to.number, at);
        }
        let (paged, layers) = (&mut written.paged, &mut written.layers);
        let mut take = |number: u32, object: &Object| {
            let kind = object.as_dict().and_then(|dict| type_of(doc, dict));
            if kind.as_deref() == Some(b"OCG") {
                layers.push(number);
            }
            let taken = source.taken_whole(object);
            if std::mem::take(&mut source.is_paged) {
                paged.insert(number, at);
            }
            taken
        };
        let annotation = beside.copied_as(editor, &Object::Dict(annotation), &mut take);
        beside.put(to.number, annotation);
        to.is_cut |= source.cut > cut;
        let entry = format!(" {} 0 R", to.number);
        beside.entries.extend_from_slice(entry.as_bytes());
    }
    beside.entries.extend_from_slice(b" ]");
    for (item, to) in gathered.items.iter().zip(&mut written.items) {
        to.is_named = item.own.is_some_and(|own| source.named.contains(&own.num));
    }
    match source.is_spent() || beside.is_over() {
        true => Err(FormDataError::TooLarge),
        false => Ok(written),
    }
}

/// The dictionary that `item` has in the file, whose references are still those of `source`.
fn said_of(source: &mut Source<'_>, item: &Item) -> Dict {
    let doc = source.doc();
    let [page, name, irt] = [&b"Page"[..], b"NM", b"IRT"].map(|key| doc.intern(key));
    let mut other = vec![doc.intern(b"P"), page, irt];
    if item.is_untied {
        // "Meaningful only if IRT is present".
        other.push(doc.intern(b"RT"));
    }
    if item.name.is_some() {
        other.push(name);
    }
    if source.is_idle {
        other.extend(ACTIONS.map(|key| doc.intern(key)));
    }
    let own = item.read(doc, |dict| {
        let entries = dict.iter().filter(|(key, _)| !other.contains(key));
        entries.cloned().collect()
    });
    let own: Dict = own.unwrap_or_default();
    let mut dict = source.annotation(&own).unwrap_or(own);
    if let Some(own) = &item.name {
        let own = encode_text_string(own, source.editor.text_version());
        dict.insert(name, Object::String(own));
    }
    dict.insert(page, Object::Int(i64::from(item.page)));
    if let Some(answers) = &item.answers {
        dict.insert(irt, Object::String(answers.clone()));
    }
    dict
}

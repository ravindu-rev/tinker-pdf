//! What a source's scripts say of the names that are others here (12.6.4.16).
//!
//! A script is text of a language the merge does not edit, and one that asks
//! for a field by its name goes on asking for the old one. So where a name of a
//! source is another here, its scripts are read as they are copied, each once,
//! for the names they say, and each name found is told of.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use tinker_pdf_cos::script::literals;
use tinker_pdf_cos::{decode_text_string, limits, Object, Resolve};

use super::names::{first_part, NameKind, Renamed};
use super::report::{MergeWarningKind, Report};

/// The names of a source that are others here, and which of its scripts say
/// them.
#[derive(Debug, Default)]
pub(super) struct Scripts {
    names: Vec<(NameKind, String)>,
    /// Which of them each first part of a field's name is.
    fields: HashMap<String, usize>,
    /// Which each name of any other kind is.
    others: HashMap<String, Vec<usize>>,
    found: Mutex<Found>,
}

#[derive(Debug, Default)]
struct Found {
    /// What has been read that is an object of its own.
    met: HashSet<u32>,
    /// How many scripts have been read, of how many bytes.
    scripts: usize,
    bytes: usize,
    /// How many there was no room for.
    unread: usize,
    /// How many scripts say each name, and the last that did.
    said: Vec<(usize, usize)>,
}

impl Scripts {
    /// For the names of one source that were `renamed`.
    pub(super) fn of<'r>(renamed: impl Iterator<Item = &'r Renamed>) -> Scripts {
        let mut scripts = Scripts::default();
        for renamed in renamed {
            // A script asks for none of these by its name.
            if matches!(
                renamed.kind,
                NameKind::Resource(_)
                    | NameKind::StructureType
                    | NameKind::AttributeClass
                    | NameKind::ElementId
                    | NameKind::LayerConfiguration
            ) {
                continue;
            }
            let (at, name) = (scripts.names.len(), renamed.old_text());
            match renamed.kind {
                NameKind::Field => {
                    scripts.fields.insert(name.clone(), at);
                }
                _ => scripts.others.entry(name.clone()).or_default().push(at),
            }
            scripts.names.push((renamed.kind.clone(), name));
        }
        scripts.found = Mutex::new(Found {
            said: vec![(0, 0); scripts.names.len()],
            ..Found::default()
        });
        scripts
    }

    /// Reads a script, the `/JS` of an action: a string, or a stream that holds
    /// one.
    pub(super) fn read<R: Resolve + ?Sized>(&self, view: &R, js: &Object) {
        if self.names.is_empty() {
            return;
        }
        let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let found = &mut *found;
        let r = js.as_objref();
        if r.is_some_and(|r| !found.met.insert(r.num)) {
            return;
        }
        // Nothing more is decoded once there was no room for one.
        if found.unread > 0 {
            found.unread += 1;
            return;
        }
        let read = view.resolve(js);
        let bytes = match (&*read, r) {
            (Object::String(text), _) => text.bytes.clone(),
            (Object::Stream(_), Some(r)) => view.stream_decoded(r).unwrap_or_default(),
            _ => return,
        };
        found.bytes = found.bytes.saturating_add(bytes.len());
        if found.bytes > limits::MAX_SCRIPT_TOTAL {
            found.unread += 1;
            return;
        }
        found.scripts += 1;
        let script = found.scripts;
        let mut says = |at: usize| {
            if let Some((count, last)) = found.said.get_mut(at) {
                *count += usize::from(*last != script);
                *last = script;
            }
        };
        literals(&decode_text_string(&bytes), &mut |text| {
            for at in self.others.get(text).into_iter().flatten() {
                says(*at);
            }
            // Fields are said in one string, too, with commas between them.
            for name in text.split(',') {
                if let Some(at) = self.fields.get(first_part(name.trim())) {
                    says(*at);
                }
            }
        });
    }

    /// Reads the scripts of `action`, which is not copied since it is here
    /// already, and of what follows it (12.6.2).
    pub(super) fn read_action<R: Resolve + ?Sized>(&self, view: &R, action: &Object) {
        if self.names.is_empty() {
            return;
        }
        let mut open = vec![action.clone()];
        while let Some(action) = open.pop() {
            if let Some(r) = action.as_objref() {
                let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
                if !found.met.insert(r.num) {
                    continue;
                }
            }
            let read = view.resolve(&action);
            if let Some(actions) = read.as_array() {
                open.extend(actions.iter().cloned());
            }
            if let Some(action) = read.as_dict() {
                if let Some(js) = action.get(view.intern(b"JS")) {
                    self.read(view, js);
                }
                open.extend(action.get(view.intern(b"Next")).cloned());
            }
        }
    }

    /// Tells which of the names were found said.
    pub(super) fn end(&self, report: &mut Report<'_>) {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        for ((kind, name), (scripts, _)) in self.names.iter().zip(&found.said) {
            if *scripts > 0 {
                report.warn(MergeWarningKind::ScriptNames {
                    kind: kind.clone(),
                    name: name.clone(),
                    scripts: *scripts,
                });
            }
        }
        if found.unread > 0 {
            report.warn(MergeWarningKind::ScriptsUnread {
                count: found.unread,
            });
        }
    }
}

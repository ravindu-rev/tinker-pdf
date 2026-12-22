//! What the elements of a structure tree say they are, and what its role map
//! says that stands for (14.7.3).
//!
//! A type is a name like any other, and one that both documents have for
//! something else is renamed in the source. Two sorts can be called nothing
//! else: a standard type (14.8.4), which is known by its name, and one that a
//! namespace has the name of (ISO 32000-2 14.7.4), which is that namespace's.
//! Where the document has another meaning for the name of one, it is the
//! document's elements that are of a type called something else.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    is_standard_structure_type, limits, Dict, DocumentEditor, Object, Resolve,
    STANDARD_STRUCTURE_TYPES,
};

use super::elements::{Elements, Said};
use super::names::{Call, NameKind, Names, Renamed, Renaming, Spelled};
use super::report::{MergeWarningKind, Merged, Report};
use crate::structure::role_of;

/// The types of the joined document.
#[derive(Default)]
pub(super) struct Types {
    /// The role map.
    roles: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Whether that is not the document's as it stands.
    changed: bool,
    names: Names,
    /// Those the document's own elements are of.
    own: BTreeMap<Vec<u8>, Said>,
    /// What those of them that are called something else are called.
    renamed: HashMap<Vec<u8>, Vec<u8>>,
    /// Those the elements that were put in are of.
    came: HashSet<Vec<u8>>,
}

/// One type of a source.
#[derive(Clone, Copy)]
struct Type<'t> {
    kind: &'t [u8],
    /// What it stands for, as that is called here; `None` where it stands for
    /// itself.
    means: Option<&'t [u8]>,
    said: Said,
}

impl Types {
    /// Those of the document, whose elements are of the types `said` and whose
    /// role map is `roles`.
    pub(super) fn of(roles: BTreeMap<Vec<u8>, Vec<u8>>, said: BTreeMap<Vec<u8>, Said>) -> Types {
        let mut names = Names::default();
        for kind in STANDARD_STRUCTURE_TYPES {
            names.take(kind.as_bytes());
        }
        let mapped = roles.iter().flat_map(|(kind, role)| [kind, role]);
        for kind in mapped.chain(said.keys()) {
            names.take(kind);
        }
        Types {
            roles,
            names,
            own: said,
            ..Types::default()
        }
    }

    /// What `kind` stands for here.
    fn role<'r>(&'r self, kind: &'r [u8]) -> &'r [u8] {
        role_of(&self.roles, kind).0
    }

    /// Settles what each type of a source is called here, and has each stand for
    /// what it does there. Returns those that are called something else.
    pub(super) fn settle(
        &mut self,
        elements: &Elements,
        call: &Call,
        report: &mut Report<'_>,
    ) -> HashMap<Vec<u8>, Vec<u8>> {
        let roles = &elements.roles;
        let mapped = roles.iter().flat_map(|(kind, role)| [kind, role]);
        let names = mapped.chain(elements.types.keys());
        let names: HashSet<&[u8]> = names.map(Vec::as_slice).collect();
        let theirs = |name: &[u8]| names.contains(name);
        let said = |kind| elements.types.get(kind).copied().unwrap_or_default();

        let mut here: HashMap<&[u8], Vec<u8>> = HashMap::new();
        let mut new = Vec::new();
        for kind in elements.types.keys() {
            // It is here already where something of its name stands for the same,
            // so what it stands for is settled first.
            let meaning = role_of(roles, kind).0;
            if !here.contains_key(meaning) {
                let itself = Type {
                    kind: meaning,
                    means: None,
                    said: said(meaning),
                };
                let (called, _) = self.settle_one(itself, call, &theirs, report);
                here.insert(meaning, called);
            }
            let means = here.get(meaning).cloned().unwrap_or_default();
            let mut kind = &kind[..];
            while !here.contains_key(kind) {
                let one = Type {
                    kind,
                    means: Some(&means),
                    said: said(kind),
                };
                let (called, is_here) = self.settle_one(one, call, &theirs, report);
                here.insert(kind, called.clone());
                let Some(role) = roles.get(kind).filter(|_| !is_here) else {
                    break;
                };
                new.push((called, &role[..]));
                kind = role;
            }
        }

        let mut dropped = 0;
        for (kind, role) in new {
            let role = here.get(role).cloned().unwrap_or_default();
            if self.has_room() {
                self.map(kind, role);
            } else {
                dropped += 1;
            }
        }
        if dropped > 0 {
            let (names, count) = (NameKind::StructureType, dropped);
            report.warn(MergeWarningKind::EntriesDropped { names, count });
        }
        // One that no element is of comes too, under its own name or not at all.
        for kind in roles.keys() {
            let is_said = here.contains_key(&kind[..]) || self.names.is_used(kind);
            let (role, is_loop) = role_of(roles, kind);
            let role = here.get(role).map_or(role, Vec::as_slice);
            let is_known = !is_loop && role != &kind[..] && self.role(role) == role;
            if !is_said && is_known && self.has_room() {
                self.names.take(kind);
                self.names.take(role);
                self.map(kind.clone(), role.to_vec());
            }
        }
        let here = here.into_iter().filter(|(kind, called)| kind != called);
        here.map(|(kind, called)| (kind.to_vec(), called)).collect()
    }

    fn has_room(&self) -> bool {
        self.roles.len() < limits::MAX_DICT_ENTRIES
    }

    fn map(&mut self, kind: Vec<u8>, role: Vec<u8>) {
        self.roles.insert(kind, role);
        self.changed = true;
    }

    /// Settles what `one` is called here, and whether something here has the
    /// name and stands for the same.
    fn settle_one(
        &mut self,
        one: Type<'_>,
        call: &Call,
        theirs: &dyn Fn(&[u8]) -> bool,
        report: &mut Report<'_>,
    ) -> (Vec<u8>, bool) {
        let Type { kind, means, said } = one;
        let is_standard = means.is_none() && is_standard_structure_type(kind);
        let is_other =
            |types: &Types| types.names.is_used(kind) && types.role(kind) != means.unwrap_or(kind);
        if (said.spaced || is_standard) && is_other(self) {
            self.free(kind, theirs, report.merged);
            // Nothing says it that could say something else.
            if !said.plain && is_other(self) {
                return (kind.to_vec(), true);
            }
        }
        let (names, roles) = (&mut self.names, &self.roles);
        let same = |name: &[u8]| role_of(roles, name).0 == means.unwrap_or(name);
        let (called, is_here) = names.settle(kind, call, theirs, &same);
        report.called(&NameKind::StructureType, kind, &called);
        self.came.insert(called.clone());
        (called, is_here)
    }

    /// Has nothing of the document's be called `kind`, for what can be called
    /// nothing else: its own elements of the type are of one called something
    /// that is not `theirs` either, which stands for what `kind` did. A type
    /// that is not a standard one stays where something says it that could say
    /// nothing else.
    pub(super) fn free(
        &mut self,
        kind: &[u8],
        theirs: &dyn Fn(&[u8]) -> bool,
        merged: &mut Merged,
    ) {
        let own = self.own.get(kind).copied().unwrap_or_default();
        let is_standard = is_standard_structure_type(kind);
        if !is_standard && (own.spaced || self.came.contains(kind)) {
            return;
        }
        let role = self.roles.remove(kind);
        if is_standard && role.is_none() {
            return;
        }
        let leads = self.roles.values().any(|role| role == kind);
        let mut now = role.clone();
        if own.plain || (leads && role.is_none()) {
            let call = Call {
                renaming: Renaming::Numbered,
                label: Arc::from(""),
                spelled: Spelled::Name,
            };
            let new = self.names.fresh(kind, &call, theirs);
            self.names.take(&new);
            if let Some(role) = role {
                self.roles.insert(new.clone(), role);
            }
            if own.plain {
                self.rename(kind, &new, merged);
            }
            now = Some(new);
        }
        if let Some(now) = now {
            let led = self.roles.values_mut().filter(|role| *role == kind);
            led.for_each(|role| role.clone_from(&now));
        }
        if !is_standard {
            self.names.free(kind);
        }
        self.changed = true;
    }

    /// Has the document's own elements of the type `kind` be of `new`.
    fn rename(&mut self, kind: &[u8], new: &[u8], merged: &mut Merged) {
        let plain = Said {
            plain: true,
            spaced: false,
        };
        self.own.insert(new.to_vec(), plain);
        if let Some(own) = self.own.get_mut(kind) {
            own.plain = false;
        }
        // One may be renamed again, and is what its elements still say.
        match self.renamed.values_mut().find(|called| *called == kind) {
            Some(called) => *called = new.to_vec(),
            None => {
                self.renamed.insert(kind.to_vec(), new.to_vec());
            }
        }
        merged.renamed.push(Renamed {
            document: 0,
            kind: NameKind::StructureType,
            old: kind.to_vec(),
            new: new.to_vec(),
        });
    }

    /// What the document's own elements of a type that is called something else
    /// are now of.
    pub(super) fn renamed(&self) -> &HashMap<Vec<u8>, Vec<u8>> {
        &self.renamed
    }

    /// The role map, where it is not `was`, the document's: what that has in its
    /// order, and then the rest.
    pub(super) fn write(mut self, editor: &DocumentEditor, was: Option<&Dict>) -> Option<Dict> {
        if !self.changed {
            return None;
        }
        let mut map = Dict::with_capacity(self.roles.len());
        for (key, value) in was.into_iter().flat_map(Dict::iter) {
            let role = editor.resolve(value).as_name();
            let kind = editor.name_bytes(*key).unwrap_or_default();
            match self.roles.remove(&*kind).map(|role| editor.intern(&role)) {
                Some(new) if role != Some(new) => map.insert(*key, Object::Name(new)),
                // What is no name was not read, and stays.
                None if role.is_some() => false,
                _ => map.insert(*key, value.clone()),
            };
        }
        for (kind, role) in self.roles {
            map.insert(editor.intern(&kind), Object::Name(editor.intern(&role)));
        }
        Some(map)
    }
}

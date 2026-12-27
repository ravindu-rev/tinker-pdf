//! Taking a signature out of its field (12.7.4.5, 12.8.1).

use std::collections::HashMap;

use super::{without, DocumentEditor};
use crate::form::{Field, FieldKind};
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::{first_numbers_at, integer_at, Resolve};

/// The entries of a signature dictionary (12.8.1 Table 252) but for its `/Type`, which in a
/// field's own dictionary is the annotation's.
const OF_A_SIGNATURE: [&[u8]; 16] = [
    b"Filter",
    b"SubFilter",
    b"Contents",
    b"Cert",
    b"ByteRange",
    b"Reference",
    b"Changes",
    b"Name",
    b"M",
    b"Location",
    b"Reason",
    b"ContactInfo",
    b"R",
    b"Prop_Build",
    b"Prop_AuthTime",
    b"Prop_AuthType",
];

/// The signatures that the fields of a document have.
pub(super) struct Signed {
    /// Each that is an object of its own, by its number, with how many fields have it.
    objects: HashMap<u32, usize>,
    /// How many fields have one that is not.
    others: usize,
}

/// The signature a field has, and what of the field's dictionary it is.
pub(super) struct Held {
    /// The dictionary of the field without it.
    rest: Dict,
    /// The object it is, where it is one of its own.
    at: Option<ObjRef>,
    /// The bytes it covers, as its `/ByteRange` has them.
    covers: Option<[f64; 4]>,
}

impl DocumentEditor {
    /// Takes the signature out of `field`, a signature field, which is a place to sign again
    /// (12.7.4.5).
    ///
    /// What says that it is there goes with it: the entries of the permissions dictionary
    /// (12.8.4) that are of it; its object, where no other field has that; the looks of the
    /// field's widgets, each of which is an empty box then, or has none where it is not to be
    /// seen; and, once no signature is left in the document, what its form says of how it is
    /// to be saved (12.7.2 Table 219, bit 2).
    ///
    /// Returns false, changing nothing, for what is no signature field or has no signature.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: nothing here
    /// asks what the signatures of the document allow, which the facade's `signature::clear`
    /// does.
    #[doc(hidden)]
    pub fn unsign(&mut self, field: ObjRef) -> bool {
        let _entry = self.enter("unsign");
        let fields = self.fields();
        let Some(of) = fields.iter().find(|of| of.reference == field) else {
            return false;
        };
        let mut signed = self.signed(&fields);
        if !self.take_signature(of, &mut signed) {
            return false;
        }
        self.settle_signature_flags(&signed);
        true
    }

    /// The signatures that `fields`, all of the document's, have.
    pub(super) fn signed(&self, fields: &[Field]) -> Signed {
        let mut signed = Signed {
            objects: HashMap::new(),
            others: 0,
        };
        for held in fields.iter().filter_map(|field| self.signature_in(field)) {
            match held.at {
                Some(at) => *signed.objects.entry(at.num).or_default() += 1,
                None => signed.others += 1,
            }
        }
        signed
    }

    /// Takes the signature of `field` out of it and out of `signed`, in which it is, with
    /// what shows it. False where it has none.
    pub(super) fn take_signature(&mut self, field: &Field, signed: &mut Signed) -> bool {
        let Some(held) = self.signature_in(field) else {
            return false;
        };
        self.put(field.reference, Object::Dict(held.rest));
        let is_gone = match held.at.map(|at| signed.objects.get_mut(&at.num)) {
            Some(Some(fields)) => {
                *fields -= 1;
                *fields == 0
            }
            Some(None) => true,
            None => {
                signed.others = signed.others.saturating_sub(1);
                true
            }
        };
        if is_gone {
            if let Some(at) = held.at {
                signed.objects.remove(&at.num);
            }
            self.forget_permissions(held.at, held.covers);
            if let Some(at) = held.at {
                self.delete(at);
            }
        }
        self.show_unsigned(field);
        true
    }

    /// The signature `field` has: the dictionary its `/V` is, or, where the field's own
    /// dictionary has the entries of one beside its own, those.
    pub(super) fn signature_in(&self, field: &Field) -> Option<Held> {
        if field.kind != FieldKind::Signature {
            return None;
        }
        let Some(Object::Dict(dict)) = self.get(field.reference) else {
            return None;
        };
        let [value, range] = [&b"V"[..], b"ByteRange"].map(|key| self.intern(key));
        let own = dict.get(value).filter(|own| !self.resolve(own).is_null());
        if let Some(own) = own {
            let signature = self.dictionary_of(own);
            let covers = signature.and_then(|(_, own)| first_numbers_at(self, &own, range));
            return Some(Held {
                at: self.object_named(own),
                rest: without(&dict, value),
                covers,
            });
        }
        if !dict.contains_key(range) {
            return None;
        }
        let keys = OF_A_SIGNATURE.map(|key| self.intern(key));
        let rest = dict.iter().filter(|(key, _)| !keys.contains(key));
        Some(Held {
            rest: rest.cloned().collect(),
            at: None,
            covers: first_numbers_at(self, &dict, range),
        })
    }

    /// Takes out of the permissions dictionary (12.8.4) what names a signature that is gone,
    /// the object `at` or one of its own that covers the same bytes, and the dictionary with
    /// the last of them.
    fn forget_permissions(&mut self, at: Option<ObjRef>, covers: Option<[f64; 4]>) {
        let (key, range) = (self.intern(b"Perms"), self.intern(b"ByteRange"));
        let Some(catalog) = self.catalog() else {
            return;
        };
        let (granted, home) = self.dictionary_in(catalog.get(key));
        let is_of_it = |value: &Object| match self.object_named(value) {
            Some(named) => Some(named) == at,
            None => value.as_dict().is_some_and(|own| {
                let own = first_numbers_at(self, own, range);
                own.is_some() && own == covers
            }),
        };
        let left = granted.iter().filter(|(_, value)| !is_of_it(value));
        let left: Dict = left.cloned().collect();
        if left.len() == granted.len() {
            return;
        }
        match home {
            Some(home) if left.is_empty() => {
                self.update_catalog(|catalog| *catalog = without(catalog, key));
                self.delete(home);
            }
            Some(home) => self.put(home, Object::Dict(left)),
            None => {
                self.update_catalog(|catalog| {
                    *catalog = without(catalog, key);
                    if !left.is_empty() {
                        catalog.insert(key, Object::Dict(left));
                    }
                });
            }
        }
    }

    /// Has the widgets of `field` show that there is no signature: the ground and the border
    /// that each states, and no look at all for one that is not to be seen, which has a box
    /// of no size (12.7.4.5), or has none that can be read.
    fn show_unsigned(&mut self, field: &Field) {
        let [looks, state, rect] = [&b"AP"[..], b"AS", b"Rect"].map(|key| self.intern(key));
        let mut seen = Vec::new();
        for widget in &field.widgets {
            let Some(Object::Dict(dict)) = self.get(*widget) else {
                continue;
            };
            let bare = without(&without(&dict, looks), state);
            if Rect::read(self, &dict, rect).is_some_and(|place| !place.is_empty()) {
                seen.push(*widget);
            } else {
                self.sweep_look(*widget, Vec::new());
            }
            if bare.len() < dict.len() {
                self.put(*widget, Object::Dict(bare));
            }
        }
        let seen = Field {
            widgets: seen,
            ..field.clone()
        };
        // Each of them has a box, so none is passed over.
        let _ = self.regenerate_box(&seen);
    }

    /// Has the form no longer say that the document has signatures which a rewrite would
    /// break (12.7.2 Table 219, bit 2), where neither a field nor the permissions dictionary
    /// has one.
    pub(super) fn settle_signature_flags(&mut self, signed: &Signed) {
        if signed.others > 0 || !signed.objects.is_empty() {
            return;
        }
        let range = self.intern(b"ByteRange");
        let catalog = self.catalog().unwrap_or_default();
        let (granted, _) = self.dictionary_in(catalog.get(self.intern(b"Perms")));
        let is_one = |value: &Object| {
            let own = self.dictionary_of(value);
            own.is_some_and(|(_, own)| own.contains_key(range))
        };
        if granted.iter().any(|(_, value)| is_one(value)) {
            return;
        }
        let key = self.intern(b"SigFlags");
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let flags = integer_at(self, &form, key).unwrap_or(0);
        if flags & 2 != 0 {
            form.insert(key, Object::Int(flags & !2));
            self.put_acroform(home, form);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::name::Name;

    /// What a signature's dictionary says is what is taken out of a field that has it for its
    /// own, and none of that is an entry a field or a widget is known by.
    #[test]
    fn a_field_keeps_what_makes_it_one() {
        let names = crate::name::NameTable::new();
        let taken = OF_A_SIGNATURE.map(|key| names.intern(key));
        let kept: [&[u8]; 16] = [
            b"Type", b"Subtype", b"FT", b"T", b"TU", b"Ff", b"Kids", b"Parent", b"Rect", b"P",
            b"F", b"MK", b"BS", b"Lock", b"SV", b"AA",
        ];
        for key in kept {
            assert!(!taken.contains(&names.intern(key)), "{key:?}");
        }
        assert!(taken.contains(&Name::FILTER) && taken.contains(&Name::CONTENTS));
    }
}

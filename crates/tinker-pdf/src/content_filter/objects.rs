//! What the operators of a stream name in its resources. A filter over what is drawn may
//! have a name stand for something else, and an object that is no content, an image say, be
//! something else where it is drawn, as the run has a stream be ([`super::drawn`]).

use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_content::{Operation, Token};
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, StreamData};
use tinker_pdf_crypto::sha2::sha256;

use super::drawn::{Key, Known, Put, Running, Versions};
use crate::page_objects::scope::{spell, spelled};
use crate::DocumentEditor;

/// An entry of a resource dictionary (7.8.3): its category, and its name there.
pub(crate) type Entry<'n> = (&'n [u8], &'n [u8]);

/// What an object that is no content comes to.
pub(crate) enum Another {
    /// This dictionary, or the stream it is under that.
    Dict(Dict),
    /// This stream, and what it names that is no object yet.
    Stream(StreamData, Option<Part>),
}

/// A stream that another names.
pub(crate) struct Part {
    /// The entry it goes by there.
    pub(crate) key: Name,
    pub(crate) stream: StreamData,
    /// The object it is a copy of, where it is one.
    pub(crate) of: Option<ObjRef>,
}

impl Another {
    /// What tells it from the rest that an object may come to.
    fn key(&self) -> [u8; 32] {
        let mut out = Vec::new();
        let mut add = |dict: &Dict, data: &[u8]| {
            let spelled = spelled(dict);
            out.extend_from_slice(&(spelled.len() as u64).to_le_bytes());
            out.extend_from_slice(&spelled);
            out.extend_from_slice(&sha256(data));
        };
        match self {
            Another::Dict(dict) => add(dict, &[]),
            Another::Stream(stream, part) => {
                add(&stream.dict, &stream.data);
                if let Some(part) = part {
                    add(&part.stream.dict, &part.stream.data);
                }
            }
        }
        sha256(&out)
    }

    /// Puts it in the object `to`, as what `of` comes to. The object that is made for what
    /// it names, where one is.
    pub(crate) fn put(
        self,
        editor: &mut DocumentEditor,
        view: &CosDocument,
        of: ObjRef,
        to: ObjRef,
    ) -> Option<ObjRef> {
        if to != of {
            editor.record_copy(to, of);
        }
        let is_stream = || view.get(of).is_ok_and(|of| of.as_stream().is_some());
        let (mut stream, part) = match self {
            Another::Dict(dict) if to != of && is_stream() => {
                // What does not read back is drawn by nothing.
                let data = view.stream_raw(of).unwrap_or_default();
                (StreamData { dict, data }, None)
            }
            Another::Dict(dict) => {
                editor.put_dict_stated(to, dict);
                return None;
            }
            Another::Stream(stream, part) => (stream, part),
        };
        let part = part.map(|part| {
            let object = editor.allocate();
            if let Some(of) = part.of {
                editor.record_copy(object, of);
            }
            editor.put_stream_stated(object, part.stream);
            stream.dict.insert(part.key, Object::Ref(object));
            object
        });
        editor.put_stream_stated(to, stream);
        part
    }
}

/// What the stream at hand draws in the place of an object it names.
pub(crate) struct Given {
    /// The name it goes by.
    pub(crate) name: Vec<u8>,
    pub(crate) object: ObjRef,
    /// Whether it is something else than the object was.
    pub(crate) is_made: bool,
}

/// What the names of the stream at hand stand for.
pub(crate) struct Objects<'a> {
    pub(super) view: &'a CosDocument,
    pub(super) editor: &'a mut DocumentEditor,
    pub(super) versions: &'a mut Versions,
}

impl Objects<'_> {
    pub(crate) fn intern(&self, bytes: &[u8]) -> Name {
        self.editor.intern(bytes)
    }

    pub(crate) fn editor(&self) -> &DocumentEditor {
        self.editor
    }

    /// What `object` is as the file had it before anything was made of it.
    pub(crate) fn resolve(&self, object: &Object) -> Arc<Object> {
        self.view.resolve(object)
    }

    /// What the resources of the stream at hand had by the name of `entry` before
    /// anything was made of it.
    pub(crate) fn own<H>(&self, at: &Running<H>, (category, name): Entry<'_>) -> Option<Object> {
        at.scope.borrow().own(self.editor, category, name)
    }

    /// Everything that the resources of the stream at hand had in `category` before anything
    /// was made of it.
    pub(crate) fn entries<H>(&self, at: &Running<H>, category: &[u8]) -> Vec<(Name, Object)> {
        at.scope.borrow().entries(self.editor, category)
    }

    /// How often something that was made was let go of: what was made is there as long as
    /// that is the same.
    pub(crate) fn let_go(&self) -> usize {
        self.versions.let_go
    }

    /// The object that is `stream`, which is made of nothing that was there: one for all that
    /// are alike.
    pub(crate) fn made(&mut self, stream: StreamData) -> ObjRef {
        let mut key = spelled(&stream.dict);
        key.extend_from_slice(&stream.data);
        let key = sha256(&key);
        if let Some(object) = self.versions.flat.get(&key) {
            return *object;
        }
        let to = self.editor.allocate();
        self.versions.flat.insert(key, to);
        let stream = Some(Put::Stream(stream));
        self.versions
            .settle(Known::Flat(key), to, stream, Vec::new());
        to
    }

    /// The same of `object`, which is no stream.
    pub(crate) fn stated(&mut self, object: Object) -> ObjRef {
        let mut key = Vec::new();
        spell(&mut key, &object);
        let key = sha256(&key);
        if let Some(object) = self.versions.flat.get(&key) {
            return *object;
        }
        let to = self.editor.allocate();
        self.versions.flat.insert(key, to);
        let object = Some(Put::Object(object));
        self.versions
            .settle(Known::Flat(key), to, object, Vec::new());
        to
    }

    /// The name of `object` in the resources of the stream at hand: that of `entry`, where
    /// nothing else has it.
    pub(crate) fn bind<H>(
        &self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
        object: Object,
    ) -> Vec<u8> {
        let mut scope = at.scope.borrow_mut();
        scope.bind(self.editor, category, name, object)
    }

    /// Has each thing that the resources of the stream at hand name in `category` be what
    /// `other` says of it, by its name.
    pub(crate) fn replace_each<H>(
        &self,
        at: &mut Running<H>,
        category: &[u8],
        other: impl Fn(Name, &Object) -> Option<Object>,
    ) {
        let mut scope = at.scope.borrow_mut();
        scope.replace_each(self.editor, category, other);
    }

    /// Has the resources of the stream at hand name nothing by the name of `entry`, and
    /// hands back what they had.
    pub(crate) fn drop_name<H>(
        &self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
    ) -> Option<Object> {
        let object = self.own(at, (category, name))?;
        let mut scope = at.scope.borrow_mut();
        scope.remove(self.editor, category, name);
        Some(object)
    }

    /// Has the stream at hand draw what `make` makes of the object that `entry` names, or
    /// that as it was where it makes nothing. `turns_on` is what that turns on beside the
    /// object: where it is the same the same comes of it, made once. The object itself is the
    /// first thing it comes to where it `is_own`, and nothing else goes by it. `None` where
    /// there is no such object.
    pub(crate) fn another<H>(
        &mut self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
        turns_on: Key,
        is_own: bool,
        make: impl FnOnce(&DocumentEditor) -> Option<Another>,
    ) -> Option<Given> {
        let Some(Object::Ref(of)) = self.own(at, (category, name)) else {
            return None;
        };
        let make = |objects: &mut Objects<'_>| (make(objects.editor), Vec::new());
        let (object, is_made) = self.version(of, turns_on, is_own, make);
        let name = match object == of {
            true => name.to_vec(),
            false => self.bind(at, (category, name), Object::Ref(object)),
        };
        at.draws.push(object);
        Some(Given {
            name,
            object,
            is_made,
        })
    }

    /// The object that is what `make` makes of `of`, and whether that is something else, as
    /// [`Objects::another`] has it of one that is named: `make` hands back what it names too
    /// that is to be written with it.
    pub(crate) fn version(
        &mut self,
        of: ObjRef,
        turns_on: Key,
        is_own: bool,
        make: impl FnOnce(&mut Objects<'_>) -> (Option<Another>, Vec<ObjRef>),
    ) -> (ObjRef, bool) {
        let known = self.versions.made.entry(of.num).or_default();
        if let Some(to) = known.get(&turns_on) {
            return (*to, known.get(&None) != Some(to));
        }
        let (made, draws) = match turns_on {
            Some(_) => make(self),
            None => (None, Vec::new()),
        };
        let (key, is_made) = (made.as_ref().map(Another::key), made.is_some());
        let known = self.versions.made.entry(of.num).or_default();
        if let Some(to) = known.get(&key).copied() {
            known.insert(turns_on, to);
            return (to, is_made);
        }
        // What a pass over one page does not write may draw it too.
        let is_let = !is_made || (is_own && self.versions.others.is_none());
        let is_taken = known.values().any(|to| *to == of);
        let to = match is_let && !is_taken {
            true => of,
            false => self.editor.allocate(),
        };
        known.insert(key, to);
        known.insert(turns_on, to);
        let as_it_was = || {
            let object = self.view.get(of).ok()?;
            object.as_dict().cloned().map(Another::Dict)
        };
        let put = match made {
            None if to != of => as_it_was(),
            made => made,
        };
        let known = Known::Made(of);
        self.versions
            .settle(known, to, put.map(Put::Another), draws);
        (to, is_made)
    }

    /// Has the resources of the stream at hand name each shading as it was, and each pattern
    /// of one, where that comes to something else for others.
    pub(super) fn keeps_shadings<H>(&mut self, at: &mut Running<H>) {
        for category in [&b"Shading"[..], b"Pattern"] {
            let mut kept = HashMap::new();
            for (name, value) in self.entries(at, category) {
                kept.extend(self.unshaded(at, &value).map(|value| (name, value)));
            }
            if !kept.is_empty() {
                self.replace_each(at, category, |name, _| kept.get(&name).cloned());
            }
        }
    }

    /// What names what `value` was, a shading or a pattern, where that is something else than
    /// `value` by now.
    fn unshaded<H>(&mut self, at: &mut Running<H>, value: &Object) -> Option<Object> {
        let object = self.resolve(value);
        let dict = object.as_dict()?;
        let is_pattern = dict.contains_key(self.intern(b"PatternType"));
        let shading = dict.get(Name::SHADING).filter(|_| is_pattern);
        let is_one = shading.is_some() || dict.contains_key(self.intern(b"ShadingType"));
        let shading = shading.and_then(|shading| self.unshaded(at, shading));
        let of = value.as_objref().filter(|_| is_one);
        let another = shading.map(|shading| {
            let mut dict = dict.clone();
            dict.insert(Name::SHADING, shading);
            dict
        });
        let Some(of) = of else {
            return another.map(Object::Dict);
        };
        let turns_on = another.as_ref().map(|_| sha256(b"as it was"));
        let make = |_: &mut Objects<'_>| (another.map(Another::Dict), Vec::new());
        let (to, _) = self.version(of, turns_on, false, make);
        at.draws.push(to);
        (to != of).then_some(Object::Ref(to))
    }

    /// Has the operator at hand draw what it drew, where the object it names comes to
    /// something else for others. That object, where it is no content.
    pub(super) fn as_it_was<H>(
        &mut self,
        at: &mut Running<H>,
        operation: &Operation<'_>,
    ) -> Option<ObjRef> {
        let (b"Do", [.., Token::Name(name)]) = (operation.operator, operation.operands) else {
            return None;
        };
        let (_, object) = at.names().coloured_image(name)?;
        let entry = (&b"XObject"[..], &name[..]);
        let as_it_was = self.another(at, entry, None, true, |_| None);
        if let Some(given) = as_it_was.filter(|given| given.name != *name) {
            at.edits.write(&[Token::Name(given.name)], b"Do");
        }
        Some(object)
    }
}

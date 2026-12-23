//! What the operators of a stream name in its resources. A filter over what is drawn may
//! have a name stand for something else, and an object that is no content, an image say, be
//! something else where it is drawn, as the run has a stream be ([`super::drawn`]).

use std::sync::Arc;

use tinker_pdf_content::{Operation, Token};
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, StreamData};
use tinker_pdf_crypto::sha2::sha256;

use super::drawn::{Key, Known, Put, Running, Versions};
use crate::page_objects::scope::spelled;
use crate::DocumentEditor;

/// An entry of a resource dictionary (7.8.3): its category, and its name there.
pub(crate) type Entry<'n> = (&'n [u8], &'n [u8]);

/// What an object that is no content comes to.
pub(crate) enum Another {
    /// The stream it is, under this dictionary.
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
        let (mut stream, part) = match self {
            Another::Dict(dict) if to == of => {
                editor.put_dict_stated(of, dict);
                return None;
            }
            Another::Dict(dict) => {
                // What does not read back is drawn by nothing.
                let data = view.stream_raw(of).unwrap_or_default();
                (StreamData { dict, data }, None)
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

    /// The name of `object` in the resources of the stream at hand: that of `entry`, where
    /// nothing else has it. `None` where they can name nothing new.
    pub(crate) fn bind<H>(
        &self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
        object: Object,
    ) -> Option<Vec<u8>> {
        let mut scope = at.scope.borrow_mut();
        (!at.is_fixed).then(|| scope.bind(self.editor, category, name, object))
    }

    /// Has each thing that the resources of the stream at hand name in `category` be what
    /// `other` says of it, by its name. Where they can be no other they stay what they are.
    pub(crate) fn replace_each<H>(
        &self,
        at: &mut Running<H>,
        category: &[u8],
        other: impl Fn(Name, &Object) -> Option<Object>,
    ) {
        if !at.is_fixed {
            let mut scope = at.scope.borrow_mut();
            scope.replace_each(self.editor, category, other);
        }
    }

    /// Has the resources of the stream at hand name nothing by the name of `entry`, and
    /// hands back what they had. Where they can be no other they go on naming it.
    pub(crate) fn drop_name<H>(
        &self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
    ) -> Option<Object> {
        let object = self.own(at, (category, name))?;
        if !at.is_fixed {
            let mut scope = at.scope.borrow_mut();
            scope.remove(self.editor, category, name);
        }
        Some(object)
    }

    /// Has the stream at hand draw what `make` makes of the object that `entry` names, or
    /// that as it was where it makes nothing. `turns_on` is what that turns on beside the
    /// object: where it is the same the same comes of it, made once. The object itself is the
    /// first thing it comes to where it `is_own`, and nothing else goes by it. `None` where
    /// there is no such object, or its name cannot be another's.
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
        let (object, is_made) = self.version(of, turns_on, is_own, make);
        let name = match object == of {
            true => name.to_vec(),
            false => self.bind(at, (category, name), Object::Ref(object))?,
        };
        at.draws.push(object);
        Some(Given {
            name,
            object,
            is_made,
        })
    }

    /// The object that is what `make` makes of `of`, and whether that is something else.
    fn version(
        &mut self,
        of: ObjRef,
        turns_on: Key,
        is_own: bool,
        make: impl FnOnce(&DocumentEditor) -> Option<Another>,
    ) -> (ObjRef, bool) {
        let known = self.versions.made.entry(of.num).or_default();
        if let Some(to) = known.get(&turns_on) {
            return (*to, known.get(&None) != Some(to));
        }
        let made = turns_on.and_then(|_| make(self.editor));
        let (key, is_made) = (made.as_ref().map(Another::key), made.is_some());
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
            .settle(known, to, put.map(Put::Another), Vec::new());
        (to, is_made)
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

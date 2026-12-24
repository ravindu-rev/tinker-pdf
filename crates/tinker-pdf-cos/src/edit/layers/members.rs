//! What is in a layer by an entry of its own (8.11.3.3): an annotation, an image or a form.

use super::{without, DocumentEditor};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;

impl DocumentEditor {
    /// Puts an annotation, an image or a form in `layer`, or takes it out of the layer it is in
    /// where that is `None` (`/OC`, 8.11.3.3). It is drawn where the layer is shown, and an
    /// annotation where its flags let it be drawn as well.
    ///
    /// An image or a form is in the layer wherever it is drawn, on each page that draws it. One
    /// drawing of it alone, and a path or some text, which are no objects of the document, are put
    /// in a layer in the content that draws them, between operators that name it (8.11.3.2).
    ///
    /// Returns false, changing nothing, where `object` is none of the three, and where `layer` is
    /// not one as [`DocumentEditor::is_layer`] has it.
    pub fn set_layer_of(&mut self, object: ObjRef, layer: Option<ObjRef>) -> bool {
        let _entry = self.enter("set_layer_of");
        if layer.is_some_and(|layer| !self.is_layer(layer)) {
            return false;
        }
        let Some((at, object)) = self.object_behind(object) else {
            return false;
        };
        let dict = object.as_dict();
        let Some(dict) = dict.filter(|dict| self.has_a_layer(at, dict)) else {
            return false;
        };
        let key = self.intern(b"OC");
        let layer = layer.map(Object::Ref);
        if dict.get(key) == layer.as_ref() {
            return true;
        }
        let mut dict = match &layer {
            Some(_) => dict.clone(),
            None => without(dict, key),
        };
        if let Some(layer) = layer {
            dict.insert(key, layer);
        }
        self.put_dict_stated(at, dict)
    }

    /// Whether `object` is what the `/OC` of an annotation, an image or a form may name, and
    /// content by a name of its own (8.11.3): a group that the document lists as one of its
    /// layers, or a membership dictionary, by which several of them decide
    /// ([`DocumentEditor::add_layer_membership`]). A document that lists no layers has neither.
    #[must_use]
    pub fn is_layer(&self, object: ObjRef) -> bool {
        self.first_no_layer([object]).is_none()
    }

    /// The first of `objects` that is no layer as [`DocumentEditor::is_layer`] has it, the
    /// document's layers read once for all of them.
    ///
    /// Plumbing, for a list of edits that puts many things in layers.
    #[doc(hidden)]
    pub fn first_no_layer(&self, objects: impl IntoIterator<Item = ObjRef>) -> Option<ObjRef> {
        let layers = self
            .optional_content()
            .map(|content| self.layers_of(&content))
            .unwrap_or_default();
        let membership = self.intern(b"OCMD");
        let is_membership = |object: ObjRef| {
            let dict = self.dictionary_at(object);
            dict.is_some_and(|(_, dict)| self.name_at(&dict, Name::TYPE) == Some(membership))
        };
        objects.into_iter().find(|object| {
            let is_one = layers.contains(object) || is_membership(*object);
            layers.is_empty() || !is_one
        })
    }

    /// Whether the object at `at`, whose dictionary is `dict`, is one that has a layer of its
    /// own: an image or a form (Tables 89 and 95), or an annotation (Table 164).
    fn has_a_layer(&self, at: ObjRef, dict: &Dict) -> bool {
        let kind = self.name_at(dict, Name::SUBTYPE);
        if self.is_stream(at) {
            let drawn = [&b"Image"[..], b"Form"];
            return drawn.iter().any(|drawn| kind == Some(self.intern(drawn)));
        }
        let of = Resolve::resolve_key(self, dict, Name::TYPE);
        let is_annotation = of.is_null() || of.as_name() == Some(self.intern(b"Annot"));
        let rect = Resolve::resolve_key(self, dict, self.intern(b"Rect"));
        is_annotation && kind.is_some() && rect.as_array().is_some()
    }

    /// The name that `dict` has at `key`.
    fn name_at(&self, dict: &Dict, key: Name) -> Option<Name> {
        Resolve::resolve_key(self, dict, key).as_name()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::editor;
    use super::*;
    use crate::layers::{LayerMembership, LayerPolicy};

    const A: ObjRef = ObjRef::new(10, 0);
    /// A group that the document does not list.
    const NONE: ObjRef = ObjRef::new(12, 0);
    const IMAGE: ObjRef = ObjRef::new(20, 0);
    const FORM: ObjRef = ObjRef::new(21, 0);
    const SQUARE: ObjRef = ObjRef::new(22, 0);
    /// What refers to [`SQUARE`].
    const ALIAS: ObjRef = ObjRef::new(23, 0);

    /// What a document with a layer has that may be in it, and what may not.
    fn things() -> DocumentEditor {
        editor(
            "/OCProperties << /OCGs [10 0 R] /D << >> >>",
            "12 0 obj\n<< /Type /OCG /Name (Unlisted) >>\nendobj\n\
             20 0 obj\n<< /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Length 1 >>\nstream\nx\nendstream\nendobj\n\
             21 0 obj\n<< /Subtype /Form /BBox [0 0 1.123456789 1] /Length 0 >>\nstream\n\
             \nendstream\nendobj\n\
             22 0 obj\n<< /Subtype /Square /Rect [1 1.123456789 2 2] >>\nendobj\n\
             23 0 obj\n22 0 R\nendobj\n\
             24 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             25 0 obj\n<< /Length 1 >>\nstream\nn\nendstream\nendobj\n",
        )
    }

    fn written(editor: &DocumentEditor, at: ObjRef) -> String {
        let object = Resolve::get(editor, at).expect("an object");
        let dict = Object::Dict(object.as_dict().expect("a dictionary").clone());
        let mut out = Vec::new();
        crate::write::write_object(&mut out, &dict, editor.document().names_table());
        String::from_utf8(out).expect("text")
    }

    /// Each of the three is put in a layer by the entry that names it, and nothing else of it
    /// changes; and is taken out of it again.
    #[test]
    fn what_may_be_in_a_layer_by_itself_is_put_in_one() {
        for (at, named) in [
            (IMAGE, IMAGE),
            (FORM, FORM),
            (SQUARE, SQUARE),
            (SQUARE, ALIAS),
        ] {
            let mut editor = things();
            let was = written(&editor, at);
            assert!(editor.set_layer_of(named, None));
            assert!(!editor.is_dirty(), "it is in none already");

            assert!(editor.set_layer_of(named, Some(A)));
            let in_one = format!("{}/OC 10 0 R>>", &was[..was.len() - 2]);
            assert_eq!(written(&editor, at), in_one);
            assert_eq!(editor.stream_bytes(at), things().stream_bytes(at));
            let is_so = editor.revision();
            assert!(editor.set_layer_of(named, Some(A)));
            assert_eq!(editor.revision(), is_so, "it is in it already");

            let both = LayerMembership::new(LayerPolicy::AllOff, [A]);
            let both = editor.add_layer_membership(&both).expect("a membership");
            assert!(editor.set_layer_of(named, Some(both)));
            let in_it = format!("/OC {} 0 R>>", both.num);
            assert!(written(&editor, at).ends_with(&in_it));
            assert!(editor.set_layer_of(named, None));
            assert_eq!(written(&editor, at), was);
        }
    }

    /// Nothing else has a layer of its own, and nothing else is one.
    #[test]
    fn what_has_no_layer_is_put_in_none() {
        let mut editor = things();
        let page = ObjRef::new(3, 0);
        let (font, content, missing) = (ObjRef::new(24, 0), ObjRef::new(25, 0), ObjRef::new(29, 0));
        for other in [page, font, content, missing, A] {
            assert!(!editor.set_layer_of(other, Some(A)), "{other:?}");
            assert!(!editor.set_layer_of(other, None), "{other:?}");
        }
        for other in [page, font, content, missing, NONE, SQUARE] {
            assert!(!editor.is_layer(other), "{other:?}");
            assert!(!editor.set_layer_of(SQUARE, Some(other)), "{other:?}");
        }
        assert!(!editor.is_dirty());

        // Without a list of its layers a document has none (8.11.4.2).
        let mut none = super::super::tests::editor(
            "",
            "13 0 obj\n<< /Type /OCMD /OCGs [10 0 R] >>\nendobj\n\
             22 0 obj\n<< /Subtype /Square /Rect [1 1 2 2] >>\nendobj\n",
        );
        for layer in [A, ObjRef::new(13, 0)] {
            assert!(!none.set_layer_of(SQUARE, Some(layer)));
        }
        assert!(!none.is_dirty());
    }
}

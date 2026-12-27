//! Performing the actions that are on the document alone (12.6.4, 12.7.5): those that hide
//! annotations, turn layers and reset the fields of the form.

use std::collections::HashSet;

use super::{DocumentEditor, SkippedWidget};
use crate::dest::{Action, ActionTarget, FieldSelection};
use crate::object::{ObjRef, Object};
use crate::on_page::HIDDEN;
use crate::resolve::integer_at;

/// What became of an action ([`DocumentEditor::perform`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Performed {
    /// It is on the document alone, and is done.
    Applied(Applied),
    /// It needs what the document has not: a view to turn to a place or to play something in, a
    /// file, a network, a program or an interpreter. Nothing is done, and this is what the host
    /// is asked to do.
    Request(Action),
}

/// What an action on the document has done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// All that is otherwise than it was, each once: the annotations that are now hidden, or
    /// shown; the layers that are; or the fields that have another value.
    pub changed: Vec<ObjRef>,
    /// What the action names that the document has not: no annotation, no field, or no layer.
    pub missing: Vec<ActionTarget>,
    /// The widgets of the fields that were reset whose look could not be drawn.
    pub skipped: Vec<SkippedWidget>,
}

impl DocumentEditor {
    /// Performs `action` where it is on the document alone, and hands it back where it is
    /// not: the engine opens no file, asks no network, starts no program, plays nothing and
    /// runs no script.
    ///
    /// Three types of them are on the document:
    ///
    /// - [`Action::Hide`] (12.6.4.10) sets the Hidden flag of the annotations it names, or
    ///   clears it, and no other of their flags. A field that it names stands for all of its
    ///   widgets, and one that groups others for the widgets of those.
    /// - [`Action::SetOcgState`] (12.6.4.12) sets the states of layers one after the other in
    ///   the default configuration, which is what the document shows as it is opened. Unless
    ///   the action says otherwise, a layer that is shown hides the others of its
    ///   radio-button collections (8.11.4.3 Table 101).
    /// - [`Action::ResetForm`] (12.7.5.3) restores fields to their default values, as
    ///   [`DocumentEditor::reset_fields`] does.
    ///
    /// What follows an action is not performed with it: `Resolver::chain` has all of them in
    /// their order, each to be performed by itself.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::dest::{ActionTarget, FieldSelection};
    /// # use tinker_pdf_cos::edit::Performed;
    /// # use tinker_pdf_cos::{Action, CosDocument, DocumentEditor};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(std::fs::read(file)?)?));
    /// # editor.fill_field("notes", "By post")?;
    /// // Two that a button may have: one that is on the document, and one for the program.
    /// let notes = ActionTarget::Field("notes".to_string());
    /// let reset = Action::ResetForm(FieldSelection::Only(vec![notes]));
    /// let Performed::Applied(done) = editor.perform(reset) else {
    ///     return Err("a reset needs nothing but the document".into());
    /// };
    /// assert_eq!(done.changed.len(), 1);
    /// let print = Action::Named(b"Print".to_vec());
    /// assert_eq!(editor.perform(print.clone()), Performed::Request(print));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn perform(&mut self, action: Action) -> Performed {
        let _entry = self.enter("perform");
        Performed::Applied(match &action {
            Action::Hide { targets, hide } => self.hide(targets, *hide),
            Action::SetOcgState {
                changes,
                preserve_radio,
            } => self.set_layer_states(changes, *preserve_radio),
            Action::ResetForm(fields) => self.reset(fields),
            _ => return Performed::Request(action),
        })
    }

    /// Hides the annotations that `targets` are, or the widgets of the fields that they are,
    /// or shows them.
    fn hide(&mut self, targets: &[ActionTarget], hide: bool) -> Applied {
        let mut applied = Applied::default();
        let mut annotations = Vec::new();
        let mut fields = Vec::new();
        for target in targets {
            match target {
                ActionTarget::Object(object) if self.is_annotation(*object) => {
                    annotations.push(*object);
                }
                other => fields.push(other.clone()),
            }
        }
        if !fields.is_empty() {
            let all = self.fields();
            let selected = FieldSelection::Only(fields).among(self, &all);
            applied.missing = selected.missing;
            for (field, is_selected) in all.iter().zip(selected.fields) {
                let widgets = field.widgets.iter().filter(|_| is_selected);
                annotations.extend(widgets.filter(|widget| self.is_annotation(**widget)));
            }
        }
        let mut met = HashSet::new();
        for annotation in annotations {
            if met.insert(annotation) && self.set_hidden(annotation, hide) {
                applied.changed.push(annotation);
            }
        }
        applied
    }

    /// Whether `object` is an annotation: that is, whether it says of what subtype it is,
    /// which each has to (12.5.2 Table 164) and a field that is no widget has not.
    fn is_annotation(&self, object: ObjRef) -> bool {
        let subtype = self.intern(b"Subtype");
        let is_one = self.reading(object, |dict| dict.contains_key(subtype));
        is_one.unwrap_or(false)
    }

    /// Sets the Hidden flag of `annotation` or clears it (12.5.3 Table 165). Whether that
    /// makes it another.
    fn set_hidden(&mut self, annotation: ObjRef, hide: bool) -> bool {
        let key = self.intern(b"F");
        let Some(Object::Dict(mut dict)) = self.get(annotation) else {
            return false;
        };
        let flags = integer_at(self, &dict, key).unwrap_or(0);
        let wanted = if hide {
            flags | HIDDEN
        } else {
            flags & !HIDDEN
        };
        if wanted == flags {
            return false;
        }
        dict.insert(key, Object::Int(wanted));
        self.put(annotation, Object::Dict(dict));
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;

    /// Table 165: one bit of a flag word that may be an object of its own, which others say
    /// theirs by.
    #[test]
    fn hiding_an_annotation_leaves_its_other_flags_and_those_of_others() {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [8 0 R 9 0 R] >> >>",
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [4 0 R 5 0 R 6 0 R] >>",
            "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9.1234567891] /F 7 0 R >>",
            "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] /F 7 0 R >>",
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /T (seen) /FT /Tx >>",
            "68",
            "<< /T (unseen) /FT /Tx >>",
            "<< /T (all) /Kids [6 0 R 8 0 R] >>",
        ];
        let mut out = String::from("%PDF-1.7\n");
        for (at, object) in objects.iter().enumerate() {
            out += &format!("{} 0 obj\n{object}\nendobj\n", at + 1);
        }
        out += "trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(out.into_bytes()).expect("it opens");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let object = |number| ObjRef::new(number, 0);
        let flags = |editor: &DocumentEditor, number| {
            let dict = editor.get(object(number)).expect("an object");
            integer_at(editor, dict.as_dict()?, editor.intern(b"F"))
        };

        let first = vec![ActionTarget::Object(object(4)); 2];
        let told = editor.hide(&first, true);
        assert_eq!(told.changed, [object(4)]);
        assert_eq!((flags(&editor, 4), flags(&editor, 5)), (Some(70), Some(68)));
        assert_eq!(editor.hide(&first, true), Applied::default());
        assert_eq!(editor.hide(&first, false).changed, [object(4)]);
        assert_eq!(flags(&editor, 4), Some(68));

        // A field with no widget has nothing to hide, and is there all the same.
        let named = |name: &str| ActionTarget::Field(name.to_owned());
        let told = editor.hide(&[named("all"), named("unseen"), named("none")], true);
        assert_eq!(told.changed, [object(6)]);
        assert_eq!(told.missing, [named("none")]);
        assert_eq!((flags(&editor, 6), flags(&editor, 8)), (Some(2), None));
    }
}

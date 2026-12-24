//! What a document is made to be printed or shown on (14.11.5), taken from
//! another.

use super::DocumentEditor;
use crate::copy::Copies;
use crate::doc::CosDocument;

impl DocumentEditor {
    /// Has the document say of its colours what `source` says of its own: the
    /// `/OutputIntents` of its catalog, with the profiles they name, are the ones
    /// of `source`'s, in place of any it has.
    ///
    /// Returns false, having changed nothing, where `source` states none, and where
    /// something of them has not arrived.
    #[doc(hidden)]
    pub fn take_output_intents(&mut self, source: &CosDocument) -> bool {
        let _entry = self.enter("take_output_intents");
        let taken = self.if_whole(source, |editor| editor.intents_of(source));
        taken.unwrap_or(false)
    }

    /// [`DocumentEditor::take_output_intents`] of what is there of `source`.
    fn intents_of(&mut self, source: &CosDocument) -> bool {
        const KEY: &[u8] = b"OutputIntents";
        let stated = source.catalog().and_then(|catalog| {
            let key = source.names_table().lookup(KEY)?;
            catalog.get(key).cloned()
        });
        let Some(stated) = stated else {
            return false;
        };
        self.hold_encrypted(source);
        let Some(taken) = Copies::default().value(self, source, &stated, 0) else {
            return false;
        };
        let key = self.intern(KEY);
        self.update_catalog(|catalog| {
            catalog.insert(key, taken);
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::write::WriteOptions;
    use crate::written_support::rewritten;

    /// A document of one empty page whose catalog has `entry` besides, and which
    /// has the objects `more` spells.
    fn document(entry: &str, more: &str) -> Arc<CosDocument> {
        let text = format!(
            "%PDF-1.7\n1 0 obj <</Type /Catalog /Pages 2 0 R {entry}>>\nendobj\n\
             2 0 obj <</Type /Pages /Kids [3 0 R] /Count 1>>\nendobj\n\
             3 0 obj <</Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources <<>> >>\n\
             endobj\n{more}trailer <</Root 1 0 R>>\n"
        );
        Arc::new(CosDocument::open(text.into_bytes()).expect("it opens"))
    }

    /// What each output intent of `document` is for, and its profile.
    fn intents(document: &CosDocument) -> Vec<(Vec<u8>, Vec<u8>)> {
        let entry = |dict: &crate::object::Dict, key: &[u8]| {
            document.resolve_key(dict, document.intern(key))
        };
        let catalog = document.catalog().expect("a catalog");
        let listed = entry(&catalog, b"OutputIntents");
        let listed = listed.as_array().unwrap_or_default().iter();
        let intents = listed.map(|intent| {
            let intent = document.resolve(intent);
            let intent = intent.as_dict().expect("a dictionary");
            let condition = entry(intent, b"OutputConditionIdentifier");
            let condition = condition.as_string().expect("a condition");
            let profile = intent.get_ref(document.intern(b"DestOutputProfile"));
            let profile = document.stream_decoded(profile.expect("a profile"));
            (condition.bytes.to_vec(), profile.expect("its bytes"))
        });
        intents.collect()
    }

    /// The intents come with their profiles, once, in place of those that were
    /// there. A document that has none changes nothing.
    #[test]
    fn output_intents_are_taken_with_their_profiles() {
        let source = document(
            "/OutputIntents 4 0 R",
            "4 0 obj [<</Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Coated) \
             /DestOutputProfile 5 0 R>> <</Type /OutputIntent /S /ISO_PDFE1 \
             /OutputConditionIdentifier (Drawing) /DestOutputProfile 5 0 R>>]\nendobj\n\
             5 0 obj <</N 4 /Length 7>>\nstream\nprofile\nendstream\nendobj\n",
        );
        let target = document(
            "/OutputIntents [<</Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier \
             (Newsprint) /DestOutputProfile 6 0 R>>]",
            "6 0 obj <</N 4 /Length 5>>\nstream\nother\nendstream\nendobj\n",
        );
        let named = |condition: &str, profile: &str| (condition.into(), profile.into());
        assert_eq!(intents(&target), [named("Newsprint", "other")]);

        let mut editor = DocumentEditor::new(Arc::clone(&target));
        assert!(!editor.take_output_intents(&document("", "")));
        assert!(!editor.is_dirty());

        assert!(editor.take_output_intents(&source));
        let options = WriteOptions {
            garbage_collect: true,
            ..WriteOptions::default()
        };
        let bytes = editor.save(&options);
        rewritten("other intents", target.bytes(), &bytes);
        let made = CosDocument::open(bytes).expect("it opens");
        let expected = [named("Coated", "profile"), named("Drawing", "profile")];
        assert_eq!(intents(&made), expected);
    }
}

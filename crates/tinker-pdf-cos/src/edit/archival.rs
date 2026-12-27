//! A document that is there already, written under a profile of ISO 19005.
//!
//! Feature documentation: `docs/features/pdfa.md`.
//!
//! What a rewrite is asked for gives way to what the part says of a file
//! ([`ArchivalProfile::options`]); the file says of itself what the profile does, as one that the
//! builder writes; and a stream behind a filter that no part has is put behind Flate, as the
//! builder puts an image: every byte of it is the same. Whether the document is one that the
//! profile has is asked of the file by the crate that has the validator, which hands none over
//! that is not (`tinker_pdf::write::save_archival`).

use std::collections::BTreeMap;

use tinker_pdf_filters::DeflateLevel;

use super::{without, DocumentEditor};
use crate::build::{archival_packet, ArchivalPart, ArchivalProfile};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::work::Work;
use crate::write::{
    self, KeptFilters, Lookup, ObjectSet, ObjectSyntax, StreamCoding, StreamData, WriteMode,
    WriteOptions, Written,
};

/// The filters that no part has (6.1.10): LZW, by both of its names, and the one that an
/// extension of PDF 2.0 brings.
const NOT_ARCHIVAL: [&[u8]; 3] = [b"LZWDecode", b"LZW", b"BrotliDecode"];

/// What a rewrite has a file say of itself under a profile.
pub(super) struct Claim<'a> {
    profile: &'a ArchivalProfile,
    /// The document's metadata, as the profile has it.
    packet: &'a [u8],
}

impl ArchivalProfile {
    /// `options` as a save under the profile reads them: what the part says of a file goes
    /// before what they ask of it. The file is a rewrite, of the part's version or a later one
    /// that the document says it is of ([`WriteOptions::version`]); part 1 has no object streams,
    /// for its PDF 1.4 has none; no part has the filter of an extension; the words that frame an
    /// object and a stream have lines of their own (6.1.7, 6.1.8); what the document does not
    /// lead to is no part of it, what the claim takes the place of among that; and the metadata
    /// is what the save makes it, in a file that is not encrypted (6.1.3).
    #[doc(hidden)]
    #[must_use]
    pub fn options(&self, options: &WriteOptions) -> WriteOptions {
        let has_object_streams = self.part != ArchivalPart::One;
        WriteOptions {
            mode: WriteMode::Rewrite,
            version: self.part.version(),
            garbage_collect: true,
            object_streams: options.object_streams && has_object_streams,
            keep_object_streams: options.keep_object_streams && has_object_streams,
            coding: StreamCoding::Flate,
            syntax: match options.syntax {
                ObjectSyntax::Line => ObjectSyntax::Plain,
                syntax => syntax,
            },
            original_numbers: false,
            newline_before_endstream: true,
            verbatim_metadata: false,
            encryption: None,
            legacy_encryption: None,
            ..options.clone()
        }
    }
}

impl DocumentEditor {
    /// What a file written under `profile` says of itself, and of what the document's
    /// information dictionary says as this editor has it: the XMP packet that the builder writes
    /// for the same.
    ///
    /// Plumbing, for the crate that reads what the document's own packet says beside.
    #[doc(hidden)]
    #[must_use]
    pub fn archival_packet(&self, profile: &ArchivalProfile) -> Vec<u8> {
        let (info, _) = self.dictionary_in(self.merged_trailer().get(Name::INFO));
        let stated = info
            .iter()
            .map(|(key, value)| (*key, self.look(value).clone()));
        archival_packet(profile, &stated.collect(), self.document().names_table())
    }

    /// Saves the document whole as [`DocumentEditor::save_undone`] saves it by `options`, saying
    /// that it is of `profile`: `packet` is its metadata, and the profile's output intent stands
    /// where those stood that it had for the same purpose. `options` are the profile's
    /// ([`ArchivalProfile::options`]).
    ///
    /// Plumbing, for the crate that has the validator: whether the document is of the profile is
    /// not asked here.
    #[doc(hidden)]
    #[must_use]
    pub fn save_claiming(
        &self,
        options: &WriteOptions,
        (profile, packet): (&ArchivalProfile, &[u8]),
        work: Option<&Work>,
        undone: usize,
    ) -> (Vec<u8>, BTreeMap<u32, KeptFilters>) {
        self.save_as(options, Some(&Claim { profile, packet }), work, undone)
    }

    /// Has every stream of `set` be behind the filters that a part has, coded with `effort`
    /// where it is not.
    pub(super) fn leave_filters(&self, set: &mut ObjectSet, effort: DeflateLevel) {
        self.put_behind_flate(set, &NOT_ARCHIVAL, effort);
    }

    /// Has `set`, all that a rewrite writes under `trailer`, say of itself what `claim` does.
    pub(super) fn state_claim(&self, set: &mut ObjectSet, trailer: &mut Dict, claim: &Claim<'_>) {
        let profile = claim.profile;
        let Some(mut catalog) = write::catalog(set, trailer).cloned() else {
            return;
        };
        let mut next = crate::xref::unused_past(set.max_number(), self.next);
        let mut take = || {
            let taken = ObjRef::new(next, 0);
            next = next.saturating_add(1);
            taken
        };
        let root = trailer.get_ref(Name::ROOT).unwrap_or_else(&mut take);

        // 14.11.5: the profile says how many colorants it is of, as an ICC-based space does.
        let destination = take();
        let mut dict = Dict::new();
        let components = i64::from(profile.destination_space.components());
        dict.insert(self.intern(b"N"), Object::Int(components));
        let data = profile.destination_profile.clone();
        let mut intents = self.intents_beside(set, &catalog, &data, destination);
        set.insert_stream(destination.num, StreamData { dict, data });
        let intent = take();
        set.insert(
            intent.num,
            Object::Dict(self.intent_of(profile, destination)),
        );
        intents.insert(0, Object::Ref(intent));
        catalog.insert(self.intern(b"OutputIntents"), Object::Array(intents));

        let key = self.intern(b"Metadata");
        let own = catalog.get_ref(key);
        let own = own.filter(|own| matches!(set.get(own.num), Some(Written::Stream(_))));
        let metadata = own.unwrap_or_else(&mut take);
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, self.name_object(b"Metadata"));
        dict.insert(self.intern(b"Subtype"), self.name_object(b"XML"));
        let data = claim.packet.to_vec();
        set.insert_stream(metadata.num, StreamData { dict, data });
        catalog.insert(key, Object::Ref(metadata));

        if let Some(language) = &profile.language {
            let language = PdfString::literal(language.as_bytes().to_vec());
            catalog.insert(self.intern(b"Lang"), Object::String(language));
        }
        // The header is of no earlier version, and says it.
        let catalog = without(&catalog, self.intern(b"Version"));
        if profile.part == ArchivalPart::Four {
            self.leave_the_date(set, trailer, &catalog);
        }
        set.insert(root.num, Object::Dict(catalog));
        trailer.insert(Name::ROOT, Object::Ref(root));
    }

    /// The output intent that `profile` states, its destination profile being `destination`
    /// (14.11.5, Table 365).
    fn intent_of(&self, profile: &ArchivalProfile, destination: ObjRef) -> Dict {
        let condition = PdfString::literal(profile.output_condition.as_bytes().to_vec());
        let mut intent = Dict::new();
        intent.insert(Name::TYPE, self.name_object(b"OutputIntent"));
        intent.insert(self.intern(b"S"), self.name_object(b"GTS_PDFA1"));
        intent.insert(
            self.intern(b"OutputConditionIdentifier"),
            Object::String(condition),
        );
        intent.insert(self.intern(b"DestOutputProfile"), Object::Ref(destination));
        intent
    }

    /// The output intents of `catalog` that stay beside a profile's: those for another purpose
    /// than PDF/A's, PDF/X's for one, that are for the same device. 6.2.2 has every intent of a
    /// file that has a destination profile have one, so one whose profile says what `data` does
    /// has `destination`, and one of another device goes.
    fn intents_beside(
        &self,
        set: &mut ObjectSet,
        catalog: &Dict,
        data: &[u8],
        destination: ObjRef,
    ) -> Vec<Object> {
        let key = self.intern(b"DestOutputProfile");
        let ours = self.intern(b"GTS_PDFA1");
        let listed = catalog.get(self.intern(b"OutputIntents"));
        let listed = listed.map(|listed| set.look(listed).clone());
        let mut stay = Vec::new();
        for entry in listed.iter().filter_map(Object::as_array).flatten() {
            let Some(mut intent) = set.look(entry).as_dict().cloned() else {
                continue;
            };
            let purpose = intent.get(self.intern(b"S"));
            if purpose.is_some_and(|purpose| set.look(purpose).as_name() == Some(ours)) {
                continue;
            }
            if let Some(profile) = intent.get(key) {
                let is_of_it = profile.as_objref().is_some_and(|profile| {
                    let Some(Written::Stream(stream)) = set.get(profile.num) else {
                        return false;
                    };
                    let doc = self.document();
                    let read = doc.decode_exact(&stream.data, &stream.dict, profile, None);
                    read.is_some_and(|read| read == data)
                });
                if !is_of_it {
                    continue;
                }
                intent.insert(key, Object::Ref(destination));
            }
            stay.push(match entry.as_objref() {
                Some(at) => {
                    set.insert(at.num, Object::Dict(intent));
                    entry.clone()
                }
                None => Object::Dict(intent),
            });
        }
        stay
    }

    /// ISO 19005-4 6.1.3: a file has an information dictionary only beside the data of
    /// applications (`/PieceInfo`), and in it the date of the last change alone. One that says no
    /// more than that is said in the packet, and goes where there is no such data.
    fn leave_the_date(&self, set: &ObjectSet, trailer: &mut Dict, catalog: &Dict) {
        let is_null = |value: &Object| matches!(&*set.look(value), Object::Null);
        let pieces = catalog.get(self.intern(b"PieceInfo"));
        let has_pieces = pieces.is_some_and(|pieces| !is_null(pieces));
        let info = trailer.get(Name::INFO).map(|info| set.look(info));
        let info = info.as_deref().and_then(Object::as_dict);
        let date = self.intern(b"ModDate");
        let is_no_more = info.is_none_or(|info| {
            let mut entries = info.iter();
            entries.all(|(key, value)| *key == date || is_null(value))
        });
        if is_no_more && !has_pieces {
            *trailer = without(trailer, Name::INFO);
        }
    }
}

//! A stream's filters as a write reads them (7.3.8.2), and what one of them says of
//! how the stream is sealed rather than how it is coded.

use super::ready::Making;
use super::undo::{KeptFilters, Undoing};
use super::{ObjectSet, StreamData, Written};
use crate::edit::DocumentEditor;
use crate::limits::{MAX_FILTERS, MAX_RESOLVE_DEPTH};
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{Looked, Resolve};
use crate::streams::{one_each, parameters_of};
use crate::xref::XrefEntry;
use crate::CosDocument;

/// Where a write finds what its objects refer to: the entries of a stream's dictionary,
/// and the generation of whatever is referred to. Nothing it finds is a copy, since a list
/// of filters that is an object of its own is read for every stream that names it, on
/// whichever thread codes it.
pub(crate) trait Lookup: Sync {
    /// `object`, followed where it is a reference: null for one there is nothing of.
    fn look<'a>(&'a self, object: &'a Object) -> Looked<'a>;

    /// Whether what `object` refers to can be looked at here at all, there or not.
    fn finds(&self, _object: &Object) -> bool {
        true
    }

    /// The generation that the object `r` names is at in the file that is written, which a
    /// reference to it has to state (7.3.10).
    fn generation(&self, r: ObjRef) -> u16;

    /// The number and the generation that object `num` of what is written had in the file
    /// that the document was read from, where it had any.
    fn original(&self, _num: u32) -> Option<ObjRef> {
        None
    }
}

/// What the write writes. A stream among it has no value of its own to give, and is null,
/// and every number is at generation zero, as in a file that has replaced none (7.5.4).
impl Lookup for ObjectSet {
    fn look<'a>(&'a self, object: &'a Object) -> Looked<'a> {
        let mut at = object;
        for _ in 0..MAX_RESOLVE_DEPTH {
            match at {
                Object::Ref(r) => match self.get(r.num) {
                    Some(Written::Object(next)) => at = next,
                    _ => return Looked::NULL,
                },
                direct => return Looked::Held(direct),
            }
        }
        Looked::NULL
    }

    fn generation(&self, _: ObjRef) -> u16 {
        0
    }

    fn original(&self, num: u32) -> Option<ObjRef> {
        self.originals.get(&num).copied()
    }
}

/// What the document has, changed or not, each at the generation it had: an update writes
/// an object again under the reference that what it leaves alone has to it (7.5.6).
impl Lookup for DocumentEditor {
    fn look<'a>(&'a self, object: &'a Object) -> Looked<'a> {
        match object {
            Object::Ref(_) => Looked::Shared(self.resolve(object)),
            direct => Looked::Held(direct),
        }
    }

    fn generation(&self, r: ObjRef) -> u16 {
        match self.document().generation(r.num) {
            0 => r.gen,
            at => at,
        }
    }

    fn original(&self, num: u32) -> Option<ObjRef> {
        let entry = self.document().xref().get(num)?;
        let is_there = !matches!(entry, XrefEntry::Free { .. });
        is_there.then(|| ObjRef::new(num, self.document().generation(num)))
    }
}

/// What a document has.
impl Lookup for CosDocument {
    fn look<'a>(&'a self, object: &'a Object) -> Looked<'a> {
        match object {
            Object::Ref(_) => Looked::Shared(self.resolve(object)),
            direct => Looked::Held(direct),
        }
    }

    fn generation(&self, r: ObjRef) -> u16 {
        match CosDocument::generation(self, r.num) {
            0 => r.gen,
            at => at,
        }
    }
}

/// The most that a write restates of one filter's parameters, in entries and in bytes of
/// strings: far past what any filter has, since what a file states once for all its streams
/// is restated for each of them.
const MOST_PARAMETERS: usize = 1024;

/// One filter of a stream, in the order a reader undoes them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stage {
    /// What `/Filter` names it.
    pub(super) name: Name,
    /// Its entry of `/DecodeParms`: a dictionary, or a reference to one, and null for a
    /// filter that is given nothing.
    pub(super) parms: Object,
}

impl Stage {
    /// A filter that is given nothing.
    pub(super) fn plain(name: Name) -> Stage {
        Stage {
            name,
            parms: Object::Null,
        }
    }
}

/// The filters `dict` names: none where it names none, or names them in a way no reader
/// takes for a name. `None` for more of them than a reader takes ([`MAX_FILTERS`]), or of
/// their parameters than a write does, and for any that is not to be found where the write
/// looks ([`Lookup::finds`]).
pub(super) fn stages(dict: &Dict, names: &NameTable, lookup: &dyn Lookup) -> Option<Vec<Stage>> {
    let Some(filter) = dict.get(Name::FILTER) else {
        return Some(Vec::new());
    };
    fn found<'a>(lookup: &'a dyn Lookup, object: &'a Object) -> Option<Looked<'a>> {
        lookup.finds(object).then(|| lookup.look(object))
    }
    let filter = found(lookup, filter)?;
    let named = one_each(&filter);
    if named.len() > MAX_FILTERS {
        return None;
    }
    // Table 6's abbreviation too, which the reader takes in a stream's dictionary as
    // producers write it.
    let stated = dict
        .get(Name::DECODE_PARMS)
        .or_else(|| dict.get(names.lookup(b"DP")?));
    let followed = match stated {
        Some(stated) => Some(found(lookup, stated)?),
        None => None,
    };
    let crypt = names.lookup(b"Crypt");
    let mut stages = Vec::with_capacity(named.len());
    for (place, item) in named.iter().enumerate() {
        let Some(name) = found(lookup, item)?.as_name() else {
            continue;
        };
        let given = stated.zip(followed.as_deref());
        let given = given
            .and_then(|(stated, list)| parameters_of(stated, list, place, Some(name) == crypt));
        let parms = match given {
            Some(parms) if found(lookup, parms)?.as_dict().is_some() => {
                let mut left = MOST_PARAMETERS;
                fits(parms, &mut left).then(|| parms.clone())?
            }
            _ => Object::Null,
        };
        stages.push(Stage { name, parms });
    }
    Some(stages)
}

/// Whether `object` comes to no more than `left`, its entries and the bytes of its strings
/// counted, which are taken off it.
fn fits(object: &Object, left: &mut usize) -> bool {
    let own = match object {
        Object::String(string) => string.bytes.len().saturating_add(1),
        _ => 1,
    };
    let Some(rest) = left.checked_sub(own) else {
        return false;
    };
    *left = rest;
    match object {
        Object::Array(items) => items.iter().all(|item| fits(item, left)),
        Object::Dict(dict) => dict.iter().all(|(_, value)| fits(value, left)),
        _ => true,
    }
}

/// `dict` with `stages` for its filters: one as a name and a dictionary, several as arrays
/// of them, and no entry for what there is none of.
pub(super) fn restated(dict: &Dict, stages: Vec<Stage>, names: &NameTable) -> Dict {
    let one_or_all = |mut items: Vec<Object>| match items.len() {
        1 => items.remove(0),
        _ => Object::Array(items),
    };
    let mut out = dict.clone();
    let has_parms = stages.iter().any(|stage| !stage.parms.is_null());
    let is_plain = stages.is_empty();
    let (filters, parms): (Vec<Object>, Vec<Object>) = stages
        .into_iter()
        .map(|stage| (Object::Name(stage.name), stage.parms))
        .unzip();
    // In the place they had, so that a dictionary keeps its order.
    match is_plain {
        true => out = crate::edit::without(&out, Name::FILTER),
        false => {
            out.insert(Name::FILTER, one_or_all(filters));
        }
    }
    match has_parms {
        true => {
            out.insert(Name::DECODE_PARMS, one_or_all(parms));
        }
        false => out = crate::edit::without(&out, Name::DECODE_PARMS),
    }
    match names.lookup(b"DP") {
        Some(short) if out.contains_key(short) => crate::edit::without(&out, short),
        _ => out,
    }
}

/// `dict`, that of a stream, with its filters and what they are given stated in it, where
/// any of that is an object of its own which `lookup` finds: for a write that looks nowhere
/// but in the dictionary. `None` where it is all there, and where it is more than a write
/// reads.
pub(crate) fn stating_filters(dict: &Dict, names: &NameTable, lookup: &dyn Lookup) -> Option<Dict> {
    let is_elsewhere = |object: &Object| matches!(object, Object::Ref(_));
    let keys = [
        Some(Name::FILTER),
        Some(Name::DECODE_PARMS),
        names.lookup(b"DP"),
    ];
    let mut stated = keys.into_iter().flatten().filter_map(|key| dict.get(key));
    let any = stated.any(|value| match value {
        Object::Array(items) => items.iter().any(is_elsewhere),
        value => is_elsewhere(value),
    });
    if !any {
        return None;
    }
    let mut stages = stages(dict, names, lookup)?;
    for stage in &mut stages {
        let mut left = MOST_PARAMETERS;
        let parms = lookup.look(&stage.parms);
        let parms = fits(&parms, &mut left).then(|| parms.clone())?;
        stage.parms = parms;
    }
    Some(restated(dict, stages, names))
}

/// What the file a write makes says of the encryption of its streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Enclosing {
    /// Whether it seals them at all, but for those that stay as they are ([`Clear`]).
    pub(crate) is_sealed: bool,
    /// Whether its `/Encrypt` leaves metadata in the clear: `/EncryptMetadata false`.
    pub(crate) clear_metadata: bool,
    /// Whether a crypt filter a stream names is one this file has, and the one it is
    /// sealed with. Not in a file whose `/Encrypt` is new or gone; nor in one the write
    /// seals into, which it does with the filter every stream has that names none.
    pub(crate) has_named: bool,
}

impl Enclosing {
    /// A file written afresh: its `/Encrypt` is one the write made
    /// ([`super::Sealing`]), which has metadata sealed, or there is none.
    pub(crate) fn of_a_rewrite(is_sealed: bool) -> Enclosing {
        Enclosing {
            is_sealed,
            clear_metadata: false,
            has_named: false,
        }
    }

    /// A file written after `doc`, under the `/Encrypt` that has, whose key the write
    /// has where the document was opened with it.
    pub(crate) fn of_an_update(doc: &CosDocument) -> Enclosing {
        Enclosing {
            is_sealed: doc.is_encrypted(),
            clear_metadata: !doc.encrypts_metadata(),
            has_named: doc.is_encrypted() && doc.file_key().is_none(),
        }
    }
}

/// How much of a stream a write that seals its streams leaves as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Clear {
    /// None of it: its data and the strings of its dictionary are sealed.
    #[default]
    Nothing,
    /// Its data, and not the strings of its dictionary, which are sealed as an object's
    /// are.
    Data,
    /// All of it.
    Everything,
}

/// What a write settles of a stream before it codes it: all that takes reading what its
/// dictionary refers to.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Treatment {
    /// What of it stays as it is where the write seals.
    pub(super) clear: Clear,
    /// Whether it is an embedded file's, which the file may have a cipher of its own
    /// for ([`super::ObjectCipher::for_files`]).
    pub(super) is_file: bool,
    /// The filters it came with, but for a `/Crypt` that goes. `None` where there was
    /// nothing to read them for, and for more of them than a write reads.
    pub(super) stages: Option<Vec<Stage>>,
    /// Whether those are not the ones its dictionary states.
    pub(super) is_restated: bool,
    /// How its filters are undone, or why they are not, where the write is to undo them.
    pub(super) undoing: Option<Result<Undoing, KeptFilters>>,
}

impl Treatment {
    /// What becomes of `stream` in a write that is `how`.
    ///
    /// 7.6.2 and 7.5.8.2 leave three kinds of stream unencrypted, and a reader decrypts
    /// none of them: a cross-reference stream, which is read to find `/Encrypt` and whose
    /// strings are in the clear with it; a metadata stream, where the file says so; and one
    /// whose `/Crypt` filter is `/Identity` (7.4.10). A `/Crypt` filter that names another is
    /// of a file's own `/CF`, so it goes with that file.
    pub(super) fn of(stream: &StreamData, how: &Making<'_>) -> Treatment {
        let Making {
            names,
            codings,
            enclosing,
            lookup,
            ..
        } = *how;
        let kind = stream.dict.get_name(Name::TYPE);
        let is_a = |name: &[u8]| kind.is_some() && kind == names.lookup(name);
        let mut treatment = Treatment::default();
        if is_a(b"XRef") {
            treatment.clear = Clear::Everything;
        } else if enclosing.clear_metadata && is_a(b"Metadata") {
            treatment.clear = Clear::Data;
        }
        treatment.is_file =
            enclosing.is_sealed && crate::embedded::is_file_stream(&stream.dict, names);

        // Most writes change no filter a stream has, and need none of them read but for
        // the one that says how it is sealed.
        let crypt = names.lookup(b"Crypt");
        let is_filtered = stream.dict.contains_key(Name::FILTER);
        let are_read = crypt.is_some() || how.changes_filters() || codings.counts;
        if !is_filtered || !are_read {
            return treatment;
        }
        let Some(mut stages) = stages(&stream.dict, names, lookup) else {
            treatment.undoing = codings.undoing.map(|_| Err(KeptFilters::TooMany));
            return treatment;
        };
        let mut is_named = false;
        let is_crypt = |stage: &Stage| Some(stage.name) == crypt;
        if let Some(stage) = stages.iter().find(|stage| is_crypt(stage)) {
            if is_identity(stage, names, lookup) {
                treatment.clear = treatment.clear.max(Clear::Data);
            } else if enclosing.has_named {
                is_named = true;
            } else {
                // With any after it, the first of which would speak in its place.
                stages.retain(|stage| !is_crypt(stage));
                treatment.is_restated = true;
            }
        }
        treatment.undoing = codings.undoing.map(|chain| match is_named {
            // What is sealed with a filter the write has no key to is no data yet.
            true => Err(KeptFilters::Sealed),
            false => Undoing::of(&stream.dict, &stages, &chain, how),
        });
        treatment.stages = Some(stages);
        treatment
    }
}

/// Whether a `/Crypt` filter applies no encryption: Table 14 has `/Identity` for the
/// `/Name` it states none of.
fn is_identity(crypt: &Stage, names: &NameTable, lookup: &dyn Lookup) -> bool {
    let parms = lookup.look(&crypt.parms);
    let named = names
        .lookup(b"Name")
        .and_then(|key| lookup.look(parms.as_dict()?.get(key)?).as_name());
    named.is_none_or(|named| Some(named) == names.lookup(b"Identity"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;
    use crate::write::{Codings, Passes};

    /// A dictionary as `text` spells it.
    fn dict(names: &NameTable, text: &str) -> Dict {
        let mut sink = crate::warn::WarningSink::new();
        let parsed = crate::parse::parse_object_at(text.as_bytes(), 0, names, &mut sink);
        parsed.object.as_dict().cloned().expect("a dictionary")
    }

    fn spelled(names: &NameTable, dict: Dict) -> String {
        let mut out = Vec::new();
        crate::write::write_object(&mut out, &Object::Dict(dict), names);
        String::from_utf8(out).expect("text")
    }

    /// Whatever way a dictionary names its filters, they are read as a reader reads
    /// them, each beside the parameters in its place, and written in one way: parameters
    /// that are an object of their own stay one, for the streams that share them.
    #[test]
    fn the_filters_of_a_stream_are_read_and_restated() {
        let names = NameTable::new();
        let mut objects = ObjectSet::new();
        let flate = Object::Name(names.intern(b"FlateDecode"));
        let predictor = Object::Dict(dict(&names, "<</Predictor 12/Columns 4>>"));
        let list = Object::Array(vec![Object::Ref(ObjRef::new(8, 0)), Object::Null]);
        objects.insert(7, Object::Ref(ObjRef::new(8, 0)));
        objects.insert(8, flate);
        objects.insert(9, predictor);
        objects.insert(10, list);
        objects.insert(11, Object::Ref(ObjRef::new(11, 0)));

        for (given, read, written) in [
            ("<</K 1>>", 0, "<</K 1>>"),
            ("<</Filter null/K 1>>", 0, "<</K 1>>"),
            ("<</Filter[]/DecodeParms<</Columns 4>>>>", 0, "<<>>"),
            ("<</Filter 11 0 R>>", 0, "<<>>"),
            (
                "<</Filter/FlateDecode/K 1>>",
                1,
                "<</Filter/FlateDecode/K 1>>",
            ),
            (
                "<</Filter 7 0 R/DecodeParms 9 0 R/K 1>>",
                1,
                "<</Filter/FlateDecode/DecodeParms 9 0 R/K 1>>",
            ),
            (
                "<</Filter[7 0 R]/DP[<</Columns 4>>]/K 1>>",
                1,
                "<</Filter/FlateDecode/K 1/DecodeParms<</Columns 4>>>>",
            ),
            (
                "<</Filter[/ASCIIHexDecode 7 0 R]/DecodeParms[11 0 R 9 0 R]/DP<<>>>>",
                2,
                "<</Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms[null 9 0 R]>>",
            ),
            (
                "<</Filter 10 0 R/DecodeParms[null]>>",
                1,
                "<</Filter/FlateDecode>>",
            ),
        ] {
            let given = dict(&names, given);
            let found = stages(&given, &names, &objects).expect("few enough");
            assert_eq!(found.len(), read, "{given:?}");
            let made = restated(&given, found.clone(), &names);
            let wanted = spelled(&names, dict(&names, written));
            assert_eq!(spelled(&names, made.clone()), wanted, "{given:?}");
            assert_eq!(stages(&made, &names, &objects), Some(found), "{given:?}");
        }
    }

    /// A stream with more filters, or more given to one of them, than any filter has is
    /// left as it is: what it names once, for as many streams as name it, is not read
    /// through for each.
    #[test]
    fn more_filters_than_a_stream_has_are_left_alone() {
        let names = NameTable::new();
        let mut objects = ObjectSet::new();
        let name = Object::Name(names.intern(b"FlateDecode"));
        let read = |filters: usize, entries: usize, objects: &mut ObjectSet| {
            let mut parms = Dict::new();
            for at in 0..entries {
                parms.insert(names.intern(format!("K{at}").as_bytes()), Object::Int(1));
            }
            let listed = Object::Array(vec![Object::Dict(parms)]);
            objects.insert(1, Object::Array(vec![name.clone(); filters]));
            objects.insert(2, listed);
            let given = dict(&names, "<</Filter 1 0 R/DecodeParms 2 0 R>>");
            stages(&given, &names, objects).map(|stages| stages.len())
        };
        assert_eq!(read(MAX_FILTERS, 8, &mut objects), Some(MAX_FILTERS));
        assert_eq!(read(MAX_FILTERS + 1, 8, &mut objects), None);
        assert_eq!(read(1, MOST_PARAMETERS - 1, &mut objects), Some(1));
        assert_eq!(read(1, MOST_PARAMETERS, &mut objects), None);
        assert_eq!(read(0, MOST_PARAMETERS, &mut objects), Some(0));
    }

    /// What each kind of stream comes to in a rewrite, in an update that seals, and in
    /// one that has no key to seal with.
    #[test]
    fn a_stream_is_sealed_as_its_file_says() {
        let names = NameTable::new();
        let objects = ObjectSet::new();
        let options = crate::write::WriteOptions::default();
        let sealed = Enclosing {
            is_sealed: true,
            clear_metadata: true,
            has_named: false,
        };
        let kept = |clear| (clear, None);
        let without = |clear, filters: usize| (clear, Some(filters));
        let theirs = "[/Crypt/FlateDecode]/DecodeParms[<</Name/Theirs>>null]";
        for (given, rewritten, updated, keyless) in [
            (
                "/K 1".to_string(),
                kept(Clear::Nothing),
                kept(Clear::Nothing),
                kept(Clear::Nothing),
            ),
            (
                "/Type/XRef".to_string(),
                kept(Clear::Everything),
                kept(Clear::Everything),
                kept(Clear::Everything),
            ),
            (
                "/Type/Metadata".to_string(),
                kept(Clear::Nothing),
                kept(Clear::Data),
                kept(Clear::Data),
            ),
            (
                "/Filter/Crypt".to_string(),
                kept(Clear::Data),
                kept(Clear::Data),
                kept(Clear::Data),
            ),
            (
                "/Filter/Crypt/DecodeParms<</Name/Identity>>".to_string(),
                kept(Clear::Data),
                kept(Clear::Data),
                kept(Clear::Data),
            ),
            (
                "/Filter/Crypt/DecodeParms<</Name/Theirs>>".to_string(),
                without(Clear::Nothing, 0),
                without(Clear::Nothing, 0),
                kept(Clear::Nothing),
            ),
            (
                format!("/Filter{theirs}"),
                without(Clear::Nothing, 1),
                without(Clear::Nothing, 1),
                kept(Clear::Nothing),
            ),
            // One that names a filter speaks for any after it, and goes with them.
            (
                "/Filter[/Crypt/FlateDecode/Crypt]/DecodeParms[<</Name/Theirs>>]".to_string(),
                without(Clear::Nothing, 1),
                without(Clear::Nothing, 1),
                kept(Clear::Nothing),
            ),
            (
                format!("/Type/Metadata/Filter{theirs}"),
                without(Clear::Nothing, 1),
                without(Clear::Data, 1),
                kept(Clear::Data),
            ),
        ] {
            let stream = StreamData {
                dict: dict(&names, &format!("<<{given}>>")),
                data: Vec::new(),
            };
            let has_named = true;
            for (enclosing, wanted) in [
                (Enclosing::of_a_rewrite(true), rewritten),
                (sealed, updated),
                (
                    Enclosing {
                        has_named,
                        ..sealed
                    },
                    keyless,
                ),
            ] {
                let making = Making {
                    names: &names,
                    roles: None,
                    metadata: None,
                    spelling: crate::write::Spelling::default(),
                    plainly: None,
                    codings: Codings::of_an_update(&options, &names),
                    enclosing,
                    lookup: &objects,
                    passes: Passes::default(),
                };
                let made = Treatment::of(&stream, &making);
                let left = made.stages.filter(|_| made.is_restated);
                let made = (made.clear, left.map(|stages| stages.len()));
                assert_eq!(made, wanted, "{given} in {enclosing:?}");
            }
        }
    }
}

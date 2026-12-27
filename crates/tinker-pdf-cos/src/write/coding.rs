//! What a write codes its streams with, and what the document says of it.
//!
//! `/FlateDecode` is in every edition of the standard and needs no saying.
//! `/BrotliDecode` is in none: it is the PDF Association's extension of PDF
//! 2.0, and 7.12 has a document that uses an extension declare it in the
//! catalog's `/Extensions`, under the prefix its developer registered, with
//! the version of PDF it extends. That version is one the document must have
//! too: `/BaseVersion` is no later than the header's version, nor than the
//! catalog's `/Version` where there is one. So a rewrite whose document holds
//! a stream of Brotli, one it coded or one it carried through, writes the
//! declaration, the catalog in the clear for a reader to find it in, and a
//! version of 2.0 at the least; and a rewrite that finds no stream worth
//! coding writes none of it, and keeps the version it was asked for. One that
//! undoes filters declares what is left of it once it has.

use std::collections::BTreeSet;

use tinker_pdf_filters::{BrotliLevel, DeflateLevel};

use super::chain::Stage;
use super::{ObjectSet, StreamData, WriteMode, WriteOptions, Written};
use crate::name::{Name, NameTable};
use crate::object::{Dict, Object, PdfString};
use crate::streams::ChainNames;
use crate::warn::WarningSink;
use crate::CosDocument;

/// The coding a save gives the streams it compresses
/// ([`WriteOptions::compress`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     pages, BrotliLevel, CosDocument, DocumentBuilder, DocumentEditor, StreamCoding,
/// #     WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # let content = (0..500).map(|n| format!("{n} {} m {} {n} l S\n", n * 7 % 90, n * 3 % 50));
/// # let content: String = content.collect();
/// # builder.add_page(600.0, 600.0, |page| page.raw(content.as_bytes()));
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let coded = |coding| {
///     editor.save(&WriteOptions { compress: true, coding, ..WriteOptions::default() })
/// };
/// let flate = coded(StreamCoding::Flate);
/// let brotli = coded(StreamCoding::Brotli(BrotliLevel::Ratio));
/// assert!(brotli.len() < flate.len());
/// // It is for readers that know the filter, and says so by the version it is of.
/// assert!(flate.starts_with(b"%PDF-1.7") && brotli.starts_with(b"%PDF-2.0"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum StreamCoding {
    /// `/FlateDecode` (7.4.4), which every reader of PDF decodes, written with
    /// the effort [`WriteOptions::effort`] says.
    #[default]
    Flate,
    /// `/BrotliDecode`: one RFC 7932 stream, written with the effort named.
    ///
    /// Smaller than Flate, and **not in ISO 32000-2**: the filter is the PDF
    /// Association's extension of PDF 2.0, and a reader without it opens the
    /// file, finds its pages and draws nothing of a stream coded with it. The
    /// format has no fallback to offer such a reader. PDF/A admits no such
    /// filter either, so a file that claims it is no longer one once a stream
    /// of it is coded so.
    ///
    /// A document one of whose streams was coded so declares the extension in
    /// its catalog (7.12) and is of version 2.0 at the least, in the header
    /// and in the catalog's `/Version` where it has one, whatever
    /// [`WriteOptions::version`] asks.
    Brotli(BrotliLevel),
}

/// The extension's filter.
pub(crate) const FILTER: &[u8] = b"BrotliDecode";
/// The version of PDF the extension extends, `/BaseVersion`'s.
const BASE: (u8, u8) = (2, 0);
/// The prefix the PDF Association registered its extensions under.
const PREFIX: &[u8] = b"PDFa";
/// The extension's `/ExtensionLevel`.
const LEVEL: i64 = 1;
/// The extension's `/ExtensionRevision`.
const REVISION: &[u8] = b"2026";

impl StreamCoding {
    /// Whether the coding is an extension's, which a document that uses it
    /// declares.
    pub(super) fn extends(self) -> bool {
        matches!(self, StreamCoding::Brotli(_))
    }
}

/// What a write compresses its streams with: a coding, and the effort Flate
/// takes over it ([`WriteOptions::effort`]).
///
/// Plumbing, for a pass of a save that codes what the write will not, or
/// measures what it will.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coder {
    pub coding: StreamCoding,
    pub effort: DeflateLevel,
}

impl Coder {
    /// What a write by `options` compresses with: `None` where it compresses
    /// nothing, and Flate in an update, which is written with no extension's.
    #[must_use]
    pub fn of(options: &WriteOptions) -> Option<Coder> {
        let coding = match options.mode {
            WriteMode::Rewrite => options.coding,
            WriteMode::Incremental => StreamCoding::Flate,
        };
        let effort = options.effort;
        options.compress.then_some(Coder { coding, effort })
    }

    /// `data` coded, and the filter that undoes it.
    #[must_use]
    pub fn code(self, data: &[u8]) -> (Vec<u8>, &'static [u8]) {
        match self.coding {
            StreamCoding::Flate => {
                let coded = tinker_pdf_filters::zlib_compress_at(data, self.effort);
                (coded, b"FlateDecode")
            }
            StreamCoding::Brotli(level) => {
                (tinker_pdf_filters::brotli_compress(data, level), FILTER)
            }
        }
    }

    /// The same effort over Flate, whatever the coding was.
    fn in_flate(self) -> Coder {
        Coder {
            coding: StreamCoding::Flate,
            ..self
        }
    }
}

/// How a write codes its streams, and what the document then declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Codings {
    /// What the streams that have no filter are compressed with, `None`
    /// where the write compresses nothing.
    pub(crate) coder: Option<Coder>,
    /// The names of the filters it undoes, `None` where it leaves a stream
    /// those it comes with.
    pub(super) undoing: Option<ChainNames>,
    /// Whether it is asked to put a stream that is not text in hexadecimal
    /// digits.
    pub(super) armours: bool,
    /// Whether a stream comes with the extension's filter on it already.
    carried: bool,
    /// Whether the write undoes filters, of any stream: then those that still
    /// have the extension's are counted, and otherwise each keeps the one it
    /// came with.
    pub(super) counts: bool,
}

impl Codings {
    /// A rewrite of `objects` under `options`: the coding they name, and
    /// Flate in place of an extension's where the document has no catalog to
    /// declare one in.
    pub(crate) fn of(
        options: &WriteOptions,
        objects: &ObjectSet,
        trailer: &Dict,
        names: &NameTable,
    ) -> Codings {
        if Catalog::of(objects, trailer).is_none() {
            return Codings::of_an_update(options, names);
        }
        Codings {
            carried: carried(objects, names),
            ..Codings::of_a_stream(options, names)
        }
    }

    /// An update, or a signature, under `options`. Never an extension's
    /// coding: 7.12.3 has the version one extends no later than the header's,
    /// which an update cannot raise.
    pub(crate) fn of_an_update(options: &WriteOptions, names: &NameTable) -> Codings {
        let codings = Codings::of_a_stream(options, names);
        Codings {
            coder: codings.coder.map(Coder::in_flate),
            ..codings
        }
    }

    /// What `options` have a write do with a stream, whatever document it is
    /// of.
    pub(crate) fn of_a_stream(options: &WriteOptions, names: &NameTable) -> Codings {
        Codings {
            coder: Coder::of(options),
            undoing: options.undo_filters.then(|| ChainNames::of(names)),
            armours: options.armour,
            carried: false,
            counts: options.undo_filters,
        }
    }

    /// The same, but for the filters a stream comes with, which it keeps.
    pub(super) fn leaving_filters(self) -> Codings {
        Codings {
            undoing: None,
            ..self
        }
    }

    /// The same for a stream whose filters the write does not change
    /// ([`super::roles`]): with those it came with, or with none.
    pub(super) fn leaving_streams(self) -> Codings {
        Codings {
            coder: None,
            ..self.leaving_filters()
        }
    }

    /// The same for a stream that is written as it came, in a file that is
    /// text too.
    pub(super) fn leaving_all(self) -> Codings {
        Codings {
            armours: false,
            ..self.leaving_streams()
        }
    }

    /// Whether the document may come to use the extension, which only its
    /// streams once coded can settle.
    pub(super) fn may_extend(self) -> bool {
        self.carried || self.coder.is_some_and(|coder| coder.coding.extends())
    }

    /// Whether a stream made ready under `stages`, the filters it has where
    /// they were read, has the document use the extension beyond what every
    /// stream carried through does ([`Codings::extends`]).
    pub(super) fn is_extended(self, stages: Option<&[Stage]>, names: &NameTable) -> bool {
        match stages {
            Some(stages) => names
                .lookup(FILTER)
                .is_some_and(|ours| stages.iter().any(|stage| stage.name == ours)),
            None => self.counts && self.carried,
        }
    }

    /// Whether the document uses the extension, `made` saying whether any
    /// stream made ready does. A write that undoes filters may have left none
    /// of those that came with it, so it counts what it made alone.
    pub(crate) fn extends(self, made: bool) -> bool {
        made || (self.carried && !self.counts)
    }
}

/// Whether a stream of `objects` names the extension's filter.
fn carried(objects: &ObjectSet, names: &NameTable) -> bool {
    // A document that names it has it among its names.
    let Some(ours) = names.lookup(FILTER) else {
        return false;
    };
    let is = |filter: &Object| matches!(resolved(Some(filter), objects), Some(Object::Name(name)) if *name == ours);
    let among = |filter: &Object| match filter {
        Object::Array(chain) => chain.iter().any(is),
        one => is(one),
    };
    // A chain that is an object of its own is read once, however many
    // streams name it.
    let mut shared = BTreeSet::new();
    objects.iter().any(|(_, entry)| {
        let Written::Stream(stream) = entry else {
            return false;
        };
        match stream.dict.get(Name::FILTER) {
            Some(Object::Ref(chain)) if !shared.insert(chain.num) => false,
            filter => resolved(filter, objects).is_some_and(among),
        }
    })
}

/// Where a document's catalog is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Catalog {
    /// An object of its own, as 7.5.5 has it.
    Numbered(u32),
    /// The trailer's own `/Root`, in a file that wrote the dictionary where
    /// its reference goes.
    InTrailer,
}

impl Catalog {
    /// The dictionary, where `trailer` and `objects` are those it was found in.
    pub(super) fn dict<'d>(self, objects: &'d ObjectSet, trailer: &'d Dict) -> Option<&'d Dict> {
        match self {
            Catalog::InTrailer => trailer.get(Name::ROOT)?.as_dict(),
            Catalog::Numbered(num) => match objects.get(num)? {
                Written::Object(object) => object.as_dict(),
                Written::Stream(_) => None,
            },
        }
    }

    /// The catalog `trailer` names among `objects`, where it is a dictionary.
    pub(super) fn of(objects: &ObjectSet, trailer: &Dict) -> Option<Catalog> {
        match trailer.get(Name::ROOT)? {
            Object::Dict(_) => Some(Catalog::InTrailer),
            Object::Ref(root) => match objects.get(root.num)? {
                Written::Object(Object::Dict(_)) => Some(Catalog::Numbered(root.num)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Whether `filter`, a stream's `/Filter` with nothing in it by reference, names one of
/// `named`.
pub(crate) fn is_among(filter: &Object, named: &[&[u8]], names: &NameTable) -> bool {
    let is = |filter: &Object| {
        let mut named = named.iter().filter_map(|name| names.lookup(name));
        filter
            .as_name()
            .is_some_and(|filter| named.any(|name| name == filter))
    };
    match filter {
        Object::Array(chain) => chain.iter().any(is),
        one => is(one),
    }
}

/// Whether `catalog` declares the extension, as 7.12.1 has it do so: in direct objects.
pub(crate) fn declares(catalog: &Dict, names: &NameTable) -> bool {
    let entry = |dict: &Dict, key| Some(dict.get(names.lookup(key)?)?.clone());
    let ours = declaration(names);
    let is = |entry: &Object| entry.as_dict().is_some_and(|theirs| states(theirs, &ours));
    let extensions = entry(catalog, b"Extensions");
    match extensions
        .as_ref()
        .and_then(|all| entry(all.as_dict()?, PREFIX))
    {
        Some(Object::Array(entries)) => entries.iter().any(is),
        one => one.as_ref().is_some_and(is),
    }
}

/// `stream` with Flate, at `effort`, in place of the last of its filters that is one of `named`
/// and of the ones before it: what a document that cannot have those holds instead. `dict` is its
/// dictionary with no filter and no filter's parameter in it by reference, but for one
/// that is a stream. `None` where it has none of them, and where what it has does not undo
/// whole.
pub(crate) fn behind_flate(
    stream: &StreamData,
    dict: &Dict,
    named: &[&[u8]],
    doc: &CosDocument,
    effort: DeflateLevel,
) -> Option<StreamData> {
    let names = &doc.names.table;
    let listed = |key| match dict.get(key) {
        Some(Object::Array(items)) => items.clone(),
        Some(one) => vec![one.clone()],
        None => Vec::new(),
    };
    let (mut filters, mut parameters) = (listed(Name::FILTER), listed(Name::DECODE_PARMS));
    let undone = filters
        .iter()
        .rposition(|filter| is_among(filter, named, names))?
        + 1;
    parameters.resize(filters.len(), Object::Null);

    let mut first = Dict::new();
    first.insert(
        Name::FILTER,
        Object::Array(filters.drain(..undone).collect()),
    );
    first.insert(
        Name::DECODE_PARMS,
        Object::Array(parameters.drain(..undone).collect()),
    );
    let mut sink = WarningSink::new();
    let chain = doc.filter_chain(&first, &mut sink);
    if chain.len() != undone || !sink.is_empty() {
        return None;
    }
    let limits = tinker_pdf_filters::Limits::new(crate::limits::MAX_DECODED_STREAM);
    let decoded = match tinker_pdf_filters::apply_chain(&stream.data, &chain, &limits) {
        Ok(tinker_pdf_filters::ChainOutput::Bytes(decoded)) if decoded.complete => decoded.data,
        _ => return None,
    };

    let coding = StreamCoding::Flate;
    let (data, flate) = Coder { coding, effort }.code(&decoded);
    filters.insert(0, Object::Name(names.intern(flate)));
    parameters.insert(0, Object::Null);
    let of = |mut items: Vec<Object>| match items.len() {
        1 => items.remove(0),
        _ => Object::Array(items),
    };
    let mut out = crate::edit::without(&stream.dict, Name::DECODE_PARMS);
    out.insert(Name::FILTER, of(filters));
    if parameters.iter().any(|one| *one != Object::Null) {
        out.insert(Name::DECODE_PARMS, of(parameters));
    }
    Some(StreamData { dict: out, data })
}

/// The version a document that uses the extension is written with, of the
/// one asked for.
pub(crate) fn raised(version: (u8, u8)) -> (u8, u8) {
    version.max(BASE)
}

/// `catalog` with the extension declared in it, and its `/Version` no earlier
/// than the one the extension extends.
///
/// The declaration joins what `/Extensions` already says: a developer's entry
/// under another prefix stays as it is, and one under this prefix for another
/// extension becomes an array of both, which is how 2.0 has a prefix name
/// several. 7.12.1 has the dictionary and all it holds direct in the catalog,
/// so one the source wrote as an object of its own is brought in.
pub(crate) fn declared(catalog: &Dict, objects: &ObjectSet, names: &NameTable) -> Dict {
    let mut out = catalog.clone();

    let extensions_key = names.intern(b"Extensions");
    let prefix = names.intern(PREFIX);
    let mut extensions = match resolved(catalog.get(extensions_key), objects) {
        Some(Object::Dict(dict)) => dict.clone(),
        _ => Dict::new(),
    };
    let ours = declaration(names);
    let entry = match resolved(extensions.get(prefix), objects) {
        Some(Object::Dict(theirs)) if states(theirs, &ours) => Object::Dict(theirs.clone()),
        Some(theirs @ Object::Dict(_)) => Object::Array(vec![theirs.clone(), Object::Dict(ours)]),
        Some(Object::Array(theirs)) => {
            let mut all = theirs.clone();
            let mut stated = theirs.iter().filter_map(Object::as_dict);
            if !stated.any(|theirs| states(theirs, &ours)) {
                all.push(Object::Dict(ours));
            }
            Object::Array(all)
        }
        _ => Object::Dict(ours),
    };
    extensions.insert(prefix, entry);
    out.insert(extensions_key, Object::Dict(extensions));
    match raised_to(&out, BASE, objects, names) {
        Some(raised) => raised,
        None => out,
    }
}

/// `catalog` with its `/Version` that of a document of `version`, where it says an earlier one
/// (7.7.2); `None` where it does not, and where it says none.
pub(crate) fn raised_to(
    catalog: &Dict,
    version: (u8, u8),
    objects: &ObjectSet,
    names: &NameTable,
) -> Option<Dict> {
    let key = names.intern(b"Version");
    let Some(Object::Name(stated)) = resolved(catalog.get(key), objects) else {
        return None;
    };
    let stated = names.bytes(*stated)?;
    let stated = crate::outline::version_number(std::str::from_utf8(&stated).ok()?)?;
    if stated >= (u32::from(version.0), u32::from(version.1)) {
        return None;
    }
    let mut out = catalog.clone();
    out.insert(key, named(version, names));
    Some(out)
}

/// The extension's own dictionary (7.12.2).
fn declaration(names: &NameTable) -> Dict {
    let mut dict = Dict::new();
    dict.insert(names.intern(b"BaseVersion"), named(BASE, names));
    dict.insert(names.intern(b"ExtensionLevel"), Object::Int(LEVEL));
    dict.insert(
        names.intern(b"ExtensionRevision"),
        Object::String(PdfString::literal(REVISION.to_vec())),
    );
    dict
}

/// Whether `dict` says everything `declaration` does.
fn states(dict: &Dict, declaration: &Dict) -> bool {
    declaration
        .iter()
        .all(|(key, ours)| match (ours, dict.get(*key)) {
            // A string is its bytes, however it was spelled.
            (Object::String(ours), Some(Object::String(theirs))) => ours.bytes == theirs.bytes,
            (ours, theirs) => Some(ours) == theirs,
        })
}

/// `version` as the name a dictionary states it with.
fn named((major, minor): (u8, u8), names: &NameTable) -> Object {
    Object::Name(names.intern(format!("{major}.{minor}").as_bytes()))
}

/// `object`, or the one it refers to.
fn resolved<'a>(object: Option<&'a Object>, objects: &'a ObjectSet) -> Option<&'a Object> {
    match object? {
        Object::Ref(r) => match objects.get(r.num)? {
            Written::Object(object) => Some(object),
            Written::Stream(_) => None,
        },
        direct => Some(direct),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;
    use crate::write::{rewrite, rewrite_sealed, Passes, StreamData, StreamRoles};
    use crate::CosDocument;

    /// A dictionary of `entries`, their keys spelled out.
    fn dict(names: &NameTable, entries: &[(&str, Object)]) -> Dict {
        let mut dict = Dict::new();
        for (key, value) in entries {
            dict.insert(names.intern(key.as_bytes()), value.clone());
        }
        dict
    }

    fn name(names: &NameTable, text: &str) -> Object {
        Object::Name(names.intern(text.as_bytes()))
    }

    /// The declaration as the extension's specification prints it, its
    /// revision a string spelled as `revision` makes one.
    fn printed(names: &NameTable, revision: fn(Vec<u8>) -> PdfString) -> Object {
        Object::Dict(dict(
            names,
            &[
                ("BaseVersion", name(names, "2.0")),
                ("ExtensionLevel", Object::Int(1)),
                (
                    "ExtensionRevision",
                    Object::String(revision(b"2026".to_vec())),
                ),
            ],
        ))
    }

    /// The `/Extensions` a catalog holding `given` under that key has once the
    /// extension is declared in it.
    fn extensions(names: &NameTable, given: Option<Object>, objects: &ObjectSet) -> Object {
        let mut catalog = dict(names, &[("Type", name(names, "Catalog"))]);
        if let Some(given) = given {
            catalog.insert(names.intern(b"Extensions"), given);
        }
        declared(&catalog, objects, names)
            .get(names.intern(b"Extensions"))
            .cloned()
            .expect("the catalog declares its extensions")
    }

    /// **The extension is declared as its specification prints the entry**,
    /// beside whatever another developer declared, and once: a document that
    /// declares it already is left as it is.
    #[test]
    fn the_declaration_joins_what_the_document_says() {
        let names = NameTable::new();
        let none = ObjectSet::new();
        let ours = printed(&names, PdfString::literal);
        let alone = Object::Dict(dict(&names, &[("PDFa", ours.clone())]));
        assert_eq!(extensions(&names, None, &none), alone);
        // An `/Extensions` that is no dictionary declares nothing.
        assert_eq!(extensions(&names, Some(Object::Int(3)), &none), alone);

        let esic = Object::Dict(dict(
            &names,
            &[
                ("BaseVersion", name(&names, "1.7")),
                ("ExtensionLevel", Object::Int(5)),
            ],
        ));
        let theirs = Object::Dict(dict(&names, &[("ESIC", esic.clone())]));
        assert_eq!(
            extensions(&names, Some(theirs), &none),
            Object::Dict(dict(
                &names,
                &[("ESIC", esic.clone()), ("PDFa", ours.clone())]
            )),
            "another developer's entry stays"
        );

        // Declared already, with a revision spelled as a hexadecimal string
        // and a `/URL` this writer adds none of.
        let mut already = printed(&names, PdfString::hex);
        if let Object::Dict(dict) = &mut already {
            dict.insert(
                names.intern(b"URL"),
                Object::String(PdfString::literal(b"https://example.com".to_vec())),
            );
        }
        let stated = Object::Dict(dict(&names, &[("PDFa", already)]));
        assert_eq!(extensions(&names, Some(stated.clone()), &none), stated);
    }

    /// Several extensions under one prefix are an array of their
    /// dictionaries, each once.
    #[test]
    fn a_prefix_with_another_extension_names_both() {
        let names = NameTable::new();
        let none = ObjectSet::new();
        let ours = printed(&names, PdfString::literal);
        let other = Object::Dict(dict(
            &names,
            &[
                ("BaseVersion", name(&names, "2.0")),
                ("ExtensionLevel", Object::Int(2)),
            ],
        ));
        let under = |entry: Object| Object::Dict(dict(&names, &[("PDFa", entry)]));
        let both = under(Object::Array(vec![other.clone(), ours.clone()]));
        assert_eq!(
            extensions(&names, Some(under(other.clone())), &none),
            both,
            "one dictionary becomes an array of two"
        );
        assert_eq!(
            extensions(
                &names,
                Some(under(Object::Array(vec![other.clone()]))),
                &none
            ),
            both,
            "an array takes one more"
        );
        assert_eq!(extensions(&names, Some(both.clone()), &none), both);
    }

    /// 7.12.1: the dictionary is a direct object of the catalog, so one
    /// written as an object of its own is brought in, and so is a prefix's.
    #[test]
    fn an_indirect_declaration_is_brought_into_the_catalog() {
        let names = NameTable::new();
        let ours = printed(&names, PdfString::literal);
        let other = Object::Dict(dict(
            &names,
            &[
                ("BaseVersion", name(&names, "2.0")),
                ("ExtensionLevel", Object::Int(2)),
            ],
        ));
        let mut objects = ObjectSet::new();
        objects.insert(
            7,
            Object::Dict(dict(&names, &[("PDFa", Object::Ref(ObjRef::new(8, 0)))])),
        );
        objects.insert(8, other.clone());
        assert_eq!(
            extensions(&names, Some(Object::Ref(ObjRef::new(7, 0))), &objects),
            Object::Dict(dict(&names, &[("PDFa", Object::Array(vec![other, ours]))]))
        );
    }

    /// 7.12.3: the version an extension extends is no later than the
    /// catalog's `/Version` where it states one, so an earlier one is raised,
    /// a later one stays, and a catalog that states none states none.
    #[test]
    fn the_catalogs_version_is_no_earlier_than_the_extensions() {
        let names = NameTable::new();
        let mut objects = ObjectSet::new();
        objects.insert(9, name(&names, "1.4"));
        let version = |given: Option<Object>| {
            let mut catalog = Dict::new();
            if let Some(given) = given {
                catalog.insert(names.intern(b"Version"), given);
            }
            declared(&catalog, &objects, &names)
                .get(names.intern(b"Version"))
                .cloned()
        };
        assert_eq!(version(None), None);
        for (given, stated) in [
            ("1.4", "2.0"),
            ("1.10", "2.0"),
            ("2.0", "2.0"),
            ("2.1", "2.1"),
            // No version at all, which no reader takes one from.
            ("second", "second"),
        ] {
            assert_eq!(
                version(Some(name(&names, given))),
                Some(name(&names, stated)),
                "{given}"
            );
        }
        assert_eq!(
            version(Some(Object::Ref(ObjRef::new(9, 0)))),
            Some(name(&names, "2.0")),
            "a version of its own object is read through its reference"
        );
    }

    /// One page's worth of text in a stream, and a catalog where `catalog`
    /// puts it.
    fn document(names: &NameTable, catalog: Catalog) -> (ObjectSet, Dict) {
        let mut objects = ObjectSet::new();
        let root = dict(names, &[("Type", name(names, "Catalog"))]);
        let mut trailer = Dict::new();
        match catalog {
            Catalog::Numbered(num) => {
                objects.insert(num, Object::Dict(root));
                trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(num, 0)));
            }
            Catalog::InTrailer => {
                trailer.insert(Name::ROOT, Object::Dict(root));
            }
        }
        objects.insert_stream(
            2,
            StreamData {
                dict: Dict::new(),
                data: b"0 0 m 100 100 l S ".repeat(40),
            },
        );
        objects.insert(3, Object::Int(3));
        (objects, trailer)
    }

    fn brotli(version: (u8, u8)) -> WriteOptions {
        WriteOptions {
            version,
            compress: true,
            coding: StreamCoding::Brotli(BrotliLevel::Ratio),
            ..WriteOptions::default()
        }
    }

    /// The filter `doc`'s object 2 is stored through.
    fn filter(doc: &CosDocument) -> Option<Vec<u8>> {
        let stream = doc.get(ObjRef::new(2, 0)).expect("the stream");
        let filter = stream.as_dict()?.get_name(Name::FILTER)?;
        doc.name_bytes(filter).map(|bytes| bytes.to_vec())
    }

    /// **A coded stream's document says so, and at every offset.** The header
    /// is written before it is known that anything was coded, so it is
    /// written again where the version it stated is too early, and everything
    /// after it moves where the two are of different lengths: `1.10` is a
    /// byte longer than `2.0`, and `1.255` two.
    #[test]
    fn a_coded_stream_raises_the_header_and_leaves_every_offset_right() {
        for version in [(1, 0), (1, 7), (1, 10), (1, 255), (2, 0), (2, 1), (10, 0)] {
            let names = NameTable::new();
            let (objects, trailer) = document(&names, Catalog::Numbered(1));
            let bytes = rewrite(&objects, &trailer, &brotli(version), &names);
            let label = format!("coded with Brotli, asked for {version:?}");
            let doc = crate::written_support::authored(&label, &bytes);
            let (major, minor) = version.max((2, 0));
            assert!(
                bytes.starts_with(format!("%PDF-{major}.{minor}\n%").as_bytes()),
                "{label}"
            );
            assert_eq!(filter(&doc).as_deref(), Some(&b"BrotliDecode"[..]));
            assert_eq!(
                doc.stream_decoded(ObjRef::new(2, 0)).ok(),
                Some(b"0 0 m 100 100 l S ".repeat(40))
            );
            let catalog = doc.get(ObjRef::new(1, 0)).expect("the catalog");
            let key = doc.names_table().lookup(b"Extensions");
            let declared = catalog.as_dict().zip(key);
            assert!(
                declared.is_some_and(|(catalog, key)| catalog.contains_key(key)),
                "{label}"
            );
        }
    }

    /// A write that finds nothing worth coding uses no extension and declares
    /// none: the version stays the one asked for, and every object is the
    /// bytes a write with Flate gives it, the catalog the last of them.
    #[test]
    fn a_document_with_nothing_coded_declares_nothing() {
        let names = NameTable::new();
        let (mut objects, trailer) = document(&names, Catalog::Numbered(1));
        objects.insert_stream(
            2,
            StreamData {
                dict: Dict::new(),
                data: b"q Q".to_vec(),
            },
        );
        let bytes = rewrite(&objects, &trailer, &brotli((1, 4)), &names);
        let doc = crate::written_support::authored("three bytes, coded with nothing", &bytes);
        assert_eq!(filter(&doc), None);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert_eq!(doc.names_table().lookup(b"Extensions"), None);

        let flate = WriteOptions {
            coding: StreamCoding::Flate,
            ..brotli((1, 4))
        };
        let plain = rewrite(&objects, &trailer, &flate, &names);
        let written = |bytes: &[u8]| -> Vec<String> {
            let text = String::from_utf8_lossy(bytes);
            let end = text.find("xref").expect("a classic table");
            let body = text[..end].splitn(3, '\n').last().expect("the objects");
            body.split_inclusive("endobj\n")
                .map(str::to_string)
                .collect()
        };
        let mut first = written(&plain);
        first.rotate_left(1);
        assert_eq!(written(&bytes), first);
    }

    /// **A stream coded before the rewrite has it declared too.** A rewrite
    /// that compresses nothing carries the stream through as it is, and the
    /// document it writes uses the extension all the same: whether the filter
    /// is named alone, in a chain, or by an object of its own.
    #[test]
    fn a_carried_stream_is_declared_whatever_the_rewrite_codes_with() {
        let data = b"0 0 m 100 100 l S ".repeat(40);
        let packed = tinker_pdf_filters::brotli_compress(&data, BrotliLevel::Ratio);
        for shape in ["alone", "in a chain", "of its own", "a chain of its own"] {
            let names = NameTable::new();
            let (mut objects, trailer) = document(&names, Catalog::Numbered(1));
            let filter = name(&names, "BrotliDecode");
            let chain = Object::Array(vec![filter.clone()]);
            let stated = match shape {
                "alone" => filter,
                "in a chain" => chain,
                "of its own" => {
                    objects.insert(5, filter);
                    Object::Ref(ObjRef::new(5, 0))
                }
                _ => {
                    objects.insert(5, chain);
                    Object::Ref(ObjRef::new(5, 0))
                }
            };
            for num in [2, 4] {
                let dict = dict(&names, &[("Filter", stated.clone())]);
                objects.insert_stream(
                    num,
                    StreamData {
                        dict,
                        data: packed.clone(),
                    },
                );
            }
            let bytes = rewrite(&objects, &trailer, &WriteOptions::default(), &names);
            let label = format!("a Brotli stream carried through, its filter {shape}");
            let doc = crate::written_support::authored(&label, &bytes);
            assert!(bytes.starts_with(b"%PDF-2.0\n"), "{label}");
            assert!(doc.names_table().lookup(b"Extensions").is_some(), "{label}");
            assert_eq!(
                doc.stream_decoded(ObjRef::new(4, 0)).ok(),
                Some(data.clone()),
                "{label}"
            );
        }
    }

    /// **A write that undoes filters declares the extension for a stream that
    /// keeps its own**, whether there was no room to undo it or it is of a role
    /// the write is not of; and for none where each is undone.
    #[test]
    fn a_stream_that_keeps_its_filter_is_declared() {
        let data = b"0 0 m 100 100 l S ".repeat(40);
        let packed = tinker_pdf_filters::brotli_compress(&data, BrotliLevel::Ratio);
        let none = crate::limits::MAX_UNDONE_BYTES;
        for (roles, undone, stays) in [
            (StreamRoles::ALL, 0, false),
            (StreamRoles::ALL, none, true),
            (StreamRoles::FONTS, 0, true),
        ] {
            let options = WriteOptions {
                undo_filters: true,
                roles,
                ..WriteOptions::default()
            };
            let names = NameTable::new();
            let (mut objects, trailer) = document(&names, Catalog::Numbered(1));
            let dict = dict(&names, &[("Filter", name(&names, "BrotliDecode"))]);
            let data = packed.clone();
            objects.insert_stream(2, StreamData { dict, data });
            let passes = Passes {
                undone,
                ..Passes::default()
            };
            let bytes = rewrite_sealed(&objects, &trailer, &options, &names, None, passes);
            let label = format!("undone of {roles:?}, {undone} bytes of the room taken");
            let doc = crate::written_support::authored(&label, &bytes);
            assert_eq!(filter(&doc).is_some(), stays, "{label}");
            let is_declared = doc.names_table().lookup(b"Extensions").is_some();
            assert_eq!(is_declared, stays, "{label}: it is declared");
            assert_eq!(bytes.starts_with(b"%PDF-2.0\n"), stays, "{label}");
        }
    }

    /// A trailer that holds the catalog itself declares the extension there,
    /// and a document with no catalog at all is coded with Flate: there is
    /// nowhere to declare anything.
    #[test]
    fn a_catalog_in_the_trailer_declares_and_a_missing_one_takes_flate() {
        let names = NameTable::new();
        let (objects, trailer) = document(&names, Catalog::InTrailer);
        let options = brotli((1, 7));
        let coding = |options: &WriteOptions, trailer: &Dict| {
            let codings = Codings::of(options, &objects, trailer, &names);
            codings.coder.map(|coder| coder.coding)
        };
        assert_eq!(
            coding(&options, &trailer),
            Some(StreamCoding::Brotli(BrotliLevel::Ratio))
        );
        let bytes = rewrite(&objects, &trailer, &options, &names);
        assert!(bytes.starts_with(b"%PDF-2.0\n"));
        let text = String::from_utf8_lossy(&bytes);
        let at = text.rfind("trailer").expect("a classic trailer");
        assert!(text[at..].contains("/ExtensionRevision (2026)"));

        for root in [None, Some(Object::Ref(ObjRef::new(3, 0)))] {
            let mut trailer = Dict::new();
            if let Some(root) = root {
                trailer.insert(Name::ROOT, root);
            }
            assert_eq!(coding(&options, &trailer), Some(StreamCoding::Flate));
            let bytes = rewrite(&objects, &trailer, &options, &names);
            assert!(bytes.starts_with(b"%PDF-1.7\n"));
            assert!(!String::from_utf8_lossy(&bytes).contains("BrotliDecode"));
        }
        let kept = WriteOptions {
            compress: false,
            ..options
        };
        assert_eq!(coding(&kept, &trailer), None);
    }
}

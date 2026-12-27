//! Streams whose bytes are in another file (7.3.8.2), and taking those bytes
//! into this one.

use std::collections::BTreeMap;

use super::DocumentEditor;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::write::StreamData;

/// Why [`DocumentEditor::internalise_stream`] leaves a stream as it is.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, InternaliseError};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // The content of the page is in the document already.
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let content = editor.page_contents(page)[0];
/// assert_eq!(editor.check_internalise(content), Err(InternaliseError::NotExternal));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InternaliseError {
    /// The object is no stream whose bytes are in another file.
    ///
    /// Remedy: none is needed: the stream's bytes are in the document already,
    /// or it is no stream.
    NotExternal,
    /// Its `/FFilter` has a `/Crypt` filter other than `/Identity` (7.4.10): the
    /// file is ciphertext under one of the document's crypt filters, which what is
    /// written here need not be.
    ///
    /// Remedy: decrypt the file with what encrypted it, and write the stream
    /// anew with `DocumentEditor::put_stream`.
    Encrypted,
}

impl core::fmt::Display for InternaliseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            InternaliseError::NotExternal => "the stream's bytes are in no other file",
            InternaliseError::Encrypted => "the stream's file is encrypted",
        })
    }
}

impl std::error::Error for InternaliseError {}

/// A stream's `/Filter` and `/DecodeParms`, where it states each.
type Coded = (Option<Object>, Option<Object>);

impl DocumentEditor {
    /// The streams whose bytes are in other files, by number: with `reached`, those
    /// something reaches from the trailer, which are what a save that collects
    /// garbage writes, and otherwise every one there is.
    ///
    /// A cross-reference stream or an object stream is not among them, whatever it
    /// says: it is how the file was written, and a save writes its own.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, Object, PdfString, StreamData,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let page = editor.page_ref(0).ok_or("no page")?;
    /// # let name = Object::String(PdfString::literal(b"page.txt".to_vec()));
    /// # let dict = Dict::from_entries([(editor.intern(b"F"), name)]);
    /// # editor.put_stream(editor.page_contents(page)[0], StreamData { dict, data: vec![] });
    /// # let read = |name: &[u8]| (name == b"page.txt").then(|| b"0 0 100 50 re f".to_vec());
    /// // Every file the document draws from is asked for by its name, and taken in.
    /// for stream in editor.external_streams(true) {
    ///     editor.check_internalise(stream)?;
    ///     let file = editor.external_specification(stream);
    ///     let name = file.as_ref().and_then(|file| file.as_string()).ok_or("no plain name")?;
    ///     let data = read(&name.bytes).ok_or("no such file")?;
    ///     editor.internalise_stream(stream, data)?;
    /// }
    /// assert!(editor.external_streams(true).is_empty());
    /// let content = editor.page_contents(page)[0];
    /// assert_eq!(editor.stream_bytes(content).as_deref(), Some(&b"0 0 100 50 re f"[..]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn external_streams(&self, reached: bool) -> Vec<ObjRef> {
        let reached = reached.then(|| self.reached(&Resolve::trailer(self), &BTreeMap::new()));
        let numbers = self.object_numbers().into_iter();
        numbers
            .filter(|num| reached.as_ref().is_none_or(|live| live.contains(num)))
            .map(|num| ObjRef::new(num, 0))
            .filter(|r| self.external_specification(*r).is_some())
            .collect()
    }

    /// The file specification of the file that has the bytes of the stream `r`, as
    /// its `/F` states it; `None` where `r` is no stream, or one with bytes of its
    /// own.
    #[must_use]
    pub fn external_specification(&self, r: ObjRef) -> Option<Object> {
        if !self.is_stream(r) {
            return None;
        }
        let object = Resolve::get(self, r).ok()?;
        let dict = object.as_dict()?;
        if self.is_container(dict) {
            return None;
        }
        self.stated(dict, self.intern(b"F"))
    }

    /// Whether [`DocumentEditor::internalise_stream`] writes the stream `r`, which a
    /// caller asks before it asks anyone for the file.
    ///
    /// # Errors
    ///
    /// [`InternaliseError`], as that says it.
    pub fn check_internalise(&self, r: ObjRef) -> Result<(), InternaliseError> {
        self.internalised(r).map(drop)
    }

    /// Writes the stream `r` with `data` for its bytes: those of the file its `/F`
    /// names, as that file has them, still coded as its `/FFilter` says.
    ///
    /// `/FFilter` and `/FDecodeParms` become its `/Filter` and `/DecodeParms`, `/F`
    /// goes, and so does what was said of the bytes between its keywords, which
    /// nothing read. A `/Crypt` filter that is `/Identity`, which says a file is not
    /// encrypted, goes with them: what is written here is encrypted as the rest of
    /// what a save writes is.
    ///
    /// # Errors
    ///
    /// [`InternaliseError`], and then nothing was written.
    pub fn internalise_stream(&mut self, r: ObjRef, data: Vec<u8>) -> Result<(), InternaliseError> {
        let _entry = self.enter("internalise_stream");
        let dict = self.internalised(r)?;
        self.put_stream_stated(r, StreamData { dict, data });
        Ok(())
    }

    /// The dictionary of the external stream `r` once its bytes are its own.
    fn internalised(&self, r: ObjRef) -> Result<Dict, InternaliseError> {
        self.external_specification(r)
            .ok_or(InternaliseError::NotExternal)?;
        let object = Resolve::get(self, r).map_err(|_| InternaliseError::NotExternal)?;
        let external = object.as_dict().ok_or(InternaliseError::NotExternal)?;
        let [filter, parameters] = [&b"FFilter"[..], b"FDecodeParms"].map(|key| self.intern(key));
        let (filters, parameters_of) = self.without_identity((
            self.stated(external, filter),
            self.stated(external, parameters),
        ))?;
        // What says how the bytes between the keywords are written (Table 5) goes
        // with them, `/DP` being how some writers spell `/DecodeParms`.
        let [file, short] = [&b"F"[..], b"DP"].map(|key| self.intern(key));
        let here = [Name::LENGTH, Name::FILTER, Name::DECODE_PARMS, short];
        let there = [file, filter, parameters];
        let stays = external
            .iter()
            .filter(|(key, _)| !here.contains(key) && !there.contains(key));
        let mut dict: Dict = stays.cloned().collect();
        for (key, value) in [(Name::FILTER, filters), (Name::DECODE_PARMS, parameters_of)] {
            if let Some(value) = value {
                dict.insert(key, value);
            }
        }
        Ok(dict)
    }

    /// The value of `key` in `dict` as it stands there, where it is not null.
    fn stated(&self, dict: &Dict, key: Name) -> Option<Object> {
        let value = dict.get(key)?;
        (!self.resolve(value).is_null()).then(|| value.clone())
    }

    /// `coded` without a `/Crypt` that is `/Identity`: as it stands where it has
    /// none.
    fn without_identity(&self, coded: Coded) -> Result<Coded, InternaliseError> {
        let listed = |value: &Option<Object>| -> Vec<Object> {
            let value = value.as_ref().map(|value| self.resolve(value));
            match value.as_deref() {
                Some(Object::Array(items)) => items.clone(),
                Some(one) => vec![one.clone()],
                None => Vec::new(),
            }
        };
        let [crypt, name, identity] =
            [&b"Crypt"[..], b"Name", b"Identity"].map(|name| self.intern(name));
        let is_crypt = |filter: &Object| self.resolve(filter).as_name() == Some(crypt);
        let chain = listed(&coded.0);
        if !chain.iter().any(is_crypt) {
            return Ok(coded);
        }
        let with = listed(&coded.1)
            .into_iter()
            .chain(core::iter::repeat(Object::Null));
        let (mut filters, mut parameters) = (Vec::new(), Vec::new());
        for (filter, with) in chain.into_iter().zip(with) {
            if !is_crypt(&filter) {
                filters.push(filter);
                parameters.push(with);
                continue;
            }
            // Table 14: a `/Crypt` that names no filter is `/Identity`.
            let with = self.resolve(&with);
            let named = with.as_dict().map(|with| self.resolve_key(with, name));
            let named = named.and_then(|named| named.as_name());
            if named.is_some_and(|named| named != identity) {
                return Err(InternaliseError::Encrypted);
            }
        }
        if parameters.iter().all(Object::is_null) {
            parameters.clear();
        }
        let list = |items: Vec<Object>| (!items.is_empty()).then_some(Object::Array(items));
        Ok((list(filters), list(parameters)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;
    use crate::write::WriteOptions;
    use crate::written_support::rewritten;

    /// A document whose catalog names each of `streams`, given as the entries of
    /// its dictionary, from object 2 on; each has a decoy for its bytes.
    fn editor(streams: &[&str]) -> DocumentEditor {
        let list: Vec<String> = (0..streams.len())
            .map(|at| format!("{} 0 R", at + 2))
            .collect();
        let mut file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Streams [{}] >>\nendobj\n",
            list.join(" ")
        );
        for (at, entries) in streams.iter().enumerate() {
            file.push_str(&format!(
                "{} 0 obj\n<< {entries} /Length 5 >>\nstream\ndecoy\nendstream\nendobj\n",
                at + 2
            ));
        }
        file.push_str("trailer\n<< /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(file.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
    }

    /// What `editor` writes of the object `number`, on one line.
    fn written(editor: &DocumentEditor, number: u32) -> String {
        let bytes = editor.save(&WriteOptions::default());
        rewritten("streams taken in", editor.doc.bytes(), &bytes);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let from = text
            .find(&format!("\n{number} 0 obj"))
            .expect("it is written")
            + 1;
        let to = from + text[from..].find("endobj").expect("and ends");
        text[from..to]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The file's filters become the stream's own, as the stream states them, and
    /// nothing is left of `/F`, of the decoy or of what coded it.
    #[test]
    fn a_streams_file_becomes_its_bytes() {
        let mut editor = editor(&[
            "/F (a) /FFilter /FlateDecode /FDecodeParms << /Predictor 12 >> /Kept 0.12345678 \
             /Filter /LZWDecode /DecodeParms << /EarlyChange 0 >> /DP null",
            "/F (a) /Filter [/ASCIIHexDecode /FlateDecode]",
            "/F (a) /FFilter null",
            "/Kept true /FFilter /FlateDecode",
        ]);
        let external = [2, 3, 4].map(|num| ObjRef::new(num, 0));
        assert_eq!(editor.external_streams(false), external);
        for r in external {
            editor
                .internalise_stream(r, b"file".to_vec())
                .expect("written");
        }
        assert_eq!(
            written(&editor, 2),
            "2 0 obj <</Kept 0.12345678/Filter /FlateDecode/DecodeParms <</Predictor 12>>\
             /Length 4>> stream file endstream"
        );
        for plain in [3, 4] {
            assert_eq!(
                written(&editor, plain),
                format!("{plain} 0 obj <</Length 4>> stream file endstream")
            );
        }
        // A stream of its own bytes is none of these, whatever keys it has.
        let own = ObjRef::new(5, 0);
        assert_eq!(
            editor.check_internalise(own),
            Err(InternaliseError::NotExternal)
        );
        assert_eq!(
            editor.internalise_stream(own, Vec::new()),
            Err(InternaliseError::NotExternal)
        );
        assert!(written(&editor, 5).contains("decoy"));
        assert_eq!(editor.external_streams(false), []);
    }

    /// 7.4.10: `/Identity` says that a file is not encrypted, and is not written
    /// into a file whose streams are; any other says that it is.
    #[test]
    fn an_identity_crypt_goes_and_any_other_is_a_refusal() {
        let mut editor = editor(&[
            "/F (a) /FFilter /Crypt",
            "/F (a) /FFilter [/Crypt /FlateDecode] /FDecodeParms [null << /Predictor 12 >>]",
            "/F (a) /FFilter [/FlateDecode /Crypt] /FDecodeParms [null << /Name /Identity >>]",
            "/F (a) /FFilter [/Crypt /FlateDecode] /FDecodeParms [<< /Name /StdCF >> null]",
        ]);
        // Two rows of one byte, each under the filter type its predictor reads.
        let file = tinker_pdf_filters::zlib_compress(&[0, b'a', 2, b'b']);
        for r in [2, 3, 4].map(|num| ObjRef::new(num, 0)) {
            editor.check_internalise(r).expect("not encrypted");
            editor.internalise_stream(r, file.clone()).expect("written");
        }
        for (number, filters) in [
            (2, ""),
            (3, "/Filter [/FlateDecode]/DecodeParms [<</Predictor 12>>]"),
            (4, "/Filter [/FlateDecode]"),
        ] {
            let held = format!("{number} 0 obj <<{filters}/Length {}>> stream ", file.len());
            assert!(
                written(&editor, number).starts_with(&held),
                "{held}: {}",
                written(&editor, number)
            );
        }
        let encrypted = ObjRef::new(5, 0);
        assert_eq!(
            editor.check_internalise(encrypted),
            Err(InternaliseError::Encrypted)
        );
        assert_eq!(
            editor.internalise_stream(encrypted, b"file".to_vec()),
            Err(InternaliseError::Encrypted)
        );
        assert_eq!(editor.external_streams(true), [encrypted]);
    }

    /// What no reader follows is no external stream: the containers a file was
    /// written in, an object that is a dictionary and one nothing reaches.
    #[test]
    fn only_a_stream_of_the_document_is_external() {
        let mut editor = editor(&["/Type /ObjStm /F (a)", "/Type /XRef /F (a)", "/F (a)"]);
        let stray = editor.allocate();
        editor.put_stream(
            stray,
            StreamData {
                dict: [(editor.intern(b"F"), Object::Int(1))]
                    .into_iter()
                    .collect(),
                data: Vec::new(),
            },
        );
        let named = ObjRef::new(4, 0);
        assert_eq!(editor.external_streams(true), [named]);
        assert_eq!(editor.external_streams(false), [named, stray]);
        assert_eq!(editor.external_specification(ObjRef::new(1, 0)), None);
    }
}

//! What an FDF file holds beside the names and the values of its fields, and the objects of
//! it (12.7.7.2): what a submission of a form sends (12.7.5.2), and what a whole file says
//! ([`FdfFile`](super::FdfFile)), that [`FormData`](super::FormData) has no place for.
//!
//! What is of a document is copied, with all that it reaches, each object once.

use std::collections::{BTreeMap, HashMap};

use tinker_pdf_cos::edit::byte_file_name;
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{
    encode_text_string, limits, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object, PdfString,
    Resolve, StreamObj,
};

use super::write_string;

/// The number of the first object after the catalogue, which is the first of them.
const FIRST: u32 = 2;

/// What is written of an object that is copied, which is given the number that it has in the
/// file; `None` where that is what it is.
type Take<'t> = dyn FnMut(u32, &Object) -> Option<Object> + 't;

/// What an FDF file says that no [`FormData`](super::FormData) holds.
#[derive(Default)]
pub(crate) struct Beside {
    /// The entry that a field has for its value, where that is none that a `FieldValue`
    /// says, by the field's place among them all.
    pub(crate) fields: BTreeMap<usize, Vec<u8>>,
    /// The entries that a field has beside its value, by the same place.
    pub(super) said: BTreeMap<usize, Vec<u8>>,
    /// The entries of what is none of the fields, by its name: one that some are beneath, or
    /// one of which no value is said.
    pub(super) others: Vec<(String, Vec<u8>)>,
    /// The entry `/F` of the FDF dictionary, where the name that the data has for its source is
    /// not all that is said of that.
    pub(super) source: Option<Vec<u8>>,
    /// Entries of the FDF dictionary (Table 243).
    pub(crate) entries: Vec<u8>,
    /// Whether those are pages among them.
    pub(super) has_pages: bool,
    /// The version that all of this is of, where it is later than the header's (Table 242).
    version: Option<(u8, u8)>,
    /// What stands in each object, from [`FIRST`].
    objects: Vec<Vec<u8>>,
    /// The objects of a document that have a copy here, by where that is held and their numbers
    /// there: whoever writes holds it until all is written.
    copies: HashMap<(*const CosDocument, u32), u32>,
    /// How many bytes the objects may be, where that is not left to what is copied: any number
    /// of streams of one file may have the same bytes.
    most: Option<usize>,
    held: usize,
}

impl Beside {
    /// What may hold no more than `most` bytes of objects, and copies none once it has them.
    pub(crate) fn within(most: usize) -> Beside {
        Beside {
            most: Some(most),
            ..Beside::default()
        }
    }

    /// Whether there was more to copy than it may hold.
    pub(crate) fn is_over(&self) -> bool {
        self.most.is_some_and(|most| self.held > most)
    }

    /// Says that what is held here is of a version up to `version`.
    pub(crate) fn is_of(&mut self, version: (u8, u8)) {
        self.version = self.version.max(Some(version));
    }

    /// A number for an object that is put there later.
    fn next(&mut self) -> u32 {
        let number = FIRST + self.objects.len() as u32;
        self.objects.push(Vec::new());
        number
    }

    /// The number of what `own`, an object of the document that `editor` has, is to be here; or,
    /// where there is none, of an object that is only here. Whoever asks for it puts it there.
    pub(crate) fn number_for(&mut self, editor: &DocumentEditor, own: Option<ObjRef>) -> u32 {
        let own = own.map(|own| (std::ptr::from_ref(editor.document()), own.num));
        let known = own.and_then(|own| self.copies.get(&own).copied());
        known.unwrap_or_else(|| {
            let number = self.next();
            self.copies.extend(own.map(|own| (own, number)));
            number
        })
    }

    pub(crate) fn put(&mut self, number: u32, object: Vec<u8>) {
        if let Some(place) = self.objects.get_mut((number - FIRST) as usize) {
            self.held = self.held.saturating_add(object.len());
            *place = object;
        }
    }

    /// Adds `object`, in the syntax of the file; its number.
    pub(super) fn object(&mut self, object: Vec<u8>) -> u32 {
        let number = self.next();
        self.put(number, object);
        number
    }

    /// Adds a stream of `data`, whose dictionary has `entries` beside its length; its number.
    pub(crate) fn stream(&mut self, entries: &str, data: &[u8]) -> u32 {
        let mut object = format!("<< {entries}/Length {} >>", data.len()).into_bytes();
        write_data(&mut object, data);
        self.object(object)
    }

    /// Adds a file specification of `path` that has the file with it, whose type and contents
    /// these are: an object of its own, as Table 44 has one; its number.
    pub(crate) fn file(&mut self, path: &str, media_type: &str, data: &[u8]) -> u32 {
        let file = self.contents(media_type, data);
        let mut object = b"<< ".to_vec();
        write_names(&mut object, path);
        object.extend_from_slice(format!(" /EF << /F {file} 0 R /UF {file} 0 R >> >>").as_bytes());
        // `/UF`.
        self.is_of((1, 7));
        self.object(object)
    }

    /// Adds the stream of a file that is within, whose type and contents these are (7.11.4); its
    /// number.
    pub(super) fn contents(&mut self, media_type: &str, data: &[u8]) -> u32 {
        // 7.3.5: a solidus is written by its number in a name.
        let media_type = media_type.replace('/', "#2F");
        let size = data.len();
        let entries =
            format!("/Type /EmbeddedFile /Subtype /{media_type} /Params << /Size {size} >> ");
        self.stream(&entries, data)
    }

    /// `value`, one of the document that `editor` has, in the syntax of the file, with a copy
    /// of every object that it reaches.
    ///
    /// A page, the page tree and the catalogue have none, and null stands where one is
    /// named: nothing that a field is sent with is drawn with them, and any of them would
    /// bring the whole of the document along.
    pub(crate) fn copied(&mut self, editor: &DocumentEditor, value: &Object) -> Vec<u8> {
        self.copied_as(editor, value, &mut |_, _| None)
    }

    /// [`Beside::copied`] of what `take` has of each object that `value` reaches.
    pub(crate) fn copied_as(
        &mut self,
        editor: &DocumentEditor,
        value: &Object,
        take: &mut Take<'_>,
    ) -> Vec<u8> {
        self.is_of(editor.text_version());
        self.copy_with(editor, value, take)
    }

    /// [`Beside::copied`], of whichever version it is.
    pub(super) fn copy_of(&mut self, editor: &DocumentEditor, value: &Object) -> Vec<u8> {
        self.copy_with(editor, value, &mut |_, _| None)
    }

    fn copy_with(
        &mut self,
        editor: &DocumentEditor,
        value: &Object,
        take: &mut Take<'_>,
    ) -> Vec<u8> {
        let of = std::ptr::from_ref(editor.document());
        let names = editor.document().names_table();
        let mut open = Vec::new();
        let mut said = Vec::new();
        write_object(&mut said, &self.renumbered(of, value, &mut open, 0), names);
        while let Some((from, to)) = open.pop() {
            if self.is_over() {
                break;
            }
            let object = Resolve::get(editor, from).ok();
            let taken = object.as_ref().and_then(|object| take(to, object));
            let mut copy = Vec::new();
            match taken.as_ref().or(object.as_deref()) {
                // One that the editor wrote is had as its dictionary.
                Some(Object::Stream(StreamObj { dict, .. }) | Object::Dict(dict))
                    if editor.is_stream(from) =>
                {
                    let data = editor.stored_data(from).ok().flatten().unwrap_or_default();
                    // Never the number of an object that has it (12.7.7.1).
                    let mut dict = dict.clone();
                    dict.insert(Name::LENGTH, Object::Int(data.len() as i64));
                    let dict = self.renumbered_dict(of, &dict, &mut open, 0);
                    write_object(&mut copy, &Object::Dict(dict), names);
                    write_data(&mut copy, &data);
                }
                Some(object) if !is_of_pages(editor, object) => {
                    let object = self.renumbered(of, object, &mut open, 0);
                    write_object(&mut copy, &object, names);
                }
                _ => copy.extend_from_slice(b"null"),
            }
            self.put(to, copy);
        }
        said
    }

    /// `value`, one of the document that is held at `of`, with the numbers that the objects it
    /// names have here; those named for the first time are put in `open`, by both of their
    /// numbers.
    fn renumbered(
        &mut self,
        of: *const CosDocument,
        value: &Object,
        open: &mut Vec<(ObjRef, u32)>,
        depth: u32,
    ) -> Object {
        if depth > limits::MAX_NEST_DEPTH {
            return Object::Null;
        }
        match value {
            Object::Ref(from) => {
                let known = self.copies.get(&(of, from.num)).copied();
                let number = known.unwrap_or_else(|| {
                    let number = self.next();
                    self.copies.insert((of, from.num), number);
                    open.push((*from, number));
                    number
                });
                Object::Ref(ObjRef::new(number, 0))
            }
            Object::Array(items) => {
                let items = items.iter();
                let items = items.map(|item| self.renumbered(of, item, open, depth + 1));
                Object::Array(items.collect())
            }
            Object::Dict(dict) => Object::Dict(self.renumbered_dict(of, dict, open, depth)),
            other => other.clone(),
        }
    }

    fn renumbered_dict(
        &mut self,
        of: *const CosDocument,
        dict: &Dict,
        open: &mut Vec<(ObjRef, u32)>,
        depth: u32,
    ) -> Dict {
        let mut copy = Dict::with_capacity(dict.len());
        for (key, value) in dict.iter() {
            copy.insert(*key, self.renumbered(of, value, open, depth + 1));
        }
        copy
    }

    /// The file whose catalogue has `fdf` for its FDF dictionary.
    pub(super) fn into_file(self, fdf: &[u8]) -> Vec<u8> {
        let mut catalogue = b"<< ".to_vec();
        if let Some((major, minor)) = self.version {
            catalogue.extend_from_slice(format!("/Version /{major}.{minor} ").as_bytes());
        }
        catalogue.extend_from_slice(b"/FDF ");
        catalogue.extend_from_slice(fdf);
        catalogue.extend_from_slice(b" >>");

        // 12.7.7.2.2: the header names FDF, and the second line's four bytes
        // above 127 are 7.5.2's advice to transfer software, as for a PDF.
        let mut out = b"%FDF-1.2\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut table = String::from("0000000000 65535 f \n");
        let mut size = 1;
        for object in std::iter::once(&catalogue).chain(&self.objects) {
            table.push_str(&format!("{:010} 00000 n \n", out.len()));
            out.extend_from_slice(format!("{size} 0 obj\n").as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
            size += 1;
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {size}\n{table}").as_bytes());
        let root = "/Root 1 0 R >>\nstartxref\n";
        let trailer = format!("trailer\n<< /Size {size} {root}{xref}\n%%EOF\n");
        out.extend_from_slice(trailer.as_bytes());
        out
    }
}

/// What makes the dictionary before it a stream's.
fn write_data(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(b"\nstream\n");
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
}

/// The entries by which a file specification names the file at `path` (7.11.3, Table 44).
pub(crate) fn write_names(out: &mut Vec<u8>, path: &str) {
    let plain = PdfString::literal(byte_file_name(path));
    out.extend_from_slice(b"/Type /Filespec /F ");
    write_string(out, &plain);
    out.extend_from_slice(b" /UF ");
    write_string(out, &encode_text_string(path, (1, 7)));
}

/// Whether `object` is a page, a node of the page tree or the catalogue.
fn is_of_pages(editor: &DocumentEditor, object: &Object) -> bool {
    let kind = object
        .as_dict()
        .map(|dict| Resolve::resolve_key(editor, dict, Name::TYPE));
    let kind = kind.and_then(|kind| editor.document().name_bytes(kind.as_name()?));
    matches!(kind.as_deref(), Some(b"Page" | b"Pages" | b"Catalog"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tinker_pdf_cos::write::StreamData;
    use tinker_pdf_cos::{CosDocument, WarningKind};

    use super::*;

    /// A copy has all that it is made of, each object once however often it is named and by
    /// itself too, but for what is of the pages; and is what 12.7.7.1 asks of a file: objects
    /// of generation 0, whose streams say their lengths themselves.
    #[test]
    fn what_is_copied_is_whole_and_there_once() {
        let file = b"%PDF-1.6\n\
            1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>\nendobj\n\
            4 3 obj\n<< /Length 5 0 R /Self 4 3 R /All [6 0 R 3 0 R 9 0 R] >>\nstream\n\
            a look\nendstream\nendobj\n\
            5 0 obj\n6\nendobj\n\
            6 0 obj\n<< /Of 4 3 R /Is [(text) <</Deep 6 0 R>>] >>\nendobj\n\
            trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n";
        let document = CosDocument::open(file.to_vec()).expect("the document opens");
        let mut editor = DocumentEditor::new(Arc::new(document));
        let mut beside = Beside::default();
        let named = Object::Ref(ObjRef::new(4, 3));
        assert_eq!(beside.copied(&editor, &named), b"2 0 R");
        assert_eq!(beside.copied(&editor, &named), b"2 0 R");
        assert_eq!(beside.objects.len(), 4);
        // What an editor has changed is copied as it has it.
        let added = editor.allocate();
        editor.put(added, Object::Int(7));
        let list = Object::Array(vec![Object::Ref(added), Object::Ref(ObjRef::new(6, 0))]);
        let list = String::from_utf8(beside.copied(&editor, &list)).expect("ASCII");
        beside.entries = format!(" /Annots {list}").into_bytes();
        assert_eq!(list, "[6 0 R 3 0 R]");

        let fdf = CosDocument::open(beside.into_file(b"<< /Fields [] >>")).expect("it opens");
        // The header of a PDF is all that it lacks of one.
        let told: Vec<_> = fdf.warnings().iter().map(|it| it.kind).collect();
        assert_eq!(told, [WarningKind::HeaderMissing]);
        let said = |number| {
            let object = fdf.get(ObjRef::new(number, 0)).expect("an object");
            let mut said = Vec::new();
            write_object(&mut said, &object, fdf.names_table());
            String::from_utf8(said).expect("ASCII")
        };
        assert_eq!(said(1), "<</Version /1.6/FDF <</Fields []>>>>");
        assert_eq!(said(2), "<</Length 6/Self 2 0 R/All [3 0 R 4 0 R 5 0 R]>>");
        assert_eq!(said(3), "<</Of 2 0 R/Is [(text) <</Deep 3 0 R>>]>>");
        assert_eq!((said(4), said(5)), ("null".to_owned(), "null".to_owned()));
        assert_eq!(said(6), "7");
        let data = fdf.stream_raw(ObjRef::new(2, 0)).expect("its data");
        assert_eq!(data, b"a look");
    }

    /// A stream that the editor wrote, which it hands back as a dictionary, is copied with its
    /// data as one of the file is, and nothing is of one that it deleted.
    #[test]
    fn a_stream_that_the_editor_wrote_is_copied_with_its_data() {
        let file = b"%PDF-1.6\n1 0 obj\n<< /Type /Catalog >>\nendobj\n\
            2 0 obj\n<< /Length 3 /Is /Old >>\nstream\nold\nendstream\nendobj\n\
            3 0 obj\n<< /Length 4 >>\nstream\ngone\nendstream\nendobj\n\
            trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n";
        let document = CosDocument::open(file.to_vec()).expect("the document opens");
        let mut editor = DocumentEditor::new(Arc::new(document));
        let [changed, gone] = [2, 3].map(|number| ObjRef::new(number, 0));
        let made = editor.allocate();
        for (at, data) in [(changed, b"new".to_vec()), (made, b"made".to_vec())] {
            let mut dict = Dict::new();
            dict.insert(editor.intern(b"Of"), Object::Ref(made));
            editor.put_stream(at, StreamData { dict, data });
        }
        editor.delete(gone);
        let list = Object::Array([changed, made, gone].map(Object::Ref).to_vec());
        let mut beside = Beside::default();
        assert_eq!(beside.copied(&editor, &list), b"[2 0 R 3 0 R 4 0 R]");
        let fdf = CosDocument::open(beside.into_file(b"<< >>")).expect("it opens");
        let of = fdf.intern(b"Of");
        for (number, data) in [(2, b"new".as_slice()), (3, b"made")] {
            let at = ObjRef::new(number, 0);
            assert_eq!(fdf.stream_raw(at).as_deref(), Ok(data));
            let stream = fdf.get(at).expect("an object");
            let dict = stream.as_dict().expect("a dictionary");
            assert_eq!(dict.get_ref(of), Some(ObjRef::new(3, 0)));
            assert_eq!(dict.get_int(Name::LENGTH), Some(data.len() as i64));
        }
        let gone = fdf.get(ObjRef::new(4, 0)).expect("an object");
        assert!(gone.is_null());
    }
}

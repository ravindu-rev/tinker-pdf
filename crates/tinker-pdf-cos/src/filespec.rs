//! What a file specification names (7.11): a URL, or a path as 7.11.2 writes one
//! for every platform. The copy of the file it may hold itself is
//! [`embedded_stream`](crate::embedded::embedded_stream)'s to find.
//!
//! Naming a file is all this does. Nothing here opens one, and what a path or a
//! URL comes to is for whoever is asked for the file to say: both are a
//! document's own words, and neither is checked beyond its grammar.
//!
//! Feature documentation: `docs/features/writing.md`.

use crate::embedded::file_name;
use crate::object::Object;
use crate::resolve::Resolve;
use crate::text_string::decode_text_string;

/// What a file specification names.
///
/// What a specification of a file has whoever is asked for it look for:
///
/// ```
/// # use tinker_pdf_cos::{parse_object_at, CosDocument, DocumentBuilder, WarningSink};
/// use tinker_pdf_cos::filespec::{named_file, FilePath, NamedFile};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let doc = CosDocument::open(builder.finish())?;
/// # let object =
/// #     |text: &[u8]| parse_object_at(text, 0, doc.names_table(), &mut WarningSink::new()).object;
/// let address = object(b"<< /FS /URL /F (https://example.org/data.fdf) >>");
/// let path = object(b"<< /F (data/orders.fdf) >>");
/// let said = [address, path].map(|file| match named_file(&doc, &file) {
///     Some(NamedFile::Url(url)) => format!("from the network: {url}"),
///     Some(NamedFile::Path(FilePath { names, .. })) => format!("beside it: {}", names.join("/")),
///     _ => "nothing".to_string(),
/// });
/// assert_eq!(said[0], "from the network: https://example.org/data.fdf");
/// assert_eq!(said[1], "beside it: data/orders.fdf");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NamedFile {
    /// A URL: the `/F` of a specification whose `/FS` is `/URL` (7.11.5).
    Url(String),
    /// A path.
    Path(FilePath),
}

/// A file specification string, taken apart as 7.11.2.1 says.
///
/// A path from the root of a file system, and one from the folder above the document's, with
/// a solidus that is part of a name:
///
/// ```
/// use tinker_pdf_cos::filespec::FilePath;
///
/// let sums = FilePath::parse("/accounts/sums.xls");
/// assert!(sums.absolute);
/// assert_eq!(sums.names, ["accounts", "sums.xls"]);
///
/// let mut half = FilePath::parse("../part 1\\/2.pdf");
/// assert!(!half.absolute);
/// assert_eq!(half.names.pop().as_deref(), Some("part 1/2.pdf"));
/// assert_eq!(half.names, [".."]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePath {
    /// Whether it begins with a SOLIDUS: it is from the root of a file system,
    /// and otherwise from where the document's own file lies (7.11.2.2).
    pub absolute: bool,
    /// Its components, the file's last and the folders to it before, each
    /// without the REVERSE SOLIDUS that says a SOLIDUS belongs to it. `..` is
    /// the folder above, and any may be empty.
    pub names: Vec<String>,
}

impl FilePath {
    /// Takes `text` apart.
    #[must_use]
    pub fn parse(text: &str) -> FilePath {
        let rest = text.strip_prefix('/');
        let mut names = Vec::new();
        let mut name = String::new();
        let mut chars = rest.unwrap_or(text).chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if chars.peek() == Some(&'/') => {
                    name.push('/');
                    chars.next();
                }
                '/' => names.push(core::mem::take(&mut name)),
                other => name.push(other),
            }
        }
        names.push(name);
        FilePath {
            absolute: rest.is_some(),
            names,
        }
    }
}

/// What `specification` names: a string (7.11.2) or a dictionary (7.11.3), or a
/// reference to one.
///
/// A dictionary in the file system of URLs names the URL its `/F` is, and one
/// that says no file system the path that the first of
/// [`crate::embedded::FILE_KEYS`] it has is. `None` for anything else: an object
/// that is no specification, one that names nothing, and one in a file system PDF
/// does not define, whose entries only that system reads.
#[must_use]
pub fn named_file<R: Resolve + ?Sized>(doc: &R, specification: &Object) -> Option<NamedFile> {
    let path = |text: &str| Some(NamedFile::Path(FilePath::parse(text)));
    let object = doc.resolve(specification);
    let dict = match object.as_ref() {
        Object::String(text) => return path(&decode_text_string(&text.bytes)),
        Object::Dict(dict) => dict,
        _ => return None,
    };
    let system = doc.resolve_key(dict, doc.intern(b"FS"));
    match system.as_ref() {
        Object::Null => path(&file_name(doc, dict)?),
        system => {
            let system = system.as_name().and_then(|name| doc.name_bytes(name))?;
            if system.as_ref() != b"URL" {
                return None;
            }
            let url = doc.resolve_key(dict, doc.intern(b"F"));
            Some(NamedFile::Url(match url.as_string() {
                Some(url) => decode_text_string(&url.bytes),
                None => file_name(doc, dict)?,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;
    use crate::object::ObjRef;

    fn path(absolute: bool, names: &[&str]) -> NamedFile {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        NamedFile::Path(FilePath { absolute, names })
    }

    /// 7.11.2.1's grammar: a SOLIDUS separates, one after a REVERSE SOLIDUS is
    /// part of a name, and a REVERSE SOLIDUS before anything else is itself.
    #[test]
    fn a_path_comes_apart_at_its_separators() {
        for (text, absolute, names) in [
            ("a.bin", false, &["a.bin"][..]),
            ("ArtFiles/Figure1.pdf", false, &["ArtFiles", "Figure1.pdf"]),
            ("../a//b", false, &["..", "a", "", "b"]),
            ("/c/a.bin", true, &["c", "a.bin"]),
            ("/", true, &[""]),
            ("", false, &[""]),
            (r"in\/out", false, &["in/out"]),
            (r"a\b\/c/d\", false, &[r"a\b/c", r"d\"]),
        ] {
            let parsed = FilePath::parse(text);
            assert_eq!(NamedFile::Path(parsed), path(absolute, names), "{text}");
        }
    }

    /// A string, a dictionary's Unicode name before its other ones, a URL, and what
    /// names nothing.
    #[test]
    fn a_specification_names_one_file() {
        let file = b"%PDF-1.7\n\
            1 0 obj\n[(a.bin) << /F (b.bin) /UF <FEFF0062003F> >> << /DOS (C.BIN) >> \
            << /FS /URL /F (https://example.com/a) /UF (no) >> << /FS /URL >> \
            << /FS /Archive /F (a) >> << >> /a 3 null 4 0 R 9 0 R]\nendobj\n\
            4 0 obj\n(/d/a.bin)\nendobj\n\
            trailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(&file[..]).expect("it opens");
        let list = doc.get(ObjRef::new(1, 0)).expect("read");
        let named: Vec<Option<NamedFile>> = list
            .as_array()
            .expect("an array")
            .iter()
            .map(|specification| named_file(&doc, specification))
            .collect();
        assert_eq!(
            named,
            [
                Some(path(false, &["a.bin"])),
                Some(path(false, &["b?"])),
                Some(path(false, &["C.BIN"])),
                Some(NamedFile::Url("https://example.com/a".to_owned())),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(path(true, &["d", "a.bin"])),
                None,
            ]
        );
    }
}

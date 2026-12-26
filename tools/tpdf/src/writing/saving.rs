//! `linearize`, and the flags that say how a file is written rather than what is
//! in it, which `linearize` and `clean` take: what its streams are coded in, how
//! its objects are spelled, and what becomes of its metadata and its identifier;
//! and `clean`, whose files are not laid out for their first page, which of its
//! objects lie together in streams.
//!
//! The facade does all of it: each flag is one field of [`WriteOptions`], by the
//! names that field's values have there, and with none of them a file is written
//! as every other command writes one. What this adds is that a flag which would
//! say nothing — how hard to look where nothing is compressed — is refused, and
//! so is a document that has no first page to lay a file out for.

use std::sync::Arc;

use tinker_pdf::write::save;
use tinker_pdf::{
    BrotliLevel, DeflateLevel, Document, FileIdentifier, ObjectSyntax, SliceSource, StreamCoding,
    StreamRoles, WriteOptions,
};

use super::furniture::read;
use super::{
    check, needs_out, only_input, open_input, pages, rewrite, save_options, takes, write_saved,
};
use crate::Options;

/// The flags that say how a file is written.
pub(super) const WRITTEN: [&str; 11] = [
    "--decompress",
    "--compress",
    "--coding",
    "--effort",
    "--streams",
    "--syntax",
    "--original-numbers",
    "--ascii",
    "--no-newline-before-endstream",
    "--keep-metadata",
    "--identifier",
];

/// The flags that say which objects lie together in object streams, of which a file
/// that is laid out for its first page has none.
pub(super) const PACKED: [&str; 2] = ["--object-streams", "--keep-object-streams"];

/// The flags that say how a file is written, as they were given.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Saving {
    /// `--decompress`: the filters the streams came with undone.
    decompress: bool,
    /// `--compress`: every stream compressed that has no filter.
    compress: bool,
    /// `--coding flate|brotli`, of `--compress`.
    coding: Option<Coding>,
    /// `--effort fast|ratio|dense`, of `--compress`.
    effort: Option<Effort>,
    /// `--streams LIST`: the streams that those four are of.
    roles: Option<StreamRoles>,
    /// `--syntax plain|pretty|compact|line`.
    syntax: ObjectSyntax,
    /// `--original-numbers`: each object followed by what it was.
    original_numbers: bool,
    /// `--ascii`: the file as text.
    ascii: bool,
    /// `--no-newline-before-endstream`: the data of a stream ended by that word alone.
    runs_on: bool,
    /// `--keep-metadata`: the metadata as it came.
    keep_metadata: bool,
    /// `--identifier revised|kept|regenerated|static`.
    identifier: FileIdentifier,
    /// `--object-streams`: every object that can be packed into one.
    object_streams: bool,
    /// `--keep-object-streams`: those that came in one in it again.
    keep_object_streams: bool,
}

/// What streams are compressed in: [`StreamCoding`] without the effort of it, which a
/// flag of its own says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coding {
    Flate,
    Brotli,
}

/// How hard either coding looks for what it has written before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effort {
    Fast,
    Ratio,
    Dense,
}

impl Saving {
    /// Reads `flag` if it is one of these, `value` being what gives the argument after
    /// it. Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--decompress" => self.decompress = true,
            "--compress" => self.compress = true,
            "--coding" => {
                let coding = |raw: &str| match raw {
                    "flate" => Some(Coding::Flate),
                    "brotli" => Some(Coding::Brotli),
                    _ => None,
                };
                self.coding = Some(read(flag, &value()?, "`flate` or `brotli`", coding)?);
            }
            "--effort" => {
                let effort = |raw: &str| match raw {
                    "fast" => Some(Effort::Fast),
                    "ratio" => Some(Effort::Ratio),
                    "dense" => Some(Effort::Dense),
                    _ => None,
                };
                let what = "`fast`, `ratio` or `dense`";
                self.effort = Some(read(flag, &value()?, what, effort)?);
            }
            "--streams" => {
                let what = "`fonts`, `images` or `others`, or several of them, `fonts,images`";
                self.roles = Some(read(flag, &value()?, what, roles)?);
            }
            "--syntax" => {
                let syntax = |raw: &str| match raw {
                    "plain" => Some(ObjectSyntax::Plain),
                    "pretty" => Some(ObjectSyntax::Pretty),
                    "compact" => Some(ObjectSyntax::Compact),
                    "line" => Some(ObjectSyntax::Line),
                    _ => None,
                };
                let what = "`plain`, `pretty`, `compact` or `line`";
                self.syntax = read(flag, &value()?, what, syntax)?;
            }
            "--original-numbers" => self.original_numbers = true,
            "--ascii" => self.ascii = true,
            "--no-newline-before-endstream" => self.runs_on = true,
            "--keep-metadata" => self.keep_metadata = true,
            "--identifier" => {
                let identifier = |raw: &str| match raw {
                    "revised" => Some(FileIdentifier::Revised),
                    "kept" => Some(FileIdentifier::Kept),
                    "regenerated" => Some(FileIdentifier::Regenerated),
                    "static" => Some(FileIdentifier::Static),
                    _ => None,
                };
                let what = "`revised`, `kept`, `regenerated` or `static`";
                self.identifier = read(flag, &value()?, what, identifier)?;
            }
            "--object-streams" => self.object_streams = true,
            "--keep-object-streams" => self.keep_object_streams = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The options that write a file as these flags say, and otherwise as every
    /// command writes one.
    pub(super) fn write(&self) -> Result<WriteOptions, String> {
        let of_what_is_compressed = [
            ("--coding", self.coding.is_some()),
            ("--effort", self.effort.is_some()),
        ];
        let given = of_what_is_compressed.iter().find(|(_, given)| *given);
        if let Some((flag, _)) = given.filter(|_| !self.compress) {
            return Err(format!("{flag} is for --compress"));
        }
        if self.roles.is_some() && !self.compress && !self.decompress {
            return Err("--streams is for --compress and --decompress".to_string());
        }
        let usual = rewrite();
        let (flate, brotli) = match self.effort {
            None => (usual.effort, BrotliLevel::Ratio),
            Some(Effort::Fast) => (DeflateLevel::Fast, BrotliLevel::Fast),
            Some(Effort::Ratio) => (DeflateLevel::Ratio, BrotliLevel::Ratio),
            Some(Effort::Dense) => (DeflateLevel::Dense, BrotliLevel::Dense),
        };
        Ok(WriteOptions {
            undo_filters: self.decompress,
            compress: self.compress,
            coding: match self.coding {
                None => usual.coding,
                Some(Coding::Flate) => StreamCoding::Flate,
                Some(Coding::Brotli) => StreamCoding::Brotli(brotli),
            },
            effort: flate,
            roles: self.roles.unwrap_or(usual.roles),
            syntax: self.syntax,
            original_numbers: self.original_numbers,
            armour: self.ascii,
            newline_before_endstream: !self.runs_on,
            verbatim_metadata: self.keep_metadata,
            identifier: self.identifier,
            object_streams: self.object_streams,
            keep_object_streams: self.keep_object_streams,
            ..usual
        })
    }
}

/// What `--streams` names: one kind of stream, or several with a comma between them.
fn roles(raw: &str) -> Option<StreamRoles> {
    let mut roles = StreamRoles {
        fonts: false,
        images: false,
        others: false,
    };
    for name in raw.split(',') {
        match name.trim() {
            "fonts" => roles.fonts = true,
            "images" => roles.images = true,
            "others" => roles.others = true,
            _ => return None,
        }
    }
    Some(roles)
}

/// `tpdf linearize <file.pdf> --out FILE`: the file laid out for its first page to
/// arrive first (Annex F), so that a reader that is sent it piece by piece shows that
/// page before it has the rest; and written as the flags of this module say.
///
/// A save drops the layout for a document it finds no first page in, and for one that
/// lists its pages again more often than it copies them. Here that is refused, since it
/// is all that was asked for.
pub(crate) fn linearize(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "linearize";
    takes(options, COMMAND, &WRITTEN)?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let write = WriteOptions {
        linearize: true,
        ..options.saving.write()?
    };
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "laying it out anew")?;

    let asked = save_options(options, write)?;
    let saved = save(&mut editor, &asked);
    if !is_linearized(&saved.bytes) {
        let why = match doc.page_count() {
            0 => "has no page that a file could be laid out for",
            _ => "has a page at more places than a file can be laid out for",
        };
        return Err(format!("{path} {why}"));
    }
    let count = doc.page_count();
    let mut lines = vec![format!(
        "  {path}: {} laid out, the first to arrive first",
        pages(count)
    )];
    lines.extend(write_saved(&asked, out, editor.page_refs().len(), &saved)?);
    Ok(lines)
}

/// Whether a reader that is sent `bytes` piece by piece opens them by their first page.
fn is_linearized(bytes: &[u8]) -> bool {
    Document::open_streaming(Arc::new(SliceSource::new(bytes)))
        .is_ok_and(|doc| doc.first_page_end().is_some())
}

#[cfg(test)]
mod tests {
    use super::super::clean;
    use super::super::tests::{fixture, held, parse, reopen, scratch, write};
    use super::*;
    use crate::source::FileSource;
    use crate::written_support::authored;
    use tinker_pdf::clean::CleanOptions;
    use tinker_pdf::write::{SaveOptions, Saved};
    use tinker_pdf::{DocumentBuilder, EmbeddedFile, ImageData, Name, Object};

    /// What a command is given and what that is of [`WriteOptions`], and whether any of
    /// the documents of [`sources`] is another file for it.
    type Asked = (&'static [&'static str], fn(&mut WriteOptions), bool);

    /// Every flag with each of its values.
    const ASKED: [Asked; 24] = [
        (&["--decompress"], |o| o.undo_filters = true, true),
        (&["--compress"], |o| o.compress = true, true),
        (
            &["--compress", "--decompress"],
            |o| (o.compress, o.undo_filters) = (true, true),
            true,
        ),
        (
            &["--compress", "--decompress", "--coding", "flate"],
            |o| (o.compress, o.undo_filters) = (true, true),
            true,
        ),
        (
            &["--compress", "--decompress", "--coding", "brotli"],
            |o| {
                (o.compress, o.undo_filters) = (true, true);
                o.coding = StreamCoding::Brotli(BrotliLevel::Ratio);
            },
            true,
        ),
        (
            &["--compress", "--coding", "brotli", "--effort", "fast"],
            |o| {
                (o.compress, o.effort) = (true, DeflateLevel::Fast);
                o.coding = StreamCoding::Brotli(BrotliLevel::Fast);
            },
            true,
        ),
        (
            &["--compress", "--effort", "fast"],
            |o| (o.compress, o.effort) = (true, DeflateLevel::Fast),
            true,
        ),
        (
            &["--compress", "--effort", "ratio"],
            |o| (o.compress, o.effort) = (true, DeflateLevel::Ratio),
            true,
        ),
        (
            &["--compress", "--effort", "dense"],
            |o| (o.compress, o.effort) = (true, DeflateLevel::Dense),
            true,
        ),
        (
            &["--decompress", "--streams", "images,fonts"],
            |o| {
                o.undo_filters = true;
                o.roles.others = false;
            },
            true,
        ),
        (
            &["--decompress", "--streams", "others"],
            |o| {
                o.undo_filters = true;
                (o.roles.fonts, o.roles.images) = (false, false);
            },
            true,
        ),
        (
            &["--syntax", "plain"],
            |o| o.syntax = ObjectSyntax::Plain,
            false,
        ),
        (
            &["--syntax", "pretty"],
            |o| o.syntax = ObjectSyntax::Pretty,
            true,
        ),
        (
            &["--syntax", "compact"],
            |o| o.syntax = ObjectSyntax::Compact,
            true,
        ),
        (
            &["--syntax", "line"],
            |o| o.syntax = ObjectSyntax::Line,
            true,
        ),
        (&["--original-numbers"], |o| o.original_numbers = true, true),
        (&["--ascii"], |o| o.armour = true, true),
        (
            &["--no-newline-before-endstream"],
            |o| o.newline_before_endstream = false,
            true,
        ),
        (
            &["--keep-metadata", "--syntax", "plain"],
            |o| o.verbatim_metadata = true,
            true,
        ),
        (
            &["--keep-metadata", "--decompress", "--syntax", "pretty"],
            |o| {
                (o.verbatim_metadata, o.undo_filters) = (true, true);
                o.syntax = ObjectSyntax::Pretty;
            },
            true,
        ),
        (
            &["--identifier", "revised"],
            |o| o.identifier = FileIdentifier::Revised,
            false,
        ),
        (
            &["--identifier", "kept"],
            |o| o.identifier = FileIdentifier::Kept,
            true,
        ),
        (
            &["--identifier", "regenerated"],
            |o| o.identifier = FileIdentifier::Regenerated,
            true,
        ),
        (
            &["--identifier", "static"],
            |o| o.identifier = FileIdentifier::Static,
            true,
        ),
    ];

    /// The flags that `clean` has beside those, the same way.
    const ASKED_OF_CLEAN: [Asked; 3] = [
        (&["--object-streams"], |o| o.object_streams = true, true),
        (
            &["--keep-object-streams"],
            |o| o.keep_object_streams = true,
            true,
        ),
        (
            &["--keep-object-streams", "--object-streams", "--compress"],
            |o| (o.object_streams, o.keep_object_streams, o.compress) = (true, true, true),
            true,
        ),
    ];

    /// The committed documents, one of them written into object streams, and one made of
    /// another that has metadata of every kind, an identifier, an image and a file attached
    /// to it, with every stream compressed and every object spelled as this engine spells
    /// none.
    fn sources(dir: &str) -> Vec<String> {
        let names = [
            "simple-text.pdf",
            "outline-3level.pdf",
            "form-fields.pdf",
            "annotations.pdf",
        ];
        let mut sources = names.map(fixture).to_vec();
        let packed = WriteOptions {
            object_streams: true,
            ..rewrite()
        };
        let packed = facades(&sources[0], false, packed).bytes;
        authored("a text in object streams", &packed);
        sources.push(write(dir, "packed.pdf", &packed));
        let mut editor = reopen(&fixture("form-fields.pdf"), None).editor();
        let _ = editor.set_title("Of a form");
        assert!(editor.set_xmp_metadata(PACKET).is_some());
        let picture = editor.add_image(&ImageData::Gray8 {
            width: 64,
            height: 64,
            data: &[7; 64 * 64],
        });
        let picture = Object::Ref(picture.expect("an image"));
        let named = editor.add_resource(0, b"XObject", b"Im", picture);
        assert!(named.is_some());
        let notes = EmbeddedFile {
            name: "notes.txt".into(),
            filename: "notes.txt".into(),
            data: b"what was said, and ".repeat(40),
            ..EmbeddedFile::default()
        };
        assert!(editor.attach_file(&notes).is_ok());
        let options = SaveOptions {
            write: WriteOptions {
                compress: true,
                syntax: ObjectSyntax::Pretty,
                ..rewrite()
            },
            ..SaveOptions::default()
        };
        let described = save(&mut editor, &options).bytes;
        authored("a form with metadata, compressed", &described);
        sources.push(write(dir, "described.pdf", &described));
        sources
    }

    const PACKET: &[u8] = b"<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
        <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
        xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/></x:xmpmeta>\n\
        <?xpacket end=\"w\"?>";

    /// The facade's save of `source`, its content cleaned where `cleans`.
    fn facades(source: &str, cleans: bool, write: WriteOptions) -> Saved {
        let mut editor = reopen(source, None).editor();
        if cleans {
            tinker_pdf::clean::apply(&mut editor, &CleanOptions::default());
        }
        let options = SaveOptions {
            write,
            ..SaveOptions::default()
        };
        save(&mut editor, &options)
    }

    /// Whether the file at `path` is opened by its first page.
    fn opens_by_its_first_page(path: &str) -> bool {
        let file = FileSource::open(path).expect("the file");
        let doc = Document::open_streaming(Arc::new(file)).expect("it opens");
        doc.first_page_end().is_some()
    }

    /// **`linearize` and `clean` write the bytes the facade does with each option**: over
    /// the committed documents, every flag with every value it has is the field of
    /// [`WriteOptions`] it is named for, and no other; it makes another file of one that it
    /// has something to say of; and what `linearize` writes is opened by its first page.
    #[test]
    fn linearize_and_clean_write_the_bytes_the_facade_does_with_each_option() {
        let dir = scratch("saving");
        let out = format!("{dir}/out.pdf");
        let sources = sources(&dir);
        for cleans in [false, true] {
            let command = if cleans { clean } else { linearize };
            let usual = WriteOptions {
                linearize: !cleans,
                ..rewrite()
            };
            let plainly = sources.iter().map(|source| {
                let lines = command(&parse(&[source, "--out", &out])).expect("it is written");
                let bytes = std::fs::read(&out).expect("the output");
                assert!(
                    bytes == facades(source, cleans, usual.clone()).bytes,
                    "{source}"
                );
                assert!(!lines.iter().any(|line| line.contains("filters:")));
                assert_eq!(opens_by_its_first_page(&out), !cleans, "{source}");
                held("a file written anew", (source, None), &out, None);
                bytes
            });
            let plainly: Vec<Vec<u8>> = plainly.collect();
            let of_clean = ASKED_OF_CLEAN.into_iter().filter(|_| cleans);
            for (flags, set, says) in ASKED.into_iter().chain(of_clean) {
                let mut write = usual.clone();
                set(&mut write);
                let mut others = 0;
                for (source, plainly) in sources.iter().zip(&plainly) {
                    let what = format!("{source} {flags:?}, cleaned: {cleans}");
                    let args = [&[source.as_str(), "--out", &out], flags].concat();
                    let lines = command(&parse(&args)).expect(&what);
                    let bytes = std::fs::read(&out).expect("the output");
                    let facades = facades(source, cleans, write.clone());
                    assert!(bytes == facades.bytes, "{what}");
                    let undone = facades.filters.map(|report| report.kept.len());
                    let said = lines.iter().any(|line| line == "  filters: undone");
                    assert_eq!(said.then_some(0), undone, "{what}");
                    assert_eq!(opens_by_its_first_page(&out), !cleans, "{what}");
                    held(&what, (source, None), &out, None);
                    others += usize::from(bytes != *plainly);
                }
                assert_eq!(others > 0, says, "{flags:?}, cleaned: {cleans}");
            }
        }
    }

    /// **A stream that will not decode is written as it came, and named with the
    /// reason**, while the others have their filters undone.
    #[test]
    fn a_stream_that_keeps_its_filters_is_named() {
        let dir = scratch("saving-kept");
        let out = format!("{dir}/out.pdf");
        // A document whose streams are compressed, and one stream more by an update as
        // another writer may have written it, in a filter of that writer's own.
        let described = sources(&dir).pop().expect("the last of them");
        let doc = reopen(&described, None);
        let theirs = doc.editor().allocate();
        let root = doc.cos().trailer().get_ref(Name::ROOT).expect("a catalog");
        let mut bytes = std::fs::read(&described).expect("the document");
        let has = |bytes: &[u8], text: &[u8]| bytes.windows(text.len()).any(|at| at == text);
        assert!(has(&bytes, b"/FlateDecode"));
        let end = String::from_utf8_lossy(&bytes[bytes.len() - 40..]).into_owned();
        let before = end.lines().rev().nth(1).expect("where its table is");
        let (num, at) = (theirs.num, bytes.len());
        bytes.extend_from_slice(
            format!(
                "{num} 0 obj\n<</Length 14/Filter/TheirDecode>>\nstream\nwhat they made\n\
                 endstream\nendobj\n"
            )
            .as_bytes(),
        );
        let (table, size) = (bytes.len(), num + 1);
        bytes.extend_from_slice(
            format!(
                "xref\n{num} 1\n{at:010} 00000 n \ntrailer\n<</Root {root}/Size {size}\
                 /Prev {before}>>\nstartxref\n{table}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let source = write(&dir, "theirs.pdf", &bytes);
        for command in [linearize, clean] {
            let args = [&source, "--decompress", "--out", &out];
            let lines = command(&parse(&args)).expect("it is written");
            let filters: Vec<&String> = lines.iter().filter(|l| l.contains("filters:")).collect();
            assert_eq!(
                filters,
                [
                    "  filters: undone, but for those of 1 stream",
                    &format!(
                        "  filters: stream {theirs} keeps its filters: /TheirDecode is no filter \
                         known here"
                    ),
                ]
            );
            held("one stream kept", (&source, None), &out, None);
            let bytes = std::fs::read(&out).expect("the output");
            assert!(has(&bytes, b"/TheirDecode") && has(&bytes, b"what they made"));
            assert!(!has(&bytes, b"/FlateDecode"));
        }
    }

    /// **A document of a later version stays of it**, whichever command writes it: PDF 2.0's is
    /// not said to be 1.7's, which every command asks for.
    #[test]
    fn a_document_of_a_later_version_stays_of_it() {
        let dir = scratch("later-version");
        let out = format!("{dir}/out.pdf");
        for (version, says) in [((2, 0), "%PDF-2.0\n"), ((1, 5), "%PDF-1.7\n")] {
            let mut builder = DocumentBuilder::with_version(version.0, version.1);
            builder.add_page(100.0, 100.0, |page| page.fill_rect(1.0, 1.0, 9.0, 9.0, 0.5));
            let built = builder.finish();
            authored("a document of its version", &built);
            let source = write(&dir, "in.pdf", &built);
            for command in [linearize, clean] {
                command(&parse(&[&source, "--out", &out])).expect("it is written");
                held("a later version", (&source, None), &out, None);
                let bytes = std::fs::read(&out).expect("the output");
                assert!(bytes.starts_with(says.as_bytes()), "{version:?}");
            }
        }
    }

    /// **A flag that would say nothing is refused**: how to compress where nothing is,
    /// which streams where none is written another way, and a value a flag does not have.
    #[test]
    fn a_flag_that_would_say_nothing_is_refused() {
        let source = fixture("simple-text.pdf");
        for (flags, why) in [
            (&["--coding", "brotli"][..], "--coding is for --compress"),
            (&["--effort", "dense"], "--effort is for --compress"),
            (
                &["--decompress", "--effort", "dense"],
                "--effort is for --compress",
            ),
            (
                &["--streams", "fonts"],
                "--streams is for --compress and --decompress",
            ),
        ] {
            for command in [linearize, clean] {
                let args = [&[source.as_str(), "--out", "none.pdf"], flags].concat();
                assert_eq!(command(&parse(&args)).err().as_deref(), Some(why));
            }
        }
        for (flag, raw, what) in [
            ("--coding", "lzma", "`flate` or `brotli`"),
            ("--effort", "9", "`fast`, `ratio` or `dense`"),
            (
                "--streams",
                "fonts,faces",
                "`fonts`, `images` or `others`, or several of them, `fonts,images`",
            ),
            ("--syntax", "", "`plain`, `pretty`, `compact` or `line`"),
            (
                "--identifier",
                "none",
                "`revised`, `kept`, `regenerated` or `static`",
            ),
        ] {
            let args = [source.as_str(), flag, raw].map(str::to_string);
            let refused = Options::parse(&args).err();
            assert_eq!(refused, Some(format!("`{flag} {raw}` is not {what}")));
        }
        for name in ["rotate", "merge"] {
            let refused = takes(&parse(&[&source, "--compress"]), name, &[]);
            assert_eq!(refused, Err(format!("{name} takes no --compress")));
        }
        // A file laid out for its first page has no object streams.
        for flag in PACKED {
            let refused = linearize(&parse(&[&source, "--out", "none.pdf", flag]));
            assert_eq!(refused, Err(format!("linearize takes no {flag}")));
        }
    }

    /// **A document with no page is not linearized**, and no file is written that would
    /// not be what was asked for.
    #[test]
    fn a_document_with_no_page_is_not_linearized() {
        let dir = scratch("saving-no-page");
        let source = write(&dir, "none.pdf", &DocumentBuilder::new().finish());
        let out = format!("{dir}/out.pdf");
        assert_eq!(
            linearize(&parse(&[&source, "--out", &out])),
            Err(format!(
                "{source} has no page that a file could be laid out for"
            ))
        );
        assert!(!std::path::Path::new(&out).exists());
        clean(&parse(&[&source, "--out", &out])).expect("it is cleaned all the same");
    }
}

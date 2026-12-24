//! What [`WriteOptions`] has a save do with a document beside laying it out:
//! each option over every document the tree commits (`committed_support`), and
//! over the shapes none of them has.
//!
//! Whatever is asked, what is written is held strictly valid, and each page of
//! it draws the pixels and reads the text that the page drew and read before.

use tinker_pdf::write::{save, ContentPolicy, FontPolicy, SaveOptions};
use tinker_pdf::{
    BrotliLevel, Document, DocumentEditor, Encryption, ObjRef, Parallelism, StreamCoding,
    WriteMode, WriteOptions,
};

mod written_support;
use written_support::{authored, Key, Locked};

mod committed_support;
use committed_support::{committed, shown, shown_at, streams, Source, Stored};

/// [`SaveOptions`] that write by `write` and leave the fonts whole.
fn by(write: WriteOptions) -> SaveOptions {
    SaveOptions {
        write,
        fonts: FontPolicy::Keep,
        ..SaveOptions::default()
    }
}

impl Source {
    /// Saves `editor`'s document, which shows what this one does, by
    /// `options`, and holds what was written.
    #[track_caller]
    fn saved_from(
        &self,
        editor: &mut DocumentEditor,
        how: &str,
        options: &WriteOptions,
    ) -> (Vec<u8>, Document) {
        let bytes = save(editor, &by(options.clone())).bytes;
        let label = format!("{}, {how}", self.name);
        let encryption = options.encryption.as_ref();
        let written = match encryption.map(|encryption| &encryption.user_password) {
            Some(password) => {
                let key = Key::Password(password);
                let bytes = bytes.clone();
                self.written(&label, Locked { bytes, key })
            }
            None => self.written(&label, bytes.clone()),
        };
        // A JPEG drawn at less than half its size is decoded at a half of it,
        // a quarter or an eighth, which is another mean of its samples than
        // the page takes of them where they are all there is: a document with
        // one is compared at a size that asks for every sample.
        let is_jpeg = |stream: &Stored| stream.filters.iter().any(|name| name == "DCTDecode");
        if streams(&self.doc).values().any(is_jpeg) {
            let (is, was) = (shown_at(&written, 96.0), shown_at(&self.doc, 96.0));
            assert!(is == was, "{label}: its pages");
        } else {
            assert!(shown(&written) == self.pages, "{label}: its pages");
        }
        (bytes, written)
    }

    /// [`Source::saved_from`] of the document as it is.
    #[track_caller]
    fn saved(&self, how: &str, options: &WriteOptions) -> (Vec<u8>, Document) {
        self.saved_from(&mut self.doc.editor(), how, options)
    }
}

/// The filters undone.
fn undone() -> WriteOptions {
    WriteOptions {
        undo_filters: true,
        ..WriteOptions::default()
    }
}

/// `options`, the file text alone.
fn armoured(options: WriteOptions) -> WriteOptions {
    WriteOptions {
        armour: true,
        ..options
    }
}

/// The streams of `doc` that have a filter, but for the ones `allowed` names,
/// each as its number and its filters.
fn filtered(doc: &Document, allowed: &[&str]) -> Vec<(u32, Vec<String>)> {
    let streams = streams(doc).into_iter();
    let filters = streams.map(|(num, stream)| (num, stream.filters));
    filters
        .filter(|(_, filters)| !filters.iter().all(|name| allowed.contains(&name.as_str())))
        .collect()
}

/// Holds that `bytes`, which `doc` was read from, are ASCII text but for the
/// comment that says it is a binary file (7.5.2) and its metadata streams.
#[track_caller]
fn is_text(label: &str, bytes: &[u8], doc: &Document) {
    let mut lines = bytes.splitn(3, |byte| *byte == b'\n');
    let (header, comment) = (lines.next(), lines.next());
    assert!(header.is_some_and(<[u8]>::is_ascii), "{label}: its header");
    let is_high = |byte: &u8| *byte > 127;
    let has_comment =
        comment.is_some_and(|comment| comment.iter().filter(|b| is_high(b)).count() >= 4);
    assert!(has_comment, "{label}: it says that it is binary data");

    let mut rest = lines.next().expect("a body").to_vec();
    for (_, stream) in streams(doc) {
        if stream.kind.as_deref() == Some("Metadata") {
            let at = find(&rest, &stream.raw).expect("a metadata stream in the clear");
            rest.drain(at..at + stream.raw.len());
        }
    }
    let is_text = |byte: &u8| matches!(byte, b'\t' | b'\n' | b'\r' | b' '..=b'~');
    let other = rest.iter().position(|byte| !is_text(byte));
    let around = other.map(|at| &rest[at.saturating_sub(40)..(at + 20).min(rest.len())]);
    let around = around.map(String::from_utf8_lossy);
    assert_eq!(around, None, "{label}: a byte that is no text");
}

/// Where `needle` begins in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// **A document written with its filters undone has no filter in it, one
/// written as text is ASCII, and either is the document it was.** Every
/// committed document, by one option and by the other and by both at once.
#[test]
fn decompress_and_armour() {
    for name in committed() {
        let source = Source::open(&name);
        let (_, written) = source.saved("undone", &undone());
        assert_eq!(filtered(&written, &[]), [], "{name}, undone");

        let as_it_is = armoured(WriteOptions::default());
        let (bytes, written) = source.saved("as text", &as_it_is);
        is_text(&format!("{name}, as text"), &bytes, &written);

        let (bytes, written) = source.saved("undone, as text", &armoured(undone()));
        assert_eq!(
            filtered(&written, &["ASCIIHexDecode"]),
            [],
            "{name}, undone, as text"
        );
        is_text(&format!("{name}, undone, as text"), &bytes, &written);
    }
}

/// The options a file is sealed with, and what opens it.
const PASSWORD: &str = "reader";

fn sealed(options: WriteOptions) -> WriteOptions {
    WriteOptions {
        encryption: Some(Encryption {
            user_password: PASSWORD.to_string(),
            owner_password: "owner".to_string(),
            permissions: -1,
            entropy: [0x5A; 48],
        }),
        ..options
    }
}

/// The layouts a rewrite has.
fn layouts() -> [(&'static str, WriteOptions); 4] {
    let plain = WriteOptions::default;
    [
        ("plain", plain()),
        (
            "in object streams, each stream once, with nothing unreachable",
            WriteOptions {
                object_streams: true,
                garbage_collect: true,
                deduplicate_streams: true,
                ..plain()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..plain()
            },
        ),
        ("sealed", sealed(plain())),
    ]
}

/// The documents the shapes of a file are held over: a form, a book whose
/// images are deflated, one whose images are JPEGs, and a fixed document.
const SHAPED: [&str; 4] = [
    "testdata/form-fields.pdf",
    "crates/tinker-pdf/tests/epub/pandoc-plates.epub",
    "crates/tinker-pdf/tests/epub/kcc-fixed-layout.epub",
    "crates/tinker-pdf/tests/xps/wpf-three-pages.xps",
];

/// **Whatever the layout, and whatever the file came as**: compressed, in
/// object streams, linearized or sealed, every stream of it is written with no
/// filter, and as text; the containers and the cross-reference stream a save
/// adds have none either. A sealed file is no text and is not made one.
#[test]
fn every_layout_is_decompressed_and_armoured() {
    let compressed = |options: WriteOptions| WriteOptions {
        compress: true,
        ..options
    };
    for name in SHAPED {
        let source = Source::open(name);
        for (layout, options) in layouts() {
            let undo = WriteOptions {
                undo_filters: true,
                ..options.clone()
            };
            let (_, written) = source.saved(&format!("{layout}, undone"), &undo);
            assert_eq!(filtered(&written, &[]), [], "{name}, {layout}, undone");

            let how = format!("{layout}, as text");
            if options.encryption.is_some() {
                let is_same = save(&mut source.doc.editor(), &by(armoured(options.clone()))).bytes
                    == save(&mut source.doc.editor(), &by(options)).bytes;
                assert!(is_same, "{name}, {how}: what the cipher makes is no text");
            } else {
                let (bytes, written) = source.saved(&how, &armoured(options));
                is_text(&format!("{name}, {how}"), &bytes, &written);
            }
        }

        for (layout, options) in layouts() {
            let bytes = save(&mut source.doc.editor(), &by(compressed(options))).bytes;
            let doc = Document::open(bytes.clone()).expect("it opens");
            if doc.is_encrypted() {
                doc.authenticate(PASSWORD).expect("its password");
            }
            // This engine wrote it, as it wrote what a converted one is.
            let source = Source {
                name: format!("{name} written compressed, {layout}"),
                bytes,
                converted: true,
                pages: shown(&doc),
                doc,
            };
            let (_, written) = source.saved("undone", &undone());
            assert_eq!(filtered(&written, &[]), [], "{}, undone", source.name);
            let (bytes, written) = source.saved("as text", &armoured(undone()));
            is_text(&source.name, &bytes, &written);
        }
    }
}

/// **An update has undone, and as text, what it writes**, which is what was
/// edited: the file before it is what it was, an image it does not write is in
/// its codec still, and one that was put in is in none.
#[test]
fn an_update_is_decompressed_and_armoured_alone() {
    let source = Source::open("crates/tinker-pdf/tests/epub/kcc-fixed-layout.epub");
    let jpegs = |doc: &Document| -> Vec<u32> {
        let all = streams(doc).into_iter();
        all.filter(|(_, stream)| stream.filters == ["DCTDecode"])
            .map(|(num, _)| num)
            .collect()
    };
    let before = jpegs(&source.doc);
    let (first, rest) = before.split_first().expect("a JPEG");
    let mut editor = source.doc.editor();
    let first = ObjRef::new(*first, 0);
    let dict = editor
        .get(first)
        .and_then(|object| object.as_dict().cloned());
    assert!(editor.put_dict_stated(first, dict.expect("its dictionary")));

    let update = armoured(WriteOptions {
        mode: WriteMode::Incremental,
        ..undone()
    });
    let (bytes, written) = source.saved_from(&mut editor, "an update", &update);
    let section = bytes.strip_prefix(&source.bytes[..]);
    let section = section.expect("the file, and an update after it");
    let is_text = |byte: &u8| matches!(byte, b'\t' | b'\n' | b'\r' | b' '..=b'~');
    assert!(section.iter().all(is_text), "the update is text");
    assert_eq!(jpegs(&written), rest, "the images it does not write");
    let first = &streams(&written)[&first.num];
    assert_eq!(first.filters, ["ASCIIHexDecode"]);
}

/// **Threads change no byte** of a save that undoes filters.
#[test]
fn a_save_on_threads_is_decompressed_the_same() {
    for name in SHAPED {
        let source = Source::open(name);
        for (layout, options) in layouts() {
            for compress in [false, true] {
                let serial = WriteOptions {
                    undo_filters: true,
                    compress,
                    ..options.clone()
                };
                let threads = WriteOptions {
                    parallelism: Parallelism::Threads(4),
                    ..serial.clone()
                };
                let saved = |options| save(&mut source.doc.editor(), &by(options)).bytes;
                let what = format!("{name}, {layout}, compressed: {compress}");
                assert!(saved(threads) == saved(serial), "{what}");
            }
        }
    }
}

/// **The content pass measures what the save writes**
/// ([`tinker_pdf::MinifiedStream`]): of each stream it writes in fewer bytes,
/// `before` is what the same save writes of it without the pass, and `after`
/// what it writes with it, whatever the save does with the filters.
#[test]
fn content_is_measured_as_the_save_writes_it() {
    let name = "crates/tinker-pdf/tests/xps/wpf-three-pages.xps";
    let source = Source::open(name);
    let plain = WriteOptions::default;
    let compressed = WriteOptions {
        compress: true,
        ..plain()
    };
    let stored = save(&mut source.doc.editor(), &by(compressed.clone())).bytes;
    let stored = Document::open(stored).expect("it opens");
    for (what, write) in [
        ("as it is", plain()),
        ("compressed", compressed.clone()),
        ("undone", undone()),
        (
            "undone and compressed",
            WriteOptions {
                compress: true,
                ..undone()
            },
        ),
        (
            "undone and in Brotli",
            WriteOptions {
                coding: StreamCoding::Brotli(BrotliLevel::Ratio),
                compress: true,
                ..undone()
            },
        ),
    ] {
        for (of, doc) in [("plain", &source.doc), ("compressed", &stored)] {
            let what = format!("{of} content, {what}");
            let kept = save(&mut doc.editor(), &by(write.clone()));
            let minified = save(
                &mut doc.editor(),
                &SaveOptions {
                    content: ContentPolicy::Minify,
                    ..by(write.clone())
                },
            );
            let (before, after) = (
                streams(&authored(&what, kept.bytes)),
                streams(&authored(&format!("{what}, minified"), minified.bytes)),
            );
            let report = minified.content.report().expect("the pass ran");
            assert!(
                !report.minified.is_empty(),
                "{what}: there is some to write"
            );
            for done in &report.minified {
                let num = done.stream.num;
                let is = (before[&num].raw.len(), after[&num].raw.len());
                assert_eq!((done.before, done.after), is, "{what}, object {num}");
                assert!(done.after < done.before, "{what}, object {num}");
            }
        }
    }
}

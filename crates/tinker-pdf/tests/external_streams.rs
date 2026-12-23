//! **Streams whose bytes are in other files, taken in by a save**
//! (`SaveOptions::external`, ISO 32000-1 7.3.8.2).
//!
//! The claim is an equality with a file that needed no other: each document
//! here is written out twice by hand, once with its streams in other files and
//! once with the same bytes in their own places, and what a save makes of the
//! first draws as the second does and has the same streams.

mod cbz_support;
mod render_support;
mod written_support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cbz_support::{grey_jpeg, pdf, stream};
use render_support::{curvy_font, ink};
use tinker_pdf::write::{
    save, BilevelCodec, ContinuousCodec, ExternalFile, ExternalFiles, ExternalRefusal,
    ExternalReport, ExternalStreams, ImageCoding, ImagePolicy, ImageRecoding, SaveOptions, Saved,
    UntouchedImageReason,
};
use tinker_pdf::{
    Document, FontPolicy, HostRefusal, ObjRef, RenderOptions, ResourceName, ResourceProvider,
};
use tinker_pdf_cos::{Encryption, Name, Resolve, WriteMode, WriteOptions};
use tinker_pdf_filters::zlib_compress;
use written_support::rewritten;

// ---- helpers -----------------------------------------------------------------

/// A host that answers from what it holds, and remembers what it was asked.
#[derive(Default)]
struct Shelf {
    held: BTreeMap<ResourceName, Vec<u8>>,
    asked: Mutex<Vec<ResourceName>>,
}

impl Shelf {
    fn of(held: impl IntoIterator<Item = (ResourceName, Vec<u8>)>) -> Arc<Shelf> {
        Arc::new(Shelf {
            held: held.into_iter().collect(),
            asked: Mutex::default(),
        })
    }

    /// What it was asked for since the last time this was read, in order.
    fn asked(&self) -> Vec<String> {
        let mut asked = self.asked.lock().expect("nothing panics holding it");
        asked.drain(..).map(|name| name.to_string()).collect()
    }
}

impl ResourceProvider for Shelf {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        self.asked
            .lock()
            .expect("nothing panics holding it")
            .push(name.clone());
        self.held.get(name).cloned()
    }
}

fn beside(path: &str) -> ResourceName {
    ResourceName::Beside(path.to_owned())
}

/// A save that takes files from `files` and leaves everything else as it is.
fn taking(files: ExternalFiles) -> SaveOptions {
    SaveOptions {
        external: ExternalStreams::Internalise(files),
        fonts: FontPolicy::Keep,
        ..SaveOptions::default()
    }
}

/// `input` saved with its streams taken from `files`, and held to what a
/// rewrite of it may be.
#[track_caller]
fn saved_from(input: &[u8], files: ExternalFiles) -> (Vec<u8>, ExternalReport) {
    saved_with(input, &taking(files))
}

#[track_caller]
fn saved_with(input: &[u8], options: &SaveOptions) -> (Vec<u8>, ExternalReport) {
    let document = Document::open(input.to_vec()).expect("it opens");
    let Saved {
        bytes, external, ..
    } = save(&mut document.editor(), options);
    rewritten("a file with its streams taken in", input, &bytes);
    (bytes, external.expect("it was asked to take them in"))
}

/// The keys of 7.3.8.2 that say a stream is in another file, wherever a stream
/// of `document` has one.
fn external_keys(document: &Document) -> Vec<(u32, &'static str)> {
    let cos = document.cos();
    let mut found = Vec::new();
    for (number, _) in cos.xref().iter() {
        let object = cos.get(ObjRef::new(number, 0)).expect("read");
        let Some(stream) = object.as_stream() else {
            continue;
        };
        for key in ["F", "FFilter", "FDecodeParms"] {
            if stream.dict.contains_key(cos.intern(key.as_bytes())) {
                found.push((number, key));
            }
        }
    }
    found
}

/// The one page of `document`, drawn.
fn drawn(document: &Document) -> tinker_pdf::Bitmap {
    let page = document.page(0).expect("a page");
    page.render(&RenderOptions::default())
}

/// Every stream of the two, by number, is of the same bytes under the same
/// filters.
#[track_caller]
fn same_streams(one: &Document, twin: &Document) {
    let streams = |document: &Document| -> BTreeMap<u32, (Vec<u8>, Vec<u8>)> {
        let cos = document.cos();
        let numbers = cos.xref().iter().map(|(number, _)| ObjRef::new(number, 0));
        numbers
            .filter(|r| Resolve::is_stream(cos, *r))
            .map(|r| {
                let raw = cos.stream_raw(r).expect("its bytes");
                (r.num, (raw, cos.stream_decoded(r).expect("it decodes")))
            })
            .collect()
    };
    assert_eq!(streams(one), streams(twin));
}

// ---- the page ------------------------------------------------------------------

/// A page whose every stream may be written as one with bytes of its own or as
/// one in another file, by `write`: handed the object's number, its dictionary
/// without what says how it is coded, its filters and their parameters, and its
/// bytes.
fn page(write: impl Fn(usize, &str, &str, &[u8]) -> Vec<u8>) -> Vec<u8> {
    let content = concat!(
        "q 80 0 0 80 10 70 cm /Photo Do Q\n",
        "q 80 0 0 80 110 70 cm /Raw Do Q\n",
        "/Form Do\n",
        "BT /F1 30 Tf 10 15 Td (ABC) Tj ET\n",
    );
    // Ten pixels by ten in rows of a PNG's Sub filter.
    let rows: Vec<u8> = (0..10u8)
        .flat_map(|y| [1, 10 * y, 200, 90].into_iter().chain([7; 27]))
        .collect();
    let hex: String = zlib_compress(&rows)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let widths = ["600"; 3].join(" ");
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        concat!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] /Contents 4 0 R ",
            "/Resources << /XObject << /Photo 5 0 R /Raw 6 0 R /Form 7 0 R >> ",
            "/Font << /F1 8 0 R >> >> >>"
        )
        .into(),
        write(4, "", "/FlateDecode", &zlib_compress(content.as_bytes())),
        write(
            5,
            "/Type /XObject /Subtype /Image /Width 16 /Height 16 \
             /ColorSpace /DeviceGray /BitsPerComponent 8",
            "/DCTDecode",
            &grey_jpeg(16, 16),
        ),
        write(
            6,
            "/Type /XObject /Subtype /Image /Width 10 /Height 10 \
             /ColorSpace /DeviceRGB /BitsPerComponent 8",
            "[/ASCIIHexDecode /FlateDecode] \
             [null << /Predictor 15 /Colors 3 /Columns 10 >>]",
            format!("{hex}>").as_bytes(),
        ),
        write(
            7,
            "/Type /XObject /Subtype /Form /BBox [0 0 200 160]",
            "",
            b"0.2 0.6 0.4 rg 120 10 60 40 re f",
        ),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Curvy /FirstChar 65 /LastChar 67 \
             /Widths [{widths}] /FontDescriptor 9 0 R /Encoding /WinAnsiEncoding >>"
        )
        .into_bytes(),
        concat!(
            "<< /Type /FontDescriptor /FontName /Curvy /Flags 32 /FontBBox [0 0 1000 1000] ",
            "/ItalicAngle 0 /Ascent 800 /Descent 0 /CapHeight 700 /StemV 80 ",
            "/FontFile2 10 0 R >>"
        )
        .into(),
        write(
            10,
            &format!("/Length1 {}", curvy_font().len()),
            "",
            &curvy_font(),
        ),
        // The font again, as a file the document holds.
        stream("/Type /EmbeddedFile", &curvy_font()),
    ])
}

/// How each stream of [`page`] is coded, as the entries `filter` and
/// `parameters` of its dictionary.
fn coded(chain: &str, filter: &str, parameters: &str) -> String {
    match chain.split_once("] [") {
        _ if chain.is_empty() => String::new(),
        Some((filters, with)) => format!("/{filter} {filters}] /{parameters} [{with}"),
        None => format!("/{filter} {chain}"),
    }
}

/// The page with every stream's bytes in its own place.
fn whole() -> Vec<u8> {
    page(|_, dict, chain, data| {
        let coded = coded(chain, "Filter", "DecodeParms");
        stream(&format!("{dict} {coded}"), data)
    })
}

/// How the page names the file each of its streams is in: by a string, by a
/// dictionary's two names, by a path from a folder above, by a URL, and by a
/// specification that has the file in the document.
fn specification(number: usize) -> &'static str {
    match number {
        4 => "(page/contents.z)",
        5 => "<< /Type /Filespec /F (img/x.jpg) /UF (img/photo.jpg) >>",
        6 => "(../shared/raw.hex)",
        7 => "<< /FS /URL /F (https://example.com/a%20form.txt) >>",
        10 => "<< /F (face.ttf) /EF << /F 11 0 R >> >>",
        other => panic!("no stream {other}"),
    }
}

/// The page with every stream in another file, and between the keywords of
/// each a decoy, with a filter of its own, that no reader is to look at.
fn scattered() -> Vec<u8> {
    page(|number, dict, chain, _| {
        let coded = coded(chain, "FFilter", "FDecodeParms");
        let specification = specification(number);
        stream(
            &format!("{dict} /F {specification} {coded} /Filter /ASCIIHexDecode"),
            b"31 20 30 20 30 20 72 67 20 30 20 30 20 32 30 30 20 31 36 30 20 72 65 20 66>",
        )
    })
}

/// Where [`scattered`] lies in the folder the host serves.
const ADDRESS: &str = "notes/a.pdf";

/// The bytes of each file [`scattered`] names, but the one it holds.
fn files() -> Vec<(ResourceName, Vec<u8>)> {
    let whole = Document::open(whole()).expect("it opens");
    let of = |number| whole.cos().stream_raw(ObjRef::new(number, 0)).expect("it");
    vec![
        (beside("notes/page/contents.z"), of(4)),
        (beside("notes/img/photo.jpg"), of(5)),
        (beside("shared/raw.hex"), of(6)),
        (
            ResourceName::Url("https://example.com/a%20form.txt".to_owned()),
            of(7),
        ),
    ]
}

fn placed(shelf: &Arc<Shelf>) -> ExternalFiles {
    ExternalFiles::at(shelf.clone(), ADDRESS).expect("an address")
}

// ---- the claims ------------------------------------------------------------------

/// **A document whose content, pictures, form and font are in other files is
/// saved as one that needs none**: no stream of it says it is in another file,
/// each has the bytes and the filters its file had, and the page draws as the
/// page that was whole to begin with.
#[test]
fn an_external_stream_saves_self_contained() {
    let (input, twin) = (scattered(), Document::open(whole()).expect("it opens"));
    let opened = Document::open(input.clone()).expect("it opens");
    assert_eq!(external_keys(&opened).len(), 5 + 3 + 1);

    let shelf = Shelf::of(files());
    let (bytes, report) = saved_from(&input, placed(&shelf));
    assert!(report.is_self_contained(), "{report:?}");
    let taken: Vec<(u32, String, usize)> = report
        .internalised
        .iter()
        .map(|taken| {
            let file = match &taken.file {
                ExternalFile::Host(name) => name.to_string(),
                ExternalFile::Embedded(stream) => format!("object {}", stream.num),
            };
            (taken.stream.num, file, taken.bytes)
        })
        .collect();
    let long = |number| twin.cos().stream_raw(ObjRef::new(number, 0)).expect("it");
    let named = [
        (4, "notes/page/contents.z"),
        (5, "notes/img/photo.jpg"),
        (6, "shared/raw.hex"),
        (7, "https://example.com/a%20form.txt"),
        (10, "object 11"),
    ];
    let named = named.map(|(number, file)| (number, file.to_owned(), long(number).len()));
    assert_eq!(taken, named);
    assert_eq!(
        shelf.asked(),
        named[..4]
            .iter()
            .map(|(_, file, _)| file.clone())
            .collect::<Vec<_>>()
    );

    let saved = Document::open(bytes).expect("it opens");
    assert_eq!(external_keys(&saved), []);
    same_streams(&saved, &twin);
    let (saved, twin) = (drawn(&saved), drawn(&twin));
    assert!(ink(&twin) > 5_000, "the page draws something");
    assert!(saved.data == twin.data, "the pixels differ");
}

/// **A file that does not come is a refusal with its name**, and its stream
/// stays in that file while the rest are taken in.
#[test]
fn a_missing_resource_is_a_typed_refusal() {
    let mut held = files();
    held.retain(|(name, _)| *name != beside("shared/raw.hex"));
    let shelf = Shelf::of(held);
    let (bytes, report) = saved_from(&scattered(), placed(&shelf));
    assert!(!report.is_self_contained());
    let left: Vec<(u32, &ExternalRefusal)> = report
        .left
        .iter()
        .map(|left| (left.stream.num, &left.refusal))
        .collect();
    let missing = ExternalRefusal::Missing {
        name: beside("shared/raw.hex"),
    };
    assert_eq!(left, [(6, &missing)]);
    assert_eq!(missing.to_string(), "shared/raw.hex was not to be had");
    assert_eq!(report.internalised.len(), 4);
    let saved = Document::open(bytes).expect("it opens");
    assert_eq!(
        external_keys(&saved),
        [(6, "F"), (6, "FFilter"), (6, "FDecodeParms")]
    );
}

/// A document of one external stream for each of `specifications`, each named
/// from the catalog.
fn naming(specifications: &[&str]) -> Vec<u8> {
    let first = 4;
    let list: Vec<String> = (0..specifications.len())
        .map(|at| format!("{} 0 R", at + first))
        .collect();
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Streams [{}] >>",
            list.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
    ];
    for specification in specifications {
        objects.push(stream(&format!("/F {specification}"), b""));
    }
    pdf(&objects)
}

/// **Every file has one name, below the root the host serves or a URL, and is
/// asked for once**; what climbs above that root, starts from it unplaced, is of
/// a file system nobody here reads or is no specification has none.
#[test]
fn a_host_is_asked_for_each_file_by_one_name() {
    let of_paths = [
        "(a.bin)",
        "(./img//../a.bin)",
        "<< /F (no) /UF (a.bin) >>",
        // A percent sign is one: a path is not in a URL's escapes.
        "(50%25.bin)",
        r"(in\\/out.bin)",
        "(../a.bin)",
        "(/srv/a.bin)",
        "(C:/a.bin)",
        "(folder/)",
        "<< /FS /URL /F (HTTPS://Example.com/x/../a.bin) >>",
        "<< /FS /URL /F (https://example.com/a.bin) >>",
        "<< /FS /Archive /F (a.bin) >>",
        "<< >>",
        "/FlateDecode",
    ];
    let names = |files: ExternalFiles, shelf: &Shelf| -> (Vec<String>, Vec<Option<String>>) {
        let (_, report) = saved_from(&naming(&of_paths), files);
        assert_eq!(report.internalised, []);
        let refused = report.left.into_iter().map(|left| match left.refusal {
            ExternalRefusal::Missing { name } => Some(name.to_string()),
            ExternalRefusal::Unnamed => None,
            other => panic!("{other:?}"),
        });
        (shelf.asked(), refused.collect())
    };

    let shelf = Shelf::of([]);
    let (asked, each) = names(ExternalFiles::new(shelf.clone()), &shelf);
    assert_eq!(asked, ["a.bin", "50%25.bin", "https://example.com/a.bin"]);
    let named = |names: &[&str]| names.iter().map(|name| Some((*name).to_owned())).collect();
    let mut expected: Vec<Option<String>> = named(&["a.bin", "a.bin", "a.bin", "50%25.bin"]);
    expected.extend([None, None, None, None, None]);
    expected.extend::<Vec<_>>(named(&["https://example.com/a.bin"; 2]));
    expected.extend([None, None, None]);
    assert_eq!(each, expected);

    // Placed below the root, what is above the document has a name, and so has
    // what is from the root.
    let below = ExternalFiles::at(shelf.clone(), "docs/a.pdf").expect("an address");
    let (asked, _) = names(below, &shelf);
    assert_eq!(
        asked,
        [
            "docs/a.bin",
            "docs/50%25.bin",
            "a.bin",
            "srv/a.bin",
            "https://example.com/a.bin"
        ]
    );
    // And placed at a URL, each is one (7.11.2.2): in a URL's escapes, and by the
    // rules of one, where what is between two slashes is a part of the path that
    // `..` takes back (RFC 3986 5.2.4).
    let there = ExternalFiles::at(shelf.clone(), "https://example.com/docs/a.pdf");
    let (asked, _) = names(there.expect("an address"), &shelf);
    assert_eq!(
        asked,
        [
            "https://example.com/docs/a.bin",
            "https://example.com/docs/img/a.bin",
            "https://example.com/docs/50%2525.bin",
            "https://example.com/docs/in%2Fout.bin",
            "https://example.com/a.bin",
            "https://example.com/srv/a.bin",
            "https://example.com/docs/C%3A/a.bin",
        ]
    );
    assert!(ExternalFiles::at(shelf, "../a.pdf").is_none());
}

/// **What a host answers past a bound is not taken**, and says which.
#[test]
fn a_file_past_the_bound_is_refused_by_name() {
    let bytes = tinker_pdf_zip::limits::MAX_ZIP_ENTRY_BYTES + 1;
    let shelf = Shelf::of([(beside("a.bin"), vec![0; bytes])]);
    let (_, report) = saved_from(&naming(&["(a.bin)"; 2]), ExternalFiles::new(shelf.clone()));
    let refusal = ExternalRefusal::Refused {
        name: beside("a.bin"),
        refusal: HostRefusal::TooLarge { bytes },
    };
    let left: Vec<ExternalRefusal> = report.left.into_iter().map(|left| left.refusal).collect();
    assert_eq!(left, [refusal.clone(), refusal]);
    assert_eq!(shelf.asked(), ["a.bin"]);
}

/// **A stream the save does not write is not asked for**: one nothing reaches,
/// where the save collects garbage or appends. A rewrite that collects none
/// writes it, and takes it in.
#[test]
fn a_stream_no_save_writes_is_not_asked_for() {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Reached 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
    ];
    objects.push(stream("/F (reached.bin)", b""));
    objects.push(stream("/F (stray.bin)", b""));
    let input = pdf(&objects);
    let held = ["reached.bin", "stray.bin"].map(|name| (beside(name), b"words".to_vec()));
    let shelf = Shelf::of(held);
    for (write, asked) in [
        (WriteOptions::default(), &["reached.bin", "stray.bin"][..]),
        (
            WriteOptions {
                garbage_collect: true,
                ..WriteOptions::default()
            },
            &["reached.bin"],
        ),
        (
            WriteOptions {
                mode: WriteMode::Incremental,
                ..WriteOptions::default()
            },
            &["reached.bin"],
        ),
    ] {
        let mode = write.mode;
        let options = SaveOptions {
            write,
            ..taking(ExternalFiles::new(shelf.clone()))
        };
        let (bytes, report) = saved_with(&input, &options);
        assert!(report.is_self_contained());
        assert_eq!(shelf.asked(), asked);
        assert_eq!(
            bytes.starts_with(&input),
            mode == WriteMode::Incremental,
            "an update leaves the file it updates"
        );
        let saved = Document::open(bytes).expect("it opens");
        let reached = saved.cos().stream_decoded(ObjRef::new(4, 0));
        assert_eq!(reached.as_deref(), Ok(&b"words"[..]));
    }
}

/// **A file's bytes are nobody's ciphertext** (7.6.2 encrypts what is in the
/// PDF file): they are taken as they are, into an encrypted document as into any
/// other, and encrypted there with the rest of what is written.
#[test]
fn a_file_taken_into_an_encrypted_document_is_encrypted_there() {
    let words = b"what the file says, and nobody encrypted".to_vec();
    let shelf = Shelf::of([(beside("a.bin"), words.clone())]);
    let encryption = Encryption {
        user_password: String::new(),
        owner_password: "owner".to_owned(),
        permissions: -1,
        entropy: [7; 48],
    };
    let document = Document::open(naming(&["(a.bin)"])).expect("it opens");
    let locked = SaveOptions {
        write: WriteOptions {
            encryption: Some(encryption.clone()),
            ..WriteOptions::default()
        },
        ..SaveOptions::default()
    };
    let input = save(&mut document.editor(), &locked).bytes;

    // Opened with its key and updated under it, and rewritten under another.
    for write in [
        WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        },
        WriteOptions {
            encryption: Some(Encryption {
                entropy: [9; 48],
                ..encryption
            }),
            ..WriteOptions::default()
        },
    ] {
        let document = Document::open(input.clone()).expect("it opens");
        document.authenticate("").expect("the empty password");
        let options = SaveOptions {
            write,
            ..taking(ExternalFiles::new(shelf.clone()))
        };
        let Saved {
            bytes, external, ..
        } = save(&mut document.editor(), &options);
        assert!(external.expect("asked").is_self_contained());
        assert!(
            !bytes.windows(words.len()).any(|at| at == words),
            "the file is in the clear"
        );
        let saved = Document::open(bytes).expect("it opens");
        saved.authenticate("").expect("the empty password");
        let read = saved.cos().stream_decoded(ObjRef::new(4, 0));
        assert_eq!(read.as_deref(), Ok(&words[..]));
    }
}

/// **A save that was not asked leaves each stream where it is**, and says
/// nothing of them.
#[test]
fn a_save_that_is_not_asked_leaves_them() {
    let input = scattered();
    let document = Document::open(input.clone()).expect("it opens");
    let saved = save(&mut document.editor(), &SaveOptions::default());
    assert_eq!(saved.external, None);
    let rewrite = document.editor().save(&WriteOptions::default());
    assert_eq!(
        Document::open(saved.bytes)
            .map(|saved| external_keys(&saved))
            .ok(),
        Document::open(rewrite)
            .map(|saved| external_keys(&saved))
            .ok()
    );
    let kept = external_keys(&document);
    assert!(kept.contains(&(4, "F")));
    assert_eq!(Name::FILTER, document.cos().intern(b"Filter"));
}

// ---- images, coded again ---------------------------------------------------------

/// A page of three pictures and one's soft mask, each written by `write` as
/// [`page`]'s streams are, and every one finer than 72 samples an inch.
fn pictures(write: impl Fn(usize, &str, &str, &[u8]) -> Vec<u8>) -> Vec<u8> {
    let content = concat!(
        "0.8 0.9 1 rg 0 0 200 160 re f\n",
        "q 40 0 0 40 10 100 cm /Shade Do Q\n",
        "q 40 0 0 40 80 100 cm /Photo Do Q\n",
        "0 0 0 rg q 40 0 0 40 10 20 cm /Ink Do Q\n",
    );
    let shade: Vec<u8> = (0..64 * 64u32)
        .flat_map(|at| [at % 64 * 4, at / 64 * 4, 90].map(|v| v as u8))
        .collect();
    let mask: Vec<u8> = (0..64 * 64u32).map(|at| 255 - (at / 64) as u8).collect();
    let ink: String = (0..64)
        .map(|y| {
            if y % 16 < 8 {
                "F0F000F0FF0000FF"
            } else {
                "0F0FFF0F00FFFF00"
            }
        })
        .collect();
    let image = "/Type /XObject /Subtype /Image /Width 64 /Height 64";
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        concat!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] /Contents 4 0 R ",
            "/Resources << /XObject << /Shade 5 0 R /Photo 7 0 R /Ink 8 0 R >> >> >>"
        )
        .into(),
        stream("", content.as_bytes()),
        write(
            5,
            &format!("{image} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R"),
            "",
            &shade,
        ),
        write(
            6,
            &format!("{image} /ColorSpace /DeviceGray /BitsPerComponent 8"),
            "/FlateDecode",
            &zlib_compress(&mask),
        ),
        write(
            7,
            &format!("{image} /ColorSpace /DeviceGray /BitsPerComponent 8"),
            "/DCTDecode",
            &grey_jpeg(64, 64),
        ),
        write(
            8,
            &format!("{image} /ImageMask true /BitsPerComponent 1"),
            "/ASCIIHexDecode",
            format!("{ink}>").as_bytes(),
        ),
    ])
}

/// **An image whose samples are in another file is coded again as the one that
/// has them is**: resampled where it was finer than asked, by the same report, to
/// the same streams and the same page. A save that leaves it in its file leaves
/// it whole, for that reason and no filter's.
#[test]
fn an_external_image_recodes() {
    let input = pictures(|number, dict, chain, _| {
        let coded = coded(chain, "FFilter", "FDecodeParms");
        stream(&format!("{dict} /F (img/{number}) {coded}"), b"")
    });
    let twin = pictures(|_, dict, chain, data| {
        let coded = coded(chain, "Filter", "DecodeParms");
        stream(&format!("{dict} {coded}"), data)
    });
    let whole = Document::open(twin.clone()).expect("it opens");
    let held = [5, 6, 7, 8].map(|number| {
        let bytes = whole.cos().stream_raw(ObjRef::new(number, 0));
        (beside(&format!("img/{number}")), bytes.expect("it"))
    });
    let options = |external| SaveOptions {
        external,
        images: ImagePolicy::Recode(
            ImageRecoding::new(ContinuousCodec::Flate, BilevelCodec::CcittG4).with_max_ppi(72.0),
        ),
        ..SaveOptions::default()
    };
    let recoded = |input: &[u8], external| {
        let document = Document::open(input.to_vec()).expect("it opens");
        let saved = save(&mut document.editor(), &options(external));
        let opened = Document::open(saved.bytes).expect("it opens");
        (saved.images.report().expect("the pass ran").clone(), opened)
    };

    let files = ExternalStreams::Internalise(ExternalFiles::new(Shelf::of(held)));
    let (report, saved) = recoded(&input, files);
    let (same, twin) = recoded(&twin, ExternalStreams::Keep);
    assert_eq!(report, same);
    assert_eq!(report.untouched, []);
    let sizes: Vec<(u32, ImageCoding, (u32, u32))> = report
        .recoded
        .iter()
        .map(|image| (image.image.num, image.coding, image.resized))
        .collect();
    assert_eq!(
        sizes,
        [
            (5, ImageCoding::Flate, (32, 32)),
            (6, ImageCoding::Flate, (32, 32)),
            (7, ImageCoding::Flate, (32, 32)),
            (8, ImageCoding::CcittG4, (64, 64)),
        ]
    );
    same_streams(&saved, &twin);
    let (drawn, twin) = (drawn(&saved), drawn(&twin));
    assert!(ink(&twin) > 5_000, "the page draws something");
    assert!(drawn.data == twin.data, "the pixels differ");

    let (report, _) = recoded(&input, ExternalStreams::Keep);
    assert_eq!(report.recoded, []);
    for image in &report.untouched {
        assert_eq!(image.reason, UntouchedImageReason::External);
        assert_eq!(image.reason.to_string(), "its samples are in another file");
    }
    assert_eq!(report.untouched.len(), 4);
}

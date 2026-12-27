//! What a build does not have, it says by name (`docs/architecture.md`, *What a build leaves
//! out*): in whatever build these tests are made, a file of each format opens where the part
//! that opens it is there, and is refused by the name of its feature where it is not.

mod look_support;
mod render_support;
mod written_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use look_support::{edited, page_file, pdf_file, unlooked, FIRST_OBJECT};
use tinker_pdf::standalone::SNIFF_WINDOW;
use tinker_pdf::{
    BuildFeature, CalcError, CountingSource, Document, OpenError, OpenOptions, RichTextFault,
    SliceSource, Trigger, WarningKind,
};
use tinker_pdf_filters::crc32;
use tinker_pdf_zip::write::{EntryOptions, Writer};
use written_support::synthesised;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A committed file of each format that a part opens, and the part.
fn files() -> Vec<(&'static str, Vec<u8>, BuildFeature)> {
    let mut files: Vec<_> = [
        ("testdata/formats/book.epub", BuildFeature::Epub),
        ("testdata/formats/comic.cbz", BuildFeature::Comics),
        ("testdata/formats/pages.xps", BuildFeature::Xps),
        ("testdata/formats/picture.png", BuildFeature::Images),
        ("testdata/formats/drawing.svg", BuildFeature::Svg),
        ("testdata/formats/page.html", BuildFeature::Html),
        ("testdata/formats/story.fb2", BuildFeature::Fb2),
        (
            "crates/tinker-pdf-filters/tests/images/bmp/pillow-rgb-13x7.bmp",
            BuildFeature::Images,
        ),
        (
            "crates/tinker-pdf/tests/cbz/7z-tar.cbt",
            BuildFeature::Comics,
        ),
        (
            "crates/tinker-pdf/tests/cbz/7z-lzma2.cb7",
            BuildFeature::Comics,
        ),
        (
            "crates/tinker-pdf/tests/cbz/winrar-rar5.cbr",
            BuildFeature::Comics,
        ),
        (
            "crates/tinker-pdf/tests/xps/xpsom-image-and-text.oxps",
            BuildFeature::Xps,
        ),
    ]
    .map(|(name, part)| {
        let bytes = std::fs::read(root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        (name, bytes, part)
    })
    .into();
    // A FictionBook file in a ZIP of its own, as most of them come.
    let story = files.iter().find(|file| file.2 == BuildFeature::Fb2);
    let mut zip = Writer::new(Vec::new());
    zip.add("story.fb2", &story.expect("it").1, &EntryOptions::DEFLATED)
        .expect("an entry");
    let zip = zip.finish().expect("an archive");
    files.push(("story.fb2 in a ZIP", zip, BuildFeature::Fb2));
    files
}

/// `data` as a gzip file of stored blocks (RFC 1952, RFC 1951 3.2.4).
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    let mut chunks = data.chunks(65_535).peekable();
    while let Some(chunk) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// **A file of a part that is there opens, and one of a part that is left out is refused by
/// the name of its feature**: from its bytes, by its ranges, and out of a gzip file.
#[test]
fn a_file_of_a_part_that_is_left_out_is_refused_by_the_name_of_its_feature() {
    for (name, bytes, part) in files() {
        let source = Arc::new(SliceSource::new(bytes.clone()));
        for (how, opened) in [
            ("from its bytes", Document::open(bytes.clone())),
            ("by its ranges", Document::open_streaming(source)),
            ("out of a gzip file", Document::open(gzip(&bytes))),
        ] {
            match opened {
                Ok(document) => {
                    assert!(part.is_on(), "{name} opens {how} without `{part}`");
                    assert!(document.page_count() > 0, "{name}, {how}");
                    if how == "from its bytes" {
                        synthesised(name, document);
                    }
                }
                Err(error) => {
                    assert!(!part.is_on(), "{name}, {how}: {error}");
                    assert_eq!(error, OpenError::NotInThisBuild(part), "{name}, {how}");
                    let said = error.to_string();
                    assert!(said.contains(&format!("the feature `{part}`")), "{said}");
                }
            }
        }
    }
}

/// **A host's handler is asked for a file whose part is left out**, as for any that nothing
/// opens, and for none whose part is there; one that has no answer leaves the refusal as it is.
#[test]
fn a_handler_is_asked_for_what_is_left_out() {
    for (name, bytes, part) in files() {
        let count = Arc::new(Mutex::new(0));
        let asked = Arc::clone(&count);
        let handler = move |_: &[u8]| -> Option<Vec<u8>> {
            *asked.lock().expect("the count") += 1;
            None
        };
        let options = OpenOptions::default().with_handler(Arc::new(handler));
        let source = Arc::new(SliceSource::new(bytes.clone()));
        let refusals = [
            Document::open_with(bytes, &options).err(),
            Document::open_streaming_with(source, &options).err(),
        ];
        let left_out = (!part.is_on()).then_some(OpenError::NotInThisBuild(part));
        assert_eq!(refusals, [left_out.clone(), left_out], "{name}");
        let times = if part.is_on() { 0 } else { 2 };
        assert_eq!(*count.lock().expect("the count"), times, "{name}");
    }
}

/// **What the beginning of a file says is asked before all of it is fetched**: an archive that
/// is no ZIP is refused, where its part is left out, by as much of it as tells what it is.
#[test]
fn a_file_of_a_part_that_is_left_out_is_not_fetched_whole() {
    let mut tar = vec![0; 3 << 20];
    tar[257..262].copy_from_slice(b"ustar");
    let source = Arc::new(CountingSource::new(SliceSource::new(tar)));
    let refused = Document::open_streaming(source.clone()).err();
    let left_out = Some(OpenError::NotInThisBuild(BuildFeature::Comics));
    assert_eq!(refused == left_out, !BuildFeature::Comics.is_on());
    let is_whole = source.bytes_read() > 4 * SNIFF_WINDOW as u64;
    assert_eq!(is_whole, BuildFeature::Comics.is_on());
}

/// **A rich text is set by a build that has what sets one, and by another the plain text beside
/// it is shown** (12.7.3.4), which the document is warned of.
#[test]
fn a_rich_text_that_is_not_set_shows_the_plain_one() {
    let annotation = "<< /Type /Annot /Subtype /FreeText /Rect [10 10 190 90] /DA (/Cv 20 Tf 0 g) \
                      /Contents (AA) /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>AAAA</p>\
                      </body>) >>";
    let file = page_file((200.0, 100.0), "", &[annotation.as_bytes().to_vec()]);
    let mut faults = Vec::new();
    let shown = edited("a rich text", file, |editor| {
        let dict = unlooked(editor, FIRST_OBJECT);
        let added = editor.add_annotation(0, dict);
        added.expect("the annotation is added");
        let warnings = editor.document().warnings().to_vec().into_iter();
        faults.extend(warnings.filter_map(|warning| match warning.kind {
            WarningKind::RichText(fault) => Some(fault),
            _ => None,
        }));
    });
    let text = shown.page(0).expect("the page").annotation_text(0);
    let text = text.expect("it is drawn").plain_text();
    if BuildFeature::Html.is_on() {
        assert_eq!((text.trim_end(), &faults[..]), ("AAAA", &[][..]));
    } else {
        assert_eq!(
            (text.trim_end(), &faults[..]),
            ("AA", &[RichTextFault::Unset][..])
        );
    }
}

/// **A form's script is run by a build that has what runs one, and by another it is refused as
/// by a policy that runs none**: by the names of its field and of the feature, with nothing
/// written.
#[test]
fn a_script_that_nothing_runs_is_refused_by_name() {
    let script = "/AA << /C << /S /JavaScript /JS (event.value = 2 + 3;) >> >>";
    let field = format!("<< /FT /Tx /T (total) /V (1) {script} >>");
    let form = "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /CO [4 0 R] >> >>";
    let pages = "<< /Type /Pages /Count 1 /Kids [3 0 R] >>";
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] >>";
    let bodies = [form, pages, page, field.as_str()].map(|body| body.as_bytes().to_vec());
    let document = Document::open(pdf_file(&bodies)).expect("it opens");
    let mut editor = document.editor();
    let ran = editor.recalculate();
    let total = editor.fields()[0].value.as_text();
    if BuildFeature::Scripts.is_on() {
        let changed = ran.expect("it runs").changed;
        assert_eq!(changed, [("total".to_owned(), "5".to_owned())]);
        assert_eq!(total, "5");
        return;
    }
    let refused = ran.expect_err("nothing runs it");
    let (trigger, subject) = (Trigger::Calculate, "total".to_owned());
    assert_eq!(refused, CalcError::Refused { trigger, subject });
    assert!(
        refused.to_string().contains("the feature `scripts`"),
        "{refused}"
    );
    assert_eq!(total, "1");
}

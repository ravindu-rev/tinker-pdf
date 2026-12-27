//! The journal over an editor: every public operation undone and done again
//! (`docs/features/editing.md`, *Undoing and doing again*).
//!
//! The claim is an equality of files. [`operations`] has a call of each operation that
//! changes something of one document, which has something for all of them; what is saved
//! before it, after it, once it is undone and once it is done again is compared byte for
//! byte. The sources are read for the operations there are, so one that is added without
//! a row here, or that is no entry of its own, fails and says what it needs.

#![cfg(all(feature = "scripts", feature = "signing"))]

mod written_support;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::slice::from_ref;
use std::sync::{Arc, OnceLock};

use proptest::prelude::*;

use tinker_pdf_cos::appearance::{AppearanceKind, Drawn};
use tinker_pdf_cos::collection::{
    Portfolio, PortfolioDetail, PortfolioField, PortfolioFieldKind, PortfolioFolder, PortfolioValue,
};
use tinker_pdf_cos::dest::{ActionTarget, FieldSelection};
use tinker_pdf_cos::edit::{PageDrawing, Performed};
use tinker_pdf_cos::form::flags;
use tinker_pdf_cos::{
    limits, pages, parse_object_at, Action, ActionPlace, ArticleThread, Bead, ChoiceOption,
    CosDocument, Date, DestKind, Detached, DeveloperExtension, Dict, DigestAlgorithm,
    DocumentEditor, Dressing, EmbeddedFile, Encryption, Field, FileHolder, FileRelationship,
    FlagChange, FlattenPolicy, FormXObject, Given, GraftMap, ImageData, Journal, JournalEntry,
    JournalError, LabelStyle, LaidTemplate, LayerMembership, LayerPolicy, LayerUsage, MarkInfo,
    Metadata, NewAssociatedFile, NewField, NewFieldKind, NewLayerConfiguration, ObjRef, Object,
    OutlineEntry, PageArrangement, PageBoundary, PageForm, PageLabelRange, PageLayout, PageMode,
    PageTransition, PayloadEncryption, Rect, Resolve, Sanitise, ScriptPolicy, SignRefused, Signer,
    SigningRequest, SigningTarget, StampPlacement, StreamData, Target, TemplateSource,
    TimestampRequest, Timestamper, TransitionStyle, Trapped, ValidationData, ViewerPreferences,
    WarningSink, WriteMode, WriteOptions,
};

// ---- the document ------------------------------------------------------------

/// Annotations of the first page that no look is drawn for yet, and that ones that have one.
const SQUARE: ObjRef = at(13);
const NOTE: ObjRef = at(14);
const POPUP: ObjRef = at(15);
const LINK: ObjRef = at(16);
const ATTACHMENT: ObjRef = at(17);
/// One of the second page's, whose look somebody else drew, for two of its appearances.
const PICTURED: ObjRef = at(18);
const OUTLINE: ObjRef = at(30);
const LAYER: ObjRef = at(50);
/// The stream whose bytes are in another file.
const OUTSIDE: ObjRef = at(70);

const fn at(number: u32) -> ObjRef {
    ObjRef::new(number, 0)
}

fn stream(entries: &str, data: &str) -> String {
    let length = data.len();
    format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
}

/// The file of `objects`, each by its number, whose trailer says `trailer`. It has no
/// cross-reference table.
fn raw(objects: &[(u32, String)], trailer: &str) -> Vec<u8> {
    let mut out = String::from("%PDF-1.7\n");
    for (number, object) in objects {
        out.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
    }
    out.push_str(&format!("trailer\n<< {trailer} >>\n%%EOF\n"));
    out.into_bytes()
}

/// `file`, written by hand, as a rewrite has it: a file with a table, which an update can be
/// written behind.
fn whole(label: &str, file: Vec<u8>) -> Arc<CosDocument> {
    let opened = Arc::new(CosDocument::open(file.clone()).expect("the file opens"));
    let bytes = DocumentEditor::new(opened).save(&WriteOptions::default());
    Arc::new(written_support::rewritten(label, file, bytes))
}

/// A document with something for each operation to change: three pages under a node that
/// hands them their box and their font; notes, a link, a file and a form with a field that
/// is calculated; a hidden template; an outline, labels, a destination, a script, a layer
/// and files of the document's; and an image whose bytes are in another file.
fn furnished() -> Vec<u8> {
    let catalog = "<< /Type /Catalog /Pages 2 0 R /AcroForm 20 0 R /Outlines 30 0 R \
        /Lang (en) /Metadata 60 0 R \
        /PageLabels << /Nums [0 << /S /r >> 1 << /S /D >>] >> \
        /Names << /Dests << /Names [(there) [4 0 R /Fit]] >> \
        /EmbeddedFiles << /Names [(a.txt) 40 0 R (b.txt) 42 0 R] >> \
        /Templates << /Names [(REPEAT) 6 0 R] >> \
        /JavaScript << /Names [(open) << /S /JavaScript /JS (var open = 1;) >>] >> >> \
        /OCProperties << /OCGs [50 0 R] /D << /Order [50 0 R] >> >> >>";
    let page = |rest: &str| format!("<< /Type /Page /Parent 2 0 R {rest} >>");
    let field = |rest: &str| format!("<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 {rest} >>");
    let note = |rest: &str| format!("<< /Type /Annot /P 3 0 R /F 4 {rest} >>");
    let file = |name: &str, held: u32| {
        format!("<< /Type /Filespec /F ({name}) /UF ({name}) /EF << /F {held} 0 R >> >>")
    };
    let held = |text: &str| {
        let params = format!("/Type /EmbeddedFile /Params << /Size {} >>", text.len());
        stream(&params, text)
    };
    let form = |colour: &str| {
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
            &format!("{colour} rg 2 2 16 16 re f"),
        )
    };
    let objects = [
        (1, catalog.to_owned()),
        (
            2,
            "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] /MediaBox [0 0 300 400] \
             /Resources << /Font << /F0 7 0 R >> >> >>"
                .to_owned(),
        ),
        (
            3,
            page(
                "/Contents 10 0 R /Annots [13 0 R 14 0 R 15 0 R 16 0 R 17 0 R 21 0 R 22 0 R \
                 23 0 R 24 0 R 26 0 R 27 0 R << /Type /Annot /Subtype /Square /F 4 \
                 /Rect [200 20 220 40] /C [1 0 0] >>]",
            ),
        ),
        (
            4,
            page(
                "/Contents 11 0 R /Thumb 12 0 R /Annots [18 0 R] \
                 /Resources << /XObject << /Im0 70 0 R >> >>",
            ),
        ),
        (5, page("/Contents 11 0 R")),
        (
            6,
            "<< /Type /Template /MediaBox [0 0 300 400] /Contents 11 0 R /Resources << >> >>"
                .to_owned(),
        ),
        // A font of whose codes one stands for no text.
        (
            7,
            "<< /Type /Font /Subtype /TrueType /BaseFont /Sent /FirstChar 65 /LastChar 66 \
             /Widths [500 500] /FontDescriptor 9 0 R \
             /Encoding << /Type /Encoding /Differences [65 /A /g17] >> >>"
                .to_owned(),
        ),
        (
            8,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_owned(),
        ),
        (
            9,
            "<< /Type /FontDescriptor /FontName /Sent /Flags 4 /FontBBox [0 -200 1000 800] \
             /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 >>"
                .to_owned(),
        ),
        (10, stream("", "BT /F0 12 Tf 20 350 Td (AB) Tj ET")),
        (11, stream("", "0 0 1 rg 20 20 50 50 re f")),
        (
            12,
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray",
                "x",
            ),
        ),
        (
            13,
            note("/Subtype /Square /Rect [20 20 80 60] /C [0 0 1] /Contents (a square)"),
        ),
        (
            14,
            note("/Subtype /Text /Rect [100 20 120 40] /Contents (a note) /T (me) /Popup 15 0 R"),
        ),
        (
            15,
            note("/Subtype /Popup /Rect [120 20 190 90] /Parent 14 0 R /Open true"),
        ),
        (
            16,
            note(
                "/Subtype /Link /Rect [20 340 60 360] /Border [0 0 0] \
                 /A << /S /URI /URI (https://example.com/a) >>",
            ),
        ),
        (
            17,
            note("/Subtype /FileAttachment /Rect [230 20 250 40] /FS 44 0 R /Contents (a file)"),
        ),
        (
            18,
            "<< /Type /Annot /Subtype /Square /P 4 0 R /F 4 /Rect [100 100 120 120] \
             /C [0 1 0] /AP << /N 19 0 R /D 28 0 R >> >>"
                .to_owned(),
        ),
        (19, form("0 1 0")),
        (
            20,
            "<< /Fields [21 0 R 22 0 R 23 0 R 24 0 R 25 0 R] /CO [23 0 R] \
             /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 8 0 R >> >> >>"
                .to_owned(),
        ),
        (
            21,
            field("/FT /Tx /T (net) /V (100) /DV (1) /Rect [20 250 90 270]"),
        ),
        (
            22,
            field("/FT /Tx /T (rate) /V (0.2) /DV (0.1) /Rect [100 250 170 270]"),
        ),
        (
            23,
            field(
                "/FT /Tx /T (total) /V (0) /Ff 1 /Rect [180 250 250 270] /AA << /C << \
                 /S /JavaScript /JS (event.value = getField('net').value * \
                 getField('rate').value;) >> >>",
            ),
        ),
        (
            24,
            field(
                "/FT /Btn /T (agree) /V /Off /AS /Off /Rect [20 200 40 220] \
                 /AP << /N << /Yes 19 0 R /Off 28 0 R >> >>",
            ),
        ),
        (
            25,
            "<< /FT /Btn /Ff 49152 /T (colour) /V /Off /Kids [26 0 R 27 0 R] >>".to_owned(),
        ),
        (
            26,
            field(
                "/Parent 25 0 R /AS /Off /Rect [60 200 80 220] \
                 /AP << /N << /Red 19 0 R /Off 28 0 R >> >>",
            ),
        ),
        (
            27,
            field(
                "/Parent 25 0 R /AS /Off /Rect [100 200 120 220] \
                 /AP << /N << /Blue 19 0 R /Off 28 0 R >> >>",
            ),
        ),
        (28, form("0 0 0")),
        (
            30,
            "<< /Type /Outlines /First 31 0 R /Last 32 0 R /Count 2 >>".to_owned(),
        ),
        (
            31,
            "<< /Title (One) /Parent 30 0 R /Next 32 0 R /Dest [3 0 R /Fit] >>".to_owned(),
        ),
        (
            32,
            "<< /Title (Two) /Parent 30 0 R /Prev 31 0 R /Dest [4 0 R /Fit] >>".to_owned(),
        ),
        (40, file("a.txt", 41)),
        (41, held("a")),
        (42, file("b.txt", 43)),
        (43, held("b")),
        (44, file("c.txt", 45)),
        (45, held("c")),
        (50, "<< /Type /OCG /Name (Notes) >>".to_owned()),
        (60, stream("/Type /Metadata /Subtype /XML", PACKET)),
        (61, "<< /Title (Before) /Producer (by hand) >>".to_owned()),
        (
            70,
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray /F << /Type /Filespec /F (outside.bin) >>",
                "",
            ),
        ),
    ];
    raw(&objects, "/Root 1 0 R /Info 61 0 R")
}

const PACKET: &str = "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
    <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
    xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" \
    xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"><pdf:Keywords>before</pdf:Keywords>\
    </rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>";

/// A document that has a page at two places.
fn twice() -> Vec<u8> {
    let objects = [
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned()),
        (
            2,
            "<< /Type /Pages /Count 2 /Kids [3 0 R 3 0 R] /MediaBox [0 0 300 400] >>".to_owned(),
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << >> >>".to_owned(),
        ),
        (4, stream("", "0 0 1 rg 20 20 50 50 re f")),
    ];
    raw(&objects, "/Root 1 0 R")
}

/// A document whose structure tree has two paragraphs of its one page.
fn tagged() -> Vec<u8> {
    let paragraph = |mcid: u32| {
        format!("<< /Type /StructElem /S /P /P 6 0 R /Pg 3 0 R /ActualText (words) /K {mcid} >>")
    };
    let objects = [
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R /Lang (en) \
             /MarkInfo << /Marked true >> >>"
                .to_owned(),
        ),
        (
            2,
            "<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 300 400] >>".to_owned(),
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << >> /StructParents 0 >>"
                .to_owned(),
        ),
        (
            4,
            stream(
                "",
                "/P << /MCID 0 >> BDC 20 20 50 50 re f EMC /P << /MCID 1 >> BDC 80 20 50 50 re f \
                 EMC",
            ),
        ),
        (
            5,
            "<< /Type /StructTreeRoot /K 6 0 R /ParentTree << /Nums [0 [7 0 R 8 0 R]] >> \
             /ParentTreeNextKey 1 >>"
                .to_owned(),
        ),
        (
            6,
            "<< /Type /StructElem /S /Document /P 5 0 R /K [7 0 R 8 0 R] >>".to_owned(),
        ),
        (7, paragraph(0)),
        (8, paragraph(1)),
    ];
    raw(&objects, "/Root 1 0 R")
}

/// Another document, for what is brought in from one: a page with a note that has a look,
/// under a node that hands it its box, and what it says of its colours.
fn other() -> Arc<CosDocument> {
    static OTHER: OnceLock<Arc<CosDocument>> = OnceLock::new();
    Arc::clone(OTHER.get_or_init(|| whole("the document that is brought in", others())))
}

fn others() -> Vec<u8> {
    let objects = [
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /Type /OutputIntent \
             /S /GTS_PDFX /OutputConditionIdentifier (CGATS TR 001) /Info (paper) >>] >>"
                .to_owned(),
        ),
        (
            2,
            "<< /Type /Pages /Count 2 /Kids [3 0 R 7 0 R] /MediaBox [0 0 200 100] >>".to_owned(),
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Annots [5 0 R] /Resources << \
             /Font << /H 8 0 R >> >> >>"
                .to_owned(),
        ),
        (4, stream("", "BT /H 12 Tf 10 50 Td (there) Tj ET")),
        (
            5,
            "<< /Type /Annot /Subtype /Square /P 3 0 R /F 4 /Rect [100 20 120 40] /C [0 1 0] \
             /AP << /N 6 0 R >> >>"
                .to_owned(),
        ),
        (
            6,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
                "0 1 0 rg 2 2 16 16 re f",
            ),
        ),
        (
            7,
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << >> >>".to_owned(),
        ),
        (
            8,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_owned(),
        ),
    ];
    raw(&objects, "/Root 1 0 R")
}

// ---- what a row is made of -----------------------------------------------------

/// What `text` says, by the names of the document `editor` is of.
fn object(editor: &DocumentEditor, text: &str) -> Object {
    let mut sink = WarningSink::new();
    let names = editor.document().names_table();
    let parsed = parse_object_at(text.as_bytes(), 0, names, &mut sink);
    assert!(sink.is_empty(), "{text}: {:?}", sink.take());
    parsed.object
}

fn dict(editor: &DocumentEditor, text: &str) -> Dict {
    let said = object(editor, text);
    said.as_dict().cloned().expect("a dictionary")
}

/// A square of `colour` on the first page.
fn square(editor: &DocumentEditor, colour: &str) -> Dict {
    let text =
        format!("<< /Type /Annot /Subtype /Square /F 4 /Rect [30 100 60 130] /C [{colour}] >>");
    dict(editor, &text)
}

/// The dictionary of the object `r`, where it is there, with the entries `text` says of it
/// too.
fn also(editor: &DocumentEditor, r: ObjRef, text: &str) -> Dict {
    let now = editor.get(r).and_then(|object| object.as_dict().cloned());
    let mut now = now.unwrap_or_default();
    for (key, value) in dict(editor, text).iter() {
        now.insert(*key, value.clone());
    }
    now
}

fn image() -> ImageData<'static> {
    ImageData::Rgb8 {
        width: 2,
        height: 1,
        data: &[255, 0, 0, 0, 255, 0],
    }
}

fn form(editor: &mut DocumentEditor, content: &[u8]) -> Option<ObjRef> {
    let form = FormXObject {
        bbox: [0.0, 0.0, 30.0, 30.0],
        matrix: None,
        group: None,
        content,
    };
    editor.add_form(&form, Dict::new())
}

fn file(name: &str, data: &[u8]) -> EmbeddedFile {
    EmbeddedFile {
        name: name.to_owned(),
        filename: name.to_owned(),
        data: data.to_vec(),
        ..EmbeddedFile::default()
    }
}

fn portfolio() -> Portfolio {
    let folder = |id: u32, name: &str| PortfolioFolder {
        id: Some(id),
        name: name.to_owned(),
        ..PortfolioFolder::default()
    };
    Portfolio {
        fields: vec![PortfolioField {
            key: "who".to_owned(),
            name: "Who".to_owned(),
            kind: PortfolioFieldKind::Text,
            visible: true,
            editable: false,
        }],
        folders: Some(PortfolioFolder {
            folders: vec![folder(1, "letters")],
            ..folder(0, "all")
        }),
        ..Portfolio::default()
    }
}

const RECT: Rect = Rect {
    x0: 200.0,
    y0: 300.0,
    x1: 280.0,
    y1: 320.0,
};

const DAY: Date = Date {
    year: 2020,
    month: 2,
    day: 3,
    hour: 4,
    minute: 5,
    second: 6,
    utc_offset_minutes: Some(0),
};

/// A signature and a time stamp that are neither, for what a save writes round them.
struct Seal;

impl Signer for Seal {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(digest.to_vec())
    }
}

impl Timestamper for Seal {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn timestamp(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(digest.to_vec())
    }
}

fn unseen(name: &str) -> SigningTarget {
    SigningTarget::NewInvisibleField {
        name: name.to_owned(),
    }
}

// ---- the operations ------------------------------------------------------------

/// A call of an operation that changes something of a document.
struct Row {
    /// What it is called, which is what its entry in the journal is.
    name: &'static str,
    /// The document.
    of: fn() -> Vec<u8>,
    /// What has to be done before it, and the objects that made: `None` where that cannot
    /// be done, as it always can in a document that nothing else was done to.
    before: fn(&mut DocumentEditor) -> Option<Vec<ObjRef>>,
    /// The call, and whether it was taken.
    run: fn(&mut DocumentEditor, &[ObjRef]) -> bool,
}

fn row(name: &'static str, run: fn(&mut DocumentEditor, &[ObjRef]) -> bool) -> Row {
    after(name, |_| Some(Vec::new()), run)
}

fn after(
    name: &'static str,
    before: fn(&mut DocumentEditor) -> Option<Vec<ObjRef>>,
    run: fn(&mut DocumentEditor, &[ObjRef]) -> bool,
) -> Row {
    Row {
        name,
        of: furnished,
        before,
        run,
    }
}

fn one_form(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    Some(vec![form(editor, b"1 0 0 rg 0 0 30 30 re f")?])
}

/// Another layer, and another configuration, which has it alone on.
fn shown_otherwise(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    let more = editor.add_layer("More", true, &LayerUsage::default());
    let mut alone = NewLayerConfiguration::new("Alone");
    alone.off.push(LAYER);
    let index = editor.add_layer_configuration(&alone)?;
    (index == 0).then(|| vec![more])
}

/// A form that is stamped on the first page, as `Stamp0`, and another.
fn stamped(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    let red = form(editor, b"1 0 0 rg 0 0 30 30 re f")?;
    let green = form(editor, b"0 1 0 rg 0 0 30 30 re f")?;
    let name = editor.stamp(0, red, StampPlacement::Over)?;
    (name == b"Stamp0").then(|| vec![red, green])
}

fn in_folders(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    editor.set_portfolio(Some(&portfolio())).ok()?;
    Some(Vec::new())
}

/// Every operation there is, each once: `every_operation_is_an_entry_and_has_a_row` holds
/// the sources to it.
fn operations() -> Vec<Row> {
    let mut rows = on_annotations();
    rows.extend(on_the_document());
    rows.extend(on_forms());
    rows.extend(on_objects());
    rows.extend(on_pages());
    rows
}

fn on_annotations() -> Vec<Row> {
    vec![
        row("add_annotation", |editor, _| {
            let square = square(editor, "1 0 0");
            editor.add_annotation(0, square).is_some()
        }),
        row("add_annotations", |editor, _| {
            let two = ["1 0 0", "0 1 0"].map(|colour| square(editor, colour));
            editor.add_annotations(0, two.to_vec()).is_some()
        }),
        row("add_annotations_stated", |editor, _| {
            let two = ["1 0 0", "0 1 0"].map(|colour| square(editor, colour));
            editor.add_annotations_stated(0, two.to_vec()).is_some()
        }),
        row("add_annotation_stated", |editor, _| {
            let square = square(editor, "1 0 0");
            editor.add_annotation_stated(0, square, None).is_some()
        }),
        after(
            "list_annotations",
            |editor| {
                let square = square(editor, "1 0 0");
                let made = editor.allocate();
                editor.put_stated(made, Object::Dict(square));
                Some(vec![made])
            },
            |editor, made| editor.list_annotations(0, made),
        ),
        // The first of the page's, and a field's.
        row("take_annotations", |editor, _| {
            editor.take_annotations(at(3), &[0, 5]) == 2
        }),
        row("add_popup_window", |editor, _| {
            editor.add_popup_window(POPUP).is_some()
        }),
        after(
            "add_image_stamp",
            |editor| Some(vec![editor.add_image(&image())?]),
            |editor, made| {
                let stamp = dict(editor, "<< /Rect [30 100 60 130] /F 4 >>");
                editor.add_image_stamp(0, stamp, made[0]).is_some()
            },
        ),
        row("add_uri_link", |editor, _| {
            let quad = [20.0, 340.0, 60.0, 340.0, 20.0, 360.0, 60.0, 360.0];
            let link = editor.add_uri_link(1, &[quad], "https://example.com/b");
            link.is_some()
        }),
        row("set_link_target", |editor, _| {
            let target = Target::Uri("https://example.com/c".to_owned());
            editor.set_link_target(LINK, &target)
        }),
        after(
            "refresh_annotations",
            |editor| {
                let square = square(editor, "1 0 0");
                let added = editor.add_annotation(0, square)?;
                let blue = also(editor, added, "<< /C [0 0 1] >>");
                editor.put(added, Object::Dict(blue));
                Some(vec![added])
            },
            |editor, made| editor.refresh_annotations(0).as_deref() == Some(made),
        ),
        row("redraw_annotation", |editor, _| {
            editor.redraw_annotation(SQUARE)
        }),
        row("update_annotation", |editor, _| {
            let other = also(editor, SQUARE, "<< /C [0 1 1] >>");
            editor.update_annotation(SQUARE, other, None)
        }),
        row("annotation_object", |editor, _| {
            editor.annotation_object(0, 11).is_some()
        }),
        row("add_drawn", |editor, _| {
            let dict = dict(
                editor,
                "<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] >>",
            );
            let data = b"0 0 1 1 re f".to_vec();
            let _ = editor.add_drawn(Drawn {
                form: StreamData { dict, data },
                objects: Vec::new(),
            });
            true
        }),
        after("set_annotation_appearance", one_form, |editor, made| {
            let normal = AppearanceKind::Normal;
            editor.set_annotation_appearance(SQUARE, normal, None, made[0])
        }),
        row("set_annotation_drawing", |editor, _| {
            let source = other();
            let page = pages::at(&source, 0).expect("a page");
            let drawing = PageDrawing {
                source: &source,
                page: &page,
                annotations: &[0],
                shows: &|_| None,
            };
            let normal = AppearanceKind::Normal;
            editor.set_annotation_drawing(SQUARE, normal, None, &drawing)
        }),
        row("remove_annotation_appearance", |editor, _| {
            editor.remove_annotation_appearance(PICTURED, AppearanceKind::Down, None)
        }),
        row("remove_annotation", |editor, _| {
            editor.remove_annotation(NOTE).is_some()
        }),
        row("remove_annotations", |editor, _| {
            let some = BTreeMap::from([(0, vec![0, 3])]);
            editor.remove_annotations(&some).is_some()
        }),
        after(
            "tie",
            |editor| {
                editor.remove_entry("14 0 R/Popup").ok()?;
                Some(Vec::new())
            },
            |editor, _| {
                let was = first_said(editor, NOTE);
                editor.tie(NOTE, &was);
                true
            },
        ),
        row("flatten_annotations", |editor, _| {
            editor.flatten_annotations(0).is_some_and(|drawn| drawn > 0)
        }),
        row("flatten", |editor, _| {
            editor.flatten(&[0, 1], FlattenPolicy::default()).is_some()
        }),
    ]
}

/// The dictionary that the object `r` is in the file.
fn first_said(editor: &DocumentEditor, r: ObjRef) -> Dict {
    let object = editor.document().get(r).expect("it is read");
    object.as_dict().cloned().expect("a dictionary")
}

fn on_the_document() -> Vec<Row> {
    vec![
        row("set_article_threads", |editor, _| {
            let thread = ArticleThread {
                info: Metadata {
                    title: Some("a story".to_owned()),
                    ..Metadata::default()
                },
                beads: [0, 2].map(|page| Bead { page, rect: RECT }).to_vec(),
            };
            editor.set_article_threads(&[thread]).is_ok()
        }),
        row("set_portfolio", in_folders_now),
        after("set_portfolio_details", in_folders, |editor, _| {
            let detail = PortfolioDetail {
                field: "who".to_owned(),
                value: Some(PortfolioValue::Text("me".to_owned())),
                prefix: None,
            };
            let set = editor.set_portfolio_details("a.txt", &[detail]);
            set.is_ok()
        }),
        after("move_portfolio_file", in_folders, |editor, _| {
            let moved = editor.move_portfolio_file("a.txt", Some(1));
            moved.is_ok()
        }),
        row("add_named_destination", |editor, _| {
            editor.add_named_destination(b"here", 0, DestKind::Fit)
        }),
        after(
            "retire_all",
            |editor| {
                editor.remove_entry("/Root/Outlines").ok()?;
                Some(Vec::new())
            },
            |editor, _| {
                let links = [&b"First"[..], b"Last", b"Next"].map(|key| editor.intern(key));
                editor.retire_all(&[(Object::Ref(OUTLINE), &links)]);
                true
            },
        ),
        row("set_page_labels", |editor, _| {
            let range = PageLabelRange {
                first_page: 0,
                style: LabelStyle::LettersUpper,
                prefix: Some("p".to_owned()),
                start: 2,
            };
            editor.set_page_labels(&[range]).is_ok()
        }),
        row("shift_page_labels", |editor, _| {
            editor.shift_page_labels(1, 2).is_ok()
        }),
        row("label_as_at", |editor, _| {
            editor.label_as_at(&[2, 0, 1]);
            true
        }),
        row("set_outline", |editor, _| {
            let entry = OutlineEntry {
                title: "All".to_owned(),
                target: Some(Target::Page {
                    index: 2,
                    view: DestKind::Fit,
                }),
                ..OutlineEntry::default()
            };
            editor.set_outline(&[entry])
        }),
        row("set_viewer_preferences", |editor, _| {
            let bare = ViewerPreferences {
                hide_toolbar: Some(true),
                ..ViewerPreferences::default()
            };
            editor.set_viewer_preferences(&bare)
        }),
        row("set_language", |editor, _| editor.set_language(Some("fr"))),
        row("set_page_mode", |editor, _| {
            editor.set_page_mode(Some(PageMode::UseThumbs))
        }),
        row("set_page_layout", |editor, _| {
            editor.set_page_layout(Some(PageArrangement::OneColumn))
        }),
        row("set_mark_info", |editor, _| {
            let unmarked = MarkInfo {
                marked: Some(false),
                ..MarkInfo::default()
            };
            editor.set_mark_info(&unmarked)
        }),
        row("attach_file", |editor, _| {
            editor.attach_file(&file("d.txt", b"d")).is_ok()
        }),
        row("attach_encrypted_payload", |editor, _| {
            let encryption = PayloadEncryption::new("Standard");
            let attached = editor.attach_encrypted_payload(&file("d.pdf", b"d"), &encryption);
            attached.is_ok()
        }),
        row("embed_file", |editor, _| {
            editor.embed_file(&file("d.txt", b"d")).is_ok()
        }),
        row("replace_attached_file", |editor, _| {
            let other = file("a.txt", b"another");
            editor.replace_attached_file(&other).is_ok()
        }),
        row("detach_file", |editor, _| {
            editor.detach_file("a.txt").is_ok()
        }),
        row("detach_files", |editor, _| {
            editor.detach_files(&["a.txt", "b.txt"]).is_ok()
        }),
        after(
            "leave_files",
            |editor| {
                editor.remove_entry("17 0 R/FS").ok()?;
                Some(Vec::new())
            },
            |editor, _| {
                let was = first_said(editor, ATTACHMENT);
                editor.leave_files(ATTACHMENT, &was);
                true
            },
        ),
        row("take_output_intents", |editor, _| {
            editor.take_output_intents(&other())
        }),
        row("set_layer_visible", |editor, _| {
            editor.set_layer_visible(LAYER, false)
        }),
        row("add_layer", |editor, _| {
            let _ = editor.add_layer("More", true, &LayerUsage::default());
            true
        }),
        row("remove_layer", |editor, _| editor.remove_layer(LAYER)),
        row("set_layer_of", |editor, _| {
            editor.set_layer_of(SQUARE, Some(LAYER))
        }),
        row("add_layer_membership", |editor, _| {
            let membership = LayerMembership::new(LayerPolicy::AllOff, [LAYER]);
            editor.add_layer_membership(&membership).is_some()
        }),
        row("add_layer_configuration", |editor, _| {
            let more = NewLayerConfiguration::new("More");
            editor.add_layer_configuration(&more).is_some()
        }),
        after(
            "remove_layer_configuration",
            shown_otherwise,
            |editor, _| editor.remove_layer_configuration(0),
        ),
        after(
            "choose_layer_configuration",
            shown_otherwise,
            |editor, _| editor.choose_layer_configuration(0),
        ),
        row("set_layer_order", |editor, _| {
            editor.set_layer_order(None, None)
        }),
        after("set_radio_layers", shown_otherwise, |editor, made| {
            let of_both = [vec![LAYER, made[0]]];
            editor.set_radio_layers(Some(0), Some(&of_both))
        }),
        row("set_layer_locked", |editor, _| {
            editor.set_layer_locked(None, LAYER, true)
        }),
        row("set_layer_visible_in", |editor, _| {
            editor.set_layer_visible_in(None, LAYER, false)
        }),
        row("set_title", |editor, _| {
            let _ = editor.set_title("After");
            true
        }),
        row("set_author", |editor, _| {
            let _ = editor.set_author("Me");
            true
        }),
        row("set_subject", |editor, _| {
            let _ = editor.set_subject("This");
            true
        }),
        row("set_keywords", |editor, _| {
            let _ = editor.set_keywords("one, two");
            true
        }),
        row("set_creator", |editor, _| {
            let _ = editor.set_creator("A hand");
            true
        }),
        row("set_producer", |editor, _| {
            let _ = editor.set_producer("Another hand");
            true
        }),
        row("set_creation_date", |editor, _| {
            editor.set_creation_date(DAY).is_some()
        }),
        row("set_modification_date", |editor, _| {
            editor.set_modification_date(DAY).is_some()
        }),
        row("set_trapped", |editor, _| {
            let _ = editor.set_trapped(Trapped::True);
            true
        }),
        row("set_xmp_metadata", |editor, _| {
            let packet = PACKET.replace("before", "after");
            editor.set_xmp_metadata(packet.as_bytes()).is_some()
        }),
        row("sanitise", |editor, _| {
            let what = Sanitise {
                javascript: true,
                embedded_files: true,
                ..Sanitise::default()
            };
            let _ = editor.sanitise(&what);
            true
        }),
        row("note_encrypted_source", |editor, _| {
            editor.note_encrypted_source();
            true
        }),
        row("declare_extension", |editor, _| {
            let extension = DeveloperExtension::new("TNKR", (1, 7), 1);
            editor.declare_extension(&extension)
        }),
        row("set_info", |editor, _| {
            editor.set_info(b"Department", "Ours");
            true
        }),
        row("update_catalog", |editor, _| {
            let (key, value) = (editor.intern(b"Lang"), object(editor, "(de)"));
            editor.update_catalog(|catalog| {
                catalog.insert(key, value);
            })
        }),
        row("set_catalog", |editor, _| {
            let (key, value) = (editor.intern(b"Lang"), object(editor, "(fr)"));
            let mut catalog = editor.catalog().expect("it has one");
            catalog.insert(key, value);
            editor.set_catalog(catalog)
        }),
        row("add_validation_data", |editor, _| {
            let mut data = ValidationData::new();
            data.certificates = vec![vec![0x30, 0]];
            editor.add_validation_data(&data)
        }),
    ]
}

fn in_folders_now(editor: &mut DocumentEditor, _: &[ObjRef]) -> bool {
    in_folders(editor).is_some()
}

fn on_forms() -> Vec<Row> {
    vec![
        row("set_field_value", |editor, _| {
            editor.set_field_value("net", "200")
        }),
        row("fill_field", |editor, _| {
            editor.fill_field("net", "200").is_ok()
        }),
        row("set_field_values", |editor, _| {
            let values = [("net", "200"), ("rate", "0.1")];
            editor.set_field_values(&values).is_ok()
        }),
        row("set_calculated_values", |editor, _| {
            let values = [("total", "7")];
            let set = editor.set_calculated_values(&values);
            set.is_ok()
        }),
        row("recalculate", |editor, _| editor.recalculate().is_ok()),
        row("recalculate_under", |editor, _| {
            let done = editor.recalculate_under(ScriptPolicy::default());
            done.is_ok()
        }),
        row("set_checkbox", |editor, _| {
            editor.set_checkbox("agree", true)
        }),
        row("select_radio", |editor, _| {
            editor.select_radio("colour", "Red")
        }),
        after("select_options", listed, |editor, _| {
            editor.select_options("size", &[2]).is_ok()
        }),
        after(
            "fill_rich_text",
            |editor| {
                let kind = NewFieldKind::Text {
                    page: 1,
                    rect: RECT,
                    value: None,
                    max_len: None,
                };
                let mut field = NewField::new("rich", kind);
                field.flags = flags::RICH_TEXT;
                Some(vec![editor.add_field(&field).ok()?])
            },
            |editor, _| {
                let rich = "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>new</p></body>";
                editor.fill_rich_text("rich", "new", rich).is_ok()
            },
        ),
        row("give", |editor, _| {
            let given = Given::Value("200".into());
            field_named(editor, "net").is_some_and(|net| editor.give(&net, &given).is_ok())
        }),
        after("give_all", listed, |editor, _| {
            let values = [("net", "200"), ("size", "")];
            let given = editor.give_all(&values, |_, _, value: &str| {
                Ok(match value {
                    "" => Given::Options(vec![1]),
                    text => Given::Value(text.into()),
                })
            });
            given.is_ok()
        }),
        row("reset_form", |editor, _| {
            let _ = editor.reset_form();
            true
        }),
        row("reset_fields", |editor, _| {
            let net = ActionTarget::Field("net".to_owned());
            let _ = editor.reset_fields(&FieldSelection::Only(vec![net]));
            true
        }),
        after(
            "unsign",
            |editor| {
                let kind = NewFieldKind::Signature {
                    page: 1,
                    rect: RECT,
                };
                let field = editor.add_field(&NewField::new("seal", kind)).ok()?;
                let mut dict = editor.get(field)?.as_dict()?.clone();
                let mut signature = Dict::new();
                let range = [0, 10, 20, 30].map(Object::Int);
                signature.insert(editor.intern(b"ByteRange"), Object::Array(range.to_vec()));
                dict.insert(editor.intern(b"V"), Object::Dict(signature));
                editor.put(field, Object::Dict(dict));
                Some(vec![field])
            },
            |editor, made| editor.unsign(made[0]),
        ),
        row("set_actions", |editor, _| {
            let next = Action::Named(b"NextPage".to_vec());
            editor.set_actions(&ActionPlace::Open, &[next]).is_ok()
        }),
        after("associate_file", of_version_two, |editor, _| {
            let file = associated("new.txt");
            editor.associate_file(&FileHolder::Page(0), &file).is_ok()
        }),
        after(
            "remove_associated_file",
            |editor| {
                of_version_two(editor)?;
                let file = associated("new.txt");
                editor.associate_file(&FileHolder::Page(0), &file).ok()?;
                Some(Vec::new())
            },
            |editor, _| {
                let gone = editor.remove_associated_file(&FileHolder::Page(0), 0);
                gone == Ok(Detached::Deleted)
            },
        ),
        row("set_document_script", |editor, _| {
            editor.set_document_script("new", "var added;").is_ok()
        }),
        after(
            "remove_document_script",
            |editor| {
                editor.set_document_script("new", "var added;").ok()?;
                Some(Vec::new())
            },
            |editor, _| editor.remove_document_script("new") == Ok(true),
        ),
        row("perform", |editor, _| {
            let hide = Action::Hide {
                targets: vec![ActionTarget::Object(SQUARE)],
                hide: true,
            };
            matches!(editor.perform(hide), Performed::Applied(done) if done.changed == [SQUARE])
        }),
        row("add_field", |editor, _| {
            let kind = NewFieldKind::Text {
                page: 1,
                rect: RECT,
                value: Some("new".to_owned()),
                max_len: None,
            };
            let added = editor.add_field(&NewField::new("more", kind));
            added.is_ok()
        }),
        row("add_fields", |editor, _| {
            let button = |name| {
                let kind = NewFieldKind::Checkbox {
                    page: 1,
                    rect: RECT,
                    export: "Yes".to_owned(),
                    checked: true,
                };
                NewField::new(name, kind)
            };
            let added = editor.add_fields(&["first", "second"].map(button));
            added.is_ok_and(|added| added.len() == 2)
        }),
        row("spawn_page", |editor, _| {
            editor.spawn_page(b"REPEAT", 3).is_ok()
        }),
        row("make_pages", |editor, _| {
            // One of the page that all the fields are on, which are parted for it, and of the
            // template over that.
            let [form, over] =
                [(at(3), b"FORM"), (at(6), b"OVER")].map(|(template, name)| LaidTemplate {
                    other: None,
                    template: Some(template),
                    name: name.to_vec(),
                    is_renamed: false,
                });
            // And one of a page of another document.
            let of_another = LaidTemplate {
                other: Some(0),
                ..form.clone()
            };
            let mut others = [TemplateSource::new(&other())];
            let pages = [vec![form, over], vec![of_another]];
            let made = editor.make_pages(&pages, &mut others, &mut { usize::MAX });
            let all_laid = made
                .pages
                .iter()
                .flat_map(|page| &page.templates)
                .all(Result::is_ok);
            made.pages.len() == 2 && all_laid && editor.page_count() == 5
        }),
        row("page_as_a_look", |editor, _| {
            let mut room = usize::MAX;
            editor.page_as_a_look(at(3), None, &mut room).is_some()
        }),
        row("restate_flags", |editor, _| {
            let Some(net) = field_named(editor, "net") else {
                return false;
            };
            editor.restate_flags(&[(net.reference, net.flags, FlagChange::To(1))]);
            field_named(editor, "net").is_some_and(|net| net.is_read_only())
        }),
        after("restate_options", listed, |editor, _| {
            let options = ["none".to_owned()];
            let size = field_named(editor, "size");
            size.is_some_and(|size| editor.restate_options(&size, &options).options == options)
        }),
        after("settle_looks", unsettled, |editor, _| {
            editor.settle_looks();
            true
        }),
        row("redraw_field", |editor, _| {
            let net = field_named(editor, "net");
            net.is_some_and(|net| editor.redraw_field(&net).is_empty())
        }),
        row("dress_fields", |editor, _| {
            let dressing = Dressing {
                flags: Some(FlagChange::By { set: 4, clear: 0 }),
                ..Dressing::default()
            };
            let net = field_named(editor, "net");
            net.is_some_and(|net| editor.dress_fields(&[(&net, dressing)]).is_empty())
        }),
        row("add_document_scripts", |editor, _| {
            let scripts = [("new".to_owned(), "var a = 1;".to_owned())];
            editor.add_document_scripts(&scripts).is_ok()
        }),
    ]
}

/// The field of this name.
/// Has the document declare PDF 2.0, which some of what is put into one is from.
fn of_version_two(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    let (key, two) = (editor.intern(b"Version"), editor.intern(b"2.0"));
    let declare = |catalog: &mut Dict| {
        catalog.insert(key, Object::Name(two));
    };
    editor.update_catalog(declare).then(Vec::new)
}

fn associated(name: &str) -> NewAssociatedFile {
    NewAssociatedFile::new(name, "text/plain", FileRelationship::Data, b"new".to_vec())
}

fn field_named(editor: &DocumentEditor, name: &str) -> Option<Field> {
    editor.fields().into_iter().find(|field| field.name == name)
}

/// The form as one whose looks are for whoever shows it to draw.
fn unsettled(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    let form = editor.catalog()?.get_ref(editor.intern(b"AcroForm"))?;
    let mut dict = editor.get(form)?.as_dict()?.clone();
    dict.insert(editor.intern(b"NeedAppearances"), Object::Bool(true));
    editor.put(form, Object::Dict(dict));
    Some(vec![form])
}

/// A list with a field of its own, `size`, of whose three options the first is selected.
fn listed(editor: &mut DocumentEditor) -> Option<Vec<ObjRef>> {
    let options = ["small", "middling", "large"].map(ChoiceOption::new);
    let kind = NewFieldKind::ListBox {
        page: 1,
        rect: RECT,
        options: options.to_vec(),
        selected: vec![0],
        top: 0,
    };
    Some(vec![editor.add_field(&NewField::new("size", kind)).ok()?])
}

fn on_objects() -> Vec<Row> {
    vec![
        row("allocate", |editor, _| {
            let _ = editor.allocate();
            true
        }),
        after(
            "record_copy",
            |editor| Some(vec![editor.allocate()]),
            |editor, made| {
                editor.record_copy(made[0], SQUARE);
                true
            },
        ),
        row("transaction", |editor, _| {
            let done: Result<(), ()> = editor.transaction(|editor| {
                let own = editor.allocate();
                editor.put(own, Object::Int(7));
                let _ = editor.set_title("After");
                Ok(())
            });
            done.is_ok()
        }),
        row("if_arrived", |editor, _| {
            let done = editor.if_arrived(|editor| {
                let own = editor.allocate();
                editor.put(own, Object::Int(7));
                editor.set_title("After")
            });
            done.is_ok()
        }),
        row("put", |editor, _| {
            let other = also(editor, SQUARE, "<< /Contents (another) >>");
            editor.put(SQUARE, Object::Dict(other));
            true
        }),
        row("put_stream", |editor, _| {
            let dict = Dict::new();
            let data = b"1 0 0 rg 20 20 50 50 re f".to_vec();
            editor.put_stream(at(11), StreamData { dict, data });
            true
        }),
        row("put_stated", |editor, _| {
            let other = also(editor, SQUARE, "<< /CA 0.123456789 >>");
            editor.put_stated(SQUARE, Object::Dict(other));
            true
        }),
        row("put_stream_stated", |editor, _| {
            let dict = Dict::new();
            let data = b"1 0 0 rg 20 20 50 50 re f".to_vec();
            editor.put_stream_stated(at(11), StreamData { dict, data });
            true
        }),
        row("put_dict_stated", |editor, _| {
            let other = also(editor, SQUARE, "<< /CA 0.123456789 >>");
            editor.put_dict_stated(SQUARE, other)
        }),
        after(
            "delete",
            |editor| {
                editor.remove_entry("3 0 R/Annots/3").ok()?;
                Some(Vec::new())
            },
            |editor, _| {
                editor.delete(LINK);
                true
            },
        ),
        row("set_entry", |editor, _| {
            let value = object(editor, "(de)");
            editor.set_entry("/Root/Lang", value).is_ok()
        }),
        row("remove_entry", |editor, _| {
            editor.remove_entry("/Root/Lang").is_ok()
        }),
        row("internalise_stream", |editor, _| {
            let done = editor.internalise_stream(OUTSIDE, vec![7]);
            done.is_ok()
        }),
        row("set_trailer_entry", |editor, _| {
            let key = editor.intern(b"Mark");
            editor.set_trailer_entry(key, Object::Int(7))
        }),
        row("add_name_tree", |editor, _| {
            let entry = (b"one".to_vec(), Object::Int(1));
            editor.add_name_tree(vec![entry]).is_ok()
        }),
        row("add_name_tree_stated", |editor, _| {
            let entry = (b"one".to_vec(), Object::Int(1));
            editor.add_name_tree_stated(vec![entry]).is_ok()
        }),
        row("add_number_tree", |editor, _| {
            let entry = (1, Object::Int(1));
            editor.add_number_tree(vec![entry]).is_ok()
        }),
        row("add_number_tree_stated", |editor, _| {
            let entry = (1, Object::Int(1));
            editor.add_number_tree_stated(vec![entry]).is_ok()
        }),
        row("add_to_unicode", |editor, _| {
            let texts = BTreeMap::from([(66, "fi".to_owned())]);
            editor.add_to_unicode(at(7), &texts).is_ok()
        }),
        after("delete_unreached", one_form, |editor, made| {
            editor.delete_unreached(made) == 1
        }),
        after("shed_loose", one_form, |editor, _| {
            editor.shed_loose();
            true
        }),
        row("rename_keys", |editor, _| {
            let mut renamed = |_: &[u8], key: &[u8]| (key == b"there").then(|| b"here".to_vec());
            editor.rename_keys(&mut renamed) == 1
        }),
        Row {
            of: tagged,
            ..row("leave_items", |editor, _| {
                let gone = BTreeMap::from([((3, Some(0)), true)]);
                let mut holders = editor.holders();
                editor.leave_items(&mut holders, &gone).elements == 1
            })
        },
        Row {
            of: tagged,
            ..row("claim_content", |editor, _| {
                editor.claim_content(&BTreeSet::from([(0, Some(0))]), at(8));
                true
            })
        },
        Row {
            of: tagged,
            ..after(
                "forget_identifiers",
                |editor| {
                    let tree = dict(editor, "<< /Names [(one) 7 0 R] >>");
                    editor.set_entry("5 0 R/IDTree", Object::Dict(tree)).ok()?;
                    Some(Vec::new())
                },
                |editor, _| {
                    editor.forget_identifiers(&[at(7)], &HashSet::from([b"one".to_vec()]));
                    true
                },
            )
        },
        row("graft", |editor, _| {
            let mut map = GraftMap::new(other());
            let copy = editor.graft(&mut map, &Object::Ref(at(8)));
            copy.as_objref().is_some()
        }),
        after(
            "graft_as",
            |editor| Some(vec![editor.allocate()]),
            |editor, made| {
                let mut map = GraftMap::new(other());
                editor.graft_as(&mut map, at(8), made[0])
            },
        ),
        row("graft_page", |editor, _| {
            let mut map = GraftMap::new(other());
            editor.graft_page(&mut map, 0, 1).is_some()
        }),
        row("copy_object", |editor, _| {
            let copy = editor.copy_object(&Object::Ref(at(7)));
            copy.as_objref().is_some()
        }),
    ]
}

fn on_pages() -> Vec<Row> {
    vec![
        row("set_page_boundary", |editor, _| {
            let boundary = PageBoundary::MediaBox;
            editor.set_page_boundary(0, boundary, 0.0, 0.0, 310.0, 410.0)
        }),
        row("set_crop_box", |editor, _| {
            editor.set_crop_box(0, 5.0, 5.0, 295.0, 395.0)
        }),
        row("set_bleed_box", |editor, _| {
            editor.set_bleed_box(0, 5.0, 5.0, 295.0, 395.0)
        }),
        row("set_trim_box", |editor, _| {
            editor.set_trim_box(0, 5.0, 5.0, 295.0, 395.0)
        }),
        row("set_art_box", |editor, _| {
            editor.set_art_box(0, 5.0, 5.0, 295.0, 395.0)
        }),
        row("state_inherited", |editor, _| {
            editor.state_inherited(&[0, 1]) == [0, 1]
        }),
        row("delete_page", |editor, _| editor.delete_page(1)),
        row("move_page", |editor, _| editor.move_page(0, 2)),
        row("rotate_page", |editor, _| editor.rotate_page(0, 90)),
        row("set_page_transition", |editor, _| {
            let transition = PageTransition {
                style: TransitionStyle::Dissolve,
                duration: 2.0,
            };
            editor.set_page_transition(0, Some(&transition))
        }),
        row("set_page_duration", |editor, _| {
            editor.set_page_duration(0, Some(3.0))
        }),
        row("set_page_thumbnail", |editor, _| {
            editor.set_page_thumbnail(0, &image()).is_some()
        }),
        row("remove_page_thumbnails", |editor, _| {
            editor.remove_page_thumbnails(&[0, 1, 2]) == 1
        }),
        row("insert_page", |editor, _| {
            editor.insert_page(1, 100.0, 100.0).is_some()
        }),
        row("import_page", |editor, _| {
            editor.import_page(&other(), 0, 1).is_some()
        }),
        row("import_pages", |editor, _| {
            editor.import_pages(&other(), &[0, 1], 3).is_some()
        }),
        row("keep_pages", |editor, _| editor.keep_pages(&[2, 0])),
        after(
            "forget_removed_pages",
            |editor| editor.delete_page(1).then(Vec::new),
            |editor, _| editor.forget_removed_pages(),
        ),
        Row {
            of: twice,
            ..row("part_page", |editor, _| {
                let own = editor.part_page(1);
                own.is_some_and(|page| page != at(3))
            })
        },
        row("lay_out_pages", |editor, _| {
            let half = Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 150.0,
                y1: 200.0,
            };
            let layout = PageLayout {
                page: 0,
                matrix: [0.5, 0.0, 0.0, 0.5, 0.0, 0.0],
                boxes: vec![(PageBoundary::MediaBox, half)],
                cut: None,
            };
            editor.lay_out_pages(&[layout])
        }),
        row("append_content", |editor, _| {
            editor.append_content(0, b"0 0 5 5 re f")
        }),
        after("add_resource", one_form, |editor, made| {
            let named = editor.add_resource(0, b"XObject", b"Fm", Object::Ref(made[0]));
            named.is_some()
        }),
        after("stamp", one_form, |editor, made| {
            editor.stamp(0, made[0], StampPlacement::Over).is_some()
        }),
        after("stamp_marked", one_form, |editor, made| {
            let empty = Dict::new();
            let marked = Some((&b"Artifact"[..], &empty));
            let name = editor.stamp_marked(0, made[0], StampPlacement::Under, marked);
            name.is_some()
        }),
        after("unstamp", stamped, |editor, _| {
            editor.unstamp(0, b"Stamp0").is_some()
        }),
        after("restamp", stamped, |editor, made| {
            editor.restamp(0, b"Stamp0", made[1], None).is_some()
        }),
        row("add_form", |editor, _| {
            form(editor, b"0 0 30 30 re f").is_some()
        }),
        row("add_image", |editor, _| {
            editor.add_image(&image()).is_some()
        }),
        row("import_page_as_form", |editor, _| {
            editor.import_page_as_form(&other(), 0, None).is_some()
        }),
        row("import_pages_as_forms", |editor, _| {
            let second = PageForm {
                page: 1,
                ..PageForm::default()
            };
            editor.import_pages_as_forms(&other(), &[second]).is_some()
        }),
        row("import_shown_pages", |editor, _| {
            editor.import_shown_pages(&other(), &[0]).is_some()
        }),
    ]
}

// ---- what a state is told by ---------------------------------------------------

fn update() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// What an editor has made of its document: all that a save writes of it, and what it says
/// of itself beside that.
#[derive(PartialEq)]
struct State {
    /// An update of the file, a rewrite of it, and one of what is reached, in containers.
    saves: [Vec<u8>; 3],
    /// How much there is of each thing, with the number the next object is given.
    counts: String,
    /// The copies of objects that it knows of.
    copies: Vec<(ObjRef, ObjRef)>,
    /// Whether it may be written in the clear.
    is_clear: bool,
}

impl State {
    fn of(editor: &DocumentEditor) -> State {
        let whole = WriteOptions::default();
        let reached = WriteOptions {
            garbage_collect: true,
            object_streams: true,
            ..WriteOptions::default()
        };
        State {
            is_clear: editor.check_save(&whole).is_ok(),
            saves: [update(), whole, reached].map(|options| editor.save(&options)),
            counts: format!("{:?}", editor.checkpoint()),
            copies: editor.copies(),
        }
    }

    /// Holds this to be the state `other` is, which is a long thing to print.
    #[track_caller]
    fn is(&self, other: &State, when: &str) {
        assert_eq!(self.counts, other.counts, "{when}");
        assert!(self == other, "{when}, what is saved is other than it was");
    }
}

fn opened(of: fn() -> Vec<u8>) -> Arc<CosDocument> {
    whole("the document that is edited", of())
}

/// Every operation is one entry of the journal, by its name. Undone, it leaves the editor in
/// the state there was before it, down to the bytes each kind of save writes; done again, in
/// the one it left; and called again where it is undone, it does what it did.
#[test]
fn every_operation_undoes_to_the_previous_save() {
    for row in operations() {
        let Row {
            name,
            of,
            before,
            run,
        } = row;
        let document = opened(of);
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        let made = before(&mut editor).expect("the document has something for it");
        editor.keep_journal();
        assert_eq!(editor.undo(), None, "{name}: nothing is done yet");

        let was = State::of(&editor);
        assert!(run(&mut editor, &made), "{name} was not taken");
        let is = State::of(&editor);
        assert!(was != is, "{name} changed nothing");
        for save in &is.saves[..2] {
            written_support::rewritten(name, document.bytes(), save.as_slice());
        }

        assert_eq!(editor.undo().as_deref(), Some(name));
        State::of(&editor).is(&was, &format!("{name}, undone"));
        assert_eq!(editor.undo(), None, "{name} is one entry");
        assert_eq!(editor.redo().as_deref(), Some(name));
        State::of(&editor).is(&is, &format!("{name}, done again"));
        assert_eq!(editor.redo(), None, "{name} is one entry");

        assert_eq!(editor.undo().as_deref(), Some(name));
        assert!(run(&mut editor, &made), "{name} was not taken again");
        State::of(&editor).is(&is, &format!("{name}, called again"));
        assert_eq!(editor.redo(), None, "{name}: it is done anew");
    }
}

/// A session of many operations is undone, one after the other, to the file it began with,
/// and done again to where it was left, by way of every state there was.
#[test]
fn a_session_goes_back_to_its_start_and_forward_again() {
    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    rows.extend(operations().into_iter().map(|row| (row.name, row)));
    let mut editor = DocumentEditor::new(opened(furnished));
    editor.keep_journal();
    let steps = [
        "set_title",
        "add_annotation",
        "redraw_annotation",
        "update_annotation",
        "rotate_page",
        "set_field_values",
        "recalculate",
        "remove_annotation",
        "insert_page",
        "transaction",
        "set_outline",
        "attach_file",
        "move_page",
        "flatten",
        "delete_page",
        "sanitise",
        "set_info",
    ];
    let mut states = vec![State::of(&editor)];
    for step in steps {
        assert!((rows[step].run)(&mut editor, &[]), "{step} was not taken");
        states.push(State::of(&editor));
    }
    // To and fro on the way: how it got there is nothing to a state.
    for (back, forth) in [(3, 2), (5, 5), (steps.len() - 1, 0)] {
        for _ in 0..back {
            assert!(editor.undo().is_some());
        }
        for _ in 0..forth {
            assert!(editor.redo().is_some());
        }
    }
    State::of(&editor).is(&states[0], "all of it undone");
    assert_eq!(editor.undo(), None);
    for (step, state) in steps.iter().zip(&states[1..]) {
        assert_eq!(editor.redo().as_deref(), Some(*step));
        State::of(&editor).is(state, step);
    }
    assert_eq!(editor.redo(), None);
    for (step, state) in steps.iter().zip(&states).rev() {
        assert_eq!(editor.undo().as_deref(), Some(*step));
        State::of(&editor).is(state, step);
    }
}

fn rotate(editor: &mut DocumentEditor, page: u32) {
    assert!(editor.rotate_page(page, 90));
}

/// What is refused, rolled back or found to be nothing to do is no entry, and leaves what
/// was undone to be done again. What does change something is the end of that.
#[test]
fn what_changes_nothing_is_no_entry() {
    let mut editor = DocumentEditor::new(opened(furnished));
    rotate(&mut editor, 0);
    assert_eq!((editor.undo(), editor.redo()), (None, None), "none is kept");
    editor.keep_journal();
    assert_eq!(editor.undo(), None, "it was done before one was kept");
    rotate(&mut editor, 1);
    let is = State::of(&editor);
    assert_eq!(editor.undo().as_deref(), Some("rotate_page"));

    let was = State::of(&editor);
    assert!(!editor.rotate_page(99, 90));
    assert!(editor.fill_field("no such field", "1").is_err());
    let refused: Result<(), &str> = editor.transaction(|editor| {
        rotate(editor, 2);
        assert_eq!(
            (editor.undo(), editor.redo()),
            (None, None),
            "it has not ended"
        );
        Err("changed its mind")
    });
    assert!(refused.is_err());
    assert_eq!(editor.refresh_annotations(1), Some(Vec::new()));
    assert_eq!(editor.undo(), None);
    State::of(&editor).is(&was, "nothing was done");
    // One that keeps a journal goes on with it.
    editor.keep_journal();
    assert_eq!(editor.redo().as_deref(), Some("rotate_page"));
    State::of(&editor).is(&is, "done again");

    assert!(editor.undo().is_some());
    rotate(&mut editor, 2);
    assert_eq!(editor.redo(), None);
    assert!(editor.undo().is_some());
    editor.end_journal();
    assert_eq!((editor.undo(), editor.redo()), (None, None));
    State::of(&editor).is(&was, "the document stays as it stands");
}

/// Whatever is done within an operation is part of it: it is undone whole, by the name its
/// caller gave it, once it has ended.
#[test]
fn an_operation_of_others_is_one_entry() {
    let mut editor = DocumentEditor::new(opened(furnished));
    let turn = |editor: &mut DocumentEditor| {
        editor.operation("turn both pages", |editor| {
            rotate(editor, 0);
            let within = editor.operation("the other", |editor| {
                rotate(editor, 1);
                (editor.undo(), editor.redo())
            });
            assert_eq!(within, (None, None), "neither has ended");
            7
        })
    };
    let start = State::of(&editor);
    assert_eq!(turn(&mut editor), 7, "it is run where no journal is kept");
    let turned = State::of(&editor);
    assert!(start != turned);

    let mut editor = DocumentEditor::new(opened(furnished));
    editor.keep_journal();
    assert_eq!(turn(&mut editor), 7);
    State::of(&editor).is(&turned, "in a journal or not");
    assert_eq!(editor.undo().as_deref(), Some("turn both pages"));
    State::of(&editor).is(&start, "undone whole");
    assert_eq!(editor.undo(), None);
    assert_eq!(editor.redo().as_deref(), Some("turn both pages"));
    State::of(&editor).is(&turned, "done again");

    // A name is as long as one may be, and is not cut within a character.
    let long = "\u{e9}".repeat(limits::MAX_OPERATION_NAME);
    editor.operation(&long, |editor| rotate(editor, 2));
    let kept = editor.undo().expect("it is an entry");
    assert_eq!(kept.len(), limits::MAX_OPERATION_NAME - 1);
    assert!(long.starts_with(&kept));

    // One within which the journal is ended, and another begun, is no entry of that.
    editor.operation("not kept", |editor| {
        rotate(editor, 0);
        editor.end_journal();
        editor.keep_journal();
        rotate(editor, 1);
    });
    rotate(&mut editor, 2);
    let names = std::iter::from_fn(|| editor.undo()).collect::<Vec<_>>();
    assert_eq!(names, ["rotate_page", "rotate_page"]);
}

/// **What is done between a begin and an end is the entry a closure's is**: its name, what
/// it holds and what it is undone to; one within another is part of that, and one that is
/// dropped has ended.
#[test]
fn an_operation_that_is_begun_and_ended_is_the_entry_a_closures_is() {
    let entries = |turn: fn(&mut DocumentEditor)| {
        let mut editor = DocumentEditor::new(opened(furnished));
        editor.keep_journal();
        turn(&mut editor);
        rotate(&mut editor, 2);
        let journal = editor.journal().expect("it is kept");
        let names = std::iter::from_fn(|| editor.undo()).collect::<Vec<_>>();
        (journal, names, State::of(&editor))
    };
    let (journal, names, start) = entries(|editor| {
        editor.operation("turn both pages", |editor| {
            rotate(editor, 0);
            editor.operation("the other", |editor| rotate(editor, 1));
        });
    });
    assert_eq!(names, ["rotate_page", "turn both pages"]);
    let (begun, called, back) = entries(|editor| {
        let both = editor.begin_operation("turn both pages");
        rotate(editor, 0);
        let other = editor.begin_operation("the other");
        rotate(editor, 1);
        assert_eq!(
            (editor.undo(), editor.redo()),
            (None, None),
            "neither has ended"
        );
        other.end();
        assert_eq!(editor.undo(), None, "it is part of what has not ended");
        drop(both);
    });
    assert_eq!(begun, journal);
    assert_eq!(called, names);
    back.is(&start, "undone whole");
}

/// A checkpoint that is restored takes back the entries since it was taken, as a rollback
/// leaves none; and one of a state the journal does not have is an operation like others.
#[test]
fn a_checkpoint_that_is_restored_takes_its_entries_back() {
    let mut editor = DocumentEditor::new(opened(furnished));
    let start = editor.checkpoint();
    rotate(&mut editor, 0);
    editor.keep_journal();
    let begun = State::of(&editor);
    rotate(&mut editor, 1);
    let once = (editor.checkpoint(), State::of(&editor));
    rotate(&mut editor, 2);
    let _ = editor.set_title("After");
    let twice = (editor.checkpoint(), State::of(&editor));
    editor.restore(&once.0);
    State::of(&editor).is(&once.1, "restored");
    assert_eq!(editor.redo(), None);
    assert_eq!(editor.undo().as_deref(), Some("rotate_page"));
    State::of(&editor).is(&begun, "undone");
    assert_eq!(editor.undo(), None, "the ones since are gone");

    // Nothing is taken back by restoring where the editor stands.
    assert_eq!(editor.redo().as_deref(), Some("rotate_page"));
    editor.restore(&once.0);
    assert_eq!(editor.undo().as_deref(), Some("rotate_page"));
    // Neither of these is a state the journal has.
    for (state, by) in [(&start, None), (&twice.0, Some(&twice.1))] {
        editor.restore(state);
        if let Some(by) = by {
            State::of(&editor).is(by, "restored");
        }
        assert_eq!(editor.undo().as_deref(), Some("restore"));
        State::of(&editor).is(&begun, "the restoring undone");
        assert_eq!(editor.undo(), None);
    }
}

/// What the entries hold is bounded: the oldest are let go, and those that are left lead to
/// the states there were. One that is too large by itself is not kept.
#[test]
fn a_journal_holds_no_more_than_it_may() {
    const MEBIBYTE: usize = 1 << 20;
    let mut editor = DocumentEditor::new(opened(furnished));
    editor.keep_journal();
    let fill = |editor: &mut DocumentEditor, step: u8, size: usize| {
        let data = vec![step; size];
        let dict = Dict::new();
        editor.put_stream(at(11), StreamData { dict, data });
    };
    let filled = |editor: &DocumentEditor| editor.stream_bytes(at(11))?.first().copied();
    for step in 0..8 {
        fill(&mut editor, step, MEBIBYTE);
    }
    // Each holds the mebibyte that it replaced, but for the first, which replaced what is in
    // the file.
    editor.limit_journal(3 * MEBIBYTE + MEBIBYTE / 2);
    for step in [6, 5, 4] {
        assert!(editor.undo().is_some());
        assert_eq!(filled(&editor), Some(step));
    }
    assert_eq!(editor.undo(), None, "the ones before were let go");
    for step in [5, 6, 7] {
        assert!(editor.redo().is_some());
        assert_eq!(filled(&editor), Some(step));
    }
    // The newest is held for the oldest.
    fill(&mut editor, 8, MEBIBYTE);
    let undone = std::iter::from_fn(|| editor.undo()).count();
    assert_eq!((undone, filled(&editor)), (3, Some(5)));
    // One undone may be larger than what it replaced was, and is let go where it is too much.
    fill(&mut editor, 9, 4 * MEBIBYTE);
    assert!(editor.undo().is_some());
    assert_eq!((filled(&editor), editor.redo()), (Some(5), None));
    // One that replaces what is too much is no entry that can be undone, nor is any before it.
    fill(&mut editor, 9, 4 * MEBIBYTE);
    fill(&mut editor, 10, 1);
    assert_eq!((editor.undo(), filled(&editor)), (None, Some(10)));
    fill(&mut editor, 11, 1);
    assert!(editor.undo().is_some() && filled(&editor) == Some(10));
    editor.limit_journal(0);
    assert_eq!((editor.undo(), editor.redo()), (None, None));
}

// ---- the sources ---------------------------------------------------------------

/// What takes the editor to change it and is no operation: the journal's own doors, among them
/// the restoring of a checkpoint, which is an entry only where the journal has not the state
/// it is of; what one pass leaves for the next; what is only asked; and the saves that sign,
/// whose field is in the file alone.
const NO_OPERATION: [&str; 21] = [
    "begin_attempt",
    "begin_operation",
    "count_work",
    "end_attempt",
    "end_journal",
    "enter",
    "if_whole",
    "keep_journal",
    "leave_note",
    "limit_journal",
    "operation",
    "page_of_annotation",
    "redo",
    "restore",
    "save_signed",
    "save_timestamped",
    "set_rich_texts",
    "set_stand_ins",
    "take_note",
    "undo",
    "unfit_change",
];

/// The public functions in `source` that take an editor to change it, by name, each with
/// whether the first thing it does is to begin an entry of that name.
fn changing(source: &str) -> Vec<(String, bool)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut is_editor = false;
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        match *line {
            "impl DocumentEditor {" => is_editor = true,
            "}" => is_editor = false,
            _ => {}
        }
        let Some(rest) = line.trim_start().strip_prefix("pub fn ") else {
            continue;
        };
        let opens = |line: &&str| line.ends_with('{');
        let body = at + lines[at..].iter().position(opens).expect("it has a body") + 1;
        let signature = lines[at..body].concat();
        let editor = match () {
            () if is_editor && signature.contains("&mut self") => "self",
            () if signature.contains("editor: &mut DocumentEditor") => "editor",
            () => continue,
        };
        let name = rest.split(['(', '<']).next().unwrap_or_default();
        let entry = format!("let _entry = {editor}.enter(\"{name}\");");
        found.push((name.to_owned(), lines[body].trim() == entry));
    }
    found
}

fn sources(under: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(under).expect("the sources are there") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// Whatever is added to the editor's operations is an entry of the journal by its own name,
/// and has a row in the table above, which holds that it is undone. What is not says here
/// what it needs.
#[test]
fn every_operation_is_an_entry_and_has_a_row() {
    type Names = BTreeSet<String>;
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let (mut entries, mut others) = (Names::new(), Names::new());
    for file in files {
        let source = std::fs::read_to_string(&file).expect("it is read");
        for (name, is_entry) in changing(&source) {
            match is_entry {
                true => entries.insert(name),
                false => others.insert(name),
            };
        }
    }
    let of = |names: &[&str]| -> Names { names.iter().copied().map(str::to_owned).collect() };
    let none = of(&NO_OPERATION);
    let table: Vec<&str> = operations().iter().map(|row| row.name).collect();
    let rows = of(&table);
    let listed = |names: Names| names.into_iter().collect::<Vec<_>>().join(", ");

    let no_entries = listed(&others - &none);
    assert!(
        no_entries.is_empty(),
        "no entry of the journal: {no_entries}. The body of each public function that takes \
         the editor to change it begins with `let _entry = self.enter(\"its_own_name\");`, or \
         `editor.enter(..)` where it takes an editor by that name. One that changes nothing of \
         the document is named in `NO_OPERATION` in this file instead"
    );
    let no_rows = listed(&(&entries - &none) - &rows);
    assert!(
        no_rows.is_empty(),
        "no row in the table: {no_rows}. Each needs one among those of `operations()` in this \
         file, `row(\"its_own_name\", |editor, _| ..)`, that calls it so that it changes \
         something of the document `furnished()` makes and answers whether it was taken; \
         `after(..)` first does what has to be there for it"
    );
    let gone = listed(&(&(&rows | &none) - &entries) - &others);
    assert!(
        gone.is_empty(),
        "in the table, or in `NO_OPERATION`, and nowhere else: {gone}"
    );
    assert_eq!(table.len(), rows.len(), "one row for each");
}

// ---- what a journal says is in it ------------------------------------------------

/// What an editor has, read through it: each object by its number, with its data where it is
/// a stream, the pages, and what it says of the trailer.
struct Contents {
    objects: BTreeMap<ObjRef, (Option<Object>, Option<Vec<u8>>)>,
    pages: Vec<ObjRef>,
    trailer: Dict,
}

impl Contents {
    fn of(editor: &DocumentEditor) -> Contents {
        let numbers = editor.object_numbers().into_iter().map(at);
        let read = |r| {
            let data = editor.stored_stream(r).map(|stream| stream.data);
            (r, (editor.get(r), data))
        };
        Contents {
            objects: numbers.map(read).collect(),
            pages: editor.page_refs(),
            trailer: Resolve::trailer(editor).into_owned(),
        }
    }

    /// Holds `entry` to say what became of this once it was `is`. An object that was written
    /// as it stood is one that changed, too.
    #[track_caller]
    fn became(&self, is: &Contents, entry: &JournalEntry) {
        let name = &entry.name;
        let only = |of: &Contents, other: &Contents| -> Vec<ObjRef> {
            let there = of.objects.keys().copied();
            there.filter(|r| !other.objects.contains_key(r)).collect()
        };
        assert_eq!(entry.added, only(is, self), "{name} added");
        assert_eq!(entry.deleted, only(self, is), "{name} deleted");
        for (r, now) in &is.objects {
            let is_other = self.objects.get(r).is_some_and(|was| was != now);
            assert!(!is_other || entry.changed.contains(r), "{name} changed {r}");
        }
        for r in &entry.changed {
            let is_there = self.objects.contains_key(r) && is.objects.contains_key(r);
            assert!(is_there, "{name} did not change {r}");
        }
        assert!(entry.changed.is_sorted(), "{name}: {:?}", entry.changed);
        assert_eq!(entry.pages, self.pages != is.pages, "{name}, the pages");
        assert_eq!(
            entry.trailer,
            self.trailer != is.trailer,
            "{name}, the trailer"
        );
    }
}

/// Each operation is listed by its name, with the objects it added, changed and deleted,
/// undone as it stands.
#[test]
fn an_entry_names_what_its_operation_touched() {
    for row in operations() {
        let Row {
            name,
            of,
            before,
            run,
        } = row;
        let mut editor = DocumentEditor::new(opened(of));
        let made = before(&mut editor).expect("the document has something for it");
        assert_eq!(editor.journal(), None, "{name}: none is kept yet");
        editor.keep_journal();
        let was = Contents::of(&editor);
        assert!(run(&mut editor, &made), "{name} was not taken");

        let journal = editor.journal().expect("one is kept");
        assert_eq!((&journal.undone[..], journal.forgotten), (&[][..], 0));
        let [entry] = &journal.done[..] else {
            panic!("{name} is one entry: {journal:?}");
        };
        assert_eq!(entry.name, name);
        was.became(&Contents::of(&editor), entry);

        assert!(editor.undo().is_some());
        let undone = editor.journal().expect("one is kept");
        assert_eq!(undone.done, []);
        assert_eq!(undone.undone, from_ref(entry), "it is the same, undone");
        assert!(editor.redo().is_some());
        assert_eq!(
            editor.journal(),
            Some(journal),
            "it is the same, done again"
        );
    }
}

/// The doors a document is saved by that change nothing of it, signed or not.
fn snapshots(editor: &mut DocumentEditor) -> Vec<Vec<u8>> {
    let rewrite = WriteOptions::default;
    let encryption = Encryption {
        user_password: "open".to_owned(),
        owner_password: "own".to_owned(),
        permissions: -4,
        entropy: [7; 48],
    };
    let options = [
        rewrite(),
        update(),
        WriteOptions {
            linearize: true,
            ..rewrite()
        },
        WriteOptions {
            object_streams: true,
            garbage_collect: true,
            deduplicate_streams: true,
            ..rewrite()
        },
        WriteOptions {
            encryption: Some(encryption),
            ..rewrite()
        },
    ];
    let mut saved: Vec<Vec<u8>> = options.iter().map(|options| editor.save(options)).collect();
    saved.push(editor.save_update(&update()));
    let signing = SigningRequest::new(unseen("signed"), &Seal);
    let signed = editor.save_signed(&update(), &signing);
    saved.push(signed.expect("it is signed"));
    let stamping = TimestampRequest::new(unseen("stamped"), &Seal);
    let stamped = editor.save_timestamped(&update(), &stamping);
    saved.push(stamped.expect("it is stamped"));
    saved
}

/// A session is listed operation by operation, in the order they were done, whatever was
/// saved on the way, and is undone to where it began.
#[test]
fn the_journal_is_inspected_and_snapshots_keep_it() {
    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    rows.extend(operations().into_iter().map(|row| (row.name, row)));
    let mut editor = DocumentEditor::new(opened(furnished));
    editor.keep_journal();
    let steps = [
        "add_annotation",
        "set_title",
        "insert_page",
        "flatten",
        "delete_page",
    ];
    let first = State::of(&editor);
    let mut contents = vec![Contents::of(&editor)];
    for (at, step) in steps.iter().enumerate() {
        assert!((rows[step].run)(&mut editor, &[]), "{step} was not taken");
        contents.push(Contents::of(&editor));
        let journal = editor.journal().expect("one is kept");
        let names: Vec<&str> = journal.done.iter().map(|entry| &*entry.name).collect();
        assert_eq!(names, steps[..=at]);
        for save in snapshots(&mut editor) {
            assert!(!save.is_empty());
        }
        assert_eq!(editor.journal(), Some(journal), "the saves left it");
    }
    let listed = editor.journal().expect("one is kept");
    for (entry, states) in listed.done.iter().zip(contents.windows(2)) {
        states[0].became(&states[1], entry);
    }

    // What is undone is listed as it would be done again, saved or not.
    for left in (0..steps.len()).rev() {
        assert_eq!(editor.undo().as_deref(), Some(steps[left]));
        snapshots(&mut editor);
        let journal = editor.journal().expect("one is kept");
        assert_eq!(journal.done, listed.done[..left]);
        assert_eq!(journal.undone, listed.done[left..]);
    }
    State::of(&editor).is(&first, "all of it undone");
    assert_eq!(editor.undo(), None);

    // Within an operation it lists what had ended before that.
    let within = editor.operation("two", |editor| {
        rotate(editor, 0);
        editor.journal()
    });
    assert_eq!(within.map(|journal| journal.done.len()), Some(0));
    let journal = editor.journal().expect("one is kept");
    assert_eq!((journal.done.len(), journal.undone.len()), (1, 0));
    assert_eq!(journal.done[0].name, "two");
}

/// What was let go for the journal to hold no more than it may is counted, and what it
/// holds is told.
#[test]
fn a_journal_says_what_it_holds_and_what_it_let_go() {
    let mut editor = DocumentEditor::new(opened(furnished));
    editor.keep_journal();
    for step in 0..4 {
        let data = vec![step; 1 << 16];
        let dict = Dict::new();
        editor.put_stream(at(11), StreamData { dict, data });
    }
    let all = editor.journal().expect("one is kept");
    assert_eq!((all.done.len(), all.forgotten), (4, 0));
    assert!(all.bytes >= 3 << 16, "it holds what three of them replaced");
    editor.limit_journal(all.bytes / 2);
    let left = editor.journal().expect("one is kept");
    assert!(left.bytes <= all.bytes / 2);
    assert_eq!(left.done.len() as u64 + left.forgotten, 4);
    assert_eq!(left.done, all.done[all.done.len() - left.done.len()..]);
}

// ---- a journal's file --------------------------------------------------------------

/// What `editor` is told by and lists of its journal, but for what a file has not: how many
/// objects each map brought in, and what the journal takes in memory.
fn kept(editor: &DocumentEditor) -> (State, Option<Journal>) {
    let mut state = State::of(editor);
    let (before, rest) = state.counts.split_once("grafted: ").expect("it is counted");
    let rest = rest.trim_start_matches(|digit: char| digit.is_ascii_digit());
    state.counts = format!("{before}{rest}");
    let mut journal = editor.journal();
    if let Some(journal) = &mut journal {
        journal.bytes = 0;
    }
    (state, journal)
}

/// Holds `other` to be `editor` in what it is and in whatever it is undone to and done again
/// to, and leaves both where they were.
#[track_caller]
fn go_on_alike(editor: &mut DocumentEditor, other: &mut DocumentEditor, when: &str) {
    let alike = |editor: &DocumentEditor, other: &DocumentEditor, at: &str| {
        let ((state, journal), (is, listed)) = (kept(editor), kept(other));
        is.is(&state, &format!("{when}, {at}"));
        assert_eq!(listed, journal, "{when}, {at}");
    };
    alike(editor, other, "as it stands");
    let mut undone = 0;
    while let Some(name) = editor.undo() {
        assert_eq!(other.undo().as_ref(), Some(&name), "{when}");
        alike(editor, other, "undone");
        undone += 1;
    }
    assert_eq!(other.undo(), None, "{when}");
    let mut redone = 0;
    while let Some(name) = editor.redo() {
        assert_eq!(other.redo().as_ref(), Some(&name), "{when}");
        alike(editor, other, "done again");
        redone += 1;
    }
    assert_eq!(other.redo(), None, "{when}");
    for _ in undone..redone {
        assert_eq!(editor.undo(), other.undo(), "{when}");
    }
}

/// The journal of every operation reads back as the journal it was, beside the file that was
/// opened and beside an update of it: the editor stands where the first one stood, saves
/// what it saved, and undoes and does again what that would have. So does that of a session,
/// part of which is undone. Beside any other bytes it is refused.
#[test]
fn a_journal_round_trips() {
    let elsewhere = other();
    for row in operations() {
        let Row {
            name,
            of,
            before,
            run,
        } = row;
        let document = opened(of);
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        let made = before(&mut editor).expect("the document has something for it");
        editor.keep_journal();
        assert!(run(&mut editor, &made), "{name} was not taken");

        if name == "note_encrypted_source" {
            // What came out of an encrypted document is not written beside one that is none.
            let refused = editor.save_journal(document.bytes());
            assert_eq!(refused, Err(JournalError::WouldDecrypt));
            continue;
        }
        let file = editor.save_journal(document.bytes()).expect(name);
        assert_eq!(editor.save_journal(document.bytes()).as_ref(), Ok(&file));
        let mut resumed = DocumentEditor::resume(Arc::clone(&document), &file).expect(name);
        assert_eq!(
            resumed.save_journal(document.bytes()).as_ref(),
            Ok(&file),
            "{name}"
        );
        go_on_alike(&mut editor, &mut resumed, name);
        let refused = DocumentEditor::resume(Arc::clone(&elsewhere), &file).err();
        assert_eq!(refused, Some(JournalError::OtherBytes), "{name}");

        // An update of the file is another file, and the one there was is in front of it.
        let updated = editor.save(&update());
        let file = editor.save_journal(&updated).expect(name);
        let beside = Arc::new(CosDocument::open(updated).expect("it opens"));
        let mut resumed = DocumentEditor::resume(beside, &file).expect(name);
        go_on_alike(&mut editor, &mut resumed, name);
        let refused = DocumentEditor::resume(document, &file).err();
        assert_eq!(refused, Some(JournalError::OtherBytes), "{name}");
    }

    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    rows.extend(operations().into_iter().map(|row| (row.name, row)));
    let document = opened(furnished);
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    editor.keep_journal();
    let steps = [
        "add_annotation",
        "update_annotation",
        "graft_page",
        "set_field_values",
        "delete_page",
        "flatten",
        "sanitise",
        "set_info",
    ];
    for step in steps {
        assert!((rows[step].run)(&mut editor, &[]), "{step} was not taken");
    }
    for undone in [0, 3, steps.len() - 3] {
        for _ in 0..undone {
            assert!(editor.undo().is_some());
        }
        let file = editor.save_journal(document.bytes()).expect("a journal");
        let mut resumed = DocumentEditor::resume(Arc::clone(&document), &file).expect("read");
        go_on_alike(&mut editor, &mut resumed, "a session");
    }
}

/// An editor that resumes goes on as the first would have: with the same operations it comes
/// to the same documents, the numbers it hands out and the looks it draws included.
#[test]
fn an_editor_that_resumes_edits_as_the_first_would() {
    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    rows.extend(operations().into_iter().map(|row| (row.name, row)));
    let document = opened(furnished);
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    editor.keep_journal();
    for step in ["redraw_annotation", "add_annotation", "remove_annotation"] {
        assert!((rows[step].run)(&mut editor, &[]), "{step} was not taken");
    }
    let file = editor.save_journal(document.bytes()).expect("a journal");
    let mut resumed = DocumentEditor::resume(document, &file).expect("it is read");
    for step in [
        "update_annotation",
        "add_annotations",
        "flatten",
        "insert_page",
        "recalculate",
    ] {
        for editor in [&mut editor, &mut resumed] {
            assert!((rows[step].run)(editor, &[]), "{step} was not taken");
        }
        kept(&resumed).0.is(&kept(&editor).0, step);
    }
    go_on_alike(&mut editor, &mut resumed, "gone on with");
}

/// A journal is not written of an editor that keeps none or is within an operation, nor
/// beside bytes that do not begin with the file that was opened: another document, or a
/// rewrite of this one, linearized or not.
#[test]
fn a_journal_is_written_beside_its_own_bytes_alone() {
    let document = opened(furnished);
    let file = document.bytes();
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    assert_eq!(editor.save_journal(file), Err(JournalError::NotKept));
    editor.keep_journal();
    rotate(&mut editor, 0);
    let within = editor.operation("not ended", |editor| editor.save_journal(file));
    assert_eq!(within, Err(JournalError::Unfinished));
    let linearized = WriteOptions {
        linearize: true,
        ..WriteOptions::default()
    };
    for bytes in [
        editor.save(&WriteOptions::default()),
        editor.save(&linearized),
        other().bytes().to_vec(),
        file[..file.len() - 1].to_vec(),
        Vec::new(),
    ] {
        let refused = editor.save_journal(&bytes);
        assert_eq!(refused, Err(JournalError::OtherBytes));
    }
    // One that holds what no reader would take back is not written.
    let many = vec![Object::Null; limits::MAX_ARRAY_LEN + 1];
    editor.put(SQUARE, Object::Array(many));
    assert_eq!(editor.save_journal(file), Err(JournalError::TooLarge));
}

/// An editor over an earlier revision of a file keeps a journal of that, beside the revision
/// or beside the whole file, and resumes as one that has left the rest out.
#[test]
fn a_journal_of_an_earlier_revision_is_of_that() {
    let first = opened(furnished);
    let mut editor = DocumentEditor::new(first);
    let _ = editor.set_title("Later");
    let whole = editor.save(&update());
    let whole = Arc::new(CosDocument::open(whole).expect("it opens"));
    let mut back = whole.roll_back(1).expect("the first revision");
    back.keep_journal();
    let left = back.save(&update());
    let unedited = back.save_journal(whole.bytes()).expect("a journal");
    let resumed = DocumentEditor::resume(Arc::clone(&whole), &unedited).expect("it is read");
    assert_eq!(
        resumed.save(&update()),
        left,
        "it still leaves out what came after"
    );
    rotate(&mut back, 0);
    let file = back.save_journal(whole.bytes()).expect("a journal");
    let mut resumed = DocumentEditor::resume(whole, &file).expect("it is read");
    go_on_alike(&mut back, &mut resumed, "rolled back");
}

/// The journal of an encrypted document is encrypted under its key: nothing that was taken
/// out of it is in the file, and nobody reads it who has not opened the document. One that
/// would hold such things in the clear is not written.
#[test]
fn the_journal_of_an_encrypted_document_is_encrypted() {
    let clear = DocumentEditor::new(opened(furnished));
    let encryption = Encryption {
        user_password: "open".to_owned(),
        owner_password: String::new(),
        permissions: -4,
        entropy: [9; 48],
    };
    let sealed = clear.save(&WriteOptions {
        encryption: Some(encryption),
        ..WriteOptions::default()
    });
    let open = |password: Option<&str>| {
        let document = CosDocument::open(sealed.clone()).expect("it opens");
        if let Some(password) = password {
            document.authenticate(password).expect("it is the password");
        }
        Arc::new(document)
    };
    let document = open(Some("open"));
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    editor.keep_journal();
    let secret = b"nobody is to read this";
    for text in [&secret[..], b"and this is over it"] {
        let dict = Dict::new();
        let data = text.to_vec();
        editor.put_stream(at(11), StreamData { dict, data });
        editor.set_info(b"Said", &String::from_utf8_lossy(text));
    }
    let file = editor.save_journal(&sealed).expect("a journal");
    let has = |file: &[u8], text: &[u8]| file.windows(text.len()).any(|at| at == text);
    assert!(has(&editor.journal_states().expect("the states"), secret));
    assert!(!has(&file, secret) && !has(&file, b"Said"));
    let mut resumed = DocumentEditor::resume(document, &file).expect("it is read");
    go_on_alike(&mut editor, &mut resumed, "encrypted");
    let refused = DocumentEditor::resume(open(None), &file).err();
    assert_eq!(refused, Some(JournalError::Locked));

    // The journal of one that nobody has unlocked is of what it is locked.
    let mut locked = DocumentEditor::new(open(None));
    locked.keep_journal();
    rotate(&mut locked, 0);
    let file = locked.save_journal(&sealed).expect("a journal");
    let mut resumed = DocumentEditor::resume(open(None), &file).expect("it is read");
    go_on_alike(&mut locked, &mut resumed, "locked");
    let refused = DocumentEditor::resume(open(Some("open")), &file).err();
    assert_eq!(refused, Some(JournalError::Locked));

    // What came out of an encrypted document is not written beside one that is not.
    let document = opened(furnished);
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    editor.keep_journal();
    editor.note_encrypted_source();
    let refused = editor.save_journal(document.bytes());
    assert_eq!(refused, Err(JournalError::WouldDecrypt));
    assert!(editor.undo().is_some());
    let refused = editor.save_journal(document.bytes());
    assert_eq!(
        refused,
        Err(JournalError::WouldDecrypt),
        "it can be done again"
    );
}

/// Whatever is not a journal's file as it was written is refused, and why is told: one cut
/// short, one with any byte of it changed, one of another version, and what is none.
#[test]
fn whatever_is_not_a_journal_is_refused() {
    let document = opened(twice);
    let sealed = DocumentEditor::new(Arc::clone(&document)).save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: String::new(),
            owner_password: "own".to_owned(),
            permissions: -4,
            entropy: [9; 48],
        }),
        ..WriteOptions::default()
    });
    let encrypted = CosDocument::open(sealed).expect("it opens");
    encrypted.authenticate("").expect("it has no password");
    for document in [document, Arc::new(encrypted)] {
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        editor.keep_journal();
        rotate(&mut editor, 0);
        let _ = editor.set_title("After");
        let file = editor.save_journal(document.bytes()).expect("a journal");
        let read = |file: &[u8]| DocumentEditor::resume(Arc::clone(&document), file).err();
        assert_eq!(read(&file), None);
        for end in 0..file.len() {
            let expected = match end {
                0..15 => JournalError::NotAJournal,
                _ => JournalError::Damaged,
            };
            assert_eq!(read(&file[..end]), Some(expected), "to {end}");
        }
        for at in 0..file.len() {
            let mut changed = file.clone();
            changed[at] ^= 1;
            let expected = match at {
                0..15 => JournalError::NotAJournal,
                15 => JournalError::Version(0),
                16 => JournalError::Locked,
                17..57 => JournalError::OtherBytes,
                _ => JournalError::Damaged,
            };
            assert_eq!(read(&changed), Some(expected), "{at}");
        }
        let longer = [&file[..], &[0; 16]].concat();
        assert_eq!(read(&longer), Some(JournalError::Damaged));
        assert_eq!(read(document.bytes()), Some(JournalError::NotAJournal));
    }
}

// ---- any sequence --------------------------------------------------------------

/// The document the sequences are of, and the state of an editor that has done nothing to it.
fn original() -> &'static (Arc<CosDocument>, State) {
    static ORIGINAL: OnceLock<(Arc<CosDocument>, State)> = OnceLock::new();
    ORIGINAL.get_or_init(|| {
        let document = opened(furnished);
        let state = State::of(&DocumentEditor::new(Arc::clone(&document)));
        (document, state)
    })
}

/// An operation of the table by its name, or now and then a step back or forward again.
fn step() -> impl Strategy<Value = &'static str> {
    let names: Vec<&str> = operations().iter().map(|row| row.name).collect();
    prop_oneof![8 => prop::sample::select(names), 1 => Just("undo"), 1 => Just("redo")]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever is done to a document, in whatever order, with whatever undone and done again
    /// on the way, is undone to the document that was opened: each kind of save writes the
    /// bytes it writes of one that nothing was done to. And it is done again to where it was
    /// left. An operation that finds nothing to do, or that is refused, after what was done
    /// before it is part of that.
    #[test]
    fn random_sequences_undo_to_the_original(steps in prop::collection::vec(step(), 0..24)) {
        let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
        rows.extend(operations().into_iter().map(|row| (row.name, row)));
        let (document, original) = original();
        let mut editor = DocumentEditor::new(Arc::clone(document));
        editor.keep_journal();
        for step in steps {
            match rows.get(step) {
                Some(row) => {
                    if let Some(made) = (row.before)(&mut editor) {
                        let _ = (row.run)(&mut editor, &made);
                    }
                }
                None if step == "undo" => drop(editor.undo()),
                None => drop(editor.redo()),
            }
        }
        while editor.redo().is_some() {}
        let end = State::of(&editor);
        for _ in 0..2 {
            while editor.undo().is_some() {}
            State::of(&editor).is(original, "all of it undone");
            while editor.redo().is_some() {}
            State::of(&editor).is(&end, "all of it done again");
        }
    }
}

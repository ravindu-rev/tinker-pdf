//! The annotations of a document in a file of form data and back (12.7.7.3.4):
//! `form_data::export_annotations`, `form_data::read_fdf_annotations` and
//! `form_data::import_annotations`, held to the annotations as the document has them, entry by
//! entry and through every object that they reach; and the same as one part of a whole file,
//! `form_data::FdfFile`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use tinker_pdf::form_actions::{
    import_file, submission, Sender, SentAnnotations, SentFile, SubmitError, SubmitForm,
    SubmitFormat,
};
use tinker_pdf::form_data::{
    export_annotations, import_annotations, read_fdf, read_fdf_annotations, AnnotationData,
    AnnotationExport, AnnotationImport, AnnotationRefusal, ExportedAnnotations, FdfFile,
    FdfRejection, FieldData, FormData, FormDataError, FormDataWarning, ImportOutcome,
    ImportedAnnotation, KnownAnnotations,
};
use tinker_pdf::{
    annotate, Annotation, AnnotationKind, Document, DocumentEditor, Encryption, FieldValue, ObjRef,
    Object, WriteMode, WriteOptions,
};
use tinker_pdf_cos::{decode_text_string, CosDocument, Dict};

mod render_support;
use render_support::raw_pdf;
mod written_support;
use written_support::{rewritten, Key, Locked};

/// The objects of a document by their names, each with its text, in which `@name` is a
/// reference to the one of that name.
type Named = Vec<(&'static str, String)>;

/// The document of `objects`, numbered in their order, the first its catalogue.
fn document(objects: &Named) -> Vec<u8> {
    raw_pdf(&bodies(objects))
}

/// What each of `objects` is in the file of them.
fn bodies(objects: &Named) -> Vec<Vec<u8>> {
    let number = |name: &str| {
        let at = objects.iter().position(|(own, _)| *own == name);
        at.unwrap_or_else(|| panic!("there is no object {name}")) + 1
    };
    let bodies = objects.iter().map(|(_, text)| {
        let mut parts = text.split('@');
        let mut body = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let end = part.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
            let (name, rest) = part.split_at(end.unwrap_or(part.len()));
            let _ = write!(body, "{} 0 R{rest}", number(name));
        }
        body.into_bytes()
    });
    bodies.collect()
}

/// The document of `was` with an update that makes it the one of `now` (7.5.6).
fn updated(was: &Named, now: &Named) -> Vec<u8> {
    let mut file = document(was);
    let text = String::from_utf8_lossy(&file);
    let (_, end) = text.rsplit_once("startxref\n").expect("where its table is");
    let previous = end.lines().next().expect("a number").to_owned();
    let (was, now) = (bodies(was), bodies(now));
    let mut table = String::new();
    for (at, body) in now.iter().enumerate() {
        if was.get(at) != Some(body) {
            let _ = write!(table, "{} 1\n{:010} 00000 n \n", at + 1, file.len());
            file.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
            file.extend_from_slice(body);
            file.extend_from_slice(b"\nendobj\n");
        }
    }
    let (size, xref) = (now.len() + 1, file.len());
    let end = format!(
        "xref\n{table}trailer\n<< /Size {size} /Root 1 0 R /Prev {previous} >>\n\
         startxref\n{xref}\n%%EOF\n"
    );
    file.extend_from_slice(end.as_bytes());
    file
}

/// The object that `name` is in the document of `objects`.
fn named(objects: &Named, name: &str) -> ObjRef {
    let at = objects.iter().position(|(own, _)| *own == name);
    ObjRef::new(at.expect("an object of that name") as u32 + 1, 0)
}

fn stream(entries: &str, data: &str) -> String {
    let length = data.len();
    format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
}

fn look(data: &str) -> String {
    let entries = "/Type /XObject /Subtype /Form /BBox [0 0 40 20] /Resources << >>";
    stream(entries, data)
}

/// The annotations of each page of [`reviewed`] that a file may have, by their names, with what
/// each says after its subtype.
const FIRST: [(&str, &str); 14] = [
    (
        "note",
        "/Text /Rect [20 740 40 760] /NM (note) /T (Ada) /Subj (Query) /Contents (Is this so?) \
         /RC (<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\"><p>Is <b>this</b> so?</p></body>) \
         /CreationDate (D:20260102030405Z) /M (D:20260102030406+01'00') /C [1 .8 0] /CA .5 /F 28 \
         /Name /Comment /Open true /Popup @note-window /StructParent 1 /OC @notes \
         /AP << /N @look /R @look-over /D @look-down >>",
    ),
    (
        "note-window",
        "/Popup /Rect [300 700 500 780] /Parent @note /Open true /NM (note window) /C [1 1 0] /F 4",
    ),
    // One that has no name and is answered, and one of its states (12.5.6.3).
    (
        "answer",
        "/Text /Rect [20 700 40 720] /IRT @note /RT /R /T (Bob) /Contents <FEFF00590065007300210020AC>",
    ),
    (
        "state",
        "/Text /Rect [20 700 40 720] /IRT @answer /StateModel (Review) /State (Accepted) /F 30 /T (Ada)",
    ),
    // A group, whose first has no name either (12.5.6.2).
    (
        "box",
        "/Square /Rect [50 600 150 650] /BS << /Type /Border /W 2 /S /D /D [3 1] >> \
         /BE << /S /C /I 1.5 >> /IC [.9 .9 1] /RD [3 3 3 3] /AP << /N @look >> /Contents @words",
    ),
    (
        "oval",
        "/Circle /Rect [160 600 250 650] /IRT @box /RT /Group /C [] /Border [0 0 1.5 [2 1]]",
    ),
    (
        "line",
        "/Line /Rect [45 480 255 520] /NM (line) /L [50 500 250 500] /LE [/OpenArrow /Circle] /LL 12 \
         /LLE 4 /LLO 2 /Cap true /CP /Top /CO [0 2] /IT /LineDimension /IC [1 0 0] /Measure @ruler",
    ),
    (
        "area",
        "/Polygon /Rect [50 400 150 450] /Vertices [50 400 150 400 100 450] /IT /PolygonDimension \
         /Measure @ruler /BE << /S /C /I 2 >>",
    ),
    (
        "path",
        "/PolyLine /Rect [160 400 250 450] /Vertices [160 400 250 400 200 450] /LE [/None /ClosedArrow] \
         /IT /PolyLineDimension /Measure @ruler",
    ),
    (
        "marked",
        "/Highlight /Rect [50 300 250 340] /C [1 1 0] \
         /QuadPoints [50 340 250 340 50 325 250 325 50 315 150 315 50 300 150 300] \
         /OC << /Type /OCMD /OCGs [@notes @draft] /P /AnyOn >>",
    ),
    (
        "ruled",
        "/Underline /Rect [50 280 250 295] /QuadPoints [50 295 250 295 50 280 250 280]",
    ),
    (
        "waved",
        "/Squiggly /Rect [50 260 250 275] /QuadPoints [50 275 250 275 50 260 250 260]",
    ),
    // What stands in the place of what is struck out.
    (
        "caret",
        "/Caret /Rect [250 240 260 255] /NM (caret) /RD [1 1 1 1] /Sy /P /IT /Replace /Contents (so)",
    ),
    (
        "struck",
        "/StrikeOut /Rect [50 240 250 255] /QuadPoints [50 255 250 255 50 240 250 240] \
         /IRT @caret /RT /Group /IT /StrikeOutTextEdit",
    ),
];

const SECOND: [(&str, &str); 10] = [
    (
        "typed",
        "/FreeText /Rect [50 700 250 760] /DA (/Helv 12 Tf 0 0 1 rg) /Q 1 /DS (font: 12pt Helvetica) \
         /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>Typed</p></body>) /Contents (Typed) \
         /CL [40 690 60 710 80 720] /IT /FreeTextCallout /LE /OpenArrow /RD [10 10 0 0] /BS << /W 1 >>",
    ),
    (
        "drawn",
        "/Ink /Rect [50 600 250 680] /InkList [[50 600 100 680 150 600] [160 610 250 670]] /BS << /W 1.5 >>",
    ),
    (
        "stamp",
        "/Stamp /Rect [50 500 150 550] /Name /Approved /AS /Fresh \
         /AP << /N << /Fresh @look-picture /Old @look >> /D << /Fresh @look-down /Old @look-down >> >> \
         /A << /S /GoTo /D [@third /XYZ 10 700 null] /Next [<< /S /URI /URI (https://example.org/) >> \
         << /S /SetOCGState /State [/Toggle @notes] >> << /S /GoToR /F (other.pdf) /D [3 /Fit] >> \
         << /S /JavaScript /JS @script >> << /S /Named /N /NextPage >> @there] >> \
         /AA << /E @there /X << /S /Hide /T @note /H true >> >>",
    ),
    (
        "file",
        "/FileAttachment /Rect [160 500 180 520] /Name /Paperclip /FS << /Type /Filespec /F (a.txt) \
         /UF (a.txt) /Desc (A file) /EF << /F @data /UF @data >> >> /Contents (See this)",
    ),
    (
        "spoken",
        "/Sound /Rect [190 500 210 520] /Name /Mic /Sound @sample",
    ),
    (
        "water",
        "/Watermark /Rect [0 0 300 100] /AP << /N @look >> \
         /FixedPrint << /Type /FixedPrint /Matrix [1 0 0 1 72 -72] /H 0 /V 1.0 >>",
    ),
    (
        "gone",
        "/Redact /Rect [50 400 250 420] /QuadPoints [50 420 250 420 50 400 250 400] /IC [0 0 0] \
         /RO @look /OverlayText (gone) /Repeat true /DA (/Helv 9 Tf 1 g) /Q 1",
    ),
    (
        "art",
        "/3D /Rect [50 200 250 390] /NM (art) /3DD @model /3DV @view /3DA << /A /PV /D /PI >> \
         /3DI true /3DB [0 0 200 190] /AP << /N @look >>",
    ),
    (
        "remark",
        "/Text /Rect [50 200 70 220] /Popup @remark-window /Contents (Turn it) \
         /ExData << /Type /ExData /Subtype /Markup3D /3DA @art /3DV @view \
         /MD5 <00112233445566778899AABBCCDDEEFF> >>",
    ),
    (
        "remark-window",
        "/Popup /Rect [300 200 500 280] /Parent @remark",
    ),
];

/// What they reach, and the rest of the document but for its pages.
const REST: [(&str, &str); 16] = [
    ("words", "(Written \\(once\\)\\r\\n)"),
    ("look-over", "@look"),
    ("notes", "<< /Type /OCG /Name (Notes) >>"),
    ("draft", "<< /Type /OCG /Name (Draft) /Usage << /Print << /PrintState /OFF >> >> >>"),
    (
        "ruler",
        "<< /Type /Measure /Subtype /RL /R (1 in = 2 ft) /X [@inches] /D [@inches << /U (in) /C 12 >>] \
         /A [<< /Type /NumberFormat /U (sq ft) /C .25 /F /D /D 100 /FD true >>] /O [0 0] >>",
    ),
    ("inches", "<< /Type /NumberFormat /U (ft) /C .027778 /RT (,) /RD (.) /PS () /SS ( ) /O /S >>"),
    ("there", "<< /S /GoTo /D @there-place >>"),
    ("there-place", "[@first /FitR 0 0 100 100]"),
    ("view", "<< /Type /3DView /XN (Front) /MS /M /C2W [1 0 0 0 1 0 0 0 1 0 0 9] /P << /Subtype /O >> >>"),
    ("article", "<< /Type /Thread /F @bead /I << /Title (Article) >> >>"),
    ("bead", "<< /Type /Bead /T @article /N @bead-next /V @bead-next /P @first /R [0 0 100 100] >>"),
    ("bead-next", "<< /Type /Bead /T @article /N @bead /V @bead /P @second /R [0 0 100 100] >>"),
    ("tree", "<< /Type /StructTreeRoot /K @part >>"),
    ("part", "<< /Type /StructElem /S /Document /P @tree >>"),
    (
        "person",
        "<< /T (person) /Kids [@person-name] >>",
    ),
    (
        "person-name",
        "<< /Type /Annot /Subtype /Widget /Rect [400 400 500 420] /P @second /Parent @person \
         /T (name) /FT /Tx /V (Ada) /DA (/Helv 0 Tf 0 g) >>",
    ),
];

/// A document of three pages that has been reviewed, or, where it `is_original`, before that.
fn reviewed(is_original: bool) -> Named {
    let list = |annotations: &[(&str, &str)]| {
        let names = annotations.iter().map(|(name, _)| format!("@{name} "));
        names.filter(|_| !is_original).collect::<String>()
    };
    // One that its page holds, and two on the last page that say the same, of which the second is
    // answered.
    let held = "<< /Type /Annot /Subtype /Square /Rect [300 600 310 610] /Contents (Held) >>";
    let twins = "<< /Type /Annot /Subtype /Highlight /Rect [50 700 90 715] \
                 /QuadPoints [50 715 90 715 50 700 90 700] /P @third >>";
    let page = "/Type /Page /Parent @pages /MediaBox [0 0 600 800] /Resources << >>";
    let mut objects: Named =
        vec![
        (
            "catalogue",
            "<< /Type /Catalog /Pages @pages /AcroForm << /Fields [@person] \
             /DR << /Font << /Helv @face >> >> >> /Threads [@article] /StructTreeRoot @tree \
             /MarkInfo << /Marked true >> /OCProperties << /OCGs [@draft @notes] \
             /D << /Order [@draft @notes] /OFF [@draft] >> >> >>"
                .to_owned(),
        ),
        (
            "pages",
            "<< /Type /Pages /Kids [@first @second @third] /Count 3 >>".to_owned(),
        ),
        (
            "first",
            format!(
                "<< {page} /B [@bead] /Annots [@link {}{}] >>",
                list(&FIRST),
                if is_original { "" } else { held },
            ),
        ),
        (
            "second",
            format!(
                "<< {page} /B [@bead-next] /Annots [@person-name {}] >>",
                list(&SECOND)
            ),
        ),
        ("third", format!("<< {page} /Annots @third-list >>")),
        (
            "third-list",
            if is_original { "[]" } else { "[@twin @twin-other @told-apart]" }.to_owned(),
        ),
        (
            "link",
            "<< /Type /Annot /Subtype /Link /Rect [0 0 50 10] /P @first /Dest [@second /Fit] >>"
                .to_owned(),
        ),
        (
            "face",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ),
        ("look", look("0 0 40 20 re f")),
        ("look-down", look("1 0 0 rg 0 0 40 20 re f")),
        (
            "look-picture",
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 40 20] /Matrix [1 0 0 1 0 0] \
                 /Resources << /XObject << /Im0 @picture >> >>",
                "q 40 0 0 20 0 0 cm /Im0 Do Q",
            ),
        ),
        (
            "picture",
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceRGB /SMask @mask /Filter /ASCIIHexDecode",
                "FF8000>",
            ),
        ),
        (
            "mask",
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray /Filter /ASCIIHexDecode",
                "80>",
            ),
        ),
        (
            "data",
            stream(
                "/Type /EmbeddedFile /Subtype /text#2Fplain /Params << /Size 5 \
                 /ModDate (D:20260102030405Z) >>",
                "words",
            ),
        ),
        (
            "sample",
            stream("/Type /Sound /R 8000 /C 1 /B 8 /E /Signed", "\u{1}\u{2}\u{3}\u{4}"),
        ),
        (
            "model",
            stream(
                "/Type /3D /Subtype /U3D /VA [@view] /DV 0 /OnInstantiate @script",
                "U3D",
            ),
        ),
        ("script", stream("", "app.beep\\(\\);")),
    ];
    objects.extend(REST.map(|(name, text)| (name, text.to_owned())));
    if !is_original {
        for (page, annotations) in [("first", &FIRST[..]), ("second", &SECOND)] {
            for (name, says) in annotations {
                let text = format!("<< /Type /Annot /P @{page} /Subtype {says} >>");
                objects.push((*name, text));
            }
        }
        objects.push(("twin", twins.to_owned()));
        objects.push(("twin-other", twins.to_owned()));
        let answer =
            "<< /Type /Annot /Subtype /Text /Rect [50 700 90 715] /P @third /IRT @twin-other >>";
        objects.push(("told-apart", answer.to_owned()));
    }
    objects
}

/// What the annotations of a document say, each with all that it reaches: a page as which it is,
/// a layer as its name, and any other dictionary or stream as what it says where it is first come
/// to, and as when that was from then on.
struct Told<'d> {
    document: &'d Document,
    doc: &'d CosDocument,
    pages: Vec<ObjRef>,
    /// What each page is called, by the number of its object.
    names: HashMap<u32, String>,
    seen: HashMap<u32, usize>,
    to: To,
}

/// How far annotations are told.
#[derive(Clone, Copy, PartialEq, Eq)]
enum To {
    /// To the end, each object once.
    All,
    /// To the end, and an object that is told already again, whether or not it is the same one:
    /// only within itself is it when it was come to. An artwork that a comment is made for is its
    /// name, which a file may have of it (Table 313).
    Says,
    /// So as well, but what is of the document and of no annotation, and any other annotation,
    /// is its number.
    Own,
}

/// The subtypes that no file of form data has (Table 243), and those of a later edition than the
/// one that lists them.
const NOT_IN_FILES: [AnnotationKind; 8] = [
    AnnotationKind::Link,
    AnnotationKind::Movie,
    AnnotationKind::Widget,
    AnnotationKind::PrinterMark,
    AnnotationKind::Screen,
    AnnotationKind::TrapNet,
    AnnotationKind::Projection,
    AnnotationKind::RichMedia,
];

/// The annotations that a file may have of each page of `document`, as text.
fn told(document: &Document) -> Vec<(u32, String)> {
    let mut told = Told::of(document, To::All, |page, _| page.to_string());
    let pages = 0..document.page_count();
    let all = pages.flat_map(|page| {
        let listed = told.listed(page).into_iter();
        let listed: Vec<_> = listed
            .map(|(_, _, entry)| (page, told.annotation(&entry, page)))
            .collect();
        listed
    });
    all.collect()
}

/// Those of each page, each told by itself, in whatever order the page has them. A page is called
/// what `name` has, given which one it is and the object.
fn each_of(document: &Document, name: impl Fn(usize, ObjRef) -> String) -> Vec<Vec<String>> {
    let mut told = Told::of(document, To::Says, name);
    let pages = (0..document.page_count()).map(|page| {
        let listed = told.listed(page).into_iter();
        let each = listed.map(|(_, _, entry)| {
            told.seen.clear();
            told.annotation(&entry, page)
        });
        let mut each: Vec<String> = each.collect();
        each.sort();
        each
    });
    pages.collect()
}

/// What a page is by the object that it is.
fn by_number(_: usize, own: ObjRef) -> String {
    format!("{} 0 R", own.num)
}

impl Told<'_> {
    /// What is told of `document`, whose pages are called as `name` has them, by where each is
    /// and the object that it is.
    fn of(document: &Document, to: To, name: impl Fn(usize, ObjRef) -> String) -> Told<'_> {
        let pages = document.editor().page_refs();
        let names = pages.iter().enumerate();
        Told {
            document,
            doc: document.cos(),
            names: names.map(|(at, own)| (own.num, name(at, *own))).collect(),
            pages,
            seen: HashMap::new(),
            to,
        }
    }

    /// What `page` lists of the kinds that a file may have, and where.
    fn listed(&self, page: u32) -> Vec<(usize, AnnotationKind, Object)> {
        let listed = self.document.page(page).expect("a page").annotations();
        let object = self.doc.get(self.pages[page as usize]).expect("a page");
        let list = self.entry(object.as_dict().expect("a page"), "Annots");
        let list = list.as_array().unwrap_or_default();
        assert_eq!(listed.len(), list.len());
        let list = listed.into_iter().zip(list).enumerate();
        list.filter(|(_, (annotation, _))| !NOT_IN_FILES.contains(&annotation.kind))
            .map(|(place, (annotation, entry))| (place, annotation.kind, entry.clone()))
            .collect()
    }

    /// What each annotation of `page` says itself and in its window, and nothing of the others
    /// there: its place in the list, and the object that it is.
    fn alone(&mut self, page: u32) -> Vec<(usize, Option<u32>, String)> {
        let listed = self.listed(page).into_iter();
        let each = listed.filter(|(_, kind, _)| *kind != AnnotationKind::Popup);
        let each = each.map(|(place, _, entry)| {
            self.seen.clear();
            let object = self.doc.resolve(&entry);
            let dict = object.as_dict().expect("an annotation");
            let window = self.entry(dict, "Popup");
            let mut says = self.entries(dict);
            if let Some(window) = window.as_dict() {
                says.push_str(&self.entries(window));
            }
            (place, entry.as_objref().map(|own| own.num), says)
        });
        each.collect()
    }

    /// Whether `object` is no part of the annotation that leads to it.
    fn is_other(&self, object: &Object) -> bool {
        let Object::Dict(dict) = object else {
            return false;
        };
        let own = self.entry(dict, "Type").as_name().map(|own| self.name(own));
        let of_document = [
            "/Annot",
            "/Thread",
            "/Bead",
            "/StructElem",
            "/StructTreeRoot",
        ];
        own.is_some_and(|own| of_document.contains(&own.as_str()))
            || dict.contains_key(self.doc.intern(b"Kids"))
    }

    fn entry(&self, dict: &Dict, key: &str) -> Object {
        (*self.doc.resolve_key(dict, self.doc.intern(key.as_bytes()))).clone()
    }

    /// The one that `page` lists as `entry`. One that it holds in place is no object of its own
    /// and need not say which page it is on, which it is and does wherever it is put.
    fn annotation(&mut self, entry: &Object, page: u32) -> String {
        let Object::Dict(held) = entry else {
            return self.value(entry);
        };
        let mut held = held.clone();
        let page = self.pages[page as usize];
        held.insert(self.doc.intern(b"P"), Object::Ref(page));
        let number = self.seen.len();
        self.seen.insert(u32::MAX - number as u32, number);
        format!("#{number}={}", self.entries(&held))
    }

    fn value(&mut self, value: &Object) -> String {
        match value {
            Object::Ref(r) => {
                if let Some(page) = self.names.get(&r.num) {
                    return format!("page {page}");
                }
                let object = self.doc.get(*r).expect("an object");
                if let Some(dict) = object.as_dict() {
                    if self.entry(dict, "Type") == Object::Name(self.doc.intern(b"OCG")) {
                        return format!("layer {:?}", self.entry(dict, "Name"));
                    }
                }
                if self.to == To::Own && self.is_other(&object) {
                    return by_number(0, *r);
                }
                // Any value may be an object of its own (7.3.10), and which dictionary one is
                // is what tells an annotation from another.
                if !matches!(&*object, Object::Dict(_) | Object::Stream(_)) {
                    return self.value(&object);
                }
                let next = self.seen.len();
                if let Some(seen) = self.seen.get(&r.num) {
                    return format!("#{seen}");
                }
                self.seen.insert(r.num, next);
                let says = match &*object {
                    Object::Stream(stream) => {
                        let data = self.doc.stream_raw(*r).expect("its data");
                        let dict = self.entries(&stream.dict);
                        format!("{dict} stream {:?}", String::from_utf8_lossy(&data))
                    }
                    object => self.value(object),
                };
                if self.to != To::All {
                    self.seen.remove(&r.num);
                }
                format!("#{next}={says}")
            }
            Object::Array(items) => {
                let items: Vec<String> = items.iter().map(|item| self.value(item)).collect();
                format!("[{}]", items.join(" "))
            }
            Object::Dict(dict) => self.entries(dict),
            Object::Name(name) => self.name(*name),
            // 7.3.3: a whole number may be written either way.
            Object::Int(_) | Object::Real(_) => format!("{:?}", value.as_number()),
            other => format!("{other:?}"),
        }
    }

    fn name(&self, name: tinker_pdf_cos::Name) -> String {
        let bytes = self.doc.name_bytes(name).expect("a name");
        format!("/{}", String::from_utf8_lossy(&bytes))
    }

    /// The entries of `dict`, by their keys, but for what no copy of it has: how long its data
    /// is, which is nobody's to say, and where it is in the structure tree.
    fn entries(&mut self, dict: &Dict) -> String {
        let entries: BTreeMap<String, Object> = (dict.iter())
            .map(|(key, value)| (self.name(*key), value.clone()))
            .filter(|(key, _)| !["/Length", "/StructParent"].contains(&key.as_str()))
            .filter(|(_, value)| !self.doc.resolve(value).is_null())
            .collect();
        let entries = entries.iter().map(|(key, value)| {
            let artwork = self.doc.resolve(value);
            let artwork = artwork
                .as_dict()
                .filter(|_| key == "/3DA" && self.to == To::Says);
            match artwork.map(|artwork| self.entry(artwork, "NM")) {
                Some(name) => format!("{key} {}", self.value(&name)),
                None => format!("{key} {}", self.value(value)),
            }
        });
        format!("<<{}>>", entries.collect::<Vec<_>>().join(" "))
    }
}

fn open(objects: &Named) -> Document {
    Document::open(document(objects)).expect("the document opens")
}

/// What became of the annotations of a document since its revision `number`.
fn since(number: u32) -> AnnotationExport {
    AnnotationExport {
        since: Some(number),
        ..AnnotationExport::default()
    }
}

/// All the annotations of the document that `editor` has that a file may have.
fn exported(editor: &DocumentEditor) -> ExportedAnnotations {
    export_annotations(editor, &AnnotationExport::default()).expect("it is exported")
}

/// What became of each annotation of `data` in the document that `editor` has.
fn imported(
    editor: &mut DocumentEditor,
    data: &AnnotationData,
    known: KnownAnnotations,
) -> Vec<ImportedAnnotation> {
    let how = AnnotationImport {
        known,
        ..AnnotationImport::default()
    };
    import_annotations(editor, data, &how).expect("it is imported")
}

fn saved(editor: &DocumentEditor, mode: WriteMode) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    })
}

/// `data`, which `document` has been given, changes nothing in it.
fn changes_nothing(document: &Document, data: &AnnotationData) {
    let mut editor = document.editor();
    for imported in imported(&mut editor, data, KnownAnnotations::Keep) {
        let is_there = matches!(
            imported.outcome,
            ImportOutcome::Kept | ImportOutcome::Refused(_)
        );
        assert!(is_there, "{imported:?}");
    }
    assert!(!editor.is_dirty());
}

/// Where the annotation called `name` is among those of `page`.
fn place_of(page: &[Annotation], name: &str) -> usize {
    let place = page
        .iter()
        .position(|it| it.unique_name.as_deref() == Some(name));
    place.expect("one of that name")
}

/// The annotations that `file` lists, as they stand in it.
fn listed_in(file: &[u8]) -> (CosDocument, Vec<Dict>) {
    let doc = CosDocument::open(file.to_vec()).expect("the file opens");
    let root = doc.catalog().expect("a catalogue");
    let fdf = doc.resolve_key(&root, doc.intern(b"FDF"));
    let list = doc.resolve_key(fdf.as_dict().expect("its data"), doc.intern(b"Annots"));
    let list = list.as_array().expect("its annotations").iter();
    let list = list.map(|entry| doc.resolve(entry).as_dict().expect("one").clone());
    let list = list.collect();
    (doc, list)
}

/// The entry `key` of the annotation `name`, one of the document of `objects` that has become
/// `document`.
fn entry(document: &Document, objects: &Named, name: &str, key: &str) -> Object {
    let object = document.cos().get(named(objects, name)).expect("an object");
    let dict = object.as_dict().expect("a dictionary");
    let key = document.cos().intern(key.as_bytes());
    dict.get(key).cloned().unwrap_or(Object::Null)
}

fn text(value: &Object) -> String {
    decode_text_string(&value.as_string().expect("a text").bytes)
}

/// The same objects, of which those named are as `with` has them.
fn changed(mut objects: Named, with: &[(&'static str, &str)]) -> Named {
    for (name, text) in with {
        let at = objects.iter().position(|(own, _)| own == name);
        match at {
            Some(at) => objects[at].1 = (*text).to_owned(),
            None => objects.push((*name, (*text).to_owned())),
        }
    }
    objects
}

/// A document of one page of these annotations, which are named in `list`, with whatever else
/// they need.
fn page_of(list: &str, others: &[(&'static str, &str)]) -> Named {
    let page = format!("<< /Type /Page /Parent @pages /MediaBox [0 0 200 200] /Annots [{list}] >>");
    let start = [
        ("catalogue", "<< /Type /Catalog /Pages @pages >>"),
        ("pages", "<< /Type /Pages /Kids [@page] /Count 1 >>"),
        ("page", page.as_str()),
    ];
    changed(Named::new(), &[&start[..], others].concat())
}

#[test]
fn fdf_round_trips_every_dictionary() {
    let reviewed_objects = reviewed(false);
    let source = open(&reviewed_objects);
    let wanted = told(&source);
    assert_eq!(wanted.len(), FIRST.len() + 1 + SECOND.len() + 3);

    let exported = exported(&source.editor());
    let of_file = read_fdf_annotations(&exported.data.to_fdf()).expect("it is read");
    assert_eq!(of_file.refused(), []);
    let original = document(&reviewed(true));
    // As it was taken out, and as a file of it is read.
    for data in [&exported.data, &of_file] {
        for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
            let mut editor = Document::open(original.clone()).expect("it opens").editor();
            let imported = import_annotations(&mut editor, data, &AnnotationImport::default());
            for imported in imported.expect("it is imported") {
                assert_eq!(imported.outcome, ImportOutcome::Added, "{imported:?}");
                assert!(
                    !imported.is_cut && imported.unanswered.is_none(),
                    "{imported:?}"
                );
            }
            let output = saved(&editor, mode);
            let target = rewritten("the reviewed document", &original, &output);
            let said = told(&target);
            for (said, wanted) in said.iter().zip(&wanted) {
                assert_eq!(said, wanted);
            }
            assert_eq!(said.len(), wanted.len());
            changes_nothing(&target, data);
        }
    }
}

/// A file has its annotations as Table 251 and Table 170 have them, and nothing else of the
/// document that they are of.
#[test]
fn a_file_says_pages_by_number_and_answers_by_name() {
    let file = exported(&open(&reviewed(false)).editor()).data.to_fdf();
    let (doc, listed) = listed_in(&file);
    let of_document = [
        "/Page /",
        "/Pages",
        "/Catalog",
        "/StructTreeRoot",
        "/StructElem",
        "/StructParent",
        "/Widget",
        "/Link",
        "/Parent 0",
        "/AcroForm",
        "/P null",
        "/Thread",
        "/OCProperties",
    ];
    let said = String::from_utf8_lossy(&file);
    for entry in of_document {
        assert!(!said.contains(entry), "{entry}");
    }

    let entry = |dict: &Dict, key: &[u8]| (*doc.resolve_key(dict, doc.intern(key))).clone();
    let pages: Vec<Object> = listed.iter().map(|it| entry(it, b"Page")).collect();
    let on = |page: i64, count: usize| vec![Object::Int(page); count];
    assert_eq!(pages, [on(0, 15), on(1, 10), on(2, 3)].concat());
    assert!(listed.iter().all(|it| !it.contains_key(doc.intern(b"P"))));
    // What each answers, which is called so.
    let text_of = |dict: &Dict, key: &[u8]| match entry(dict, key) {
        Object::Null => None,
        text_string => Some(text(&text_string)),
    };
    let answers: Vec<(usize, usize)> = (listed.iter().enumerate())
        .filter_map(|(at, it)| Some((at, text_of(it, b"IRT")?)))
        .map(|(at, name)| {
            let is_it = |it: &Dict| text_of(it, b"NM").as_ref() == Some(&name);
            assert_eq!(listed.iter().filter(|it| is_it(it)).count(), 1, "{name}");
            (at, listed.iter().position(is_it).expect("one of the file"))
        })
        .collect();
    assert_eq!(answers, [(2, 0), (3, 2), (5, 4), (13, 12), (27, 26)]);
    // And only what is answered is given a name that it did not have.
    let names: Vec<usize> = (0..listed.len())
        .filter(|at| text_of(&listed[*at], b"NM").is_some())
        .collect();
    assert_eq!(names, [0, 1, 2, 4, 6, 12, 22, 26]);
}

/// What an FDF file may not have stays behind, and so does what no list has: each is told of
/// with the reason.
#[test]
fn what_does_not_go_along_is_told() {
    let plain = |kind: &str| format!("<< /Type /Annot /Subtype /{kind} /Rect [0 0 9 9] >>");
    let kinds = [
        "Link",
        "Movie",
        "Widget",
        "PrinterMark",
        "Screen",
        "TrapNet",
        "Projection",
        "RichMedia",
        "Foo",
    ];
    let mut list = kinds.map(plain).join(" ");
    list.push_str(
        " @square null 7 @square @window @alone << /Rect [0 0 9 9] >> \
         << /Type /Annot /Subtype /Popup /Rect [0 0 9 9] /Parent @square >> @window",
    );
    let square = plain("Square");
    let objects = page_of(
        &list,
        &[
            ("square", &square),
            (
                "window",
                "<< /Type /Annot /Subtype /Popup /Rect [0 0 9 9] /Parent @link >>",
            ),
            (
                "alone",
                "<< /Type /Annot /Subtype /Popup /Rect [0 0 9 9] >>",
            ),
            ("link", &plain("Link")),
        ],
    );
    let document = open(&objects);
    let whole = exported(&document.editor());
    let told = |exported: &ExportedAnnotations| -> Vec<(usize, AnnotationRefusal)> {
        exported
            .left
            .iter()
            .map(|left| (left.index, left.why))
            .collect()
    };
    let mut left: Vec<_> = (0..kinds.len())
        .map(|at| (at, AnnotationRefusal::Subtype))
        .collect();
    left.extend([
        (10, AnnotationRefusal::Unreadable),
        (11, AnnotationRefusal::Unreadable),
        (12, AnnotationRefusal::Listed),
        (15, AnnotationRefusal::Subtype),
        (13, AnnotationRefusal::Window),
        (14, AnnotationRefusal::Window),
        (17, AnnotationRefusal::Window),
    ]);
    assert_eq!(told(&whole), left);
    let kinds: Vec<AnnotationKind> = whole
        .data
        .annotations()
        .map(|it| it.annotation.kind)
        .collect();
    assert_eq!(kinds, [AnnotationKind::Square, AnnotationKind::Popup]);

    // Only those that are asked for are told of.
    let places = BTreeMap::from([(0, vec![0, 9, 99]), (4, vec![1])]);
    let which = AnnotationExport {
        places: Some(places),
        ..AnnotationExport::default()
    };
    let some = export_annotations(&document.editor(), &which).expect("it is exported");
    assert_eq!(some.data.len(), 2, "the square, and its window");
    let places: Vec<_> = some
        .left
        .iter()
        .map(|left| (left.page, left.index, left.why))
        .collect();
    assert_eq!(
        places,
        [
            (Some(0), 0, AnnotationRefusal::Subtype),
            (Some(0), 99, AnnotationRefusal::NotThere),
            (Some(4), 1, AnnotationRefusal::NotThere),
        ]
    );
}

/// What is of the document and has another name than its reference is said by that, and nothing
/// is said of the rest, which is told.
#[test]
fn what_the_document_has_is_said_another_way() {
    let stamp = |action: &str| {
        format!("<< /Type /Annot /Subtype /Stamp /Rect [0 0 9 9] /A << {action} >> >>")
    };
    // What an action says, what the file says in its place, and whether that is all of it.
    let actions = [
        (
            "/S /SubmitForm /F (x) /Fields [@person @name (town)]",
            "/Fields [(person) (person.name) (town)]",
            true,
        ),
        (
            "/S /ResetForm /Fields @listed",
            "/Fields [(person.name)]",
            true,
        ),
        ("/S /Hide /T @name", "/T (person.name)", true),
        ("/S /Hide /T [@one @note (town)]", "/T [NOTE (town)]", false),
        ("/S /Thread /D @article /B @bead-next", "/D 1/B 1", true),
        ("/S /Thread /D (Article)", "/D (Article)", true),
        ("/S /Thread /D @nowhere", "/S /Thread>>", false),
        (
            "/S /Movie /Annotation @film /Operation /Play",
            "/Operation /Play/T (Film)",
            true,
        ),
        (
            "/S /Rendition /AN @screen /OP 1",
            "/S /Rendition/OP 1",
            false,
        ),
        ("/S /GoTo /D (Chapter)", "/D (Chapter)", true),
        ("/S /GoTo /D [@page /Fit]", "/D [0 /Fit]", true),
        ("/S /GoTo /D [@removed /Fit]", "/A <</S /GoTo>>", false),
        (
            "/S /GoTo /D [@page /Fit] /SD [@part /Fit]",
            "/D [0 /Fit]>>",
            false,
        ),
        ("/S /GoTo3DView /TA @art /V 0", "/TA ART", true),
        ("/S /Hide /T @link", "/S /Hide>>", false),
    ];
    let list = (0..actions.len())
        .map(|at| format!("@s{at} "))
        .collect::<String>();
    let names: Vec<&'static str> = (0..actions.len())
        .map(|at| &*format!("s{at}").leak())
        .collect();
    let stamps: Vec<String> = actions.iter().map(|(action, ..)| stamp(action)).collect();
    let mut others: Vec<(&'static str, &str)> = names
        .iter()
        .copied()
        .zip(stamps.iter().map(String::as_str))
        .collect();
    others.extend([
        ("catalogue", "<< /Type /Catalog /Pages @pages /AcroForm << /Fields [@person @two] >> \
          /Threads [@article-first @article] /StructTreeRoot @tree >>"),
        ("person", "<< /T (person) /Kids [@name] >>"),
        ("name", "<< /Subtype /Widget /Rect [0 0 9 9] /Parent @person /T (name) /FT /Tx >>"),
        ("two", "<< /T (two) /FT /Tx /Kids [@one @other] >>"),
        ("one", "<< /Subtype /Widget /Rect [0 0 9 9] /Parent @two >>"),
        ("other", "<< /Subtype /Widget /Rect [0 0 9 9] /Parent @two >>"),
        ("listed", "[@name]"),
        ("article-first", "<< /F @bead-first >>"),
        ("bead-first", "<< /T @article-first /N @bead-first /V @bead-first /P @page /R [0 0 9 9] >>"),
        ("article", "<< /F @bead /I << /Title (Article) >> >>"),
        ("bead", "<< /T @article /N @bead-next /V @bead-next /P @page /R [0 0 9 9] >>"),
        ("bead-next", "<< /T @article /N @bead /V @bead /P @page /R [0 0 9 9] >>"),
        ("nowhere", "<< /F @bead >>"),
        ("film", "<< /Subtype /Movie /Rect [0 0 9 9] /T (Film) >>"),
        ("screen", "<< /Subtype /Screen /Rect [0 0 9 9] >>"),
        ("link", "<< /Subtype /Link /Rect [0 0 9 9] >>"),
        ("note", "<< /Subtype /Text /Rect [0 0 9 9] >>"),
        ("art", "<< /Subtype /3D /Rect [0 0 9 9] /NM (art) >>"),
        ("comment", "<< /Subtype /Text /Rect [0 0 9 9] /ExData << /Type /ExData /Subtype /Markup3D /3DA @art >> >>"),
        ("removed", "<< /Type /Page /MediaBox [0 0 9 9] >>"),
        ("tree", "<< /Type /StructTreeRoot /K @part >>"),
        ("part", "<< /S /Document /P @tree >>"),
    ]);
    let list = format!("{list} @note @art @name @one @other @film @screen @link @comment");
    let document = open(&page_of(&list, &others));
    let exported = exported(&document.editor());
    let file = exported.data.to_fdf();
    let said = String::from_utf8_lossy(&file);
    let object = |at: usize| {
        let from = said
            .find(&format!("\n{} 0 obj\n", at + 2))
            .expect("an object");
        let rest = &said[from + 1..];
        &rest[..rest.find("\nendobj").expect("its end")]
    };
    for (at, (action, wanted, is_whole)) in actions.iter().enumerate() {
        let wanted = wanted.replace("NOTE", &format!("{} 0 R", actions.len() + 2));
        let wanted = wanted.replace("ART", &format!("{} 0 R", actions.len() + 3));
        assert!(object(at).contains(&wanted), "{action}: {}", object(at));
        assert_eq!(!exported.cut.contains(&(0, at)), *is_whole, "{action}");
    }

    // The artwork that a comment is made for, where that stays behind.
    let places = BTreeMap::from([(0, vec![list.split_whitespace().count() - 1])]);
    let which = AnnotationExport {
        places: Some(places),
        ..AnnotationExport::default()
    };
    let comment = export_annotations(&document.editor(), &which).expect("it is exported");
    let file = comment.data.to_fdf();
    assert!(String::from_utf8_lossy(&file).contains("/3DA (art)"));
    assert_eq!(comment.cut, []);
}

/// The same file again adds nothing, and one that was changed since comes in where the caller has
/// it do so: in the place of the page's own, which is what the others say it is.
#[test]
fn an_annotation_that_its_page_has_is_kept_or_replaced() {
    let objects = reviewed(false);
    let source = open(&objects);
    changes_nothing(&source, &exported(&source.editor()).data);

    // As somebody else has it now: another text, another window, no answer to it that the first
    // does not have, and another look of what has no name.
    let note = "<< /Type /Annot /Subtype /Text /Rect [20 740 40 760] /P @first /NM (note) \
                /T (Ada) /CreationDate (D:20260102030405Z) /Contents (It is so.) \
                /Popup @note-window /StructParent 9 >>";
    let window = "<< /Type /Annot /Subtype /Popup /Rect [0 0 99 99] /P @first /Parent @note \
                  /NM (note window) >>";
    let oval = "<< /Type /Annot /Subtype /Circle /Rect [160 600 250 650] /P @first /IRT @box \
                /RT /Group /C [1 0 0] >>";
    let with = [("note", note), ("note-window", window), ("oval", oval)];
    let theirs = changed(reviewed(false), &with);
    let theirs = exported(&open(&theirs).editor()).data;

    let mut editor = source.editor();
    let kept = imported(&mut editor, &theirs, KnownAnnotations::Keep);
    let added = kept.iter().filter(|it| it.outcome != ImportOutcome::Kept);
    let added: Vec<_> = added.map(|it| it.index).collect();
    assert_eq!(
        added,
        [Some(5)],
        "what has no name is known by what it says"
    );
    assert_eq!(kept[0].reference, Some(named(&objects, "note")));

    let mut editor = source.editor();
    let replaced = imported(&mut editor, &theirs, KnownAnnotations::Replace);
    assert_eq!(replaced[0].outcome, ImportOutcome::Replaced);
    assert_eq!(replaced[0].reference, Some(named(&objects, "note")));
    assert_eq!(replaced[1].outcome, ImportOutcome::Replaced, "its window");
    let window = Some(named(&objects, "note-window"));
    assert_eq!(replaced[1].reference, window);
    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("replaced", document(&objects), &output);
    let page = after.page(0).expect("a page").annotations();
    let before = source.page(0).expect("a page").annotations();
    assert_eq!(
        page.len(),
        before.len() + 1,
        "the oval, which is another now"
    );
    for name in ["note", "note window"] {
        assert_eq!(place_of(&page, name), place_of(&before, name), "{name}");
    }
    let at = place_of(&page, "note");
    let note = &page[at];
    assert_eq!(note.contents.as_deref(), Some("It is so."));
    let windows = page.iter().filter(|it| it.kind == AnnotationKind::Popup);
    let windows: Vec<_> = windows.map(|it| (it.rect, it.parent)).collect();
    assert_eq!(windows, [((0.0, 0.0, 99.0, 99.0), note.reference)]);
    // Its place in the structure tree is that of the document.
    let place = entry(&after, &objects, "note", "StructParent");
    assert_eq!(place, Object::Int(1));
    let answer = page.iter().find(|it| it.title.as_deref() == Some("Bob"));
    let answers = answer.and_then(|answer| answer.in_reply_to);
    assert_eq!(answers, note.reference);
}

/// An annotation has one window (12.5.6.14), so the file's is the one that the page's has, and
/// comes into its place, the same object, however the page has it. Where that has none it is one
/// more, and where the file has none the page's goes.
#[test]
fn a_window_comes_into_the_place_of_the_one_there_was() {
    let of = |kind: &str, rest: &str| format!("<< /Type /Annot /Subtype /{kind} {rest} >>");
    let note = |rest: &str| of("Text", &format!("/Rect [0 0 9 9] /NM (note) {rest}"));
    let window = |rest: &str| of("Popup", &format!("/Rect [10 0 99 99] {rest}"));
    let [square, alone, naming] = [
        of("Square", "/Rect [0 0 9 9]"),
        note(""),
        note("/Popup @window"),
    ];
    let (bare, named_by_it) = (window(""), window("/Parent @note"));
    let theirs = of("Popup", "/Rect [50 0 99 99] /Parent @note");
    let with = page_of("@note @window", &[("note", &naming), ("window", &theirs)]);
    let without = page_of("@note", &[("note", &alone)]);
    let [with, without] = [with, without].map(|it| exported(&open(&it).editor()).data);

    let own = |note, window, other| {
        [
            ("square", square.as_str()),
            ("note", note),
            ("window", window),
            ("other", other),
        ]
    };
    let each = own(&naming, &named_by_it, "null");
    let held = format!("{named_by_it} @square @note");
    use AnnotationKind::{Popup, Square, Text};
    let replaced = Some(ImportOutcome::Replaced);
    for (list, others, data, page, became) in [
        (
            "@window @square @note",
            each,
            &with,
            &[Popup, Square, Text][..],
            replaced,
        ),
        (
            "@square @window @note",
            own(&alone, &named_by_it, "null"),
            &with,
            &[Square, Popup, Text],
            replaced,
        ),
        (
            "@window @square @note",
            own(&naming, &bare, "null"),
            &with,
            &[Popup, Square, Text],
            replaced,
        ),
        (
            &held,
            own(&alone, "null", "null"),
            &with,
            &[Popup, Square, Text],
            replaced,
        ),
        (
            "@window @note @window @square",
            each,
            &with,
            &[Popup, Text, Popup, Square],
            replaced,
        ),
        (
            "@window @note @other @square",
            own(&naming, &named_by_it, &named_by_it),
            &with,
            &[Popup, Text, Square],
            replaced,
        ),
        (
            "@note @square",
            own(&alone, "null", "null"),
            &with,
            &[Text, Square, Popup],
            Some(ImportOutcome::Added),
        ),
        (
            "@window @square @note",
            each,
            &without,
            &[Square, Text],
            None,
        ),
    ] {
        let objects = page_of(list, &others);
        let mut editor = open(&objects).editor();
        // And once more, where there is a window now.
        for became in [became, became.and(replaced)] {
            let told = imported(&mut editor, data, KnownAnnotations::Replace);
            let told: Vec<_> = told.iter().map(|it| it.outcome).collect();
            let wanted: Vec<_> = [replaced, became].into_iter().flatten().collect();
            assert_eq!(told, wanted, "{list}");
            let output = saved(&editor, WriteMode::Rewrite);
            let after = rewritten(list, document(&objects), &output);
            let now = after.page(0).expect("a page").annotations();
            let kinds: Vec<_> = now.iter().map(|it| it.kind.clone()).collect();
            assert_eq!(kinds, page, "{list}");
            let note = now.iter().find(|it| it.kind == Text).expect("the note");
            for shown in now.iter().filter(|it| it.kind == Popup) {
                assert_eq!(
                    (shown.rect.0, shown.parent),
                    (50.0, note.reference),
                    "{list}"
                );
                assert_eq!(note.popup, shown.reference, "{list}");
                let is_own = shown.reference == Some(named(&objects, "window"));
                assert_eq!(is_own, others[2].1 != "null", "{list}");
            }
        }
    }
}

/// Two programs may give one name. What has that of an annotation which is of another kind, or
/// which another user made or made at another time, is no change of it: it comes without the name,
/// and what answers it in its file answers it here.
#[test]
fn an_annotation_that_has_another_s_name_is_another() {
    let objects = reviewed(false);
    let source = open(&objects);
    let own = "/Subtype /Text /T (Ada) /CreationDate (D:20260102030405Z)";
    for others in [
        "/Subtype /Square /T (Ada) /CreationDate (D:20260102030405Z)",
        "/Subtype /Text /T (Eve) /CreationDate (D:20260102030405Z)",
        "/Subtype /Text /T (Ada) /CreationDate (D:20260102030406Z)",
        "/Subtype /Text",
        own,
    ] {
        let list = format!(
            "/Annots [<< {others} /Page 0 /Rect [0 0 9 9] /NM (note) /Contents (Theirs) >> \
             << /Subtype /Text /Page 0 /Rect [0 0 9 9] /IRT (note) /Contents (To theirs) >>]"
        );
        let data = read_fdf_annotations(&file_of(&list, &[])).expect("it is read");
        let mut editor = source.editor();
        let told = imported(&mut editor, &data, KnownAnnotations::Replace);
        let is_own = others == own;
        let became = match is_own {
            true => ImportOutcome::Replaced,
            false => ImportOutcome::Added,
        };
        assert_eq!(
            (told[0].outcome, told[0].is_unnamed),
            (became, !is_own),
            "{others}"
        );
        let output = saved(&editor, WriteMode::Rewrite);
        let after = rewritten(others, document(&objects), &output);
        let page = after.page(0).expect("a page").annotations();
        let own = &page[place_of(&page, "note")];
        let says = if is_own { "Theirs" } else { "Is this so?" };
        assert_eq!(own.contents.as_deref(), Some(says), "{others}");
        let find = |says: &str| page.iter().find(|it| it.contents.as_deref() == Some(says));
        let [theirs, answer] = ["Theirs", "To theirs"].map(|says| find(says).expect("it is in"));
        assert_eq!(answer.in_reply_to, theirs.reference, "{others}");
        changes_nothing(&after, &data);
    }
}

/// An answer is one to the annotation that the page has of that name where its file has none, and
/// where there is no such one, or it would answer itself in the end, it is told and answers
/// nothing.
#[test]
fn an_answer_finds_what_it_answers_on_its_page() {
    let objects = reviewed(false);
    let source = open(&objects);
    // What Bob answered, and what Ada made of that, without what Bob answered.
    let which = AnnotationExport {
        places: Some(BTreeMap::from([(0, vec![3, 4])])),
        ..AnnotationExport::default()
    };
    let answers = export_annotations(&source.editor(), &which).expect("it is exported");
    assert_eq!((answers.data.len(), answers.cut.len()), (2, 0));

    let before = changed(
        reviewed(true),
        &[
            (
                "first",
                "<< /Type /Page /Parent @pages /MediaBox [0 0 600 800] /Annots [@note] >>",
            ),
            (
                "note",
                "<< /Type /Annot /Subtype /Text /Rect [20 740 40 760] /NM (note) >>",
            ),
        ],
    );
    let mut editor = open(&before).editor();
    let there = imported(&mut editor, &answers.data, KnownAnnotations::Keep);
    assert_eq!(there.iter().filter(|it| it.unanswered.is_none()).count(), 2);
    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("answers", document(&before), &output);
    let page = after.page(0).expect("a page").annotations();
    let replies: Vec<_> = page.iter().map(|it| it.in_reply_to).collect();
    assert_eq!(replies, [None, page[0].reference, page[1].reference]);

    let mut editor = open(&reviewed(true)).editor();
    let there = imported(&mut editor, &answers.data, KnownAnnotations::Keep);
    let unanswered: Vec<_> = there.iter().map(|it| it.unanswered.as_deref()).collect();
    assert_eq!(unanswered, [Some("note"), None]);
    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("no answers", document(&reviewed(true)), &output);
    let page = after.page(0).expect("a page").annotations();
    let replies: Vec<_> = page.iter().map(|it| it.in_reply_to).collect();
    assert_eq!(replies, [None, None, page[1].reference]);

    // The page has one that answers the other, and the file has it the other way round.
    let text = |name: &str, more: &str| {
        format!("<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /NM ({name}) {more} >>")
    };
    let [one, two] = [text("one", "/IRT @two"), text("two", "")];
    let ours = page_of("@one @two", &[("one", &one), ("two", &two)]);
    let turned = text("two", "/IRT @one /RT /R");
    let theirs = page_of("@one @two", &[("one", &text("one", "")), ("two", &turned)]);
    let which = AnnotationExport {
        places: Some(BTreeMap::from([(0, vec![1])])),
        ..AnnotationExport::default()
    };
    let theirs = export_annotations(&open(&theirs).editor(), &which).expect("it is exported");
    let mut editor = open(&ours).editor();
    let told = imported(&mut editor, &theirs.data, KnownAnnotations::Replace);
    assert_eq!(told[0].outcome, ImportOutcome::Replaced);
    assert_eq!(told[0].unanswered.as_deref(), Some("one"));
    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("a ring", document(&ours), &output);
    let page = after.page(0).expect("a page").annotations();
    assert_eq!(
        (page[0].in_reply_to, page[1].in_reply_to),
        (page[1].reference, None)
    );
    let two = named(&ours, "two");
    let two = after.cos().get(two).expect("it is there");
    assert!(!two
        .as_dict()
        .expect("one")
        .contains_key(after.cos().intern(b"RT")));
}

/// An annotation that has no name is known by what it says, and one whose name something else has
/// comes without it: whatever there is of either, the same file again adds nothing.
#[test]
fn what_has_no_name_of_its_own_is_known_all_the_same() {
    // The second of two that say the same, by itself and as it is answered.
    let source = open(&reviewed(false));
    let which = AnnotationExport {
        places: Some(BTreeMap::from([(2, vec![1, 2])])),
        ..AnnotationExport::default()
    };
    let second = export_annotations(&source.editor(), &which).expect("it is exported");
    changes_nothing(&source, &second.data);
    let original = document(&reviewed(true));
    let mut editor = Document::open(original.clone()).expect("it opens").editor();
    imported(&mut editor, &second.data, KnownAnnotations::Keep);
    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("the second of two", &original, &output);
    let page = after.page(2).expect("a page").annotations();
    assert_eq!((page.len(), page[1].in_reply_to), (2, page[0].reference));
    changes_nothing(&after, &second.data);

    // Two pages of the file are one of the document, which has the name of one of theirs.
    let square = |page: usize, says: &str| {
        format!("<< /Subtype /Square /Page {page} /Rect [0 0 9 9] {says} >>")
    };
    let list = [
        square(0, "/NM (a) /Contents (One)"),
        square(1, "/NM (a) /Contents (Other)"),
        square(1, "/IRT (a) /Contents (To the other)"),
        square(0, "/C [1 0 0]"),
        square(1, "/C [1 0 0]"),
        square(0, "/NM (window) /Popup @window"),
    ];
    let window = "<< /Subtype /Popup /Page 0 /Rect [0 0 9 9] /NM (a) >>";
    let file = file_of(
        &format!("/Annots [{}]", list.concat()),
        &[("window", window)],
    );
    let data = read_fdf_annotations(&file).expect("it is read");
    let page = "<< /Type /Page /Parent @pages /MediaBox [0 0 200 200] /Annots [@alone] >>";
    let alone = "<< /Type /Annot /Subtype /Popup /Rect [0 0 9 9] /NM (window) >>";
    let objects = changed(
        page_of("", &[("page", page), ("alone", alone)]),
        &[("pages", "<< /Type /Pages /Kids [@page @page] /Count 2 >>")],
    );
    let mut editor = open(&objects).editor();
    let told = imported(&mut editor, &data, KnownAnnotations::Keep);
    assert!(told.iter().all(|it| it.outcome == ImportOutcome::Added));
    let unnamed: Vec<bool> = told.iter().map(|it| it.is_unnamed).collect();
    assert_eq!(unnamed, [false, true, false, false, false, true, true]);
    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("two pages in one", document(&objects), &output);
    let page = after.page(1).expect("a page").annotations();
    assert_eq!(page.len(), 8);
    let names = page.iter().filter(|it| it.unique_name.is_some()).count();
    assert_eq!(
        names, 2,
        "the first of the file's, and the window that was there"
    );
    assert_eq!(page[3].in_reply_to, page[2].reference);
    changes_nothing(&after, &data);
}

/// A layer that both documents have, by its name, is that of the document, and any other comes
/// with what is on it.
#[test]
fn a_layer_is_the_document_s_own_where_it_has_it() {
    let source = open(&reviewed(false));
    let data = exported(&source.editor()).data;
    let names = |document: &Document| -> Vec<String> {
        document
            .layers()
            .into_iter()
            .map(|layer| layer.name)
            .collect()
    };
    for (own, wanted) in [
        (
            "/OCGs [@draft @notes] /D << /Order [@draft @notes] >>",
            vec!["Draft", "Notes"],
        ),
        (
            "/OCGs [@draft] /D << /Order [@draft] >>",
            vec!["Draft", "Notes"],
        ),
        // Two of one name: neither is the one that is meant.
        (
            "/OCGs [@draft @notes @notes-too] /D << >>",
            vec!["Draft", "Notes", "Notes", "Notes"],
        ),
    ] {
        let catalogue = format!("<< /Type /Catalog /Pages @pages /OCProperties << {own} >> >>");
        let objects = changed(
            reviewed(true),
            &[
                ("catalogue", &catalogue),
                ("notes-too", "<< /Type /OCG /Name (Notes) >>"),
            ],
        );
        let mut editor = open(&objects).editor();
        imported(&mut editor, &data, KnownAnnotations::Keep);
        let after = rewritten(own, document(&objects), saved(&editor, WriteMode::Rewrite));
        assert_eq!(names(&after), wanted, "{own}");
        let is_own = own == "/OCGs [@draft @notes] /D << /Order [@draft @notes] >>";
        let page = after.page(0).expect("a page").annotations();
        let note = page
            .iter()
            .find(|it| it.unique_name.as_deref() == Some("note"));
        let note = note.and_then(|note| note.reference).expect("the note");
        let note = after.cos().get(note).expect("the note");
        let layer = note
            .as_dict()
            .and_then(|note| note.get_ref(after.cos().intern(b"OC")));
        assert_eq!(layer == Some(named(&objects, "notes")), is_own, "{own}");
    }
}

/// One file has the fields of a form and its annotations, and each reader has its own of it.
#[test]
fn one_file_has_fields_and_annotations() {
    let data = exported(&open(&reviewed(false)).editor()).data;
    let fields = FormData {
        fields: vec![FieldData {
            name: "person.name".into(),
            value: FieldValue::Text("Bob".into()),
        }],
        source: Some("form.pdf".into()),
        ..FormData::default()
    };
    let file = data.to_fdf_with(&fields);
    let read = read_fdf(&file).expect("the fields are read");
    assert_eq!(
        (&read.fields, &read.source),
        (&fields.fields, &fields.source)
    );
    let not_read = FormDataWarning::NotRead {
        what: "Annots".into(),
        field: String::new(),
    };
    assert_eq!(read.warnings, [not_read]);
    let both = read_fdf_annotations(&file).expect("the annotations are read");
    let alone = read_fdf_annotations(&data.to_fdf()).expect("the annotations are read");
    let said = |data: &AnnotationData| data.to_fdf();
    assert_eq!(both.len(), data.len());
    assert!(said(&both) == said(&alone));
}

/// A file that is read whole has its annotations as the reader of them alone has them, is written
/// with them, and puts them into the document with all else that it says, whichever way it is
/// taken. Put in again it changes none of them.
#[test]
fn a_whole_file_has_its_annotations() {
    let source = open(&reviewed(false));
    let wanted = told(&source);
    let fields = FormData {
        fields: vec![FieldData {
            name: "person.name".into(),
            value: FieldValue::Text("Bob".into()),
        }],
        ..FormData::default()
    };
    let bytes = exported(&source.editor()).data.to_fdf_with(&fields);
    let file = FdfFile::read(&bytes).expect("the file is read");
    assert_eq!(file.data, fields);
    assert_eq!(file.annotations, read_fdf_annotations(&bytes).ok());
    assert_eq!(FdfFile::read(&file.to_fdf()).as_ref(), Ok(&file));

    let original = document(&reviewed(true));
    let form = Document::open(original.clone()).expect("the form opens");
    for is_strict in [true, false] {
        let put_in = |editor: &mut DocumentEditor| match is_strict {
            true => file.apply(editor).expect("it is applied").annotations,
            false => {
                let done = import_file(editor, file.clone());
                assert_eq!(done.annotations_refused, None);
                done.annotations
            }
        };
        let all_became = |outcome, told: Vec<ImportedAnnotation>| {
            assert_eq!(told.len(), wanted.len());
            assert!(told.iter().all(|one| one.outcome == outcome), "{told:?}");
        };
        let mut editor = form.editor();
        all_became(ImportOutcome::Added, put_in(&mut editor));
        let output = saved(&editor, WriteMode::Rewrite);
        let target = rewritten("a form with annotations", &original, &output);
        assert_eq!(told(&target), wanted);
        assert_eq!(target.form_fields()[0].value, fields.fields[0].value);

        let mut editor = target.editor();
        all_became(ImportOutcome::Kept, put_in(&mut editor));
        let again = rewritten("the same", &output, saved(&editor, WriteMode::Rewrite));
        assert_eq!(told(&again), wanted);
    }
}

/// Annotations whose actions are taken out do nothing in the document that they get into: they
/// have no action, their artwork has no script, and they say all else that they said.
#[test]
fn annotations_without_actions_do_nothing() {
    let objects = reviewed(false);
    let exported = exported(&open(&objects).editor()).data;
    let mut idle = edited(objects, &[("model", " /OnInstantiate @script", "")]);
    for (name, text) in &mut idle {
        if *name == "stamp" {
            let (rest, _) = text.split_once(" /A <<").expect("its actions");
            *text = format!("{rest} >>");
        }
    }
    let wanted = told(&open(&idle));

    let mut file = FdfFile::read(&exported.to_fdf()).expect("it is read");
    let acting = |data: Option<&AnnotationData>| {
        let all = data.expect("its annotations").annotations();
        let acting = all.filter(|one| one.acts).map(|one| one.annotation.kind);
        acting.collect::<Vec<_>>()
    };
    let both = [AnnotationKind::Stamp, AnnotationKind::ThreeD];
    assert_eq!(acting(file.annotations.as_ref()), both);
    file.remove_actions();
    assert_eq!(acting(file.annotations.as_ref()), []);
    let written = String::from_utf8_lossy(&file.to_fdf()).into_owned();
    for gone in [
        "app.beep",
        "/OnInstantiate",
        "/GoTo",
        "https://example.org/",
    ] {
        assert!(!written.contains(gone), "{gone}");
    }
    // As they are of a document too.
    let mut alone = exported.clone();
    alone.remove_actions();
    assert_eq!(file.annotations.as_ref(), Some(&alone));

    let original = document(&reviewed(true));
    let form = Document::open(original.clone()).expect("the form opens");
    let into = |file: &FdfFile| {
        let mut editor = form.editor();
        let done = file.apply(&mut editor).expect("it is applied");
        let acting = done.annotations.iter().filter(|one| one.acts);
        let acting: Vec<_> = acting.map(|one| one.kind.clone()).collect();
        let output = saved(&editor, WriteMode::Rewrite);
        let after = rewritten("a form with annotations", &original, &output);
        (acting, told(&after))
    };
    assert_eq!(into(&file), (vec![], wanted));
    file.annotations = Some(exported);
    assert_eq!(into(&file).0, both);
}

/// What a whole file lists that is no annotation for a page is told, and so is a list that is
/// none or that asks for more than there is room for; all else that the file says is read.
#[test]
fn what_a_whole_file_cannot_have_is_told() {
    let others = [
        ("square", "<< /Subtype /Square /Page 0 /Rect [0 0 9 9] >>"),
        (
            "link",
            "<< /Subtype /Link /Page 0 /Rect [0 0 9 9] /A << /S /Named /N /NextPage >> >>",
        ),
    ];
    let (what, field) = ("Annots".to_owned(), String::new());
    let part = FormDataWarning::PartUnreadable {
        what: what.clone(),
        field: field.clone(),
    };
    let none = FormDataWarning::Unreadable { what, field };
    let link = ImportOutcome::Refused(AnnotationRefusal::Subtype);
    let both = [link, ImportOutcome::Added];
    let many = format!("[{}]", "@square ".repeat(1 << 20));
    for (list, told, has, became) in [
        ("[@link @square]", Some(&part), true, &both[..]),
        ("[@square]", None, true, &both[1..]),
        ("[]", None, true, &[]),
        ("null", None, false, &[]),
        ("7", Some(&none), false, &[]),
        (many.as_str(), Some(&none), false, &[]),
    ] {
        let name = &list[..list.len().min(20)];
        let entries = format!("/Status (done) /Annots {list}");
        let mut file = FdfFile::read(&file_of(&entries, &others)).expect("it is read");
        assert_eq!(file.data.warnings.first(), told, "{name}");
        assert_eq!(file.status.as_deref(), Some("done"), "{name}");
        assert_eq!(file.annotations.is_some(), has, "{name}");
        for _ in 0..2 {
            let mut editor = open(&page_of("", &[])).editor();
            let done = file.apply(&mut editor).expect("it is applied");
            let done = done.annotations.iter().map(|one| one.outcome);
            assert_eq!(done.collect::<Vec<_>>(), became, "{name}");
            file.remove_actions();
        }
    }
}

/// What a document that is locked says is not read, and nothing is put into it. Once it is open
/// its annotations are taken out in the clear.
#[test]
fn a_locked_document_is_opened_first() {
    let file = document(&reviewed(false));
    let plain = Document::open(file.clone()).expect("the document opens");
    let options = WriteOptions {
        encryption: Some(Encryption {
            user_password: "one".to_owned(),
            owner_password: "two".to_owned(),
            permissions: -4,
            entropy: [0x31; 48],
        }),
        ..WriteOptions::default()
    };
    let bytes = plain.editor().save(&options);
    let written = Locked {
        bytes: bytes.clone(),
        key: Key::Password("one"),
    };
    rewritten("a document with a password", &file, written);
    let locked = Document::open(bytes).expect("it opens");
    for which in [AnnotationExport::default(), since(1)] {
        let refused = export_annotations(&locked.editor(), &which);
        assert_eq!(refused.map(|_| ()), Err(FormDataError::Locked));
    }
    for user in [None, Some("Ada")] {
        let refused = submitted(&locked.editor(), user);
        assert_eq!(refused, Err(SubmitError::Data(FormDataError::Locked)));
    }
    let data = exported(&plain.editor()).data;
    let mut editor = locked.editor();
    let refused = import_annotations(&mut editor, &data, &AnnotationImport::default());
    assert_eq!(refused, Err(FormDataError::Locked));
    assert!(!editor.is_dirty());

    locked.authenticate("one").expect("its password");
    let file = exported(&locked.editor()).data.to_fdf();
    let said = told_of(&file);
    assert_eq!(said[0].1.as_deref(), Some("Is this so?"));
    assert_eq!(said, told_of(&data.to_fdf()));

    // What it was before is as locked as it is, and is opened with it.
    let mut editor = locked.editor();
    let new = Annotation::text((0.0, 0.0, 9.0, 9.0), "New");
    annotate::add(&mut editor, 2, &new).expect("it is added");
    let after = Document::open(saved(&editor, WriteMode::Incremental)).expect("it opens");
    let delta = || export_annotations(&after.editor(), &since(1));
    assert_eq!(delta().map(|_| ()), Err(FormDataError::Locked));
    after.authenticate("one").expect("its password");
    let delta = delta().expect("it is open").data.to_fdf();
    assert_eq!(told_of(&delta), [(2, Some("New".to_owned()), None)]);
}

/// The form of the document that `editor` has, submitted with its markup annotations, or with
/// those of them that `user` made (Table 237, flags 8 and 11).
fn submitted(editor: &DocumentEditor, user: Option<&str>) -> Result<Vec<u8>, SubmitError> {
    let action = SubmitForm {
        url: Some("https://example.org/".to_owned()),
        format: SubmitFormat::Fdf {
            updates: false,
            annotations: user.map_or(SentAnnotations::All, |_| SentAnnotations::Own),
            file: SentFile::Unsaid,
        },
        ..SubmitForm::default()
    };
    let sender = Sender {
        user,
        ..Sender::default()
    };
    submission(editor, &action, &sender).map(|sent| sent.body)
}

/// What is submitted of the markup annotations of a document is what an export of them has, with
/// all that they reach.
#[test]
fn a_submission_has_what_an_export_has() {
    let document = open(&reviewed(false));
    let editor = document.editor();
    let on_page = |page: u32| {
        let page = annotate::on_page(&editor, page).expect("the page");
        page.annotations.into_iter().enumerate()
    };
    for user in [None, Some("Ada"), Some("Bob")] {
        // Here no group has an annotation of another user than its primary.
        let is_asked = |it: &Annotation| {
            it.kind.is_markup() && (user.is_none() || it.title.as_deref() == user)
        };
        let places = (0..3).map(|page| {
            let markup = on_page(page).filter(|(_, it)| is_asked(it));
            (page, markup.map(|(place, _)| place).collect::<Vec<usize>>())
        });
        let which = AnnotationExport {
            places: Some(places.collect()),
            ..AnnotationExport::default()
        };
        let taken = export_annotations(&editor, &which).expect("they are taken out");
        assert!(!taken.data.is_empty() && taken.data.len() < exported(&editor).data.len());
        let sent = submitted(&editor, user).expect("a payload");
        let read = |file: &[u8]| read_fdf_annotations(file).expect("it is read").to_fdf();
        let (sent, taken) = (read(&sent), read(&taken.data.to_fdf()));
        assert!(
            sent == taken,
            "{user:?}: {}",
            String::from_utf8_lossy(&sent)
        );
    }
}

/// What the annotations of a file say, by their pages.
fn told_of(file: &[u8]) -> Vec<(u32, Option<String>, Option<String>)> {
    let data = read_fdf_annotations(file).expect("it is read");
    let said = data.annotations();
    said.map(|it| (it.page, it.annotation.contents, it.answers))
        .collect()
}

/// A file of form data of `objects`, the first its catalogue.
fn file_of(entries: &str, others: &[(&'static str, &str)]) -> Vec<u8> {
    let root = format!("<< /FDF << {entries} >> >>");
    document(&changed(vec![("root", root)], others))
}

/// Somebody else's file has in it what they like. What no such file has does not get out of it,
/// and what does leads nowhere that the document has not put it.
#[test]
fn what_no_file_may_have_does_not_get_in() {
    let file = file_of(
        "/Annots @list",
        &[
            (
                "list",
                "[@widget @link @square @square @list 7 @text-page @before @between @beyond \
                 @one-window @two-window @loop @linked @tied]",
            ),
            (
                "widget",
                "<< /Subtype /Widget /Page 0 /Rect [0 0 9 9] /FT /Sig /T (signature) /V @page >>",
            ),
            (
                "link",
                "<< /Subtype /Link /Page 0 /Rect [0 0 9 9] /A << /S /JavaScript /JS (bad) >> >>",
            ),
            (
                "square",
                "<< /Subtype /Square /Page 0 /Rect [0 0 9 9] /P @page /Contents (Square) \
                 /AP << /N @look >> /StructParent 3 /Of @root /Popup @one-window \
                 /AA << /E << /S /GoTo /D [9 /Fit] >> /X << /S /GoTo /D [@page /Fit] >> \
                 /U << /S /Hide /T [@widget (signature)] >> /D << /S /GoTo /D [0 /Fit] >> >> >>",
            ),
            ("text-page", "<< /Subtype /Square /Page (0) /Rect [0 0 9 9] >>"),
            ("before", "<< /Subtype /Square /Page -1 /Rect [0 0 9 9] >>"),
            ("between", "<< /Subtype /Square /Page .5 /Rect [0 0 9 9] >>"),
            ("beyond", "<< /Subtype /Square /Page 7.0 /Rect [0 0 9 9] >>"),
            ("one-window", "<< /Subtype /Popup /Page 0 /Rect [0 0 9 9] /Parent @two-window >>"),
            ("two-window", "<< /Subtype /Popup /Page 0 /Rect [0 0 9 9] /Parent @one-window >>"),
            (
                "loop",
                "<< /Subtype /Text /Page 0 /Rect [0 0 9 9] /Border @ring /Contents (Loop) /C [@ring 1] >>",
            ),
            ("ring", "[@ring @ring]"),
            ("linked", "<< /Subtype /Text /Page 0 /Rect [0 0 9 9] /NM (link) /Contents (Named) >>"),
            ("tied", "<< /Subtype /Text /Page 0 /Rect [0 0 9 9] /IRT (link) /Contents (Tied) >>"),
            ("look", &look("0 0 9 9 re f")),
            (
                "page",
                "<< /Type /Page /Parent @pages /Contents @words /MediaBox [0 0 9 9] >>",
            ),
            ("pages", "<< /Type /Pages /Kids [@page] /Count 1 >>"),
            ("words", "(smuggled)"),
        ],
    );
    let data = read_fdf_annotations(&file).expect("it is read");
    let refused: Vec<_> = data.refused().iter().map(|it| (it.index, it.why)).collect();
    use AnnotationRefusal::{Listed, NoPage, NoSuchPage, Subtype, Unreadable, Window};
    let mut at_reading = vec![
        (0, Subtype),
        (1, Subtype),
        (3, Listed),
        (4, Unreadable),
        (5, Unreadable),
        (6, NoPage),
        (7, NoPage),
        (8, NoPage),
        (10, Window),
        (11, Window),
    ];
    assert_eq!(refused, at_reading);
    let clean = String::from_utf8_lossy(&data.to_fdf()).into_owned();
    for entry in [
        "smuggled",
        "/Sig",
        "bad",
        "/Widget",
        "/Link",
        "/StructParent",
        "/Parent",
    ] {
        assert!(!clean.contains(entry), "{entry}");
    }

    let link = "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /NM (link) >>";
    let objects = page_of("@link", &[("link", link)]);
    let mut editor = open(&objects).editor();
    let told = imported(&mut editor, &data, KnownAnnotations::Replace);
    let places: Vec<_> = told.iter().map(|it| it.index).collect();
    assert_eq!(
        places,
        (0..15).map(Some).collect::<Vec<_>>(),
        "all of them, in their order"
    );
    let refused = told.iter().filter_map(|it| match it.outcome {
        ImportOutcome::Refused(why) => Some((it.index?, why)),
        _ => None,
    });
    at_reading.push((9, NoSuchPage));
    at_reading.sort_by_key(|(at, _)| *at);
    assert_eq!(refused.collect::<Vec<_>>(), at_reading);
    assert!(told[2].is_cut);
    let unnamed: Vec<_> = told
        .iter()
        .filter(|it| it.is_unnamed)
        .map(|it| it.index)
        .collect();
    assert_eq!(unnamed, [Some(13)], "the link of the page has its name");

    let output = saved(&editor, WriteMode::Rewrite);
    let after = rewritten("a hostile file", document(&objects), &output);
    assert_eq!(after.page_count(), 1);
    let page = after.page(0).expect("a page").annotations();
    let contents: Vec<_> = page.iter().map(|it| it.contents.as_deref()).collect();
    assert_eq!(
        contents,
        [
            None,
            Some("Square"),
            Some("Loop"),
            Some("Named"),
            Some("Tied")
        ]
    );
    assert_eq!(
        (page[3].unique_name.as_deref(), page[4].in_reply_to),
        (None, page[3].reference)
    );
    changes_nothing(&after, &data);
    let square = after
        .cos()
        .get(page[1].reference.expect("one"))
        .expect("one");
    let entry = |dict: &Object, key: &[u8]| {
        let dict = dict.as_dict().expect("a dictionary");
        (*after.cos().resolve_key(dict, after.cos().intern(key))).clone()
    };
    let actions = entry(&square, b"AA");
    let goes = |event: &[u8]| entry(&entry(&actions, event), b"D");
    assert_eq!([goes(b"E"), goes(b"X")], [Object::Null, Object::Null]);
    let page = after.editor().page_ref(0).expect("a page");
    assert_eq!(
        goes(b"D").as_array().expect("a place")[0],
        Object::Ref(page)
    );
    let hidden = entry(&entry(&actions, b"U"), b"T");
    assert_eq!(
        hidden.as_array().map(<[Object]>::len),
        Some(1),
        "{hidden:?}"
    );
}

/// Any value of a file may be an object of its own (7.3.10), the number of a page and a name that
/// is answered among them.
#[test]
fn a_file_is_read_the_same_with_its_values_apart() {
    let window = (
        "window",
        "<< /Subtype /Popup /Page 1 /Rect [9 9 99 99] /Parent @note >>",
    );
    let note = "<< /Subtype /Text /Page 1 /Rect [0 0 9 9] /NM (a) /Contents (One) /Popup @window \
                /A << /S /GoTo /D [1 /Fit] >> >>";
    let answer = "<< /Subtype /Text /Page 1 /Rect [0 0 9 9] /IRT (a) /RT /Group >>";
    let plain = file_of(
        "/Annots [@note @answer]",
        &[window, ("note", note), ("answer", answer)],
    );
    let apart = [
        ("list", "[@note-again @answer]"),
        (
            "window",
            "<< /Subtype @popup /Page @page /Rect [9 9 99 99] /Parent @note >>",
        ),
        ("note-again", "@note"),
        (
            "note",
            "<< /Subtype @text /Page @page /Rect [0 0 9 9] /NM @name /Contents @words \
             /Popup @window-again /A << /S @go /D @place >> >>",
        ),
        ("window-again", "@window"),
        (
            "answer",
            "<< /Subtype @text /Page @page /Rect [0 0 9 9] /IRT @name /RT @group >>",
        ),
        ("popup", "/Popup"),
        ("text", "/Text"),
        ("page", "1.0"),
        ("name", "(a)"),
        ("words", "(One)"),
        ("go", "/GoTo"),
        ("place", "[@page @fit]"),
        ("fit", "/Fit"),
        ("group", "/Group"),
    ];
    let [plain, apart] = [plain, file_of("/Annots @list", &apart)].map(|file| {
        let data = read_fdf_annotations(&file).expect("it is read");
        assert_eq!((data.refused(), data.len()), (&[][..], 3));
        let mut editor = open(&reviewed(true)).editor();
        for one in imported(&mut editor, &data, KnownAnnotations::Keep) {
            assert_eq!(one.outcome, ImportOutcome::Added);
            assert!(
                !one.is_cut && one.unanswered.is_none() && !one.is_unnamed,
                "{one:?}"
            );
        }
        let original = document(&reviewed(true));
        let after = rewritten("a file", &original, saved(&editor, WriteMode::Rewrite));
        (told_of(&data.to_fdf()), told(&after))
    });
    assert_eq!(plain, apart);
    assert!(plain
        .1
        .iter()
        .any(|(_, says)| says.contains("[page 1 /Fit]")));
}

/// What a file asks for is bounded, however little of it there is: its list, the names in it, and
/// what its annotations reach.
#[test]
fn a_file_that_asks_for_too_much_is_refused() {
    let square = "<< /Subtype /Square /Page 0 /Rect [0 0 9 9] >>";
    // A list of more entries than there is anything for, however often it has one.
    let list = format!("/Annots [{}]", "@square ".repeat(1 << 20));
    let file = file_of(&list, &[("square", square)]);
    let refused = read_fdf_annotations(&file).map(|_| ());
    assert_eq!(refused, Err(FormDataError::TooLarge));

    // One name that all of them answer.
    let long = format!("({})", "n".repeat(1 << 15));
    let one = "<< /Subtype /Square /Page 0 /Rect [0 0 9 9] /IRT @long >> ";
    let list = format!("/Annots [{}]", one.repeat(1 << 12));
    let refused = read_fdf_annotations(&file_of(&list, &[("long", &long)])).map(|_| ());
    assert_eq!(refused, Err(FormDataError::TooLarge));

    // Arrays that hold each other, which are gone through to say what has no name.
    let rings = (0..40)
        .map(|at| format!("[@r{0} @r{0}]", at + 1))
        .collect::<Vec<_>>();
    let mut others: Vec<(&'static str, &str)> = (rings.iter().enumerate())
        .map(|(at, ring)| (&*format!("r{at}").leak(), ring.as_str()))
        .collect();
    others.push(("r40", "7"));
    let one = "/Annots [<< /Subtype /Square /Page 0 /Rect [0 0 9 9] /Border @r0 >>]";
    let data = read_fdf_annotations(&file_of(one, &others)).expect("each is there once");
    let mut editor = open(&page_of("", &[])).editor();
    let refused = import_annotations(&mut editor, &data, &AnnotationImport::default());
    assert_eq!(refused, Err(FormDataError::TooLarge));
    assert!(!editor.is_dirty());
    // As a part of a whole file, which is put in as one or as far as it goes.
    let file = FdfFile::read(&file_of(one, &others)).expect("it is read");
    let refused = file.apply(&mut editor).map(|_| ());
    let no = FdfRejection::Annotations(FormDataError::TooLarge);
    assert_eq!(refused, Err(no));
    assert!(!editor.is_dirty());
    let done = import_file(&mut editor, file);
    assert_eq!(done.annotations, []);
    assert_eq!(done.annotations_refused, Some(FormDataError::TooLarge));

    // Streams that all have the same bytes, each in a place of its own of them.
    let count = 1 << 10;
    let blob = "0".repeat(1 << 16);
    let mut file = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Annots [".to_vec();
    for at in 0..count {
        let one = format!(
            "<< /Subtype /Square /Page 0 /Rect [0 0 9 9] /AP << /N {} 0 R >> >> ",
            at + 2
        );
        file.extend_from_slice(one.as_bytes());
    }
    file.extend_from_slice(b"] >> >>\nendobj\n");
    let mut table = String::from("0000000000 65535 f \n0000000009 00000 n \n");
    // Each says its length in as many digits, so that where the bytes end is known.
    let head =
        |at: usize, length: usize| format!("{at:05} 0 obj\n<< /Length {length:010} >>\nstream\n");
    let start = file.len();
    let size = head(0, 0).len();
    for at in 0..count {
        let rest = size * (count - at - 1) + blob.len();
        let _ = writeln!(table, "{:010} 00000 n ", start + at * size);
        file.extend_from_slice(head(at + 2, rest).as_bytes());
    }
    file.extend_from_slice(blob.as_bytes());
    file.extend_from_slice(b"\nendstream\nendobj\n");
    let xref = file.len();
    let size = count + 2;
    let end = format!("xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n");
    file.extend_from_slice(end.as_bytes());
    let refused = read_fdf_annotations(&file).map(|data| data.to_fdf().len());
    assert_eq!(
        refused,
        Err(FormDataError::TooLarge),
        "a file of {} bytes",
        file.len()
    );
}

/// Places of the lists of pages, as they are asked for.
fn places(of: &[(u32, usize)]) -> BTreeMap<u32, Vec<usize>> {
    let mut places: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (page, place) in of {
        places.entry(*page).or_default().push(*place);
    }
    for places in places.values_mut() {
        places.sort_unstable();
        places.dedup();
    }
    places
}

/// `objects` with each `from` in the text of one of them as `to`.
fn edited(mut objects: Named, edits: &[(&str, &str, &str)]) -> Named {
    for (name, from, to) in edits {
        let own = objects.iter_mut().find(|(own, _)| own == name);
        let (_, text) = own.expect("an object of that name");
        assert!(text.contains(from), "{name} has no {from}");
        *text = text.replace(from, to);
    }
    objects
}

/// Which annotations of `head` are not as `base` has them on the same page. One is as it was
/// that is the same object, or is none as it was none, and says the same.
fn changed_since(base: &Document, head: &Document) -> Vec<(u32, usize)> {
    let [mut base, mut head] = [base, head].map(|it| Told::of(it, To::Own, by_number));
    let mut changed = Vec::new();
    for (page, own) in (0..).zip(head.pages.clone()) {
        let before = base.pages.iter().position(|was| was.num == own.num);
        let mut was = before.map_or(Vec::new(), |before| base.alone(before as u32));
        for (place, number, says) in head.alone(page) {
            let mut before = was.iter();
            match before.position(|(_, own, said)| (*own, said) == (number, &says)) {
                Some(same) => drop(was.swap_remove(same)),
                None => changed.push((page, place)),
            }
        }
    }
    changed
}

/// What tells the annotations of a file from each other.
fn told_apart(data: &AnnotationData) -> Vec<String> {
    let each = data.annotations().map(|it| {
        let own = it.annotation;
        let says = (own.kind, own.rect, own.title, own.contents);
        format!("{} {says:?}", it.page)
    });
    each.collect()
}

/// What an import of `data` with `how` makes of `document`, which is in the file `original`.
fn put_into(
    what: &str,
    (original, document): (&[u8], &Document),
    removed: &BTreeMap<u32, Vec<usize>>,
    data: &AnnotationData,
    how: &AnnotationImport,
) -> (Document, Vec<ImportedAnnotation>) {
    let mut editor = document.editor();
    annotate::remove_from(&mut editor, removed).expect("they are there");
    let told = import_annotations(&mut editor, data, how).expect("it is imported");
    let output = saved(&editor, WriteMode::Rewrite);
    (rewritten(what, original, &output), told)
}

/// Holds what became of the annotations between two revisions of a document, which was `was` and
/// is `now`, to what each of them says. The file has those that are not as they were, and the
/// ones at `along`, and the ones at `gone` are told; and it makes the one revision the other
/// ([`a_delta_makes`]).
fn a_delta_holds(
    what: &str,
    was: &Named,
    now: &Named,
    along: &[(u32, usize)],
    gone: &[(u32, usize)],
) -> ExportedAnnotations {
    let delta = a_delta_makes(what, was, now);
    assert_eq!(delta.removed, places(gone), "{what}");
    let [base, head] = [document(was), updated(was, now)].map(Document::open);
    let [base, head] = [base, head].map(|document| document.expect("it opens"));
    let changed = changed_since(&base, &head);
    let which = AnnotationExport {
        places: Some(places(&[&changed, along].concat())),
        ..AnnotationExport::default()
    };
    let wanted = export_annotations(&head.editor(), &which).expect("it is exported");
    assert_eq!(told_apart(&delta.data), told_apart(&wanted.data), "{what}");
    assert_eq!(delta.cut, wanted.cut, "{what}");
    delta
}

/// What a document that was `was` and is `now` says has changed is what makes the one of the
/// other: the first revision without the annotations that are gone has those of the second when
/// it is given the file, which then changes nothing more.
fn a_delta_makes(what: &str, was: &Named, now: &Named) -> ExportedAnnotations {
    let head = Document::open(updated(was, now)).expect("it opens");
    let original = document(was);
    let base = Document::open(original.clone()).expect("it opens");
    let delta = export_annotations(&head.editor(), &since(1)).expect("it is exported");

    // The pages of the one that the other has.
    let [were, are] = [&base, &head].map(|document| document.editor().page_refs());
    let pages = (0..).zip(&are).filter_map(|(page, own)| {
        let before = were.iter().position(|was| was.num == own.num)?;
        Some((page, before as u32))
    });
    let how = AnnotationImport {
        known: KnownAnnotations::Replace,
        pages: Some(pages.collect()),
    };
    // The action of a stamp may be about something that is not in the file, which is told.
    let listed = Told::of(&head, To::Says, by_number);
    let is_stamp = |(page, place): &(u32, usize)| {
        let mut on_page = listed.listed(*page).into_iter();
        on_page.any(|(at, kind, _)| (at, kind) == (*place, AnnotationKind::Stamp))
    };
    assert!(delta.cut.iter().all(is_stamp), "{what}: {:?}", delta.cut);
    let says = |document: &Document| {
        let mut says = each_of(document, by_number);
        if !delta.cut.is_empty() {
            for says in &mut says {
                says.retain(|says| !says.contains("/Subtype /Stamp"));
            }
        }
        says
    };

    let wanted = says(&head);
    // What was taken out is the file that is written of it.
    let file = delta.data.to_fdf();
    let data = &read_fdf_annotations(&file).expect("it is read");
    assert!(data.to_fdf() == file, "{what}");
    let target = (&original[..], &base);
    let (after, told) = put_into(what, target, &delta.removed, data, &how);
    for one in &told {
        let is_in = matches!(one.outcome, ImportOutcome::Added | ImportOutcome::Replaced);
        assert!(is_in && one.unanswered.is_none(), "{what}: {one:?}");
    }
    let (again, _) = put_into(what, (&original, &after), &BTreeMap::new(), data, &how);
    for after in [&after, &again].map(says) {
        for (page, before) in how.pages.iter().flatten() {
            let [page, before] = [page, before].map(|at| *at as usize);
            are_the_same(what, &after[before], &wanted[page]);
        }
    }
    let mut editor = after.editor();
    let keep = AnnotationImport {
        pages: how.pages.clone(),
        ..AnnotationImport::default()
    };
    let kept = import_annotations(&mut editor, data, &keep).expect("it is imported");
    let is_kept = |it: &ImportedAnnotation| it.outcome == ImportOutcome::Kept;
    assert!(kept.iter().all(is_kept) && !editor.is_dirty(), "{what}");
    delta
}

/// That what two pages have says the same, or where it first does not.
fn are_the_same(what: &str, ours: &[String], theirs: &[String]) {
    for (one, other) in ours.iter().zip(theirs) {
        let at = one.bytes().zip(other.bytes()).position(|(a, b)| a != b);
        let at = at.unwrap_or(one.len().min(other.len()));
        let near = |says: &str| {
            let part = says.as_bytes().get(at.saturating_sub(80)..);
            let part = part.map(|part| &part[..part.len().min(160)]);
            String::from_utf8_lossy(part.unwrap_or_default()).into_owned()
        };
        assert!(one == other, "{what}: {} is not {}", near(one), near(other));
    }
    assert_eq!(ours.len(), theirs.len(), "{what}");
}

/// Where the annotation `name` of [`reviewed`] is.
fn at(name: &str) -> (u32, usize) {
    let of = |list: &[(&str, &str)]| Some(list.iter().position(|(own, _)| *own == name)? + 1);
    let third = ["twin", "twin-other", "told-apart"];
    let on_third = || Some((2, third.iter().position(|own| *own == name)?));
    let place = of(&FIRST).map(|place| (0, place));
    let place = place.or_else(|| Some((1, of(&SECOND)?))).or_else(on_third);
    place.expect("one of that name")
}

/// A set of annotations gets onto the pages that a map has for it, and a delta has those that are
/// not as a revision had them: whichever object of the document is another one now, exactly the
/// annotations that say something else.
#[test]
fn mapping_and_deltas() {
    // The pages of the document with another order: the last first, an empty one, and the others.
    let source = open(&reviewed(false));
    let data = exported(&source.editor()).data;
    let kids = "[@third @empty @second @first]";
    let page = "<< /Type /Page /Parent @pages /MediaBox [0 0 9 9] /Resources << >> >>";
    let ordered = changed(
        reviewed(true),
        &[
            (
                "pages",
                &format!("<< /Type /Pages /Kids {kids} /Count 4 >>"),
            ),
            ("empty", page),
        ],
    );
    let original = document(&ordered);
    let target = Document::open(original.clone()).expect("it opens");
    let counts = [15, 10, 3];
    let of_source = each_of(&source, |page, _| page.to_string());
    let maps = [
        BTreeMap::from([(0, 3), (1, 2), (2, 0)]),
        // One of them was cut, to which an action of another goes.
        BTreeMap::from([(1, 2), (2, 0)]),
        BTreeMap::from([(0, 3)]),
        BTreeMap::new(),
        BTreeMap::from([(0, 4), (2, 0)]),
    ];
    for map in maps {
        let how = AnnotationImport {
            pages: Some(map.clone()),
            ..AnnotationImport::default()
        };
        let nothing = BTreeMap::new();
        let (after, told) = put_into("a map", (&original, &target), &nothing, &data, &how);
        for one in &told {
            let onto = one.page.and_then(|page| map.get(&page).copied());
            let outcome = match onto {
                None => ImportOutcome::Refused(AnnotationRefusal::Nowhere),
                Some(4) => ImportOutcome::Refused(AnnotationRefusal::NoSuchPage),
                Some(_) => ImportOutcome::Added,
            };
            assert_eq!(
                (one.outcome, one.onto),
                (outcome, onto.filter(|it| *it < 4))
            );
            // Which goes to the last page, and to the first.
            let is_cut = one.kind == AnnotationKind::Stamp && map.get(&1) == Some(&2);
            assert_eq!(one.is_cut, is_cut && !map.contains_key(&0), "{one:?}");
        }
        let is_whole = map.contains_key(&0) || !map.contains_key(&1);
        // The pages by what they are called in the file.
        let from = |page: usize| {
            let from = map.iter().find(|(_, onto)| **onto as usize == page);
            from.map(|(from, _)| *from as usize)
        };
        let name =
            |page: usize, _: ObjRef| from(page).map_or("none".to_owned(), |from| from.to_string());
        for (page, there) in each_of(&after, name).iter().enumerate() {
            let what = format!("page {page} of {map:?}");
            let count = from(page).map_or(0, |from| counts[from]);
            assert_eq!(there.len(), count, "{what}");
            if let Some(from) = from(page).filter(|from| is_whole || *from != 1) {
                are_the_same(&what, there, &of_source[from]);
            }
        }
        let mut editor = after.editor();
        import_annotations(&mut editor, &data, &how).expect("it is imported");
        assert!(!editor.is_dirty());
    }

    // Another text of each object of the document.
    let was = reviewed(false);
    for (at, (name, text)) in was.iter().enumerate() {
        let other = match text.as_bytes().first() {
            Some(b'<') => text.replacen("<<", "<< /Changed 1", 1),
            Some(b'(') => "(Changed)".to_owned(),
            Some(b'@') => "@look-down".to_owned(),
            _ => text.replace("100]", "99]"),
        };
        let mut now = was.clone();
        now[at].1 = other;
        // One of two that say the same is not known by what it said, which the other still does.
        let gone: &[(u32, usize)] = match *name {
            "twin" => &[(2, 0)],
            _ => &[],
        };
        a_delta_holds(name, &was, &now, &[], gone);
    }
}

/// Annotations come and go between two revisions, and become others by what they are known by:
/// their names, their kinds, whose they are. What answers one that is gone goes along with it and
/// comes again.
#[test]
fn what_became_of_annotations_is_in_a_delta() {
    let was = reviewed(false);
    let text = |more: &str| format!("<< /Type /Annot /Subtype /Text /Rect [9 9 19 19] {more} >>");
    let ruled = &was[named(&was, "ruled").num as usize - 1].1;
    let new = [
        ("new", text("/NM (new) /P @first")),
        ("unnamed", text("/P @first /Contents (Unnamed)")),
        ("likewise", ruled.clone()),
        ("to-box", text("/P @first /IRT @box /Contents (To the box)")),
        ("to-likewise", text("/P @first /IRT @likewise")),
        ("to-twin", text("/P @third /IRT @twin-other /RT /Group")),
    ];
    let more: Named = [was.clone(), new.to_vec()].concat();

    let [answer, state, oval, stamp] = ["answer", "state", "oval", "stamp"].map(at);
    let whole = |name: &str| was[named(&was, name).num as usize - 1].1.clone();
    let (note, window) = (whole("note"), whole("note-window"));
    let page_two: Vec<(u32, usize)> = (1..10).map(|place| (1, place)).collect();
    type Edits<'e> = Vec<(&'e str, &'e str, &'e str)>;
    type Places<'p> = &'p [(u32, usize)];
    let cases: [(&str, Edits<'_>, Places<'_>, Places<'_>); 13] = [
        (
            "one of a group is gone",
            vec![("first", "@oval ", "")],
            &[],
            &[at("oval")],
        ),
        (
            "what others answer is gone, and they are still there",
            vec![
                ("first", "@note @note-window ", ""),
                ("note", &note, "null"),
                ("note-window", &window, "null"),
                ("answer", "/IRT @note /RT /R ", ""),
            ],
            &[(0, 2)],
            &[at("note")],
        ),
        (
            "some are new",
            vec![
                (
                    "first",
                    "@struck ",
                    "@struck @new @unnamed @likewise @to-box @to-likewise ",
                ),
                ("third-list", "@told-apart", "@told-apart @to-twin"),
            ],
            &[],
            &[],
        ),
        (
            "one has another name",
            vec![("note", "/NM (note)", "/NM (other)")],
            &[answer, state, stamp],
            &[at("note")],
        ),
        (
            "one gets a name",
            vec![("box", "/Rect", "/NM (box) /Rect")],
            &[oval],
            &[at("box")],
        ),
        (
            "one is another user's",
            vec![("line", "/NM (line)", "/NM (line) /T (Eve)")],
            &[],
            &[at("line")],
        ),
        (
            "one is of another kind",
            vec![("caret", "/Caret", "/Square")],
            &[at("struck")],
            &[at("caret")],
        ),
        (
            "one that its page holds is changed",
            vec![("first", "(Held)", "(Held up)")],
            &[],
            &[(0, 15)],
        ),
        (
            "one that others answer is changed",
            vec![("answer", "/T (Bob)", "/T (Bob) /M (D:20260203040506Z)")],
            &[],
            &[],
        ),
        (
            "one has another place in the structure",
            vec![("ruled", "/Rect", "/StructParent 5 /Rect")],
            &[],
            &[],
        ),
        (
            "a layer has another name",
            vec![("notes", "(Notes)", "(Remarks)")],
            &[],
            &[],
        ),
        (
            "a link goes elsewhere",
            vec![("link", "/Fit]", "/FitB]")],
            &[],
            &[],
        ),
        (
            "a page is gone, and the others are in another order",
            vec![
                (
                    "pages",
                    "[@first @second @third] /Count 3",
                    "[@third @first] /Count 2",
                ),
                ("twin-other", "90 715]", "90 716]"),
                ("line", "/NM (line)", "/NM (line) /Contents (Now)"),
            ],
            &[],
            &page_two,
        ),
    ];
    for (what, edits, along, gone) in cases {
        let now = edited(more.clone(), &edits);
        let delta = a_delta_holds(what, &more, &now, along, gone);
        let left: Vec<_> = delta.left.iter().map(|it| (it.index, it.why)).collect();
        let link = [(0, AnnotationRefusal::Subtype)];
        let wanted = if what.starts_with("a link") {
            &link[..]
        } else {
            &[]
        };
        assert_eq!(left, wanted, "{what}");
    }

    // Another object that says the same is the one that was there: what refers to it says the
    // same as well.
    let again = |name: &str| whole(name).replace("@box", "@box-again");
    let new = [
        ("line-again", again("line")),
        ("box-again", again("box")),
        ("art-again", again("art")),
        ("drawn-again", again("drawn")),
    ];
    let more: Named = [was.clone(), new.to_vec()].concat();
    let now = edited(
        more.clone(),
        &[
            ("first", "@box ", "@box-again "),
            ("first", "@line ", "@line-again "),
            ("second", "@drawn ", "@drawn-again "),
            ("second", "@art ", "@art-again "),
            ("oval", "@box", "@box-again"),
            ("remark", "@art", "@art-again"),
        ],
    );
    let head = Document::open(updated(&more, &now)).expect("it opens");
    let delta = export_annotations(&head.editor(), &since(1)).expect("it is exported");
    assert_eq!(told_apart(&delta.data), Vec::<String>::new());
    assert_eq!((delta.removed, delta.left), (BTreeMap::new(), Vec::new()));
}

/// An annotation that has no name is known by what it says, and by what it said where it says
/// something else now: whichever others say the same before or after, and whichever answers it.
#[test]
fn what_has_no_name_is_followed_among_its_likes() {
    /// What three annotations say, or 0 where one is not there, and what one says that is new.
    type Says = [usize; 4];
    // What the three say, as far as they say the same, and which each of them answers.
    let befores = [
        [1, 1, 1, 0],
        [1, 1, 2, 0],
        [1, 2, 1, 0],
        [1, 2, 2, 0],
        [1, 2, 3, 0],
    ];
    let answering = [[None; 3], [None, None, Some(0)], [None, Some(0), Some(1)]];
    // All that they can say then, each on a page of its own.
    let afters = (0..4usize.pow(4)).map(|now| [0, 1, 2, 3].map(|at| now / 4usize.pow(at) % 4));
    let afters: Vec<Says> = afters.collect();
    for (before, answers) in befores.iter().flat_map(|it| answering.map(|to| (*it, to))) {
        let pages = |says: &dyn Fn(usize) -> Says| -> Named {
            let kids = (0..afters.len()).map(|page| format!("@page-{page} "));
            let kids = kids.collect::<String>();
            let count = afters.len();
            let pages = format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>");
            let mut objects = vec![
                ("catalogue", "<< /Type /Catalog /Pages @pages >>".to_owned()),
                ("pages", pages),
            ];
            for page in 0..afters.len() {
                let says = says(page);
                let mut list = String::new();
                for (at, own) in says.iter().enumerate() {
                    let name = format!("one-{page}-{at}");
                    if *own == 0 {
                        objects.push((name.leak(), "null".to_owned()));
                        continue;
                    }
                    let to = answers.get(at).copied().flatten();
                    let to = to.filter(|to| says[*to] > 0);
                    let to = to.map_or(String::new(), |to| format!("/IRT @one-{page}-{to}"));
                    let one = format!(
                        "<< /Type /Annot /Subtype /Square /P @page-{page} /Rect [0 0 9 9] \
                         /Contents ({own}) {to} >>"
                    );
                    let _ = write!(list, "@{name} ");
                    objects.push((name.leak(), one));
                }
                let own = format!(
                    "<< /Type /Page /Parent @pages /MediaBox [0 0 9 9] /Annots [{list}] >>"
                );
                objects.push((format!("page-{page}").leak(), own));
            }
            objects
        };
        let what = format!("{before:?}, by {answers:?}");
        let delta = a_delta_makes(&what, &pages(&|_| before), &pages(&|page| afters[page]));

        let mut in_file: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for one in delta.data.annotations() {
            let says = one.annotation.contents.unwrap_or_default();
            in_file.entry(one.page).or_default().push(says);
        }
        for (page, after) in (0..).zip(&afters) {
            // Where nobody else says what one of them does, before or after, those that are gone
            // are told, and those that are not as they were are in the file.
            let mut said = [const { BTreeSet::new() }; 4];
            for (who, says) in before.iter().enumerate().chain(after.iter().enumerate()) {
                said[*says].insert(who);
            }
            if said[1..].iter().any(|who| who.len() > 1) {
                continue;
            }
            let is_gone = |at: usize| before[at] > 0 && after[at] == 0;
            let gone: Vec<usize> = (0..3).filter(|at| is_gone(*at)).collect();
            let removed = delta.removed.get(&page).cloned().unwrap_or_default();
            assert_eq!(removed, gone, "{what}, then {after:?}");
            // What answers one that is gone is taken out with it, and comes again.
            let is_along = |mut at: usize| loop {
                match answers.get(at).copied().flatten() {
                    None => break false,
                    Some(to) if is_gone(to) => break true,
                    Some(to) => at = to,
                }
            };
            let is_new = |at: &usize| after[*at] != before[*at] || is_along(*at);
            let new = (0..4).filter(|at| after[*at] > 0 && is_new(at));
            let new: Vec<String> = new.map(|at| after[at].to_string()).collect();
            let there = in_file.remove(&page).unwrap_or_default();
            assert_eq!(there, new, "{what}, then {after:?}");
        }
    }
}

/// What an editor has not saved yet is new since the last revision, as it is once that is saved,
/// and of the annotations that are asked for those go along that are new.
#[test]
fn a_delta_has_what_is_not_saved_yet() {
    let document = open(&reviewed(false));
    let mut editor = document.editor();
    let delta = |editor: &DocumentEditor, which: &AnnotationExport| {
        let exported = export_annotations(editor, which).expect("it is exported");
        (exported.data.to_fdf(), exported.removed, exported.left)
    };
    let nothing = delta(&editor, &since(1));
    assert_eq!(told_of(&nothing.0), []);
    assert_eq!((&nothing.1, &nothing.2), (&BTreeMap::new(), &Vec::new()));

    let new = Annotation::text((0.0, 0.0, 9.0, 9.0), "New");
    annotate::add(&mut editor, 2, &new).expect("it is added");
    let (page, place) = at("oval");
    let oval = annotate::reference_of(&mut editor, page, place).expect("it is there");
    let mut round = annotate::read(&editor, oval).expect("it is there");
    round.contents = Some("Round".to_owned());
    annotate::update(&mut editor, oval, &round).expect("it is changed");
    let gone = places(&[at("ruled"), at("typed")]);
    annotate::remove_from(&mut editor, &gone).expect("they are there");

    let changed = delta(&editor, &since(1));
    // The box that it answers has no name, and stays behind: the file says what that is called.
    let answered = told_of(&changed.0)[0].2.clone();
    assert!(answered.is_some_and(|name| name.starts_with("unnamed-")));
    let says = |file: &[u8]| {
        let told = told_of(file).into_iter();
        let told = told.map(|(page, contents, _)| (page, contents.unwrap_or_default()));
        told.collect::<Vec<_>>()
    };
    let [round, new] = [(0, "Round".to_owned()), (2, "New".to_owned())];
    assert_eq!(says(&changed.0), [round.clone(), new]);
    assert_eq!((&changed.1, &changed.2), (&gone, &Vec::new()));

    // Of those asked for one is as it was, and one is not there.
    let asked = AnnotationExport {
        places: Some(places(&[at("oval"), at("box"), (0, 40)])),
        ..since(1)
    };
    let asked = delta(&editor, &asked);
    assert_eq!((says(&asked.0), &asked.1), (vec![round], &gone));
    let left: Vec<_> = asked.2.iter().map(|it| (it.index, it.why)).collect();
    assert_eq!(left, [(40, AnnotationRefusal::NotThere)]);

    let original = self::document(&reviewed(false));
    let after = saved(&editor, WriteMode::Incremental);
    let after = rewritten("a delta", &original, &after);
    assert_eq!(after.revision_count(), 2);
    assert!(delta(&after.editor(), &since(1)) == changed);
    assert!(delta(&after.editor(), &since(2)) == nothing);
    for number in [0, 3, u32::MAX] {
        let refused = export_annotations(&after.editor(), &since(number));
        let refused = refused.map(|_| ()).expect_err("there is none");
        assert_eq!(refused, FormDataError::NoSuchRevision);
        assert_eq!(refused.to_string(), "the document has no such revision");
    }
}

/// Any number of annotations may lead to one change through the same long way, which is gone for
/// each of them. What that may come to is bounded, and past it nothing is said of any.
#[test]
fn what_changed_is_found_within_a_bound() {
    let text = format!("[({}) @changed]", "t".repeat(1 << 20));
    let square =
        "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] /P @page /Of << /List @text >> >> ";
    for (count, is_found) in [(20, true), (400, false)] {
        let list = square.repeat(count);
        let was = page_of(&list, &[("text", &text), ("changed", "<< /V 1 >>")]);
        let now = edited(was.clone(), &[("changed", "1", "2")]);
        let document = Document::open(updated(&was, &now)).expect("it opens");
        let all = exported(&document.editor()).data.len();
        let delta = export_annotations(&document.editor(), &since(1));
        let changed = delta.map(|delta| delta.data.len());
        let wanted = is_found.then_some(count).ok_or(FormDataError::TooLarge);
        assert_eq!((all, changed), (count, wanted));
    }
}

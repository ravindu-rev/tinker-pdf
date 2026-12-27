//! How far a verdict goes through a document, and what it says where that is not to its end.
//!
//! Every validator here, of ISO 19005 ([`crate::pdfa`]), ISO 14289 ([`crate::pdfua`]) and
//! ISO 15930 ([`crate::pdfx`]), goes through a document in walks: over what its pages draw, over
//! their annotations, over the fonts that are drawn with, over its objects. How much a walk reads
//! has no bound in how long the file is, for a file writes a thing once and may have any number of
//! pages use it. So each walk has a bound of its own, and it is one on what is read and not on how
//! many pages there are: a document that is long because it says much is read to its end
//! ([`MAX_JUDGED_MULTIPLE`]).
//!
//! **A verdict that stopped says so.** What was not got to is an [`Unreached`] of the verdict,
//! which names it, and a verdict that has one has not found nothing: that no rule was broken in
//! what was read says nothing of the rest.
//!
//! A report of what a document has ([`crate::feature_report`]) goes through it in walks of the
//! same bound, and names the categories that it did not get to the end of.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::Arc;

use tinker_pdf_cos::{pages, CosDocument, CosError, ObjRef, WarningKind};

use crate::stats::Work;

/// How many bytes one walk of a verdict reads for each byte of the file.
///
/// What a walk decodes counts by its bytes, content and font programs and packets alike, and each
/// page, annotation, font and object it looks at counts 256, about what a small one is written in
/// and takes to be read. A file of less than 4 MiB has as much as one of 4 MiB, so that a short one
/// may have its pages share what is long.
///
/// Content is a third to a twentieth as long in a file as it is decoded, and a page or an
/// annotation is written in no fewer than a few tens of bytes, so a document whose pages have
/// their own content is far from this at any length. One that asks for more has many pages draw
/// one long stream: two million pages may share one of 128 MiB, which a file holds in 128 KiB. Past
/// the bound a walk stops, and the verdict names the page it stopped at ([`Unreached`]).
///
/// | | Bytes read for each of the file's |
/// | --- | --- |
/// | The most any fixture in this repository spends: two tint transforms of 160 functions each, every one compared with every one | 110 |
/// | A 200-page comic archive | 1 |
/// | A 200-page fixed document | 4 |
/// | A 300-page reflowable book | 4 |
/// | **This cap** | **256** |
///
/// The last three are arithmetic, rounded up: a comic's page has forty bytes of content beside a
/// picture that no walk decodes; a fixed document's 40 000 path segments a page are 600 KB of
/// content, which Flate makes 200 of; a book's page is ten kilobytes of glyphs, and three in the
/// file.
///
/// How much is read of a file at the most, for a caller who judges those of
/// strangers:
///
/// ```
/// use tinker_pdf::MAX_JUDGED_MULTIPLE;
///
/// let most = |length: u64| length.max(4 << 20) * MAX_JUDGED_MULTIPLE;
/// assert_eq!((most(20_000), most(10 << 20)), (1 << 30, 10 << 28));
/// ```
pub const MAX_JUDGED_MULTIPLE: u64 = 256;

/// The length that a shorter file is taken to have.
const LEAST_LENGTH: u64 = 4 << 20;

/// What a look at one thing counts, in bytes.
pub(crate) const LOOK: usize = 256;

/// The kind of what a validator did not get to ([`Unreached`]).
///
/// Remedy: raise `reading.max_judged_multiple`, of `OpenOptions::limits`, for a
/// document that is known, or judge the parts of this one by themselves, since
/// nobody can say that all of it conforms. A document so large may be made to
/// exhaust its reader.
///
/// What a verdict could not be reached on, which is another thing than a fault
/// that was found:
///
/// ```
/// # let file = br#"%PDF-1.7
/// # 1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
/// # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
/// # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R>> endobj
/// # 4 0 obj <</Filter/FlateDecode/Length 12>> stream
/// # no such data
/// # endstream endobj
/// # trailer <</Root 1 0 R>>"#;
/// # let document = tinker_pdf::Document::open(&file[..])?;
/// use tinker_pdf::UnreachedPart;
///
/// // What its page draws does not come out of its stream, so that nobody can say what it is.
/// let verdict = document.validate_pdfa();
/// let parts: Vec<UnreachedPart> = verdict.unreached.iter().map(|one| one.what).collect();
/// assert_eq!(parts, [UnreachedPart::Stream]);
/// assert!(!verdict.found_nothing());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum UnreachedPart {
    /// A page and those after it, which nobody looked at: the document has more of them, or has
    /// them in more ways, than this engine reads of one, or a walk of them stopped there.
    Pages,
    /// What a page draws and what the pages after it do: their content, and the looks of their
    /// annotations.
    Content,
    /// A form that is drawn deeper within others than this engine runs content
    /// ([`tinker_pdf_content::MAX_FORM_DEPTH`]).
    Form,
    /// The data of a stream, of content, a font's program or a packet, or the rest of it: its
    /// filters do not give it, or there is more than this engine reads of one.
    ///
    /// Remedy: have the program that made the document write the stream again,
    /// or split it.
    Stream,
    /// The annotations of a page and of the pages after it.
    Annotations,
    /// A font and those after it: their programs, and the codes that are drawn with them.
    Fonts,
    /// Colours: an output intent and those after it, a colour space and those after it or what it
    /// has deep within it, or whether the spot colours of one name are one.
    Colours,
    /// The metadata of a page and of the pages after it.
    Metadata,
    /// The rest of a packet of metadata, a page's or the document's own, that has more in it than
    /// this engine reads of one.
    Packet,
    /// The logical structure, past the elements that this engine reads of one.
    Structure,
    /// An object and those after it.
    Objects,
    /// The rest of an object, which has more entries or items, or they stand deeper within each
    /// other, than this engine reads of one.
    Object,
}

/// Something of a document that a validator did not get to, so that no rule was held to it.
///
/// A verdict has one for each kind there is, which names the first of what was left.
///
/// What to tell whoever asked for the verdict:
///
/// ```
/// # let file = br#"%PDF-1.7
/// # 1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
/// # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
/// # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R>> endobj
/// # 4 0 obj <</Filter/FlateDecode/Length 12>> stream
/// # no such data
/// # endstream endobj
/// # trailer <</Root 1 0 R>>"#;
/// # let document = tinker_pdf::Document::open(&file[..])?;
/// use tinker_pdf::Unreached;
///
/// let verdict = document.validate_pdfa();
/// let left: &Unreached = verdict.unreached.first().ok_or("all of it was read")?;
/// assert_eq!(left.page, Some(0));
/// assert!(left.to_string().contains("page 1"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Unreached {
    /// What it is.
    pub what: UnreachedPart,
    /// The first page of what was left, counted from 0. `None` where it is of no page.
    pub page: Option<u32>,
    /// The first object of what was left, where it is one.
    pub object: Option<ObjRef>,
}

impl core::fmt::Display for Unreached {
    /// `what page 12 and those after it draw`: the page as a person counts it, from 1.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let page = self
            .page
            .map(|page| format!("page {}", u64::from(page) + 1));
        let object = self
            .object
            .map(|object| format!("object {} {}", object.num, object.gen));
        // What is of an object is told by it, and of a page where it is of no object.
        let of = match (&object, &page) {
            (Some(object), Some(page)) => format!("{object}, which {page} draws"),
            (Some(one), None) | (None, Some(one)) => one.clone(),
            (None, None) => "the document".to_string(),
        };
        match self.what {
            UnreachedPart::Pages | UnreachedPart::Objects => write!(f, "{of} and those after it"),
            UnreachedPart::Content => write!(f, "what {of} and those after it draw"),
            UnreachedPart::Form => {
                write!(f, "{of}, a form deeper within others than content is run")
            }
            UnreachedPart::Stream => write!(f, "all the data of {of}"),
            UnreachedPart::Annotations => {
                write!(f, "the annotations of {of} and of those after it")
            }
            UnreachedPart::Fonts => write!(f, "the font {of} and those after it"),
            UnreachedPart::Colours => write!(f, "the colours of {of} from some place on"),
            UnreachedPart::Metadata => write!(f, "the metadata of {of} and of those after it"),
            UnreachedPart::Packet => write!(f, "the rest of the metadata of {of}"),
            UnreachedPart::Structure => f.write_str("the logical structure from some element on"),
            UnreachedPart::Object => write!(f, "the rest of {of}"),
        }
    }
}

/// What the rules of one verdict share: the tally of what they do, how much each of their walks may
/// read, and what they did not get to.
pub(crate) struct Judging<'w> {
    work: Option<&'w Arc<Work>>,
    /// How many bytes a walk reads at most.
    most: u64,
    /// How many of them the walk that is under way has left; none once it asked for more.
    left: Cell<Option<u64>>,
    unreached: RefCell<BTreeSet<Unreached>>,
}

impl<'w> Judging<'w> {
    /// For a verdict on `doc`, counting into `work` where the caller counts.
    pub(crate) fn of(doc: &CosDocument, work: Option<&'w Arc<Work>>) -> Judging<'w> {
        let length = u64::try_from(doc.bytes().len()).unwrap_or(u64::MAX);
        let multiple = crate::limits::of(doc).reading.max_judged_multiple;
        let most = length.max(LEAST_LENGTH).saturating_mul(multiple);
        Judging::within(most, work)
    }

    /// For one whose walks read `most` bytes each at most.
    pub(crate) fn within(most: u64, work: Option<&'w Arc<Work>>) -> Judging<'w> {
        Judging {
            work,
            most,
            left: Cell::new(Some(most)),
            unreached: RefCell::default(),
        }
    }

    /// The tally, where the caller counts.
    pub(crate) fn work(&self) -> Option<&'w Arc<Work>> {
        self.work
    }

    /// Begins a walk, which may read as much as any other does.
    pub(crate) fn begin(&self) {
        self.left.set(Some(self.most));
    }

    /// Takes `bytes` of what the walk may read: whether there were so many, or the walk is over.
    pub(crate) fn takes(&self, bytes: usize) -> bool {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.left
            .set(self.left.get().and_then(|left| left.checked_sub(bytes)));
        !self.is_spent()
    }

    /// Takes a look at one thing.
    pub(crate) fn looks(&self) -> bool {
        self.takes(LOOK)
    }

    /// Whether the walk has asked for more than there was.
    pub(crate) fn is_spent(&self) -> bool {
        self.left.get().is_none()
    }

    /// Every page of `doc`, by a walk of its tree that counts into the tally. That there are more
    /// than that is noted here.
    pub(crate) fn pages(&self, doc: &CosDocument) -> Vec<pages::Page> {
        let (pages, is_cut) = pages::collect_and_cut(doc, self.work.map(|work| &**work));
        if is_cut {
            self.miss(UnreachedPart::Pages, u32::try_from(pages.len()).ok(), None);
        }
        pages
    }

    /// Notes the objects that have more in them than was read of one, once a walk has gone
    /// through them all.
    pub(crate) fn has_read_every_object(&self, doc: &CosDocument) {
        for warning in doc.warnings() {
            if let WarningKind::DictCapHit | WarningKind::ArrayCapHit | WarningKind::DepthCapHit =
                warning.kind
            {
                self.miss(UnreachedPart::Object, None, warning.object);
            }
        }
    }

    /// Notes that something was not got to.
    pub(crate) fn miss(&self, what: UnreachedPart, page: Option<u32>, object: Option<ObjRef>) {
        let unreached = Unreached { what, page, object };
        self.unreached.borrow_mut().insert(unreached);
    }

    /// The data of the stream `r`, which `page` has where one does: nothing where the walk has no
    /// room for it, and nothing of what is no stream. That its filters do not give it, or not to
    /// its end, is noted here.
    pub(crate) fn decoded(
        &self,
        doc: &CosDocument,
        r: ObjRef,
        page: Option<u32>,
    ) -> Option<Vec<u8>> {
        if self.is_spent() {
            return None;
        }
        let read = doc.stream_decoded_whole(r, self.work.map(|work| &**work));
        let is_whole = match &read {
            Ok((_, is_whole)) => *is_whole,
            Err(error) => !matches!(error, CosError::Filter(_)),
        };
        if !is_whole {
            self.miss(UnreachedPart::Stream, page, Some(r));
        }
        let (data, _) = read.ok()?;
        let is_some = is_whole || !data.is_empty();
        (self.takes(data.len()) && is_some).then_some(data)
    }

    /// What was not got to: of each kind the first, in the order of the kinds.
    pub(crate) fn unreached(&self) -> Vec<Unreached> {
        let mut firsts: Vec<Unreached> = Vec::new();
        for unreached in self.unreached.borrow().iter() {
            if firsts.last().is_none_or(|last| last.what != unreached.what) {
                firsts.push(*unreached);
            }
        }
        firsts
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::pdfa::{ConformanceFinding, FindingKind};
    use crate::{pdfa, pdfua, pdfx, Document};

    /// The first page's object; the others follow it.
    const FIRST_PAGE: u32 = 40;

    /// What `n` does is nothing, so this draws nothing and asks for no rule: 255 bytes of it.
    fn nothing() -> String {
        ["n"; 128].join(" ")
    }

    /// A document that claims to be of PDF/A-2b, PDF/UA-1 and PDF/X-1a:2003, of `pages` pages that
    /// share one content, `content`, and of which the last is one of `last` where there is such.
    /// `more` are its objects from 6 on.
    fn document(pages: u32, content: &str, last: Option<&str>, more: &[(u32, String)]) -> Document {
        let packet = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""
 xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" pdfaid:part="2" pdfaid:conformance="B"
 xmlns:pdfuaid="http://www.aiim.org/pdfua/ns/id/" pdfuaid:part="1"/></rdf:RDF></x:xmpmeta>"#;
        let ends = FIRST_PAGE + pages;
        let kids = (FIRST_PAGE..ends).fold(String::new(), |mut kids, num| {
            write!(kids, "{num} 0 R ").expect("a string takes it");
            kids
        });
        let mut objects = vec![
            (
                1,
                "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R >>".to_string(),
            ),
            (
                2,
                format!(
                    "<< /Type /Pages /Kids [{kids}] /Count {pages} /MediaBox [0 0 99 99] \
                     /Resources << >> >>"
                ),
            ),
            (3, stream("/Type /Metadata /Subtype /XML", packet)),
            (
                4,
                "<< /GTS_PDFXVersion (PDF/X-1a:2003) /Trapped /False >>".to_string(),
            ),
            (5, stream("", content)),
        ];
        objects.extend(more.iter().cloned());
        let page = "/TrimBox [9 9 90 90] /Tabs /S /Contents 5 0 R";
        for num in FIRST_PAGE..ends {
            let entries = last.filter(|_| num + 1 == ends).unwrap_or(page);
            objects.push((num, format!("<< /Type /Page /Parent 2 0 R {entries} >>")));
        }

        let mut out = String::from("%PDF-1.7\n");
        let mut table = String::new();
        for (num, object) in &objects {
            write!(table, "{num} 1\n{:010} 00000 n \n", out.len()).expect("a string takes it");
            write!(out, "{num} 0 obj\n{object}\nendobj\n").expect("it does");
        }
        let at = out.len();
        write!(
            out,
            "xref\n0 1\n0000000000 65535 f \n{table}trailer\n<< /Size {ends} /Root 1 0 R \
             /Info 4 0 R /ID [<0102> <0304>] >>\nstartxref\n{at}\n%%EOF\n"
        )
        .expect("it does");
        Document::open(out.into_bytes()).expect("it opens")
    }

    fn stream(entries: &str, data: &str) -> String {
        let length = data.len();
        format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
    }

    /// The findings and what was not got to, of each standard's verdict on `document`, whose walks
    /// read `most` bytes each at most where that is given.
    fn verdicts(
        document: &Document,
        most: Option<u64>,
    ) -> [(Vec<ConformanceFinding>, Vec<Unreached>); 3] {
        let judging = || match most {
            Some(most) => Judging::within(most, None),
            None => Judging::of(&document.inner, None),
        };
        let (a, _) = pdfa::judge(document, pdfa::Coverage::IMPLEMENTED, &judging());
        let (ua, _) = pdfua::judge(document, pdfua::Coverage::IMPLEMENTED, &judging());
        let (x, _) = pdfx::judge(document, pdfx::Coverage::IMPLEMENTED, &judging());
        for (nothing, is_nothing) in [
            (
                a.found_nothing(),
                a.findings.is_empty() && a.unreached.is_empty(),
            ),
            (
                ua.found_nothing(),
                ua.findings.is_empty() && ua.unreached.is_empty(),
            ),
            (
                x.found_nothing(),
                x.findings.is_empty() && x.unreached.is_empty(),
            ),
        ] {
            assert_eq!(nothing, is_nothing);
        }
        [
            (a.findings, a.unreached),
            (ua.findings, ua.unreached),
            (x.findings, x.unreached),
        ]
    }

    fn page(what: UnreachedPart, page: u32) -> Unreached {
        Unreached {
            what,
            page: Some(page),
            object: None,
        }
    }

    fn object(what: UnreachedPart, num: u32) -> Unreached {
        Unreached {
            what,
            page: None,
            object: Some(ObjRef::new(num, 0)),
        }
    }

    /// **A document of many pages is judged to its last**, by each of the three: a colour that no
    /// output intent is for, a page without an order of its annotations and one without a trim box
    /// are found on the last of 16 400, and nothing was left out.
    #[test]
    fn a_long_document_is_judged_to_its_last_page() {
        let content = "0 0 9 9 re n";
        let faulty = "/Contents 7 0 R /Annots [8 0 R]";
        let more = [
            (7, stream("", "1 0 0 rg 0 0 9 9 re f")),
            (
                8,
                "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Contents (a) /F 4 >>".to_string(),
            ),
        ];
        let pages = 16_400;
        let last = ObjRef::new(FIRST_PAGE + pages - 1, 0);
        let faults = [
            (
                None,
                FindingKind::DeviceColourWithoutOutputIntent {
                    space: "DeviceRGB".to_string(),
                },
            ),
            (
                Some(last),
                FindingKind::TabOrderNotStructure { found: None },
            ),
            (Some(last), FindingKind::TrimOrArtBoxMissing),
        ];
        let long = document(pages, content, Some(faulty), &more);
        assert_eq!(long.page_count(), pages);
        // The same but for the last page, and shorter, for the others are all one.
        let sound = document(3, content, None, &more);
        let found = verdicts(&long, None)
            .into_iter()
            .zip(verdicts(&sound, None));
        for (((findings, unreached), (sound, _)), (at, fault)) in found.zip(faults) {
            assert_eq!(unreached, [], "{fault:?}");
            let is_it = |finding: &&ConformanceFinding| finding.kind == fault;
            let found: Vec<_> = findings.iter().filter(is_it).collect();
            assert_eq!(found.len(), 1, "{findings:?}");
            assert_eq!(found[0].object, at, "{fault:?}");
            assert!(
                !sound.iter().any(|finding| finding.kind == fault),
                "{sound:?}"
            );
        }
    }

    /// **A walk that has read all it may stops, and the verdict names where**: the page whose
    /// content was not read, the page and the object that were not looked at. A page's content is
    /// as long here as a look at it counts, so what lets the walk of the content go to the fifth
    /// page lets one that looks at each go to the ninth, and one that looks for two boxes above
    /// each to the third. Nothing is found missing that was not looked for to the end.
    #[test]
    fn a_verdict_that_stops_names_where() {
        let document = document(10, &nothing(), None, &[]);
        let whole = verdicts(&document, None);
        assert!(
            whole.iter().all(|(_, unreached)| unreached.is_empty()),
            "{whole:?}"
        );
        let most = 8 * LOOK as u64;
        let stopped = verdicts(&document, Some(most));
        for ((found, _), (whole, _)) in stopped.iter().zip(&whole) {
            assert!(found.iter().all(|found| whole.contains(found)), "{found:?}");
        }
        let [a, ua, x] = stopped.map(|(_, unreached)| unreached);
        assert_eq!(
            a,
            [
                page(UnreachedPart::Pages, 8),
                page(UnreachedPart::Content, 4),
                page(UnreachedPart::Annotations, 8),
                page(UnreachedPart::Metadata, 8),
                object(UnreachedPart::Objects, FIRST_PAGE + 3),
            ]
        );
        assert_eq!(
            ua,
            [
                page(UnreachedPart::Content, 4),
                page(UnreachedPart::Annotations, 8),
                object(UnreachedPart::Objects, FIRST_PAGE + 3),
            ]
        );
        assert_eq!(
            x,
            [
                page(UnreachedPart::Pages, 2),
                page(UnreachedPart::Content, 4),
                object(UnreachedPart::Objects, FIRST_PAGE + 3),
            ]
        );
        let told: Vec<String> = a.iter().map(ToString::to_string).collect();
        assert_eq!(
            told,
            [
                "page 9 and those after it",
                "what page 5 and those after it draw",
                "the annotations of page 9 and of those after it",
                "the metadata of page 9 and of those after it",
                "object 43 0 and those after it",
            ]
        );
    }

    /// **The annotations are counted as they are looked at**, whichever page they are of, and the
    /// verdict names the page that it stopped in: here one of twenty of them.
    #[test]
    fn annotations_are_held_by_how_many_are_looked_at() {
        let hidden = "<< /Type /Annot /Subtype /Text /F 2 /Rect [0 0 9 9] >>".to_string();
        let last = format!("/Tabs /S /Contents 5 0 R /Annots [{}]", "7 0 R ".repeat(20));
        let document = document(3, "", Some(&last), &[(7, hidden)]);
        let [_, (_, ua), (_, x)] = verdicts(&document, Some(20 * LOOK as u64));
        assert!(ua.contains(&page(UnreachedPart::Annotations, 2)), "{ua:?}");
        assert!(x.contains(&page(UnreachedPart::Pages, 2)), "{x:?}");
        let [_, (_, ua), (_, x)] = verdicts(&document, Some(40 * LOOK as u64));
        assert_eq!((ua, x), (vec![], vec![]));
    }

    /// **A stream that is not read to its end is named**, a page's content here and a form's there:
    /// one that is behind a filter nobody knows, of which nothing is judged, and one whose LZW
    /// codes stop being any, of which what came before is. The rest of the document is judged.
    #[test]
    fn a_stream_whose_filters_do_not_give_its_data_is_named() {
        // A clear, the five codes of `0 0 k`, and one that is not in the table (7.4.4.2).
        let codes = [256u16, 0x30, 0x20, 0x30, 0x20, 0x6B, 400];
        let bits = codes.iter().fold(String::new(), |mut bits, code| {
            write!(bits, "{code:09b}").expect("a string takes it");
            bits
        });
        let hex = bits
            .as_bytes()
            .chunks(4)
            .fold(String::new(), |mut hex, digit| {
                let digit = digit
                    .iter()
                    .fold(0, |digit, bit| 2 * digit + u32::from(bit - b'0'));
                write!(hex, "{digit:X}").expect("it does");
                hex
            });
        let ways = [
            ("/Nope", "0 0 k".to_string(), false),
            ("[/AHx /LZWDecode]", hex + ">", true),
        ];
        let form = "/Type /XObject /Subtype /Form /BBox [0 0 9 9]";
        for (filter, data, is_given) in &ways {
            let filter = format!("/Filter {filter}");
            let boxes = "/TrimBox [9 9 90 90] /Tabs /S";
            let of_a_page = document(
                2,
                &nothing(),
                Some(&format!("{boxes} /Contents 7 0 R")),
                &[(7, stream(&filter, data))],
            );
            let named = "/Resources << /XObject << /F 7 0 R >> >>";
            let of_a_form = document(
                2,
                &nothing(),
                Some(&format!("{boxes} /Contents 6 0 R {named}")),
                &[
                    (6, stream("", "/F Do")),
                    (7, stream(&format!("{form} {filter}"), data)),
                ],
            );
            for document in [of_a_page, of_a_form] {
                let verdicts = verdicts(&document, None);
                let named = Unreached {
                    what: UnreachedPart::Stream,
                    page: Some(1),
                    object: Some(ObjRef::new(7, 0)),
                };
                for (_, unreached) in &verdicts {
                    assert_eq!(*unreached, [named], "{filter}");
                }
                let is_painted = |finding: &ConformanceFinding| {
                    matches!(
                        finding.kind,
                        FindingKind::DeviceColourWithoutOutputIntent { .. }
                    )
                };
                let [(findings, _), ..] = &verdicts;
                assert_eq!(findings.iter().any(is_painted), *is_given, "{filter}");
            }
        }
    }

    /// **An object that has more in it than is read of one is named**: a dictionary of more
    /// entries than the reader keeps. One with as many as that is read whole.
    #[test]
    fn an_object_that_was_not_read_whole_is_named() {
        let of = |entries: usize| {
            let entries = (0..entries).fold(String::new(), |mut entries, at| {
                write!(entries, "/N{at} 0 ").expect("a string takes it");
                entries
            });
            document(1, "", None, &[(7, format!("<< {entries} >>"))])
        };
        let most = tinker_pdf_cos::limits::MAX_DICT_ENTRIES;
        for (_, unreached) in verdicts(&of(most), None) {
            assert_eq!(unreached, []);
        }
        for (_, unreached) in verdicts(&of(most + 1), None) {
            assert_eq!(unreached, [object(UnreachedPart::Object, 7)]);
        }
    }

    /// **Two spot colours that were not compared to the end are not said to be one**: the third of
    /// a name differs from the first in the last number of a long table, which is past what the
    /// walk may read, and is found where it may read enough.
    #[test]
    fn a_comparison_that_was_not_finished_is_named() {
        let tint = |last: u32| {
            let bounds = "0.5 ".repeat(200);
            format!("<< /FunctionType 3 /Domain [0 1] /Bounds [{bounds} 0.{last}] >>")
        };
        let space = |tint: u32| format!("[/Separation /Ink /DeviceRGB {tint} 0 R]");
        let more = [
            (6, stream("", "/A cs /B cs")),
            (7, space(9)),
            (8, space(10)),
            (9, tint(1)),
            (10, tint(2)),
        ];
        let named = "/Resources << /ColorSpace << /A 7 0 R /B 8 0 R >> >> /Contents 6 0 R";
        let document = document(1, "", Some(named), &more);
        let disagree = |most| {
            let judging = Judging::within(most, None);
            let (verdict, _) = pdfa::judge(&document, pdfa::Coverage::IMPLEMENTED, &judging);
            let is_it = |finding: &ConformanceFinding| {
                matches!(finding.kind, FindingKind::SeparationsDisagree { .. })
            };
            (verdict.findings.iter().any(is_it), verdict.unreached)
        };
        assert_eq!(disagree(1 << 20), (true, vec![]));
        let short = disagree(100 * LOOK as u64);
        assert_eq!(short, (false, vec![object(UnreachedPart::Colours, 8)]));
    }

    /// **A form that is drawn deeper within others than content is run is named**: of a chain of
    /// them, each drawn by the one before it, the sixteenth is judged and the one after it is not,
    /// but where it is drawn elsewhere at a depth that is run.
    #[test]
    fn a_form_deeper_than_content_is_run_is_named() {
        let chained = |count: u32, also: &str| {
            let entries = "/Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources";
            let mut objects = vec![(6, stream("", &format!("/F Do {also}")))];
            objects.extend((7..7 + count).map(|num| {
                let next = format!("{entries} << /XObject << /F {} 0 R >> >>", num + 1);
                match num + 1 == 7 + count {
                    true => (
                        num,
                        stream(&format!("{entries} << >>"), "1 0 0 rg 0 0 9 9 re f"),
                    ),
                    false => (num, stream(&next, "/F Do")),
                }
            }));
            let named = format!("/F 7 0 R /Last {} 0 R", 6 + count);
            let last = format!("/Resources << /XObject << {named} >> >> /Contents 6 0 R");
            let document = document(2, "", Some(&last), &objects);
            let [(findings, unreached), ..] = verdicts(&document, None);
            let is_a_colour = |finding: &ConformanceFinding| {
                matches!(
                    finding.kind,
                    FindingKind::DeviceColourWithoutOutputIntent { .. }
                )
            };
            (findings.iter().any(is_a_colour), unreached)
        };
        assert_eq!(chained(16, ""), (true, vec![]));
        let named = Unreached {
            what: UnreachedPart::Form,
            page: Some(1),
            object: Some(ObjRef::new(23, 0)),
        };
        assert_eq!(chained(17, ""), (false, vec![named]));
        assert_eq!(chained(17, "/Last Do"), (true, vec![]));
    }

    /// **A form that has no resources of its own is judged with those of each page that draws
    /// it** (7.8.3): the name it draws in is one font on the first page and another on the last.
    #[test]
    fn a_form_without_resources_is_judged_with_each_that_it_borrows() {
        let form = "/Type /XObject /Subtype /Form /BBox [0 0 9 9]";
        let font = "/Type /Font /Subtype /Type1 /BaseFont";
        let last = "/Contents 5 0 R /Resources << /XObject << /X 6 0 R >> /Font << /F 8 0 R >> >>";
        let more = [
            (6, stream(form, "BT /F 9 Tf (a) Tj ET")),
            (7, format!("<< {font} /Helvetica >>")),
            (8, format!("<< {font} /Courier >>")),
            (
                9,
                "<< /XObject << /X 6 0 R >> /Font << /F 7 0 R >> >>".to_string(),
            ),
        ];
        let mut document = document(2, "/X Do", Some(last), &more);
        // The first page has its resources from the tree, whose own are those of object 9.
        let bytes = document.cos().bytes().to_vec();
        let text = String::from_utf8(bytes).expect("ASCII");
        let lent = text.replacen("/Resources << >> >>", "/Resources 9 0 R >>", 1);
        document = Document::open(lent.into_bytes()).expect("it opens");
        let [(findings, unreached), ..] = verdicts(&document, None);
        assert_eq!(unreached, []);
        let is_unembedded = |finding: &&ConformanceFinding| {
            matches!(finding.kind, FindingKind::FontNotEmbedded { .. })
        };
        let named = findings.iter().filter(is_unembedded);
        let named: Vec<_> = named.filter_map(|finding| finding.object).collect();
        assert_eq!(named, [ObjRef::new(7, 0), ObjRef::new(8, 0)]);
    }
}

//! What the structure tree claims of each page: the marked content of every
//! element that holds lines of its own, that of the elements that stand in
//! those lines with it, in the order of the tree
//! (`docs/design/text-editing.md`, "What a paragraph is").

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_cos::ObjRef;

use super::forms::form_at;
use super::plan::drawings;
use super::{ObjectKind, PageObject, PageObjects, ParagraphElement};
use crate::structure::{stream_id, Numbered, StructKid, StructureTree};

/// A marked-content sequence: the stream it is numbered in, as the interpreter
/// names one, and its `/MCID` there (14.7.4.2).
pub(super) type Sequence = (u64, u32);

/// How an element stands to the text it claims (14.8.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    /// Text in a line of what holds it.
    InLine,
    /// The text of one paragraph, with whatever is inside it that is not a
    /// paragraph itself.
    Paragraph,
    /// Lines of its own, beside paragraphs inside it.
    Lines,
    /// Others, which it only groups.
    Others,
    /// Others, and in a paragraph nothing that stands apart from its lines.
    Grouping,
    /// Nothing says.
    Unknown,
}

/// What an element of the standard type `kind` holds: ISO 32000-1's 14.8.4.2 to
/// 14.8.4.5, and the types ISO 32000-2 adds.
fn holds(kind: &str) -> Holds {
    let numbered = |rest: &str| rest.bytes().all(|byte| byte.is_ascii_digit());
    match kind {
        "Span" | "Quote" | "Reference" | "BibEntry" | "Code" | "Link" | "Annot" | "Em"
        | "Strong" | "Sub" | "Ruby" | "RB" | "WT" | "WP" | "NonStruct" => Holds::InLine,
        "P" | "Title" | "Lbl" => Holds::Paragraph,
        _ if kind.strip_prefix('H').is_some_and(numbered) => Holds::Paragraph,
        // A ruby's annotation stands over its base, and a warichu in two lines
        // within one.
        "LI" | "LBody" | "TD" | "TH" | "Caption" | "TOCI" | "Note" | "FENote" | "RT" | "RP"
        | "Warichu" => Holds::Lines,
        "BlockQuote" | "L" | "Table" | "TR" | "THead" | "TBody" | "TFoot" | "Figure"
        | "Formula" | "Form" | "Artifact" => Holds::Others,
        "Document" | "DocumentFragment" | "Part" | "Art" | "Sect" | "Div" | "Aside" | "TOC"
        | "Index" | "Private" => Holds::Grouping,
        _ => Holds::Unknown,
    }
}

/// What text is claimed for.
#[derive(Debug)]
pub(super) struct Holder {
    /// The element, and its place among those of the tree; `None` for the root of that.
    pub(super) element: Option<ParagraphElement>,
    pub(super) place: Option<usize>,
    /// Whether what it claims is one paragraph's text, and not whatever no
    /// element inside it claims.
    pub(super) is_paragraph: bool,
}

/// An element of the tree.
#[derive(Debug)]
pub(super) struct Element {
    /// The one it is in; `None` in the root of the tree.
    pub(super) around: Option<usize>,
    /// Its own object; `None` for one written inside what it is in.
    pub(super) reference: Option<ObjRef>,
    /// Which of those written there it is, where it is one.
    pub(super) nth: usize,
    /// Whether what it claims, and what is inside it does, is on one page.
    pub(super) is_on_one_page: bool,
}

/// From which page to which something is claimed.
type Pages = Option<(u32, u32)>;

fn both(a: Pages, b: Pages) -> Pages {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

/// One sequence claimed on a page.
#[derive(Debug)]
struct Claim {
    holder: usize,
    /// The element whose content it is; `None` for the root of the tree.
    element: Option<usize>,
    /// The stream it is numbered in, where the reference says.
    stream: Option<u64>,
    mcid: u32,
}

/// What a structure tree claims of the pages of its document, read once for all
/// of them.
#[derive(Debug, Default)]
pub(super) struct Claims {
    holders: Vec<Holder>,
    elements: Vec<Element>,
    /// The claims on each page, in the order of the tree.
    pages: BTreeMap<u32, Vec<Claim>>,
}

/// What claims a sequence, and which claim of the page's that is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Claimed {
    pub(super) place: usize,
    pub(super) holder: usize,
    /// The element whose content it is; `None` for the root of the tree.
    pub(super) element: Option<usize>,
    /// Whether the claim says which stream it is numbered in.
    pub(super) names_stream: bool,
}

/// The marked content the text of a page stands in.
pub(super) struct Shown {
    /// The innermost sequence with an `/MCID` each of the page's scopes is of, itself or
    /// one around it.
    of: Vec<Option<Sequence>>,
    /// Which drawings of the stream it is numbered in show text in each, by the forms
    /// that is drawn inside, itself the last.
    drawn: BTreeMap<Sequence, BTreeSet<Vec<usize>>>,
}

/// Which of the streams that draw what is at `path` of `page` is the one `sequence` is
/// numbered in.
pub(super) fn numbered_in<'p>(
    page: &PageObjects,
    path: &'p [usize],
    sequence: Sequence,
) -> &'p [usize] {
    let forms = (1..=path.len()).rev().map(|at| &path[..at]);
    let is_it = |form: &&[usize]| {
        let own = form_at(page, form).map(|(_, form)| stream_id(form));
        own == Some(sequence.0)
    };
    let mut own = forms.filter(is_it);
    own.next().unwrap_or_default()
}

impl Shown {
    pub(super) fn on(page: &PageObjects) -> Shown {
        let mut of: Vec<Option<Sequence>> = Vec::with_capacity(page.scopes().len());
        for scope in page.scopes() {
            let own = scope.props.as_ref();
            let own = own.and_then(|props| Some((props.stream, props.mcid?)));
            // A scope opens after the one around it.
            let around = scope.inside.and_then(|around| of.get(around).copied());
            of.push(own.or(around.flatten()));
        }
        let mut shown = Shown {
            of,
            drawn: BTreeMap::new(),
        };
        for (path, objects) in drawings(page) {
            let texts = objects.iter();
            let texts = texts.filter(|object| matches!(object.kind, ObjectKind::Text(_)));
            for of in crate::sort::set(texts.filter_map(|text| shown.around(text))) {
                let by = numbered_in(page, &path, of).to_vec();
                shown.drawn.entry(of).or_default().insert(by);
            }
        }
        shown
    }

    /// The innermost sequence with an `/MCID` around `object`.
    pub(super) fn around(&self, object: &PageObject) -> Option<Sequence> {
        self.of.get(object.scope?).copied().flatten()
    }

    /// Every one that text stands in.
    pub(super) fn all(&self) -> BTreeSet<Sequence> {
        crate::sort::set(self.drawn.keys().copied())
    }

    /// How many of the page's drawings of its stream show text in `sequence`.
    pub(super) fn times(&self, sequence: Sequence) -> usize {
        self.drawn.get(&sequence).map_or(0, BTreeSet::len)
    }
}

impl Claims {
    /// Those of `tree`; none where the document has no structure.
    pub(super) fn of(tree: Option<StructureTree>) -> Claims {
        let mut claims = Claims::default();
        if let Some(tree) = tree {
            let unpaged = tree.unpaged();
            let root = claims.hold(None, None, false);
            claims.kids(tree.kids, (root, None), false, unpaged);
        }
        claims
    }

    fn hold(
        &mut self,
        element: Option<ParagraphElement>,
        place: Option<usize>,
        is_paragraph: bool,
    ) -> usize {
        self.holders.push(Holder {
            element,
            place,
            is_paragraph,
        });
        self.holders.len() - 1
    }

    /// Takes in `kids` of the element `of`, whose own content is for `holder`; `in_line`
    /// where that goes for all that is inside them and no paragraph itself. A reference
    /// that names no page is of `unpaged`. Hands back which pages they claim content of.
    fn kids(
        &mut self,
        kids: Vec<StructKid>,
        (holder, of): (usize, Option<usize>),
        in_line: bool,
        unpaged: Option<u32>,
    ) -> Pages {
        let mut pages = None;
        let mut inline = 0;
        for kid in kids {
            let element = match kid {
                StructKid::Element(element) => element,
                // One whose stream another object owns is of an annotation's
                // appearance, and no content of the page's.
                StructKid::Content {
                    page,
                    mcid,
                    stream,
                    stream_owner: None,
                } => {
                    if let Some(page) = page.or(unpaged) {
                        pages = both(pages, Some((page, page)));
                        self.pages.entry(page).or_default().push(Claim {
                            holder,
                            element: of,
                            stream: stream.map(stream_id),
                            mcid,
                        });
                    }
                    continue;
                }
                StructKid::Content { .. } => {
                    // It may say something for all that.
                    pages = Some((0, u32::MAX));
                    continue;
                }
                StructKid::Object(_) => continue,
            };
            let at = self.elements.len();
            self.elements.push(Element {
                around: of,
                reference: element.reference,
                nth: inline,
                is_on_one_page: false,
            });
            inline += usize::from(element.reference.is_none());
            let (is_paragraph, within) = match holds(&element.standard_type) {
                // 14.8.4.2: a `NonStruct` is passed over, and what it holds is
                // read as if it were not there.
                Holds::InLine => (None, in_line || element.standard_type != "NonStruct"),
                Holds::Grouping | Holds::Unknown if in_line => (None, true),
                Holds::Paragraph => (Some(true), true),
                Holds::Lines | Holds::Unknown => (Some(true), false),
                Holds::Others | Holds::Grouping => (Some(false), false),
            };
            let holder = match is_paragraph {
                None => holder,
                Some(is_paragraph) => {
                    let of = ParagraphElement {
                        reference: element.reference,
                        raw_type: element.raw_type,
                        standard_type: element.standard_type,
                    };
                    self.hold(Some(of), Some(at), is_paragraph)
                }
            };
            let on = self.kids(element.kids, (holder, Some(at)), within, unpaged);
            if let Some(own) = self.elements.get_mut(at) {
                own.is_on_one_page = on.is_none_or(|(first, last)| first == last);
            }
            pages = both(pages, on);
        }
        pages
    }

    /// The element at `index`.
    pub(super) fn element(&self, index: usize) -> Option<&Element> {
        self.elements.get(index)
    }

    /// The holder at `index`.
    pub(super) fn holder(&self, index: usize) -> Option<&Holder> {
        self.holders.get(index)
    }

    /// What claims each of `shown`, the sequences page `index` shows text in. Of
    /// two claims of one the first stands.
    pub(super) fn on(&self, index: u32, shown: &BTreeSet<Sequence>) -> BTreeMap<Sequence, Claimed> {
        let numbered = Numbered::of(shown.iter().copied());
        let mut out = BTreeMap::new();
        let claims = self.pages.get(&index).into_iter().flatten();
        for (place, claim) in claims.enumerate() {
            let Claim {
                holder,
                element,
                stream,
                mcid,
            } = *claim;
            let own = (stream.unwrap_or(0), mcid);
            let assumed = (stream.is_none() && !shown.contains(&own))
                .then(|| numbered.only(mcid))
                .flatten();
            let key = assumed.map_or(own, |stream| (stream, mcid));
            out.entry(key).or_insert(Claimed {
                place,
                holder,
                element,
                names_stream: stream.is_some(),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::DocumentBuilder;

    /// The types of the holders of the sequences on page 0 of `document`, by the
    /// `/MCID` of each.
    fn held(document: &crate::Document) -> Vec<String> {
        let claims = Claims::of(document.structure());
        let numbers = claims.pages.values().flatten().map(|claim| (0, claim.mcid));
        let shown = numbers.collect::<BTreeSet<Sequence>>();
        let of = |claimed: &Claimed| {
            let holder = claims.holder(claimed.holder)?;
            Some(holder.element.as_ref()?.standard_type.clone())
        };
        let on = claims.on(0, &shown);
        on.values()
            .map(|claimed| of(claimed).unwrap_or_default())
            .collect()
    }

    /// An element in a line gives its text to what holds the line, one that only
    /// groups others passes it on inside a paragraph alone, and one that stands
    /// apart keeps it.
    #[test]
    fn text_is_held_by_what_has_its_lines() {
        let inside = |around: &'static str, kinds: &[&'static str]| -> Vec<String> {
            let mut builder = DocumentBuilder::new();
            builder.add_page(100.0, 100.0, |page| {
                page.tagged(around.as_bytes(), |page| {
                    for kind in kinds {
                        page.tagged(kind.as_bytes(), |page| page.raw(b"0 0 1 1 re f"));
                    }
                });
            });
            held(&authored("an element in another", builder.finish()))
        };
        let kinds = [
            "Span",
            "Link",
            "NonStruct",
            "Div",
            "Odd",
            "Note",
            "Figure",
            "RT",
            "P",
        ];
        assert_eq!(
            inside("P", &kinds),
            ["P", "P", "P", "P", "P", "Note", "Figure", "RT", "P"]
        );
        assert_eq!(
            inside("TD", &kinds),
            ["TD", "TD", "TD", "Div", "Odd", "Note", "Figure", "RT", "P"]
        );
        assert_eq!(inside("H7", &["Sect"]), ["H7"]);
        assert_eq!(inside("Hx", &["Sect"]), ["Sect"]);
        assert_eq!(inside("Sect", &["Span", "Sect"]), ["Sect", "Sect"]);
        // One in a line of nothing is of what it is grouped in.
        assert_eq!(
            inside("Document", &["Span", "Link"]),
            ["Document", "Document"]
        );
    }

    /// An element is known by its object, or by which of those written in the one around
    /// it it is; and it has all it claims, itself or by what is inside it, on one page or
    /// on more.
    #[test]
    fn an_element_is_known_by_where_it_is_written() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 9 9] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K [<< /S /P /Pg 3 0 R /K 0 >> 6 0 R \
<< /S /Sect /Pg 4 0 R /K << /S /P /K [<< /Type /OBJR /Obj 3 0 R >> 0 << /S /Span /K 1 >> \
<< /S /Span /K << /Type /MCR /Pg 3 0 R /MCID 1 >> >>] >> >>] >>\nendobj\n\
6 0 obj\n<< /S /P /Pg 3 0 R /K << /Type /MCR /Stm 7 0 R /StmOwn 3 0 R /MCID 0 >> >>\nendobj\n\
7 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj\n\
trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n";
        let document = crate::Document::open(bytes.to_vec()).expect("it opens");
        let claims = Claims::of(document.structure());
        let elements = claims.elements.iter().map(|own| {
            let reference = own.reference.map(|own| own.num);
            (own.around, reference, own.nth, own.is_on_one_page)
        });
        assert_eq!(
            elements.collect::<Vec<_>>(),
            [
                (None, None, 0, true),
                // What an annotation draws may be on any page.
                (None, Some(6), 1, false),
                (None, None, 1, false),
                (Some(2), None, 0, false),
                (Some(3), None, 0, true),
                (Some(3), None, 1, true),
            ]
        );
        let on = claims.on(1, &BTreeSet::from([(0, 0), (0, 1)]));
        let of = on.values().map(|claimed| claimed.element);
        assert_eq!(of.collect::<Vec<_>>(), [Some(3), Some(4)]);
    }

    /// Of two claims of one sequence the first in the tree stands, and one that names
    /// no stream is of the only one that has the number.
    #[test]
    fn a_sequence_is_claimed_once() {
        let claim = |holder, stream, mcid| Claim {
            holder,
            element: None,
            stream,
            mcid,
        };
        let on_page = vec![
            claim(1, None, 0),
            claim(2, None, 0),
            claim(3, Some(70), 0),
            claim(4, None, 1),
            claim(5, None, 2),
        ];
        let claims = Claims {
            pages: BTreeMap::from([(3, on_page)]),
            ..Claims::default()
        };
        let shown = BTreeSet::from([(0, 0), (70, 0), (80, 1), (70, 2), (80, 2)]);
        let on = claims.on(3, &shown);
        let holder = |of| on.get(&of).map(|claimed| (claimed.place, claimed.holder));
        assert_eq!(holder((0, 0)), Some((0, 1)));
        assert_eq!(holder((70, 0)), Some((2, 3)));
        assert_eq!(holder((80, 1)), Some((3, 4)));
        // Two have it, and the file does not say which it means.
        assert_eq!((holder((70, 2)), holder((80, 2))), (None, None));
        assert!(claims.on(0, &shown).is_empty());
    }
}

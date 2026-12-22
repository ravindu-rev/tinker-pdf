//! What the structure tree claims of each page: the marked content of every
//! element that holds lines of its own, that of the elements that stand in
//! those lines with it, in the order of the tree
//! (`docs/design/text-editing.md`, "What a paragraph is").

use std::collections::{BTreeMap, BTreeSet};

use super::ParagraphElement;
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
    /// The element; `None` for the root of the tree.
    pub(super) element: Option<ParagraphElement>,
    /// Whether what it claims is one paragraph's text, and not whatever no
    /// element inside it claims.
    pub(super) is_paragraph: bool,
}

/// One sequence claimed on a page.
#[derive(Debug)]
struct Claim {
    holder: usize,
    /// The stream it is numbered in, where the reference says.
    stream: Option<u64>,
    mcid: u32,
}

/// What a structure tree claims of the pages of its document, read once for all
/// of them.
#[derive(Debug, Default)]
pub(super) struct Claims {
    holders: Vec<Holder>,
    /// The claims on each page, in the order of the tree.
    pages: BTreeMap<u32, Vec<Claim>>,
}

/// What claims a sequence, and which claim of the page's that is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Claimed {
    pub(super) place: usize,
    pub(super) holder: usize,
}

impl Claims {
    /// Those of `tree`; none where the document has no structure.
    pub(super) fn of(tree: Option<StructureTree>) -> Claims {
        let mut claims = Claims::default();
        if let Some(tree) = tree {
            let unpaged = tree.unpaged();
            let root = claims.hold(None, false);
            claims.kids(tree.kids, root, false, unpaged);
        }
        claims
    }

    fn hold(&mut self, element: Option<ParagraphElement>, is_paragraph: bool) -> usize {
        self.holders.push(Holder {
            element,
            is_paragraph,
        });
        self.holders.len() - 1
    }

    /// Takes in `kids`, whose own content is for `holder`; `in_line` where that
    /// goes for all that is inside them and no paragraph itself. A reference that
    /// names no page is of `unpaged`.
    fn kids(&mut self, kids: Vec<StructKid>, holder: usize, in_line: bool, unpaged: Option<u32>) {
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
                        self.pages.entry(page).or_default().push(Claim {
                            holder,
                            stream: stream.map(stream_id),
                            mcid,
                        });
                    }
                    continue;
                }
                StructKid::Content { .. } | StructKid::Object(_) => continue,
            };
            let own = holds(&element.standard_type);
            let (is_paragraph, within) = match own {
                // 14.8.4.2: a `NonStruct` is passed over, and what it holds is
                // read as if it were not there.
                Holds::InLine => {
                    let within = in_line || element.standard_type != "NonStruct";
                    self.kids(element.kids, holder, within, unpaged);
                    continue;
                }
                Holds::Grouping | Holds::Unknown if in_line => {
                    self.kids(element.kids, holder, true, unpaged);
                    continue;
                }
                Holds::Paragraph => (true, true),
                Holds::Lines | Holds::Unknown => (true, false),
                Holds::Others | Holds::Grouping => (false, false),
            };
            let of = ParagraphElement {
                reference: element.reference,
                raw_type: element.raw_type,
                standard_type: element.standard_type,
            };
            let holder = self.hold(Some(of), is_paragraph);
            self.kids(element.kids, holder, within, unpaged);
        }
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
            let Claim { holder, mcid, .. } = *claim;
            let own = (claim.stream.unwrap_or(0), mcid);
            let assumed = (claim.stream.is_none() && !shown.contains(&own))
                .then(|| numbered.only(mcid))
                .flatten();
            let key = assumed.map_or(own, |stream| (stream, mcid));
            out.entry(key).or_insert(Claimed { place, holder });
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

    /// Of two claims of one sequence the first in the tree stands, and one that names
    /// no stream is of the only one that has the number.
    #[test]
    fn a_sequence_is_claimed_once() {
        let claim = |holder, stream, mcid| Claim {
            holder,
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
            holders: Vec::new(),
            pages: BTreeMap::from([(3, on_page)]),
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

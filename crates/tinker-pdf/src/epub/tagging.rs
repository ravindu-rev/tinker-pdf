//! The structure tree an EPUB's pages are tagged into (ISO 32000-1 14.7,
//! 14.8).
//!
//! [`super::paint`] draws a laid-out page; this decides **what each thing it
//! draws is** in the document's logical structure. They are separate files
//! because they answer separate questions — where the ink goes and what the
//! ink means — and because the second is a statement about the *source*
//! document: every run carries the index of the XHTML element that wrote it,
//! so the tree built here is the book's own element tree and not a
//! description of the page.
//!
//! What each XHTML element says about itself reaches the tree as 14.9's
//! properties: `<img alt>` is a `/Figure`'s `/Alt`, and `xml:lang`/`lang` is
//! `/Lang`.
//!
//! Feature documentation: `docs/features/epub.md`, "Tagged output".

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_cos::build::{
    DocumentBuilder, LayoutWritingMode, ListAttributes, ListNumbering, NamespaceId, PageBuilder,
    PrintField, TableAttributes, TableScope, Tag, MATHML_NAMESPACE, PDF_1_7_NAMESPACE,
};
use tinker_pdf_cos::{is_language_tag, is_standard_structure_type};
use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{Display, ListStyleType, Visibility};
use tinker_pdf_layout::{Page as LayoutPage, ReplacedFragment, TextRun};

use super::controls::{self, Control};
use super::formula;
use super::paint::{
    artifact_or_run, draw_replaced, opens_right_to_left, picture_at, Effects, Fonts, Frame, OnPage,
};
use super::parts::Numbers;
use super::xhtml::{html_integer, Child, Dom, Node};

/// The bit that tells a `/Formula`'s key from its `math` element's: above any
/// element's index, which the XML reader's cap holds far below it, and below
/// the chapter's base, which starts at the thirty-second.
const FORMULA_KEY: u64 = 1 << 31;

/// What one content document's pages are tagged from.
pub(crate) struct Tagging<'a> {
    /// The content document's element tree.
    pub dom: &'a Dom,
    /// **A base per content document.** Both an element index and a
    /// reading-order stamp restart at every spine item, so two chapters would
    /// otherwise name the same element and sort into each other.
    pub chapter: u64,
    /// The language the catalog's `/Lang` states for the whole document, when
    /// it states one.
    pub document_language: Option<&'a str>,
    /// Each picture this content document draws, with the position it reads
    /// at. See [`figure_orders`].
    pub figures: &'a Figures,
    /// Every `<a>` that holds a link annotation, by element. Each is a `/Link`
    /// (14.8.4.4.2) whose `/OBJR`s `PageBuilder::link_for` attaches by key.
    pub links: &'a BTreeSet<usize>,
    /// The content document's container path, which qualifies its `id`s: a
    /// structure element's `/ID` is unique in the **document** (14.7.2), and
    /// two chapters may both say `id="h1"`.
    pub path: &'a str,
    /// What its elements are numbered by where the document has more of them
    /// than its tree ([`super::parts`]).
    pub numbers: Numbers,
    /// The number of every table cell carrying an `id` that is written, by that
    /// id. See [`table_cells`].
    pub cells: &'a BTreeMap<String, u64>,
    /// The element names written as themselves and role-mapped. See
    /// [`register_roles`].
    pub roles: &'a BTreeSet<String>,
    /// The MathML namespace a formula's elements are written in, where the
    /// document has one ([`register_roles`]). Without it — a version before
    /// 2.0, which has no namespaces — a formula is its `/Formula` alone.
    pub mathml: Option<NamespaceId>,
    /// Every element's computed style, by its index, which says what of a
    /// formula is not shown. Empty where the caller has none.
    pub styles: &'a [ComputedStyle],
    /// The direction each element declares, `true` for right to left. See
    /// [`writing_modes`].
    pub modes: &'a BTreeMap<usize, bool>,
    /// The direction that all paragraphs of an element have so far, for one
    /// that is to be given more: it may declare it in the end and may not.
    pub undecided: &'a BTreeMap<usize, bool>,
}

/// What the runs of an element say of the direction it is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Directions {
    /// Whether one of them holds a right-to-left character.
    rtl: bool,
    /// The one direction of all their paragraphs, `true` for right to left,
    /// where they agree on one.
    pub one: Option<bool>,
}

impl Directions {
    /// What these say with the runs of `more` among them.
    pub(crate) fn join(&mut self, more: Directions) {
        self.rtl |= more.rtl;
        if self.one != more.one {
            self.one = None;
        }
    }

    /// The direction that the element declares ([`writing_modes`]).
    pub(crate) fn declared(&self) -> Option<bool> {
        self.one.filter(|_| self.rtl)
    }
}

/// The direction each element of a content document declares as its
/// `/WritingMode` (ISO 32000-2 §14.8.5.4.2), `true` for right to left: its
/// paragraph's, for an element a painted run under which holds a
/// right-to-left character and every painted run under which is set in a
/// paragraph of that one direction ([`directions`]).
///
/// **One direction or none.** A declaration reaches every character drawn
/// in the element's sequences and in its descendants' that declare none, and
/// the reader reads a line in the direction every character of it declares
/// (`text_order::Declared`). An element whose runs are set in paragraphs of
/// both directions, or in one P2 and P3 left unresolved, declares nothing,
/// so whatever reaches a run is its own paragraph's direction. An element
/// holding no right-to-left character declares nothing either, and a
/// content document with none is written as before, byte for byte.
pub(crate) fn writing_modes(directions: &BTreeMap<usize, Directions>) -> BTreeMap<usize, bool> {
    let declared = directions.iter();
    let declared = declared.filter_map(|(element, of)| Some((*element, of.declared()?)));
    crate::sort::map(declared)
}

/// What the runs of each element of a content document say of its direction, by
/// their paragraphs' (`TextRun::paragraph_rtl`, or the base P2 and P3 found
/// where the container leaves it to them, `bases`, by paragraph). Asked of every
/// page of the content document, so the halves of an element on two pages declare
/// alike.
pub(crate) fn directions(
    dom: &Dom,
    pages: &[LayoutPage],
    bases: &BTreeMap<usize, bool>,
) -> BTreeMap<usize, Directions> {
    let mut seen: BTreeMap<usize, Directions> = BTreeMap::new();
    for run in pages
        .iter()
        .flat_map(|page| &page.runs)
        .filter(|run| run.painted && !run.generated)
    {
        let direction = run
            .paragraph_rtl
            .or_else(|| bases.get(&run.paragraph).copied());
        let of = Directions {
            rtl: run.text.chars().any(opens_right_to_left),
            one: direction,
        };
        for element in ancestry(dom, run.anchor) {
            seen.entry(element).or_insert(of).join(of);
        }
    }
    seen
}

/// The elements of a content document that are **written**, not merely there.
///
/// An element is opened as a structure element only when something drawn sits
/// inside it, the way [`tag_runs`] and [`draw_figure`] decide it: a painted
/// run that is not generated content, or a registered picture that is not an
/// `alt=""` artifact. What stands in the document's head, an empty header
/// cell and an element `display: none` took out of the layout are never
/// opened. A picture's own element is a `/Figure` whatever its name, and is
/// not among them; nor are a formula's elements that draw nothing, which are
/// opened by the source ([`tag_mathml`]). Nesting refuses none of them: the
/// XML reader stops at `MAX_XML_DEPTH` levels, below the depth the builder
/// refuses an element at.
pub(crate) fn written(
    dom: &Dom,
    pages: &[LayoutPage],
    pictures: &[(u32, Vec<u8>)],
) -> BTreeSet<usize> {
    let mut drawn: BTreeSet<usize> = BTreeSet::new();
    for page in pages {
        for run in page.runs.iter().filter(|run| run.painted && !run.generated) {
            drawn.extend(ancestry(dom, run.anchor));
        }
        for fragment in &page.replaced {
            let Some(anchor) = fragment.anchor else {
                continue;
            };
            if picture_at(pictures, anchor).is_none() {
                continue;
            }
            let chain = ancestry(dom, Some(anchor));
            let Some((&picture, around)) = chain.split_last() else {
                continue;
            };
            let alt = dom.nodes.get(picture).and_then(|node| node.attr("alt"));
            if alt != Some("") {
                drawn.extend(around.iter().copied());
            }
        }
    }
    drawn
}

/// Adds to `cells`, by its `id`, the number of every `<th>` and `<td>` of a
/// content document that carries one **and is [`written`]**, the first such cell
/// winning where a document repeats one — which is the set a cell's `headers` may
/// name and the cells that are written with an `/ID`. A `/Headers` entry that
/// names any other would be an identifier no element has (Table 349).
pub(crate) fn table_cells(
    dom: &Dom,
    written: impl IntoIterator<Item = usize>,
    numbers: &Numbers,
    cells: &mut BTreeMap<String, u64>,
) {
    for at in written {
        let Some(node) = dom.nodes.get(at) else {
            continue;
        };
        if !node.is_html() || !matches!(node.name.as_str(), "th" | "td") {
            continue;
        }
        let id = node.id.as_deref().filter(|id| !id.is_empty());
        if let Some(id) = id.filter(|id| !cells.contains_key(*id)) {
            cells.insert(id.to_owned(), numbers.of(at));
        }
    }
}

/// Whether a link rectangle is one `PageBuilder::link_for` will write: finite,
/// and enclosing an area. An `<a>` whose every rectangle is refused holds no
/// annotation, and so is not a `/Link`.
pub(crate) fn is_link_rect(rect: (f64, f64, f64, f64)) -> bool {
    let (x0, y0, x1, y1) = rect;
    [x0, y0, x1, y1].iter().all(|v| v.is_finite()) && x0 != x1 && y0 != y1
}

/// Where each picture of a content document reads, both ways round.
#[derive(Default)]
pub(crate) struct Figures {
    /// By element.
    by_anchor: BTreeMap<u32, u64>,
    /// By position, ascending, for "is there a picture between these two
    /// runs".
    by_order: Vec<(u64, u32)>,
}

impl Figures {
    /// Whether a picture inside `element` reads strictly between `after` and
    /// `before` (both [`Tagging::order`] positions without the chapter's
    /// base).
    fn between(&self, dom: &Dom, element: usize, after: u64, before: u64) -> bool {
        let start = self.by_order.partition_point(|(order, _)| *order <= after);
        self.by_order[start..]
            .iter()
            .take_while(|(order, _)| *order < before)
            .any(|(_, anchor)| is_descendant(dom, *anchor as usize, element))
    }
}

/// Whether `node` is `ancestor` or below it. Parents precede their children,
/// so the walk up ends.
fn is_descendant(dom: &Dom, node: usize, ancestor: usize) -> bool {
    let mut at = Some(node);
    while let Some(index) = at {
        if index == ancestor {
            return true;
        }
        if index < ancestor {
            return false;
        }
        at = dom.nodes.get(index).and_then(|n| n.parent);
    }
    false
}

impl Tagging<'_> {
    /// The key of an element: what makes its halves on two pages one element,
    /// and what a link annotation names its `/Link` by.
    pub(crate) fn key(&self, element: usize) -> u64 {
        self.chapter.saturating_add(self.numbers.of(element))
    }

    /// A run's reading position, **doubled**, so that a picture can be given
    /// the odd position between the run before it and the run after it (see
    /// [`figure_orders`]). Only the relative order of these numbers reaches
    /// the file, so the scale is free.
    fn order(&self, run: &TextRun) -> u64 {
        self.chapter
            .saturating_add((run.order as u64).saturating_mul(2))
    }

    /// The language declared on the content document's own `<body>` or
    /// `<html>` — the nearer one — which the elements directly under the
    /// body inherit and the tree has no node to carry.
    fn root_language(&self) -> Option<&str> {
        let body = self
            .dom
            .body()
            .and_then(|at| well_formed_language(self.dom, at));
        body.or_else(|| {
            self.dom
                .root
                .and_then(|at| well_formed_language(self.dom, at))
        })
    }

    /// The structure element `element` opens: its type, keyed so that its
    /// halves on two pages merge, and the 14.9 properties its markup states.
    ///
    /// `level` is its depth below `<body>`: an element at the top inherits the
    /// content document's own language, which `<body>` and `<html>` cannot
    /// carry into the tree because they are not in it.
    fn tag(&self, element: usize, level: usize, order: u64) -> Tag {
        let node = self.dom.nodes.get(element);
        if let (Some(node), Some(namespace)) = (node.filter(|node| node.is_mathml()), self.mathml) {
            let mut tag = Tag::new(node.name.as_bytes())
                .keyed(self.key(element), order)
                .namespace(namespace)
                .keep_empty();
            for (name, value) in formula::attributes(node) {
                tag = tag.namespace_attribute(name, value);
            }
            // The `/Formula` around it says it of a formula's root.
            return match node.is_formula() {
                true => tag,
                false => self.said(tag, element, level),
            };
        }
        let name = node.map_or("", |node| node.name.as_str());
        let kind = match self.roles.contains(name) {
            true => name,
            false => structure_type(name),
        };
        // An `<a>` holding an annotation is a `/Link`; one holding none — no
        // `href`, one this build could not resolve, or one to a place that never
        // comes — is what any other inline element is.
        let tag = match self.links.contains(&element) {
            true => Tag::new(b"Link").unlinked(kind.as_bytes()),
            false => Tag::new(kind.as_bytes()),
        };
        let mut tag = tag.keyed(self.key(element), order);
        if let Some(field) = field_of(self.dom, element) {
            tag = tag.print_field(field);
        }
        self.list(self.table(self.said(tag, element, level), element), element)
    }

    /// `tag` with what any element's markup may say of its content: its
    /// language and the direction it is written in.
    fn said(&self, mut tag: Tag, element: usize, level: usize) -> Tag {
        if let Some(language) = self.language(element, level) {
            tag = tag.lang(language);
        }
        if let Some(&rtl) = self.modes.get(&element) {
            tag = tag.writing_mode(match rtl {
                true => LayoutWritingMode::RlTb,
                false => LayoutWritingMode::LrTb,
            });
        }
        tag
    }

    /// Whether `element` is a formula's root: what a `/Formula` is opened for.
    fn is_formula(&self, element: usize) -> bool {
        self.dom
            .nodes
            .get(element)
            .is_some_and(|node| node.is_formula())
    }

    /// The `/Formula` around the formula at `element` (14.8.4.5), which ISO
    /// 32000-2 14.8.6.3 has enclose the `math` element of the MathML
    /// namespace. Keyed apart from that element: the two are one element of
    /// the source, and each merges with its own halves.
    fn formula(&self, element: usize, level: usize, order: u64) -> Tag {
        let tag = Tag::new(b"Formula")
            .keyed(self.key(element) | FORMULA_KEY, order)
            .alt(&formula::alternative(self.dom, element, &|at| {
                self.is_shown(at)
            }));
        self.said(tag, element, level)
    }

    /// The characters of a formula's token whose drawn ones are not them: the
    /// `x` a variable is, drawn as the italic letter mathematics has for it,
    /// and an operator that is nothing on the page, function application or an
    /// invisible times. `None` for one drawn as it is written, and for one its
    /// style hides, which says nothing.
    fn unlike(&self, element: usize, held: Held<'_, '_>) -> Option<String> {
        let own = formula::characters(self.dom.nodes.get(element)?)?;
        let hidden = self
            .styles
            .get(element)
            .is_some_and(|style| style.visibility != Visibility::Visible);
        let drawn: String = held.runs.iter().map(|run| run.text.as_str()).collect();
        (!hidden && own != drawn).then_some(own)
    }

    /// Whether anything of `element` is shown: `false` for one its style takes
    /// out of the page, whose structure would say it holds nothing.
    fn is_shown(&self, element: usize) -> bool {
        self.styles
            .get(element)
            .is_none_or(|style| style.display != Display::None)
    }

    /// The direction the reader finds declared for `run`'s characters, `true`
    /// for right to left, and whether it is certain that it does: that of the
    /// first element of its chain, from its own outwards, that declares one
    /// ([`Directions::declared`]), as the reader inherits a `/WritingMode` along
    /// `/P`. `None` for a run no element holds, an artifact, or one whose every
    /// element declares nothing.
    pub(crate) fn declared(&self, run: &TextRun) -> Option<(bool, bool)> {
        if run.generated {
            return None;
        }
        ancestry(self.dom, run.anchor)
            .iter()
            .rev()
            .find_map(|element| {
                let decided = self.modes.get(element).map(|rtl| (*rtl, true));
                decided.or_else(|| self.undecided.get(element).map(|rtl| (*rtl, false)))
            })
    }

    /// The table cell the reader finds `run`'s characters in, the nearest
    /// element of its chain that is written as a `TH` or a `TD`, by its number,
    /// and `None` within where they are in none; `None` for a run no element
    /// holds, of which the reader learns nothing.
    pub(crate) fn cell(&self, run: &TextRun) -> Option<Option<u64>> {
        let chain = ancestry(self.dom, run.anchor);
        let is_cell = |element: &&usize| {
            let node = self.dom.nodes.get(**element);
            node.is_some_and(|node| {
                !node.is_mathml() && matches!(structure_type(&node.name), "TH" | "TD")
            })
        };
        if chain.is_empty() || run.generated {
            return None;
        }
        let cell = chain.iter().rev().find(is_cell);
        Some(cell.and_then(|cell| u64::try_from(*cell).ok()))
    }

    /// A cell's identifier and a table's or cell's Table 349 attributes, from
    /// the HTML attributes that say the same things: `id`, `headers`, `scope`,
    /// `colspan`, `rowspan` and `summary`.
    fn table(&self, mut tag: Tag, element: usize) -> Tag {
        let Some(node) = self.dom.nodes.get(element).filter(|node| node.is_html()) else {
            return tag;
        };
        let mut attributes = TableAttributes::default();
        match node.name.as_str() {
            "table" => {
                attributes.summary = node.attr("summary").map(str::to_owned);
            }
            "th" | "td" => {
                if let Some(id) = node.id.as_deref() {
                    if self.cells.get(id) == Some(&self.numbers.of(element)) {
                        tag = tag.id(self.qualified(id).as_bytes());
                    }
                }
                // HTML's `headers` is a list of ids separated by white space;
                // one naming no cell this document writes — none of its
                // cells, or one with nothing drawn in it — is a reference
                // into nothing and is not written.
                attributes.headers = node
                    .attr("headers")
                    .unwrap_or_default()
                    .split_ascii_whitespace()
                    .filter(|id| self.cells.contains_key(*id))
                    .map(|id| self.qualified(id).into_bytes())
                    .collect();
                if node.name == "th" {
                    attributes.scope = node.attr("scope").and_then(scope);
                }
                attributes.row_span = node.attr("rowspan").and_then(span);
                attributes.col_span = node.attr("colspan").and_then(span);
            }
            _ => {}
        }
        if attributes.is_empty() {
            tag
        } else {
            tag.table(attributes)
        }
    }

    /// What a list says of how its items are numbered, which no character of
    /// it does: the marks its items are drawn with are artifacts. The
    /// numbering is the first item's computed `list-style-type` as Table 347
    /// names it, and `/None` where that item is drawn with no mark, a term of
    /// a `<dl>` among them; the numbers are the `<ol>`'s `start` and an item's
    /// `value`, as the layout reads them.
    fn list(&self, tag: Tag, element: usize) -> Tag {
        let Some(node) = self.dom.nodes.get(element).filter(|node| node.is_html()) else {
            return tag;
        };
        let mut attributes = ListAttributes::default();
        match structure_type(&node.name) {
            "L" => {
                attributes.numbering = self.numbering(node);
                if node.name == "ol" && node.attr("reversed").is_none() {
                    attributes.start = node.attr("start").and_then(html_integer);
                }
            }
            "LI" if node
                .parent
                .and_then(|at| self.dom.nodes.get(at))
                .is_some_and(|list| list.name == "ol") =>
            {
                attributes.value = node.attr("value").and_then(html_integer);
            }
            _ => {}
        }
        if attributes.is_empty() {
            tag
        } else {
            tag.list(attributes)
        }
    }

    /// The numbering of `list`'s first item that is shown. `None` for a list
    /// that shows none, and where the caller has no styles.
    fn numbering(&self, list: &Node) -> Option<ListNumbering> {
        let style = list.children.iter().find_map(|child| {
            let Child::Element(item) = child else {
                return None;
            };
            let node = self.dom.nodes.get(*item)?;
            let style = self.styles.get(*item)?;
            (structure_type(&node.name) == "LI" && style.display != Display::None).then_some(style)
        })?;
        Some(match style.list_style_type {
            _ if style.display != Display::ListItem => ListNumbering::None,
            ListStyleType::None => ListNumbering::None,
            ListStyleType::Disc => ListNumbering::Disc,
            ListStyleType::Circle => ListNumbering::Circle,
            ListStyleType::Square => ListNumbering::Square,
            ListStyleType::Decimal => ListNumbering::Decimal,
            ListStyleType::LowerAlpha => ListNumbering::LowerAlpha,
            ListStyleType::UpperAlpha => ListNumbering::UpperAlpha,
            ListStyleType::LowerRoman => ListNumbering::LowerRoman,
            ListStyleType::UpperRoman => ListNumbering::UpperRoman,
        })
    }

    /// An `id` of this content document as a document-wide identifier.
    fn qualified(&self, id: &str) -> String {
        format!("{}#{id}", self.path)
    }
}

/// HTML's `scope` as Table 349's. `col` and `row` are the column and row;
/// `colgroup` and `rowgroup` head the rest of their group, and the nearest
/// thing Table 349 has to a group is the same direction, so they are the
/// same answers. `auto` — HTML's default, decided from the table's shape — is
/// left unstated rather than decided here.
fn scope(value: &str) -> Option<TableScope> {
    match value.trim().to_ascii_lowercase().as_str() {
        "col" | "colgroup" => Some(TableScope::Column),
        "row" | "rowgroup" => Some(TableScope::Row),
        _ => None,
    }
}

/// A `colspan` or `rowspan` worth stating: a whole number above one. HTML's
/// `rowspan="0"` (to the end of the group) has no Table 349 spelling and is
/// left unstated.
fn span(value: &str) -> Option<u32> {
    value.trim().parse::<u32>().ok().filter(|span| *span > 1)
}

impl Tagging<'_> {
    /// The `/Lang` an element is written with (14.9.2): what its own
    /// `xml:lang` or `lang` says, or — for an element at the top that says
    /// nothing — the content document's, when that differs from the
    /// document's. Anything else is inherited through the tree and the
    /// catalog, which is what 14.9.2's hierarchy is for, and writing it again
    /// on every element would say nothing more.
    ///
    /// A value that is not shaped like a language tag is not written; the
    /// content document is reported for it once by
    /// [`malformed_language_tags`].
    fn language(&self, element: usize, level: usize) -> Option<&str> {
        // A declaration that is not a tag says nothing a reader can use, so it
        // is treated as no declaration: the element inherits, exactly as one
        // that said nothing would. Found by `every_language_declaration_is_a_lang`,
        // whose first version of this function dropped the malformed tag and
        // with it the content document's own language.
        match well_formed_language(self.dom, element) {
            Some(language) => Some(language),
            None if level == 0 => self
                .root_language()
                .filter(|root| Some(*root) != self.document_language),
            None => None,
        }
    }
}

/// An element's own declaration of its language: `xml:lang` before `lang`,
/// as the selector engine's `:lang()` reads it (EPUB 3.3 §3.2 makes a content
/// document XML, so the XML attribute is the normative one).
fn declared_language(dom: &Dom, element: usize) -> Option<&str> {
    let node = dom.nodes.get(element)?;
    node.attr("xml:lang").or_else(|| node.attr("lang"))
}

/// The same, when it is shaped like a language tag.
fn well_formed_language(dom: &Dom, element: usize) -> Option<&str> {
    declared_language(dom, element).filter(|language| is_language_tag(language))
}

/// The elements of a content document that declare a language that is not
/// shaped like a language tag, and so are written with no `/Lang`.
pub(crate) fn malformed_language_tags(dom: &Dom) -> impl Iterator<Item = usize> + '_ {
    (0..dom.nodes.len())
        .filter(|at| declared_language(dom, *at).is_some_and(|tag| !is_language_tag(tag)))
}

/// The element chain a run sits under, outermost first.
///
/// From the run's own element up to — but not including — `<body>`, then
/// reversed. `<body>` is left out because [`DocumentBuilder`] already wraps
/// every page's roots in a `/Document`, and a `/Sect` per page under it that
/// meant "this chapter's body" would be a level that says nothing.
///
/// An element with no anchor gets an empty chain and is drawn untagged rather
/// than guessed at, which is the same refusal the reader makes: this build
/// does not invent structure (`docs/design/tagged-pdf.md`).
pub(crate) fn ancestry(dom: &Dom, anchor: Option<u32>) -> Vec<usize> {
    let Some(anchor) = anchor else {
        return Vec::new();
    };
    let mut at = anchor as usize;
    if at >= dom.nodes.len() {
        return Vec::new();
    }
    let body = dom.body();
    let mut chain = Vec::new();
    loop {
        if Some(at) == body {
            break;
        }
        chain.push(at);
        match dom.nodes[at].parent {
            // `parent` is always less than the node's own index, so this
            // terminates without a visited set.
            Some(parent) => at = parent,
            None => break,
        }
    }
    chain.reverse();
    chain
}

/// Draws a run of runs, opening one structure element per level they share.
///
/// **Grouped rather than one element per run.** Consecutive runs of one
/// paragraph share its whole chain, and opening a `/P` for each of them would
/// make a paragraph of three runs three paragraphs. The runs arrive in reading
/// order — `fragment::order` sorted them — so equal chains are adjacent and a
/// partition by the level's element is all the grouping there is to do.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tag_runs(
    builder: &mut DocumentBuilder,
    page: &mut PageBuilder,
    frame: &Frame,
    fonts: &Fonts<'_>,
    tagging: &Tagging<'_>,
    runs: &[&TextRun],
    places: &[usize],
    chains: &[Vec<usize>],
    level: usize,
    refused: &mut usize,
    effects: &OnPage<'_>,
) {
    // The element these runs are inside, and where the last thing drawn in it
    // here reads — for the picture that reads between two of its runs.
    let owner = level
        .checked_sub(1)
        .and_then(|up| chains.first()?.get(up))
        .copied();
    let mut last: Option<u64> = None;
    let mut at = 0usize;
    while at < runs.len() {
        // A run whose chain has run out belongs to the element opened around
        // it, so it is drawn here rather than descended into.
        if chains[at].len() <= level {
            let here = (runs[at].order as u64).saturating_mul(2);
            // **A picture between two runs of one element splits it.** The
            // picture was drawn before the text, in painting order, and
            // `finish` places its `/Figure` among this element's kids by
            // position — which needs the text before it and the text after it
            // to be two sequences, each reading where its run does. Found by
            // `every_img_alt_is_a_figure_alt`: without it, `<p>a <img/> b</p>`
            // read "a b" and then the picture.
            if let (Some(owner), Some(previous)) = (owner, last) {
                if tagging.figures.between(tagging.dom, owner, previous, here) {
                    page.continue_at(tagging.chapter.saturating_add(here));
                }
            }
            *refused += artifact_or_run(
                builder,
                page,
                runs[at],
                places.get(at).copied(),
                frame,
                fonts,
                effects,
            );
            last = Some(here);
            at += 1;
            continue;
        }
        let element = chains[at][level];
        let mut end = at + 1;
        while end < runs.len() && chains[end].get(level) == Some(&element) {
            end += 1;
        }
        let (slice, tails) = (&runs[at..end], &chains[at..end]);
        let held = places.get(at..end).unwrap_or_default();
        if tagging.is_formula(element) {
            let mut pen = Pen {
                builder,
                frame,
                fonts,
                effects,
                refused,
            };
            let order = tagging.order(runs[at]);
            page.tagged_with(&tagging.formula(element, level, order), |page| {
                let runs = Held {
                    runs: slice,
                    places: held,
                    chains: tails,
                };
                match tagging.mathml {
                    Some(_) => {
                        let mut reads = order;
                        tag_mathml(&mut pen, page, tagging, element, runs, level, &mut reads);
                    }
                    None => pen.draw(page, runs),
                }
            });
            last = Some((runs[end - 1].order as u64).saturating_mul(2));
            at = end;
            continue;
        }
        // **The key is the element and the order is the reading position**,
        // and they are two numbers because they answer two questions. The key
        // has to be the same on every page this element appears on or its
        // halves never merge, so it is the element's own index. The order has
        // to ascend with the document or the halves merge into the wrong
        // place, so it is the reading-order stamp of the first run under it —
        // which for a float is where it was *met*, not where its box landed.
        let tag = tagging.tag(element, level, tagging.order(runs[at]));
        page.tagged_with(&tag, |page| {
            tag_runs(
                builder,
                page,
                frame,
                fonts,
                tagging,
                slice,
                held,
                tails,
                level + 1,
                refused,
                effects,
            );
        });
        last = Some((runs[end - 1].order as u64).saturating_mul(2));
        at = end;
    }
}

/// What drawing a formula's runs takes, the same for every element of it.
struct Pen<'p, 'f, 'o> {
    builder: &'p mut DocumentBuilder,
    frame: &'p Frame,
    fonts: &'p Fonts<'f>,
    effects: &'p OnPage<'o>,
    refused: &'p mut usize,
}

/// The runs under one element of a formula, in reading order, with what
/// [`tag_runs`] knows of each.
#[derive(Clone, Copy)]
struct Held<'h, 'r> {
    runs: &'h [&'r TextRun],
    places: &'h [usize],
    chains: &'h [Vec<usize>],
}

impl<'h, 'r> Held<'h, 'r> {
    /// The first `count` of them, and the rest.
    fn split(self, count: usize) -> (Held<'h, 'r>, Held<'h, 'r>) {
        let (runs, more_runs) = self.runs.split_at(count);
        let (chains, more_chains) = self.chains.split_at(count);
        let (places, more_places) = self.places.split_at(count.min(self.places.len()));
        (
            Held {
                runs,
                places,
                chains,
            },
            Held {
                runs: more_runs,
                places: more_places,
                chains: more_chains,
            },
        )
    }

    /// How many of the first are of one element at `level`: `Some(element)`
    /// for those under a child, `None` for those of the element itself.
    fn led_by(&self, level: usize, element: Option<usize>) -> usize {
        self.chains
            .iter()
            .take_while(|chain| chain.get(level).copied() == element)
            .count()
    }
}

impl Pen<'_, '_, '_> {
    /// Draws runs in the element open.
    fn draw(&mut self, page: &mut PageBuilder, held: Held<'_, '_>) {
        for (at, run) in held.runs.iter().enumerate() {
            *self.refused += artifact_or_run(
                self.builder,
                page,
                run,
                held.places.get(at).copied(),
                self.frame,
                self.fonts,
                self.effects,
            );
        }
    }
}

/// One element of a formula and everything in it, opened in the MathML
/// namespace with its own attributes.
///
/// **By the source and not by the runs**, unlike [`tag_runs`]: an empty row
/// that stands for a missing script, an `mspace`, an `mprescripts` draw
/// nothing, and a formula read back without them is another formula. An
/// element its style hides is left out, as an `annotation` is.
///
/// `reads` is where the last thing opened reads. An element with nothing drawn
/// takes it, and the sort `finish` makes is stable, so it stays where the
/// source has it.
fn tag_mathml(
    pen: &mut Pen<'_, '_, '_>,
    page: &mut PageBuilder,
    tagging: &Tagging<'_>,
    element: usize,
    held: Held<'_, '_>,
    level: usize,
    reads: &mut u64,
) {
    if let Some(first) = held.runs.first() {
        *reads = tagging.order(first);
    }
    let mut tag = tagging.tag(element, level, *reads);
    if let Some(text) = tagging.unlike(element, held) {
        tag = tag.actual_text(&text);
    }
    page.tagged_with(&tag, |page| {
        let mut held = held;
        let children = tagging
            .dom
            .nodes
            .get(element)
            .map_or(&[][..], |node| node.children.as_slice());
        for child in children {
            // What the element draws itself, its own character data or a
            // fence `mfenced` states, reads before the next element's.
            let (own, rest) = held.split(held.led_by(level + 1, None));
            pen.draw(page, own);
            held = rest;
            let Child::Element(at) = child else {
                continue;
            };
            let count = held.led_by(level + 1, Some(*at));
            let (under, rest) = held.split(count);
            let mathml = tagging
                .dom
                .nodes
                .get(*at)
                .is_some_and(|node| node.is_mathml());
            if mathml && (count > 0 || tagging.is_shown(*at)) {
                tag_mathml(pen, page, tagging, *at, under, level + 1, reads);
            } else if count > 0 {
                // Another language's markup inside a token: the document's
                // own elements, tagged as they are anywhere else.
                tag_runs(
                    pen.builder,
                    page,
                    pen.frame,
                    pen.fonts,
                    tagging,
                    under.runs,
                    under.places,
                    under.chains,
                    level + 1,
                    pen.refused,
                    pen.effects,
                );
            }
            held = rest;
        }
        pen.draw(page, held);
    });
}

/// Draws one picture inside the elements it sits in, as a `/Figure` whose
/// `/Alt` is the `<img>`'s `alt` (14.9.3).
///
/// The elements around it are opened under the keys the text runs use, so
/// the picture joins the paragraph or the `<figure>` it was written in when
/// `finish` merges them, at the position [`figure_orders`] gave it.
///
/// **An empty `alt` is an artifact, not a figure.** HTML says an `<img>`
/// whose `alt` is the empty string represents nothing — it is decoration —
/// and 14.8.2.2 puts decoration outside the structure: so it is drawn inside
/// `/Artifact BMC … EMC`, the way a list marker is. An `<img>` with no `alt`
/// at all is a `/Figure` with no `/Alt`: the book did not say, and a
/// description invented here would be this engine speaking for the author.
/// A picture that a `::before` or an `::after` generates is no element's but
/// the style's, and has *"no alt text"* where that gives it none
/// (`css-content-3` §1.2): it is an artifact too.
///
/// `effects` is what the picture's elements apply to it — their opacity, the
/// clips above it, their transforms — and it is drawn inside them exactly as
/// an untagged picture is ([`super::paint`]), within the marked-content
/// sequence so that a `q`/`Q` pair and a `BDC`/`EMC` one nest.
pub(crate) fn draw_figure(
    page: &mut PageBuilder,
    tagging: &Tagging<'_>,
    fragment: &ReplacedFragment,
    frame: &Frame,
    name: &[u8],
    effects: &OnPage<'_>,
) {
    let paint = |page: &mut PageBuilder| {
        let opened = effects.open(page, fragment.anchor, false);
        draw_replaced(page, fragment, frame, name);
        Effects::close(page, opened);
    };
    let chain = ancestry(tagging.dom, fragment.anchor);
    let Some((&picture, around)) = chain.split_last() else {
        page.raw(b"/Artifact BMC");
        paint(page);
        page.raw(b"EMC");
        return;
    };
    let alt = alternative(tagging.dom, picture);
    if alt.as_deref() == Some("") {
        page.raw(b"/Artifact BMC");
        paint(page);
        page.raw(b"EMC");
        return;
    }
    let order = fragment
        .anchor
        .and_then(|anchor| tagging.figures.by_anchor.get(&anchor))
        .map_or(tagging.chapter, |order| {
            tagging.chapter.saturating_add(*order)
        });
    let mut figure = Tag::new(b"Figure").keyed(tagging.key(picture), order);
    if let Some(alt) = &alt {
        figure = figure.alt(alt);
    }
    if let Some(language) = tagging.language(picture, around.len()) {
        figure = figure.lang(language);
    }
    open_around(
        page,
        tagging,
        around,
        0,
        order,
        &mut |page: &mut PageBuilder| {
            page.tagged_with(&figure, paint);
        },
    );
}

/// What is read out for a picture (14.9.3): an `<img>`'s `alt`, and for an `<object>` the
/// text that it holds for whoever is not shown it, its white space collapsed, or nothing
/// where it holds none.
fn alternative(dom: &Dom, picture: usize) -> Option<Cow<'_, str>> {
    let node = dom.nodes.get(picture)?;
    if !(node.is_html() && node.name == "object") {
        return node.attr("alt").map(Cow::Borrowed);
    }
    let mut words = Vec::new();
    let mut inside: Vec<&Child> = node.children.iter().rev().collect();
    while let Some(child) = inside.pop() {
        match child {
            Child::Text(text) => words.extend(text.split_whitespace()),
            Child::Element(at) => {
                let Some(node) = dom.nodes.get(*at) else {
                    continue;
                };
                match node.name.as_str() {
                    "script" | "style" => {}
                    "img" => words.extend(node.attr("alt").unwrap_or_default().split_whitespace()),
                    _ => inside.extend(node.children.iter().rev()),
                }
            }
        }
    }
    (!words.is_empty()).then(|| Cow::Owned(words.join(" ")))
}

/// What the control of a form is that an element is, where it is one: a page has the looks of
/// it and no field (14.8.5.6). A tick and a dot are told by whether it is on.
fn field_of(dom: &Dom, element: usize) -> Option<PrintField> {
    let node = dom.nodes.get(element)?;
    let (role, is_on) = controls::sort_of(node)?;
    let said = |name| node.attr(name);
    let called = said("aria-label").or(said("title")).map(str::to_owned);
    Some(PrintField {
        role,
        is_on,
        called: called.filter(|called| !called.is_empty()),
    })
}

/// Draws the mark of a control inside its structure element, as a picture is drawn in its
/// own ([`draw_figure`]): `paint` is what draws it. An arrow is that of a box which has its
/// text as its content, and is decoration.
pub(crate) fn draw_mark(
    page: &mut PageBuilder,
    tagging: &Tagging<'_>,
    anchor: u32,
    paint: impl FnOnce(&mut PageBuilder),
) {
    let mut paint = Some(paint);
    let mut paint = |page: &mut PageBuilder| {
        if let Some(paint) = paint.take() {
            paint(page);
        }
    };
    let chain = ancestry(tagging.dom, Some(anchor));
    let control = Control::of(tagging.dom, anchor as usize);
    let is_arrow = matches!(control, Some(Control::DropDown(_)));
    let Some((&control, around)) = chain.split_last().filter(|_| !is_arrow) else {
        page.raw(b"/Artifact BMC");
        paint(page);
        page.raw(b"EMC");
        return;
    };
    let order = tagging.figures.by_anchor.get(&anchor).copied().unwrap_or(0);
    let order = tagging.chapter.saturating_add(order);
    let tag = tagging.tag(control, around.len(), order);
    open_around(
        page,
        tagging,
        around,
        0,
        order,
        &mut |page: &mut PageBuilder| {
            page.tagged_with(&tag, &mut paint);
        },
    );
}

/// Opens `chain[level..]` around `draw`, outermost first, each under the key
/// and with the properties the text runs give it.
fn open_around(
    page: &mut PageBuilder,
    tagging: &Tagging<'_>,
    chain: &[usize],
    level: usize,
    order: u64,
    draw: &mut dyn FnMut(&mut PageBuilder),
) {
    let Some(&element) = chain.get(level) else {
        draw(page);
        return;
    };
    let tag = tagging.tag(element, level, order);
    let mut inside = |page: &mut PageBuilder| {
        page.tagged_with(&tag, |page| {
            open_around(page, tagging, chain, level + 1, order, draw);
        });
    };
    if tagging.is_formula(element) {
        page.tagged_with(&tagging.formula(element, level, order), inside);
    } else {
        inside(page);
    }
}

/// Where each picture of a content document reads, among its text: an odd
/// number between the doubled positions of the run before it and the run
/// after it ([`Tagging::order`]).
///
/// `tinker-pdf-layout` stamps every text run with its position in document
/// order and stamps a picture with none, so the position is recovered from
/// the element tree: a run precedes a picture when its element ends before
/// the picture's begins — which, with elements numbered in document order,
/// is a run whose element has a lower index and is not one of the picture's
/// ancestors. A run written directly in an ancestor, beside the picture —
/// `<p>see <img/> here</p>` — is placed by counting: the ancestor's text
/// before the child holding the picture has so many characters that are not
/// white space, and the ancestor's runs, taken in order, use them up. White
/// space is left out of the count because collapsing it is the one thing the
/// layout does to text that changes its length.
///
/// A picture looks at its ancestors alone, and never goes through the runs: a
/// table may have one in each of its rows. What the tree has no more, before the
/// element `gone` says, read until the place it says.
pub(crate) fn figure_orders(dom: &Dom, pages: &[LayoutPage], gone: (usize, u64)) -> Figures {
    let drawn = pages.iter().flat_map(|page| page.replaced.iter());
    let drawn = drawn.filter_map(|fragment| fragment.anchor);
    let pictures = crate::sort::set(drawn.filter(|at| (*at as usize) < dom.nodes.len()));
    if pictures.is_empty() {
        return Figures::default();
    }
    // One of white space alone says nothing of where a picture is: there is one on either
    // side of it that comes to as many characters.
    let mut runs: Vec<&TextRun> = pages
        .iter()
        .flat_map(|page| page.runs.iter())
        .filter(|run| !run.generated && run.anchor.is_some() && solid(&run.text) > 0)
        .collect();
    crate::sort::by_key(&mut runs, |run| run.order);

    // Of each element's own runs, in order: how many characters that are not white
    // space there are to the end of it, and where it reads.
    let mut own: BTreeMap<usize, Vec<(usize, u64)>> = BTreeMap::new();
    let mut last = vec![0u64; dom.nodes.len()];
    for run in &runs {
        let element = run.anchor.map_or(usize::MAX, |anchor| anchor as usize);
        let order = run.order as u64;
        let own = own.entry(element).or_default();
        let before = own.last().map_or(0, |(count, _)| *count);
        own.push((before + solid(&run.text), order));
        if let Some(last) = last.get_mut(element) {
            *last = order;
        }
    }
    let last = Greatest::of(&last);
    // How many such characters of the text that its parent has itself are before each
    // element.
    let mut before = vec![0usize; dom.nodes.len()];
    for node in &dom.nodes {
        let mut count = 0usize;
        for child in &node.children {
            match child {
                Child::Text(text) => count += solid(text),
                Child::Element(at) => {
                    if let Some(before) = before.get_mut(*at) {
                        *before = count;
                    }
                }
            }
        }
    }

    let mut out = BTreeMap::new();
    for anchor in pictures {
        let mut at = anchor as usize;
        // What is before the picture, from the last of it to the first: all that is
        // between two of its ancestors, and of what each of those has itself as much as
        // is before the one that the picture is in.
        let mut order = match at < gone.0 {
            true => 0,
            false => gone.1,
        };
        while let Some(parent) = dom.nodes.get(at).and_then(|node| node.parent) {
            order = order.max(last.within(parent + 1..at));
            let own = own.get(&parent).map_or(&[][..], Vec::as_slice);
            let count = own.partition_point(|(count, _)| *count <= before[at]);
            let own = count.checked_sub(1).and_then(|last| own.get(last));
            order = order.max(own.map_or(0, |(_, order)| *order));
            at = parent;
        }
        order = order.max(last.within(0..at));
        out.insert(anchor, order.saturating_mul(2).saturating_add(1));
    }
    let mut by_order: Vec<(u64, u32)> = out
        .iter()
        .map(|(anchor, order)| (*order, *anchor))
        .collect();
    crate::sort::ascending(&mut by_order);
    Figures {
        by_anchor: out,
        by_order,
    }
}

/// How many characters of `text` are not white space.
fn solid(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// The greatest of any run of some numbers, found in as many steps as the count of them
/// has digits.
struct Greatest {
    /// The numbers from the middle on, and before them the greater of each two.
    of: Vec<u64>,
}

impl Greatest {
    fn of(numbers: &[u64]) -> Greatest {
        let count = numbers.len();
        let mut of = vec![0; count];
        of.extend(numbers);
        for at in (1..count).rev() {
            of[at] = of[2 * at].max(of[2 * at + 1]);
        }
        Greatest { of }
    }

    /// The greatest of those at `range`, and 0 of none.
    fn within(&self, range: std::ops::Range<usize>) -> u64 {
        let count = self.of.len() / 2;
        let (mut from, mut to) = (range.start + count, range.end.min(count) + count);
        let mut greatest = 0;
        while from < to {
            if from % 2 == 1 {
                greatest = greatest.max(self.of[from]);
                from += 1;
            }
            if to % 2 == 1 {
                to -= 1;
                greatest = greatest.max(self.of[to]);
            }
            from /= 2;
            to /= 2;
        }
        greatest
    }
}

/// What [`register_roles`] registered of a content document's names.
#[derive(Default)]
pub(crate) struct Roles {
    /// The names [`Tagging::tag`] writes as themselves, role-mapped.
    pub named: BTreeSet<String>,
    /// The namespace its formulas' elements are written in.
    pub mathml: Option<NamespaceId>,
    /// The names a full role map refused.
    pub unmapped: BTreeSet<String>,
}

/// Registers a `/RoleMap` entry (14.7.3) for the name of each of `elements`,
/// what of a content document is [`written`], whose standard type is not its
/// own spelling, and returns the names it registered — the ones
/// [`Tagging::tag`] then writes as themselves — and those it could not,
/// because the document's role map was full (`DocumentBuilder::map_role` stops at the entries one dictionary
/// can carry to this engine's reader). Those are written as their standard
/// type, the way a refused standard name is, and are given back so the caller
/// can say so.
///
/// **The XHTML name is kept and its meaning stated**, rather than the name
/// thrown away: `<em>` is written `/S /em` and `<strong>` `/S /strong`, both
/// mapped to `/Span`, so a reader that knows only the standard set reads two
/// spans and one that wants the book's own vocabulary has it. A name that is
/// its standard type's spelling (`p`, `table`, `h1`) is written as the
/// standard type, since mapping `/p` to `/P` would say nothing a reader does
/// not already know. A name `DocumentBuilder::map_role` refuses — one that is
/// itself a standard type, which an element outside the XHTML namespace can
/// be — is written as its standard type too.
///
/// **MathML's names are in MathML's namespace** and not in this map: a
/// document that holds a formula registers the namespace, whose own role map
/// (ISO 32000-2 14.8.6.2) sends each name used to `/Span` of the PDF 1.7
/// namespace. PDF 2.0 asks for no such mapping of MathML; a reader that knows
/// the standard types and no other finds one.
pub(crate) fn register_roles(
    builder: &mut DocumentBuilder,
    dom: &Dom,
    elements: &BTreeSet<usize>,
) -> Roles {
    let mut out = BTreeSet::new();
    let mut unmapped: BTreeSet<String> = BTreeSet::new();
    let namespaces = dom.has_formula().then(|| {
        (
            builder.add_namespace(MATHML_NAMESPACE),
            builder.add_namespace(PDF_1_7_NAMESPACE),
        )
    });
    let (mathml, standard_namespace) = namespaces.unwrap_or_default();
    let mut mapped: BTreeSet<&str> = BTreeSet::new();
    for (at, node) in dom.nodes.iter().enumerate() {
        if let (true, Some(mathml), Some(standard)) = (node.is_mathml(), mathml, standard_namespace)
        {
            if mapped.insert(node.name.as_str())
                && !node.name.is_empty()
                && !builder.map_role_in(mathml, node.name.as_bytes(), b"Span", standard)
            {
                unmapped.insert(node.name.clone());
            }
            continue;
        }
        if !elements.contains(&at) || out.contains(&node.name) || unmapped.contains(&node.name) {
            continue;
        }
        let standard = structure_type(&node.name);
        if node.name.is_empty() || node.name.eq_ignore_ascii_case(standard) {
            continue;
        }
        if builder.map_role(node.name.as_bytes(), standard.as_bytes()) {
            out.insert(node.name.clone());
        } else if !is_standard_structure_type(node.name.as_bytes()) {
            // Every other refusal is ruled out here: the name is not a
            // standard type, it is always mapped to the same standard type,
            // and a standard type is never mapped onwards, so no loop. What
            // is left is a full map.
            unmapped.insert(node.name.clone());
        }
    }
    Roles {
        named: out,
        mathml,
        unmapped,
    }
}

/// ISO 32000 Table 333's standard structure type for an XHTML element — the
/// type its own name is role-mapped to where the two differ
/// ([`register_roles`]).
pub(crate) fn structure_type(name: &str) -> &'static str {
    match name {
        "p" => "P",
        "h1" => "H1",
        "h2" => "H2",
        "h3" => "H3",
        "h4" => "H4",
        "h5" => "H5",
        "h6" => "H6",
        "ul" | "ol" | "dl" => "L",
        "li" | "dt" | "dd" => "LI",
        "table" => "Table",
        "thead" => "THead",
        "tbody" => "TBody",
        "tfoot" => "TFoot",
        "tr" => "TR",
        "td" => "TD",
        "th" => "TH",
        "caption" | "figcaption" => "Caption",
        "blockquote" => "BlockQuote",
        "code" | "kbd" | "samp" | "var" | "pre" => "Code",
        // A subscript is text: `/Span`. It used to be `/Sub`, which is not
        // one of ISO 32000-1's types (`STANDARD_STRUCTURE_TYPES`) and was
        // written with no role map to say what it meant — a non-standard type
        // in a document claiming `/Marked true`.
        "sub" | "sup" => "Span",
        // A picture is a `/Figure` (14.8.4.5) and carries the description;
        // `<figure>` is the grouping around it and its caption, and as a
        // `/Figure` of its own it would be a figure with no `/Alt` wrapped
        // round one that has it — which every PDF/UA reading reports.
        "img" => "Figure",
        "figure" => "Div",
        "section" | "article" | "nav" | "aside" | "header" | "footer" | "main" => "Sect",
        // `<a>` is not here: one holding a link annotation is a `/Link`, and
        // [`Tagging::tag`] decides that, because it depends on whether this
        // build resolved its `href` and not on its name. One holding none is
        // a `/Span` like any other inline element — a bare `/Link` would claim
        // an association to assistive technology that is not in the file
        // (14.8.4.4.2).
        //
        // §14.8.4.2's two inline defaults. Anything block-level this build
        // does not name is a `/Div` and anything else is a `/Span`, which is
        // what a reader does with an unknown tag anyway — and is honest,
        // because the alternative is inventing a type from a class attribute.
        "div" | "body" | "html" | "form" | "fieldset" => "Div",
        // An `epub:switch` and the branch of it that is drawn say nothing of
        // what they hold, which stands where the switch does.
        "switch" | "case" | "default" => "NonStruct",
        // A control is drawn and no annotation is there for it: what it is, its
        // attributes say ([`field_of`]).
        "input" | "select" | "textarea" | "button" => "Form",
        _ => "Span",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::xhtml;
    use tinker_pdf_layout::Page;

    /// Where each picture reads as [`figure_orders`] says it, found by asking it of every
    /// run.
    fn asked_of_each(dom: &Dom, runs: &[TextRun], picture: usize) -> u64 {
        let mut before: BTreeMap<usize, usize> = BTreeMap::new();
        let mut child = picture;
        while let Some(parent) = dom.nodes[child].parent {
            let kids = dom.nodes[parent].children.iter();
            let kids = kids.take_while(|kid| **kid != Child::Element(child));
            let text = kids.map(|kid| match kid {
                Child::Text(text) => solid(text),
                Child::Element(_) => 0,
            });
            before.insert(parent, text.sum());
            child = parent;
        }
        let mut used: BTreeMap<usize, usize> = BTreeMap::new();
        let precedes = |run: &&TextRun| {
            let element = run.anchor.expect("each has one") as usize;
            match before.get(&element) {
                Some(budget) => {
                    let used = used.entry(element).or_insert(0);
                    *used += solid(&run.text);
                    *used <= *budget
                }
                None => element < picture,
            }
        };
        let runs = runs.iter().filter(|run| solid(&run.text) > 0);
        let last = runs.filter(precedes).map(|run| run.order).max();
        last.unwrap_or(0) as u64 * 2 + 1
    }

    /// **A picture reads after the text before it and before the text after it**, however
    /// deep it is and whatever is beside it: what its ancestors say of that is what every
    /// run says of it. A run for each word, so that the text beside a picture is some runs
    /// before it and some after it; some words are drawn in no run, as hidden ones are.
    #[test]
    fn a_picture_reads_where_every_run_says() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let mut seen = 0;
        for _ in 0..200 {
            let mut markup = String::from("<body>");
            let mut open = 0;
            for _ in 0..40 {
                match next(6) {
                    0 if open < 6 => {
                        markup.push_str("<div>");
                        open += 1;
                    }
                    1 if open > 0 => {
                        markup.push_str("</div>");
                        open -= 1;
                    }
                    2 | 3 => markup.push_str("<img/>"),
                    _ => markup.push_str(" word and\u{a0}another "),
                }
            }
            markup.push_str(&"</div>".repeat(open));
            markup.push_str("</body>");
            let limits = tinker_pdf_xml::Limits::default();
            let dom = xhtml::read(markup.as_bytes(), &limits).expect("it is well-formed");
            let (mut page, mut order) = (Page::default(), 0);
            let mut walk = vec![Child::Element(0)];
            let mut within = vec![0];
            while let Some(child) = walk.pop() {
                let around = within.pop().expect("one for each");
                match child {
                    Child::Text(text) => {
                        for word in text.split_whitespace() {
                            order += 1 + next(3) as usize;
                            let run = TextRun {
                                text: word.to_owned(),
                                anchor: Some(around),
                                order,
                                ..run()
                            };
                            if next(5) > 0 {
                                page.runs.push(run);
                            }
                        }
                    }
                    Child::Element(at) => {
                        let node = &dom.nodes[at];
                        let at = at as u32;
                        if node.name == "img" {
                            page.replaced.push(ReplacedFragment {
                                anchor: Some(at),
                                x: 0.0,
                                y: 0.0,
                                width: 1.0,
                                height: 1.0,
                            });
                        }
                        for child in node.children.iter().rev() {
                            walk.push(child.clone());
                            within.push(at);
                        }
                    }
                }
            }
            let runs = page.runs.clone();
            let found = figure_orders(&dom, std::slice::from_ref(&page), (0, 0));
            for (anchor, order) in &found.by_anchor {
                let expected = asked_of_each(&dom, &runs, *anchor as usize);
                assert_eq!(*order, expected, "{anchor} of {markup}");
            }
            assert_eq!(found.by_anchor.len(), page.replaced.len());
            seen += page.replaced.len();
        }
        assert!(seen > 1000, "{seen} pictures are too few to say so");
    }

    /// A run that says nothing of itself.
    fn run() -> TextRun {
        use tinker_pdf_css::property::{
            Color, FontKerning, FontOpticalSizing, FontStyle, FontVariant,
        };
        TextRun {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            text: String::new(),
            font_size: 12.0,
            families: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            variant: FontVariant::Normal,
            kerning: FontKerning::Auto,
            features: Vec::new(),
            variations: Vec::new(),
            optical_sizing: FontOpticalSizing::Auto,
            language: None,
            paragraph_rtl: Some(false),
            paragraph: 0,
            embeddings: Default::default(),
            bidi_level: None,
            bidi_gap: None,
            bidi_line_rtl: false,
            hyphenated: false,
            color: Color::BLACK,
            decorations: Default::default(),
            painted: true,
            rise: 0.0,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            justified: None,
            generated: false,
            anchor: None,
            order: 1,
            math: None,
        }
    }
}

//! A document with a table of any number of rows, laid out and written in parts
//! (`docs/design/layout-api.md`, *A table of any length*).
//!
//! What [`compose`](super::compose) lays out is there as a whole, and it is in memory until
//! the last page is written. The rows of a table may instead come one after the other,
//! and those that are on the pages that are done go. Each part of such a document is an
//! ordinary tree: all of it but the rows that are gone, those to come and, until the last
//! part, what is after the table. The cascade, the layout and the writer are those of any
//! document, and each goes on from what it left of the part before: the counters and the
//! selectors ([`Passed`]), where the pages end ([`Mark`]), and what the pages to come need
//! of those there are ([`Written`], [`Going`]).
//!
//! **What is kept does not grow with the rows**, but for what a file has of each itself:
//! where an element with an `id` is that is gone, and what a cell's is taken by.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use tinker_pdf_cos::build::{LayoutWritingMode, Scope, Target};
use tinker_pdf_cos::dest::DestKind;
use tinker_pdf_cos::DocumentBuilder;
use tinker_pdf_css::cascade::{cascade_from, StyleTree};
use tinker_pdf_css::font_face::FontFace;
use tinker_pdf_css::parser::Stylesheet;
use tinker_pdf_css::part::{Asks, Listed, Passed};
use tinker_pdf_css::selector::UiState;
use tinker_pdf_css::{Budget as CssBudget, Element as CssElement, Refusal as CssRefusal};
use tinker_pdf_layout::part::Part as LayoutPart;
use tinker_pdf_layout::part::{in_order, layout_part, Laid, Mark, NotInParts};
use tinker_pdf_layout::{
    BoxNode, Budget as LayoutBudget, Page as LayoutPage, Refusal as LayoutRefusal,
};

use super::ocf::Encryption;
use super::paint::{page_target, BookMetrics};
use super::tagging::{writing_modes, Directions};
use super::typeface::{self, FaceSet};
use super::xhtml::{Child, Dom, MarkupDefect, Node};
use super::{first_pages, ranked_face_defects, set_lines, shaping_built};
use super::{
    read, ArchiveWarning, BookCost, Chapter, Limits, Setting, Sheet, SpineDefect, Written,
};

/// What the elements of a document are numbered by: by their places in the tree, where all
/// of them are in it, and by those that they would have if they were, where the rows of a
/// table are gone.
///
/// So an element has one number in every part, and no two of them have one. What is after
/// the rows has its number from the first part on, which no row is ever given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Numbers {
    /// The first element of the rows, which is that of their first group.
    first: usize,
    /// The first after them.
    after: usize,
    /// How many are gone before the first group there is, and how many of its own.
    groups: u64,
    rows: u64,
}

/// The number of the first element after the rows.
const AFTER: u64 = 1 << 62;

impl Default for Numbers {
    fn default() -> Numbers {
        Numbers {
            first: usize::MAX,
            after: usize::MAX,
            groups: 0,
            rows: 0,
        }
    }
}

impl Numbers {
    /// Those in a tree with this `body`, where this many are `gone` before its first group
    /// and of its own.
    fn of_body(body: &Body, gone: [u64; 2]) -> Numbers {
        let Range { start, end } = body.elements();
        Numbers {
            first: start,
            after: end,
            groups: gone[0],
            rows: gone[1],
        }
    }

    pub(crate) fn of(&self, element: usize) -> u64 {
        let number = element as u64;
        if element < self.first {
            return number;
        }
        match element.checked_sub(self.after) {
            Some(past) => AFTER.saturating_add(past as u64),
            None if element == self.first => number.saturating_add(self.groups),
            None => number.saturating_add(self.groups).saturating_add(self.rows),
        }
    }

    /// That of the element that something on a page is of, and a number that no element
    /// has for what is of none.
    pub(crate) fn of_anchor(&self, anchor: u32) -> u64 {
        match anchor {
            u32::MAX => u64::MAX,
            anchor => self.of(anchor as usize),
        }
    }
}

/// How many elements something is of, each counted once however often it is met.
#[derive(Clone, Debug, Default)]
pub(super) struct Tally {
    /// How many of them are gone.
    gone: usize,
    /// The numbers of those that are not.
    here: BTreeSet<u64>,
}

impl Tally {
    pub fn add(&mut self, number: u64) {
        self.here.insert(number);
    }

    /// Has it be of these alone, of the elements that are not gone.
    pub fn set(&mut self, numbers: impl IntoIterator<Item = u64>) {
        self.here = crate::sort::set(numbers);
    }

    pub fn count(&self) -> usize {
        self.gone + self.here.len()
    }

    /// Notes that the elements with these numbers are gone.
    pub fn let_go(&mut self, numbers: &RangeInclusive<u64>) {
        let mut here = self.here.split_off(numbers.start());
        if let Some(past) = numbers.end().checked_add(1) {
            self.here.append(&mut here.split_off(&past));
        }
        self.gone += here.len();
    }
}

/// Where the rows of a table are in the tree of a part.
#[derive(Debug)]
pub(super) struct Body {
    table: usize,
    /// The element of each group of rows, and of each row.
    groups: Vec<usize>,
    rows: Vec<usize>,
    /// The first element after them.
    after: usize,
}

/// The elements in another, one below it.
fn within(dom: &Dom, element: usize) -> impl Iterator<Item = usize> + '_ {
    let children = dom.nodes.get(element).map(|node| node.children.iter());
    children
        .into_iter()
        .flatten()
        .filter_map(|child| match child {
            Child::Element(at) => Some(*at),
            Child::Text(_) => None,
        })
}

/// The first element after `element` that is not in it.
fn end_of(dom: &Dom, element: usize) -> usize {
    let mut at = Some(element);
    while let Some(node) = at.and_then(|at| dom.nodes.get(at)) {
        if let Some(next) = node.next {
            return next;
        }
        at = node.parent;
    }
    dom.nodes.len()
}

impl Body {
    fn of(dom: &Dom, table: usize) -> Body {
        let is = |name: &'static str| move |at: &usize| dom.nodes[*at].name == name;
        let groups: Vec<usize> = within(dom, table).filter(is("tbody")).collect();
        let rows = groups.iter().flat_map(|group| within(dom, *group));
        let after = match groups.last() {
            Some(last) => end_of(dom, *last),
            None => {
                let footer = within(dom, table).find(is("tfoot"));
                footer.unwrap_or_else(|| end_of(dom, table))
            }
        };
        Body {
            rows: rows.collect(),
            table,
            groups,
            after,
        }
    }

    /// All the elements of the rows and of their groups.
    fn elements(&self) -> Range<usize> {
        self.groups.first().copied().unwrap_or(self.after)..self.after
    }

    /// Which of the rows an element is in, if it is in one.
    fn row_of(&self, element: usize) -> Option<usize> {
        let is_group = self.groups.binary_search(&element).is_ok();
        let is_in_one = self.elements().contains(&element) && !is_group;
        let next = self.rows.partition_point(|row| *row <= element);
        next.checked_sub(1).filter(|_| is_in_one)
    }

    /// The group that a row is in.
    fn group_of(&self, row: usize) -> Option<usize> {
        let next = self.groups.partition_point(|group| *group < row);
        self.groups.get(next.checked_sub(1)?).copied()
    }
}

/// What a chapter is of a document that is written in parts.
#[derive(Debug)]
pub(super) struct Part {
    /// The pages that are done with it. One before them has what the tree has on earlier
    /// pages, and one after them what it has on later ones
    /// ([`tinker_pdf_layout::part::Laid::layout`]).
    pub whole: Range<usize>,
    pub numbers: Numbers,
    /// The page that the document begins on.
    first_page: usize,
    body: Body,
    /// The first row that the next part has, which the last has none for.
    next: Option<usize>,
    /// The end of the rows that something on those pages is in. They and what is before
    /// them are as they will be in the end.
    until: usize,
}

impl Part {
    /// Whether the element is as it will be in the end, and is written in its place among
    /// those of the whole document.
    pub fn is_certain(&self, element: usize) -> bool {
        self.next.is_none() || element < self.until
    }

    /// The elements that the next part does not have: the groups that are done, and the
    /// rows that are of the one that goes on. The last part leaves none, and all are gone.
    fn elements_gone(&self) -> [Range<usize>; 2] {
        let Some(next) = self.next else {
            return [0..usize::MAX, 0..0];
        };
        let first = self.body.elements().start;
        let open = self.body.group_of(next).unwrap_or(first);
        [first..open, open + 1..next]
    }

    /// Whether the element is among them.
    fn is_gone(&self, element: usize) -> bool {
        let gone = self.elements_gone();
        gone.iter().any(|gone| gone.contains(&element))
    }

    /// Their numbers.
    pub fn gone(&self) -> Vec<RangeInclusive<u64>> {
        if self.next.is_none() {
            return vec![0..=u64::MAX];
        }
        let gone = self.elements_gone().into_iter();
        let gone = gone.filter(|gone| !gone.is_empty());
        gone.map(|gone| self.numbers.of(gone.start)..=self.numbers.of(gone.end - 1))
            .collect()
    }

    /// How many groups of rows the next part does not have, and how many rows of the first
    /// that it has.
    fn done(&self) -> (usize, usize) {
        let [groups, rows] = self.elements_gone();
        let is_done = |group: &usize| *group < groups.end;
        let own = self.body.rows.iter().filter(|row| rows.contains(*row));
        (self.body.groups.partition_point(is_done), own.count())
    }

    /// How many are gone before the first group of rows of the next part, and how many of
    /// its own ([`Numbers`]).
    fn then(&self) -> [u64; 2] {
        let [groups, rows] = self.elements_gone().map(|gone| gone.len() as u64);
        let Numbers {
            groups: before,
            rows: own,
            ..
        } = self.numbers;
        match (self.next, groups) {
            (None, _) => [before, own],
            (Some(_), 0) => [before, own + rows],
            (Some(_), _) => [before + own + groups, rows],
        }
    }
}

/// The end of the last row of a tree that something on `pages` is of.
fn end_of_written(
    dom: &Dom,
    body: &Body,
    pictures: &read::Pictures,
    pages: Option<&[LayoutPage]>,
) -> usize {
    let on = pages.unwrap_or_default().iter().flat_map(|page| {
        let runs = page.runs.iter().map(|run| run.anchor);
        runs.chain(page.replaced.iter().map(|picture| picture.anchor))
    });
    let rows = on
        .flatten()
        .filter_map(|anchor| body.row_of(pictures.element_of(anchor) as usize));
    match rows.max() {
        Some(last) => end_of(dom, body.rows[last]),
        None => body.elements().start,
    }
}

/// Where an element with an `id` is.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// On this page of the document.
    On(u32),
    /// On one that is not there yet: a link to it goes to the place of this number.
    Ahead(u64),
}

/// What the pages of a document that is written in parts leave for those after them.
#[derive(Default)]
pub(super) struct Going {
    /// The table cells with an `id` ([`super::tagging::table_cells`]).
    pub cells: BTreeMap<String, u64>,
    /// The elements with one, and what links lead to that is of none so far.
    places: BTreeMap<String, Place>,
    /// How many places were linked to before it was known where they are.
    asked: u64,
    /// What the rows that are gone say of the direction of the table, and those of the
    /// group that goes on of that.
    directions: [Option<Directions>; 2],
    /// Where the last of their text is in the order that the document is read in.
    read: u64,
}

/// The directions that the elements of a part declare ([`super::tagging::writing_modes`]).
#[derive(Default)]
pub(super) struct Modes {
    pub decided: BTreeMap<usize, bool>,
    /// Of an element that may be given more, the one that all of it has so far.
    pub undecided: BTreeMap<usize, bool>,
}

/// What all of these say.
fn joined(directions: impl IntoIterator<Item = Directions>) -> Option<Directions> {
    let mut all = directions.into_iter();
    let first = all.next()?;
    Some(all.fold(first, |mut all, one| {
        all.join(one);
        all
    }))
}

impl Going {
    /// The directions that the elements of `part` declare, of which each has `said` what is
    /// in the tree of it. What is gone of the table and of its first group is added to that.
    pub fn modes(&self, dom: &Dom, part: &Part, said: &mut BTreeMap<usize, Directions>) -> Modes {
        let body = &part.body;
        let gone = [Some(body.table), body.groups.first().copied()];
        for (element, gone) in gone.into_iter().zip(self.directions) {
            if let (Some(element), Some(gone)) = (element, gone) {
                said.entry(element).or_insert(gone).join(gone);
            }
        }
        let mut modes = Modes {
            decided: writing_modes(said),
            ..Modes::default()
        };
        // Those that are not all there: what is in them that is certain, of the table what is
        // round its rows too, and what is gone.
        let open = [Some(body.table), body.groups.last().copied()];
        for open in open.into_iter().flatten().filter(|_| part.next.is_some()) {
            modes.decided.remove(&open);
            let from = body.rows.partition_point(|row| *row < open);
            let rows = body.rows[from..].iter().copied();
            let rows = rows.take_while(|row| *row < part.until);
            let others = within(dom, open).filter(|at| !body.elements().contains(at));
            let own = others.chain(rows).filter_map(|at| said.get(&at).copied());
            let gone = match open {
                _ if open == body.table => self.directions[0],
                _ if body.groups.len() == 1 => self.directions[1],
                _ => None,
            };
            let all = joined(gone.into_iter().chain(own));
            if let Some(rtl) = all.and_then(|all| all.one) {
                modes.undecided.insert(open, rtl);
            }
        }
        modes
    }

    /// The first element that rows are gone before of a chapter that is a `part`, and where
    /// the last text of those is read ([`super::tagging::figure_orders`]).
    pub fn gone_before(&self, part: Option<&Part>) -> (usize, u64) {
        let first = part.map(|part| part.body.elements().start);
        (first.unwrap_or_default(), self.read)
    }

    /// Ends the elements that are gone after `part`, once its `pages` are written: each has
    /// `said` what it had of its direction, and declares what `modes` has.
    pub fn let_go(
        &mut self,
        builder: &mut DocumentBuilder,
        part: &Part,
        pages: &[LayoutPage],
        said: &BTreeMap<usize, Directions>,
        modes: &Modes,
    ) {
        let body = &part.body;
        let ended = body.groups.iter().chain([&body.table]);
        for element in ended.filter(|element| part.is_gone(**element)) {
            // No page has said it where there was more of the element to come.
            if let Some(rtl) = modes.decided.get(element) {
                let mode = match rtl {
                    true => LayoutWritingMode::RlTb,
                    false => LayoutWritingMode::LrTb,
                };
                builder.state_writing_mode(part.numbers.of(*element), mode);
            }
        }
        for gone in part.gone() {
            builder.end_elements(gone);
        }
        let runs = pages.iter().flat_map(|page| &page.runs);
        let gone = runs.filter(|run| {
            let element = run.anchor.map(|anchor| anchor as usize);
            !run.generated && element.is_some_and(|element| part.is_gone(element))
        });
        let last = gone.map(|run| run.order as u64).max();
        self.read = self.read.max(last.unwrap_or_default());
        let [groups, rows] = part.elements_gone();
        if !groups.is_empty() {
            self.directions[1] = None;
        }
        for row in &body.rows {
            let is_gone = [
                groups.contains(row) || rows.contains(row),
                rows.contains(row),
            ];
            for (all, _) in self
                .directions
                .iter_mut()
                .zip(is_gone)
                .filter(|(_, gone)| *gone)
            {
                *all = joined(all.iter().chain(said.get(row)).copied());
            }
        }
    }

    /// Finds the elements of `part` with an `id`, whose pages are `pages`, on those. One
    /// with no text is on the first page of the document, as a place is that nothing has the
    /// `id` of; that is known of an element when it is gone, and of the others in the end.
    pub fn find_places(
        &mut self,
        builder: &mut DocumentBuilder,
        dom: &Dom,
        part: &Part,
        (first, pages): (usize, &[LayoutPage]),
    ) {
        let page = |index: usize| u32::try_from(index).unwrap_or(u32::MAX);
        let nowhere = page(part.first_page);
        let on = first_pages(dom, pages);
        let mut seen = BTreeSet::new();
        for (at, node) in dom.nodes.iter().enumerate() {
            // The first that has it is its element, and there may be rows to come before
            // what is after them.
            if part.next.is_some() && at >= part.body.after {
                break;
            }
            let id = node.id.as_deref().filter(|id| !id.is_empty());
            let Some(id) = id.filter(|id| seen.insert(*id)) else {
                continue;
            };
            let known = self.places.get(id).copied();
            if matches!(known, Some(Place::On(_))) {
                continue;
            }
            let on = on.get(at).copied().flatten();
            let on = on.map(|offset| page(first + offset as usize));
            let Some(on) = on.or_else(|| part.is_gone(at).then_some(nowhere)) else {
                continue;
            };
            if let Some(Place::Ahead(number)) = known {
                builder.put_place(number, on, DestKind::Fit);
            }
            self.places.insert(id.to_owned(), Place::On(on));
        }
        if part.next.is_none() {
            for place in self.places.values_mut() {
                if let Place::Ahead(number) = *place {
                    builder.put_place(number, nowhere, DestKind::Fit);
                    *place = Place::On(nowhere);
                }
            }
        }
    }

    /// What a link leads to that names the element with this `id`, or the document.
    pub fn place(&mut self, builder: &DocumentBuilder, part: &Part, id: Option<&str>) -> Target {
        let first = u32::try_from(part.first_page).unwrap_or(u32::MAX);
        let Some(id) = id else {
            return page_target(first);
        };
        match self.places.get(id) {
            Some(Place::On(page)) => page_target(*page),
            Some(Place::Ahead(number)) => builder.place_ahead(*number),
            None if part.next.is_none() => page_target(first),
            None => {
                let number = self.asked;
                self.asked += 1;
                self.places.insert(id.to_owned(), Place::Ahead(number));
                builder.place_ahead(number)
            }
        }
    }
}

/// An element of a part as the cascade asks for it.
struct Member<'a> {
    node: &'a Node,
    listed: Listed,
    passed: Option<&'a Passed>,
}

impl CssElement for Member<'_> {
    fn local_name(&self) -> &str {
        self.node.local_name()
    }

    fn id(&self) -> Option<&str> {
        CssElement::id(self.node)
    }

    fn classes(&self) -> &[String] {
        CssElement::classes(self.node)
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.node.attribute(name)
    }

    fn parent(&self) -> Option<usize> {
        CssElement::parent(self.node)
    }

    fn previous_sibling(&self) -> Option<usize> {
        self.node.previous_sibling()
    }

    fn next_sibling(&self) -> Option<usize> {
        self.node.next_sibling()
    }

    fn inline_style(&self) -> Option<&str> {
        self.node.inline_style()
    }

    fn presentational_hints(&self) -> Option<String> {
        self.node.presentational_hints()
    }

    fn user_agent(&self) -> &[&'static str] {
        CssElement::user_agent(self.node)
    }

    fn is_empty(&self) -> bool {
        CssElement::is_empty(self.node)
    }

    fn language(&self) -> Option<&str> {
        self.node.language()
    }

    fn direction(&self) -> Option<&str> {
        self.node.direction()
    }

    fn is_link(&self) -> bool {
        self.node.is_link()
    }

    fn ui_state(&self) -> UiState {
        self.node.ui_state()
    }

    fn listed(&self) -> Listed {
        self.listed
    }

    fn passed(&self) -> Option<&Passed> {
        self.passed
    }
}

/// The elements of a part, the first group of rows and the first row of which come after
/// those that are `gone`.
fn members<'a>(dom: &'a Dom, body: &Body, gone: [&'a Passed; 2]) -> Vec<Member<'a>> {
    let plain = dom.nodes.iter().map(|node| Member {
        node,
        listed: Listed::No,
        passed: None,
    });
    let mut all: Vec<Member<'a>> = plain.collect();
    all[body.table].listed = Listed::Followed;
    let lists = [
        (&body.groups, Listed::Settled),
        (&body.rows, Listed::Tentative),
    ];
    for ((list, listed), gone) in lists.into_iter().zip(gone) {
        for at in list {
            all[*at].listed = listed;
        }
        if let Some(first) = list.first() {
            all[*first].passed = Some(gone).filter(|gone| !gone.is_empty());
        }
    }
    all
}

/// Why a document is refused in parts, and which row of the tree it is about, where it is
/// about one.
#[derive(Debug)]
pub(crate) enum Refused {
    Styles(CssRefusal, Option<usize>),
    Layout(LayoutRefusal, Option<usize>),
}

impl Refused {
    /// What `refusal` is about in the tree with this `body`.
    fn styles(refusal: CssRefusal, body: &Body) -> Refused {
        let row = match refusal {
            CssRefusal::StillToCome { element, .. } => body.row_of(element),
            _ => None,
        };
        Refused::Styles(refusal, row)
    }

    fn layout(refusal: LayoutRefusal, body: &Body) -> Refused {
        let about = match refusal {
            LayoutRefusal::NotInParts(
                NotInParts::Row(about)
                | NotInParts::Columns { row: about, .. }
                | NotInParts::Positioned(about)
                | NotInParts::Height(about),
            ) => about,
            _ => None,
        };
        let row = about.and_then(|about| body.row_of(about as usize));
        Refused::Layout(refusal, row)
    }
}

/// A document with a table whose rows come one after the other, and whose pages go into a
/// builder as they are done.
pub(crate) struct Stream {
    limits: Limits,
    setting: Setting,
    /// The style sheets of the document's own head, which are after the caller's.
    own: Vec<Stylesheet>,
    faces: FaceSet,
    /// What of the sheets asks for elements that are gone.
    asks: Arc<Asks>,
    /// What is gone of the groups of rows, and of the rows of the first group there is.
    passed: [Passed; 2],
    /// How many elements those are ([`Numbers`]).
    gone: [u64; 2],
    /// Where the next page begins.
    mark: Option<Mark>,
    layout_budget: LayoutBudget,
    files: read::PictureFiles<Arc<str>>,
    /// The names and the numbers in the builder that are the document's own.
    scope: Scope,
    written: Written,
    /// How many elements of the next tree the last one had, and how many bytes of text.
    known: (usize, usize),
    /// The page of the builder that the document begins on, and how many it has.
    first_page: usize,
    pages: usize,
    /// What its trees have that is not as it was written.
    markup: Vec<MarkupDefect>,
    warnings: Vec<ArchiveWarning>,
    census: read::Census,
    met: super::Passed,
    cost: BookCost,
}

/// How many elements some of a tree are, and how many bytes the text in them has.
fn size_of(nodes: &[Node]) -> (usize, usize) {
    let children = nodes.iter().flat_map(|node| &node.children);
    let text = children.map(|child| match child {
        Child::Text(text) => text.len(),
        Child::Element(_) => 0,
    });
    (nodes.len(), text.sum())
}

impl Stream {
    /// Begins the document whose head is that of `dom`, on the next page of `builder`.
    ///
    /// # Errors
    /// The document refused as a whole one is whose caller's style sheet is
    /// ([`SpineDefect::NotStyled`]).
    pub(crate) fn begin<R: read::Resources + ?Sized>(
        resources: &mut R,
        builder: &mut DocumentBuilder,
        dom: &Dom,
        sheet: &Sheet<'_>,
        limits: &Limits,
    ) -> Result<Stream, SpineDefect> {
        let mut setting = Setting::of(resources, "", dom.base(), sheet, limits);
        if setting.given.is_none() {
            return Err(SpineDefect::NotStyled);
        }
        let own = read::author_sheets(
            resources,
            "",
            dom,
            limits,
            &limits.css,
            &mut setting.css_budget,
            &setting.media,
        );
        let mut warnings = Vec::new();
        if own.unresolved > 0 {
            warnings.push(ArchiveWarning::StylesheetUnresolved {
                item: String::new(),
                sheets: own.unresolved,
            });
        }
        if own.refused > 0 {
            warnings.push(ArchiveWarning::StylesheetRefused {
                item: String::new(),
                sheets: own.refused,
            });
        }
        let author = || setting.given.iter().chain(&own.sheets);
        let mut declared: Vec<FontFace> = Vec::new();
        for face in read::font_faces(author(), "") {
            if !declared.contains(&face) {
                declared.push(face);
            }
        }
        let faces = typeface::load(resources, &declared, None, &Encryption::default(), limits);
        for (family, defect, rules) in ranked_face_defects(faces.defects()) {
            warnings.push(ArchiveWarning::FontFace {
                family,
                defect,
                rules,
            });
        }
        let asks = Arc::new(Asks::of(&read::in_order(&setting.ua, author())));
        Ok(Stream {
            limits: *limits,
            faces,
            passed: [Passed::new(&asks), Passed::new(&asks)],
            asks,
            gone: [0; 2],
            mark: None,
            layout_budget: LayoutBudget::new(&limits.layout),
            files: read::PictureFiles::default(),
            scope: builder.scope(),
            written: Written::new(setting.frame.page, limits, None),
            known: (0, 0),
            first_page: builder.pages_there(),
            pages: 0,
            markup: Vec::new(),
            warnings,
            census: read::Census::of_sheets(author()),
            met: super::Passed::default(),
            cost: BookCost {
                spine_items: 1,
                css_tokens: setting.css_budget.tokens(),
                css_rules: setting.css_budget.rules(),
                css_declarations: setting.css_budget.declarations(),
                selector_matches: setting.css_budget.matches(),
                ..BookCost::default()
            },
            own: own.sheets,
            setting,
        })
    }

    /// Lays out the part whose tree is `dom`, in which `table` is the table, and writes the
    /// pages that are done into `builder`. Returns how many groups of the table's rows are
    /// done too, and how many rows of the next: the next tree is as this one without those,
    /// and with more rows after its last. Rows may come after those of a part that
    /// `goes_on`; the last one has what is after the table.
    ///
    /// # Errors
    /// [`Refused`]: no page of this part is written, and there is no next one.
    pub(crate) fn part<R: read::Resources + ?Sized>(
        &mut self,
        resources: &mut R,
        builder: &mut DocumentBuilder,
        dom: Dom,
        table: usize,
        goes_on: bool,
    ) -> Result<(usize, usize), Refused> {
        for defect in &dom.defects {
            if !self.markup.contains(defect) {
                self.markup.push(*defect);
            }
        }
        let body = Body::of(&dom, table);
        let before = (self.setting.css_budget, self.layout_budget);
        let size = size_of(&dom.nodes);
        let mut styles = self
            .styles(&dom, &body, goes_on)
            .map_err(|refusal| Refused::styles(refusal, &body))?;
        let limits = &self.limits;
        let pictures = read::pictures(resources, "", &dom, &styles, limits, &mut self.files);
        let tree = read::box_tree(&dom, &styles, &pictures);
        let laid = self
            .lay_out(&tree, &body, goes_on)
            .map_err(|refusal| Refused::layout(refusal, &body))?;
        let Laid {
            layout,
            whole,
            mark,
        } = laid;
        if goes_on && whole.is_empty() {
            self.end_part(before, size, (0, 0));
            return Ok((0, 0));
        }
        let mut pages = layout.pages;
        let next = mark.as_ref().map(|mark| mark.row() as usize);
        let part = Part {
            numbers: Numbers::of_body(&body, self.gone),
            until: match next {
                Some(_) => end_of_written(&dom, &body, &pictures, pages.get(whole.clone())),
                None => usize::MAX,
            },
            first_page: self.first_page,
            whole,
            body,
            next,
        };
        self.leave(&dom, &mut styles, &part)
            .map_err(|refusal| Refused::styles(refusal, &part.body))?;
        let gone = part.elements_gone();
        let gone = gone.map(|gone| size_of(dom.nodes.get(gone).unwrap_or_default()));
        self.end_part(before, size, (gone[0].0 + gone[1].0, gone[0].1 + gone[1].1));
        self.met.meet(layout.warnings);
        let bases = set_lines(
            &tree,
            &mut pages,
            &BookMetrics::with(&self.faces),
            &self.faces,
        );
        self.gone = part.then();
        self.mark = mark;
        let done = part.done();
        let chapter = Chapter {
            frame: self.setting.frame,
            fixed: false,
            paginated: true,
            name: String::new(),
            path: Some(String::new()),
            defect: None,
            reading: Some(read::Reading {
                dom,
                tree,
                styles,
                census: read::Census::default(),
                font_faces: Vec::new(),
                viewport: None,
                pictures,
                unresolved_sheets: 0,
                refused_sheets: 0,
            }),
            #[cfg(feature = "svg")]
            svg: None,
            pages,
            bases,
            first_page: self.first_page + self.pages,
            first_pages: OnceCell::new(),
            part: Some(part),
        };
        builder.within(&mut self.scope, |builder| {
            let chapters = std::slice::from_ref(&chapter);
            self.written
                .write(resources, builder, chapters, &self.faces);
        });
        self.scope.keep_fonts();
        self.pages += chapter.written().len();
        self.let_go_of_pictures(&chapter);
        if !goes_on && self.pages == 0 {
            // A document that nothing of is on a page has one, as a whole one does.
            let (width, height) = self.setting.frame.page;
            builder.add_page(width, height, |_| {});
            self.pages = 1;
        }
        Ok(done)
    }

    /// Lets go of the bytes of the pictures of a part that the document has, and of all
    /// there is of the others in rows that are gone.
    fn let_go_of_pictures(&mut self, chapter: &Chapter) {
        let (Some(reading), Some(part)) = (&chapter.reading, &chapter.part) else {
            return;
        };
        let mut gone: Vec<usize> = Vec::new();
        for picture in &reading.pictures.drawn {
            match self.written.has(picture) {
                true => self.files.let_go(picture),
                // One that is generated is a style's, and those are as many in any part.
                false if picture.anchor as usize == picture.element => gone.push(picture.element),
                false => {}
            }
        }
        gone.extend(reading.pictures.refused.iter().map(|(element, _)| *element));
        for element in gone.into_iter().filter(|element| part.is_gone(*element)) {
            if let Some(reference) = reading.dom.nodes[element].attr("src") {
                self.files.forget(reference);
            }
        }
    }

    /// The styles of a part: what they are in the whole document.
    fn styles(&mut self, dom: &Dom, body: &Body, goes_on: bool) -> Result<StyleTree, CssRefusal> {
        let author = self.setting.given.iter().chain(&self.own);
        let mut styles = cascade_from(
            &read::in_order(&self.setting.ua, author),
            &members(dom, body, self.passed.each_ref()),
            &self.limits.css,
            &mut self.setting.css_budget,
            &self.setting.initial,
        )?;
        if goes_on {
            // It is after the rows that are to come.
            for around in [dom.root, dom.body()].into_iter().flatten() {
                if let Some(generated) = styles.generated.get_mut(around) {
                    generated.after = None;
                }
            }
        }
        Ok(styles)
    }

    fn lay_out(
        &mut self,
        tree: &BoxNode,
        body: &Body,
        goes_on: bool,
    ) -> Result<Laid, LayoutRefusal> {
        let anchor = |element: usize| u32::try_from(element).unwrap_or(u32::MAX);
        let rows = body.elements();
        layout_part(
            tree,
            &BookMetrics::with(&self.faces),
            &self.setting.options,
            &self.limits.layout,
            &mut self.layout_budget,
            &LayoutPart {
                table: anchor(body.table),
                rows: anchor(rows.start)..anchor(rows.end),
                from: self.mark.as_ref(),
                goes_on,
            },
        )
    }

    /// Takes from the `styles` of a part what is to tell of its elements, those that are
    /// not in the next, and notes what the next asks of them ([`tinker_pdf_css::part`]).
    fn leave(&mut self, dom: &Dom, styles: &mut StyleTree, part: &Part) -> Result<(), CssRefusal> {
        for (element, report) in std::mem::take(&mut styles.listed) {
            if part.is_gone(element) {
                self.census.absorb(&read::Census::of(&report));
            }
        }
        let Some(next) = part.next else {
            self.census.absorb(&read::Census::of(&styles.report));
            return Ok(());
        };
        let known = self.passed.clone();
        let elements = members(dom, &part.body, known.each_ref());
        let budget = &mut self.setting.css_budget;
        let [groups, rows] = &mut self.passed;
        let [before, own] = part.elements_gone();
        let gone = part.body.groups.iter();
        let gone = gone.take_while(|group| before.contains(*group));
        let mut has_gone = false;
        for group in gone {
            groups.pass(&elements, styles, *group, budget)?;
            *rows = Passed::new(&self.asks);
            has_gone = true;
        }
        if has_gone {
            groups.goes_on_at(&elements, styles, before.end, budget)?;
        }
        for row in part.body.rows.iter().filter(|row| own.contains(*row)) {
            rows.pass(&elements, styles, *row, budget)?;
        }
        if !rows.is_empty() {
            rows.goes_on_at(&elements, styles, next, budget)?;
        }
        Ok(())
    }

    /// Ends the budgets of a part that began with `before`: its tree was of `size`, and the
    /// next one is without what of that is `gone`.
    fn end_part(
        &mut self,
        before: (CssBudget, LayoutBudget),
        size: (usize, usize),
        gone: (usize, usize),
    ) {
        let (was, now) = (&before.0, &mut self.setting.css_budget);
        self.cost.css_tokens += now.tokens() - was.tokens();
        self.cost.css_declarations += now.declarations() - was.declarations();
        self.cost.selector_matches += now.matches() - was.matches();
        let new = size.0.saturating_sub(self.known.0);
        now.end_part(was, new, size.0);
        let (was, now) = (&before.1, &mut self.layout_budget);
        self.cost.boxes += now.boxes() - was.boxes();
        self.cost.break_work += now.breaks() - was.breaks();
        self.cost.layout_work += now.layout() - was.layout();
        now.end_part(was, new, size.0, size.1.saturating_sub(self.known.1));
        self.known = (size.0 - gone.0, size.1 - gone.1);
    }

    /// How many pages there are, what was tolerated and what they cost, once the last part
    /// is written.
    pub(crate) fn report(mut self) -> (usize, Vec<ArchiveWarning>, BookCost) {
        in_order(&mut self.met.warnings);
        let markup = self
            .markup
            .into_iter()
            .map(|defect| ArchiveWarning::Markup {
                item: String::new(),
                defect,
            });
        let mut warnings: Vec<ArchiveWarning> = markup.collect();
        warnings.extend(self.warnings);
        self.written.tell(&self.census, &self.met, &mut warnings);
        let (shaping_plans, shaping_indexes) = shaping_built(&self.faces);
        let cost = BookCost {
            pages: self.pages,
            shaping_plans,
            shaping_indexes,
            ..self.cost
        };
        (self.pages, warnings, cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document with a table in it that has a header and a footer round these groups of
    /// rows, each row by the number of the cells that it has, and by its `id`.
    fn document(groups: &[Vec<(usize, String)>]) -> Dom {
        let group = |rows: &Vec<(usize, String)>| {
            let row = |(cells, id): &(usize, String)| {
                let cell = |at: usize| format!("<td id=\"{id}-{at}\">{at}</td>");
                let cells: String = (0..*cells).map(cell).collect();
                format!("<tr id=\"{id}\">{cells}</tr>")
            };
            let rows: String = rows.iter().map(row).collect();
            format!("<tbody>{rows}</tbody>")
        };
        let groups: String = groups.iter().map(group).collect();
        let markup = format!(
            "<body><p id=\"over\">over</p><table id=\"table\"><thead id=\"head\"><tr><th>h</th></tr>\
             </thead>{groups}<tfoot id=\"foot\"><tr><td>f</td></tr></tfoot></table>\
             <p id=\"under\">under</p></body>"
        );
        let limits = tinker_pdf_xml::Limits::DEFAULT;
        super::super::xhtml::read(markup.as_bytes(), &limits).expect("markup")
    }

    fn body(dom: &Dom) -> Body {
        let table = dom.nodes.iter().position(|node| node.name == "table");
        Body::of(dom, table.expect("a table"))
    }

    fn part(dom: &Dom, gone: [u64; 2], next: Option<usize>) -> Part {
        let body = body(dom);
        Part {
            whole: 0..0,
            numbers: Numbers::of_body(&body, gone),
            first_page: 0,
            until: next.unwrap_or(usize::MAX),
            body,
            next,
        }
    }

    /// **An element has one number in every part, and no other has it**, whichever rows are
    /// gone: groups with none, all but the last row of one, and all of it; and what is gone
    /// is told of once, by the numbers that it had.
    #[test]
    fn an_element_has_one_number_in_every_part() {
        // How many rows each group has, with one cell, two or none.
        let mut groups: Vec<Vec<(usize, String)>> = Vec::new();
        for (group, rows) in [3usize, 0, 1, 4, 0, 0, 2, 5].into_iter().enumerate() {
            let row = |row: usize| ((group + row) % 3, format!("row-{group}-{row}"));
            groups.push((0..rows).map(row).collect());
        }
        for step in 1..=5 {
            let mut left = groups.clone();
            let mut gone = [0; 2];
            let mut numbers: BTreeMap<String, u64> = BTreeMap::new();
            let mut told = BTreeSet::new();
            loop {
                let dom = document(&left);
                // The next has all but so many rows.
                let next = body(&dom).rows.get(step).copied();
                let part = part(&dom, gone, next);
                let mut here = BTreeSet::new();
                for (at, node) in dom.nodes.iter().enumerate() {
                    let number = part.numbers.of(at);
                    assert!(here.insert(number), "{number} twice in one part");
                    assert!(!told.contains(&number), "{number} is gone");
                    if let Some(id) = &node.id {
                        let known = numbers.entry(id.clone()).or_insert(number);
                        assert_eq!(*known, number, "{id}");
                    }
                }
                let gone_now = |at: &usize| part.is_gone(*at);
                let elements = (0..dom.nodes.len()).filter(gone_now);
                let elements: BTreeSet<u64> = elements.map(|at| part.numbers.of(at)).collect();
                let ranges = part.gone().into_iter();
                let listed: Vec<u64> = ranges.flat_map(|of| here.range(of).copied()).collect();
                assert!(listed.is_sorted_by(|one, next| one < next), "{listed:?}");
                assert_eq!(crate::sort::set(listed.iter().copied()), elements);
                told.extend(listed);
                if next.is_none() {
                    break;
                }
                let (whole, rows) = part.done();
                assert_eq!(left[..whole].concat().len() + rows, step);
                gone = part.then();
                left.drain(..whole);
                left[0].drain(..rows);
            }
            let rows = groups.concat();
            let cells: usize = rows.iter().map(|(cells, _)| cells).sum();
            // With the paragraphs, the table, its header and its footer.
            assert_eq!(numbers.len(), rows.len() + cells + 5, "at every {step}");
            let distinct: BTreeSet<u64> = numbers.values().copied().collect();
            assert_eq!(distinct.len(), numbers.len(), "at every {step}");
        }
    }

    /// **An element is counted once**, however many parts have it, and so is one that is
    /// gone; what may be otherwise in the end is as the last part has it.
    #[test]
    fn an_element_is_counted_once() {
        let mut tally = Tally::default();
        for number in [4, 9, 4, 5, u64::MAX, 9] {
            tally.add(number);
        }
        assert_eq!((tally.count(), tally.gone), (4, 0));
        tally.let_go(&(4..=8));
        assert_eq!((tally.count(), tally.gone), (4, 2));
        tally.add(9);
        assert_eq!(tally.count(), 4);
        // Those that are here are these.
        tally.set([10, 11, 10]);
        assert_eq!((tally.count(), tally.gone), (4, 2));
        tally.let_go(&(0..=3));
        assert_eq!((tally.count(), tally.gone), (4, 2));
        tally.add(u64::MAX);
        tally.let_go(&(11..=u64::MAX));
        assert_eq!((tally.count(), tally.gone), (5, 4));
        assert_eq!(tally.here, BTreeSet::from([10]));
    }

    /// Which row an element is in, and none for one round them.
    #[test]
    fn an_element_is_in_a_row_or_in_none() {
        let row = |cells: usize, id: &str| (cells, id.to_owned());
        let dom = document(&[vec![row(2, "a"), row(0, "b")], vec![], vec![row(1, "c")]]);
        let body = body(&dom);
        let at = |id: &str| {
            let of = dom
                .nodes
                .iter()
                .position(|node| node.id.as_deref() == Some(id));
            of.expect("it is there")
        };
        let rows = ["a", "a-0", "a-1", "b", "c", "c-0"].map(|id| body.row_of(at(id)));
        assert_eq!(rows, [0, 0, 0, 1, 2, 2].map(Some));
        for id in ["over", "table", "head", "foot", "under"] {
            assert_eq!(body.row_of(at(id)), None, "{id}");
        }
        for group in &body.groups {
            assert_eq!(body.row_of(*group), None);
        }
        assert_eq!(body.group_of(at("c")), Some(body.groups[2]));
        assert_eq!(body.group_of(at("b")), Some(body.groups[0]));
        // A table without rows has them before its footer.
        let none = document(&[]);
        let empty = Body::of(&none, at("table"));
        let foot = none
            .nodes
            .iter()
            .position(|node| node.id.as_deref() == Some("foot"));
        assert_eq!(Some(empty.elements()), foot.map(|foot| foot..foot));
    }
}

//! A document read from its structure tree (14.7, 14.8).
//!
//! The pages are read once each, into [`Drawn`], and then the tree is walked
//! once, whole: what an element holds is one block whichever pages draw it.
//! The walk meets the elements in the order [`StatedIndex`] numbers the
//! tables, their cells and every element in, and [`Places`] the sequences of
//! marked content and the texts elements state, so each is found by its number
//! ([`Walk::enter`]). Nothing is passed over: an element left out is walked for
//! what it claims all the same.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_cos::{ListAttributes, ObjRef};

use super::classify::{numbered, Numbering};
use super::links::{self, Links};
use super::marks::{self, Marks};
use super::text::{Atom, Composed, Composer, Drawn};
use super::{
    first_page, inferred, number_items, pictures, Export, ExportBlock, ExportCell, ExportImage,
    ExportItem, ExportWarning, Inline,
};
use crate::math::Formulas;
use crate::structure::{
    self, heading_level, Places, StructElement, StructKid, StructureTree, Within,
};
use crate::tables::StatedIndex;
use crate::{Document, Page};

/// Reads the pages `pages` of `document`, whose structure tree is `index`'s.
pub(super) fn read(document: &Document, index: &StatedIndex, pages: &Range<u32>) -> Export {
    let start = Within::FORMULAS;
    let places = index.tree().places(start);
    let says = Says::of(index.tree());
    let marked = says.marks;
    let mut sheets = Sheets::of(document, index.tree(), &places, says, pages);
    let mut walk = Walk {
        index,
        places: &places,
        left: std::mem::take(&mut sheets.drawn.at),
        drawn: &sheets.drawn,
        objects: sheets.objects,
        shown: BTreeSet::new(),
        sequences: &sheets.sequences,
        pages,
        marked,
        said: 0,
        linked: BTreeSet::new(),
        elements: 0,
        stated: 0,
        tables: 0,
        formulas: BTreeSet::new(),
        warnings: Vec::new(),
    };
    let mut flow = Flow::default();
    let context = Context {
        within: start,
        ..Context::default()
    };
    walk.kids(&index.tree().kids, context, &mut flow);
    walk.close(&mut flow);
    let mut out = Export {
        blocks: flow.blocks,
        warnings: sheets.warnings,
    };
    out.warnings.append(&mut walk.warnings);
    out.warnings.extend(sheets.drawn.unwritten(&walk.formulas));
    let linked = std::mem::take(&mut walk.linked);
    sheets.drawn.links.hold(&linked);
    // What the tree says nothing of is read below, its links too.
    let read = |page: u32| sheets.untagged.binary_search(&page).is_err();
    out.warnings.extend(sheets.drawn.links.warnings(read));

    let mut runs: Vec<Range<u32>> = Vec::new();
    for page in sheets.untagged {
        match runs.last_mut().filter(|run| run.end == page) {
            Some(run) => run.end += 1,
            None => runs.push(page..page.saturating_add(1)),
        }
    }
    if !runs.is_empty() {
        let mut untagged = inferred::read(document, &runs);
        out.warnings.append(&mut untagged.warnings);
        out.blocks = among(out.blocks, untagged.pages);
    }
    out
}

/// What a structure tree says of a document's text beside what each part of it is.
#[derive(Default)]
pub(crate) struct Says {
    /// Whether any element marks its text as strong or as emphasised.
    marks: bool,
    /// The annotations that `Link` elements hold beside what they are round. One held
    /// beside nothing says no more than that there is a link.
    linked: BTreeSet<ObjRef>,
}

impl Says {
    pub(crate) fn of(tree: &StructureTree) -> Says {
        let mut says = Says::default();
        says.read(&tree.kids);
        says
    }

    /// Reads the elements under `kids`, and says whether they hold any content.
    fn read(&mut self, kids: &[StructKid]) -> bool {
        let mut any = false;
        for kid in kids {
            any |= match kid {
                StructKid::Content { .. } => true,
                StructKid::Object(_) => false,
                StructKid::Element(element) => {
                    self.marks |= marks_of(element) != Marks::default();
                    let holds = self.read(&element.kids) || element.actual_text.is_some();
                    if holds && element.standard_type == "Link" {
                        self.linked.extend(links::objects(element));
                    }
                    holds
                }
            };
        }
        any
    }
}

/// What `element` marks the text it holds with, as one of ISO 32000-2's inline types
/// that say so.
fn marks_of(element: &StructElement) -> Marks {
    Marks {
        strong: element.standard_type == "Strong",
        emphasis: element.standard_type == "Em",
        link: None,
    }
}

/// `blocks` with those of the pages in `pages`, which it has nothing of, each
/// page's before the first block that starts on a later one.
fn among(blocks: Vec<ExportBlock>, mut pages: BTreeMap<u32, Vec<ExportBlock>>) -> Vec<ExportBlock> {
    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        if let Some(page) = first_page(&block) {
            let later = pages.split_off(&page);
            out.extend(std::mem::replace(&mut pages, later).into_values().flatten());
        }
        out.push(block);
    }
    out.extend(pages.into_values().flatten());
    out
}

/// The pages as they are read.
pub(crate) struct Sheets<'a> {
    places: &'a Places,
    formulas: Formulas<'a>,
    pub(crate) drawn: Drawn,
    pub(crate) objects: Objects,
    /// What the property lists of the sequences state of them, by their places.
    pub(crate) sequences: BTreeMap<u32, SequenceSays>,
    pub(crate) warnings: Vec<ExportWarning>,
    /// The pages nothing of which the tree claims, in order.
    untagged: Vec<u32>,
}

/// What the property list of a sequence states of it (14.9).
#[derive(Clone, Debug, Default)]
pub(crate) struct SequenceSays {
    /// What it shows (14.9.3).
    pub(crate) alt: Option<String>,
    /// What it is short for (14.9.5).
    pub(crate) expansion: Option<String>,
}

/// The drawings of each image XObject some element holds whole (14.7.4.3), by its
/// reference and their page.
#[derive(Default)]
pub(crate) struct Objects(BTreeMap<(ObjRef, u32), Vec<usize>>);

impl Objects {
    /// The drawings of the image XObject `reference` on `page`, or on any where that is
    /// `None`, but for those that were taken already.
    pub(crate) fn take(&mut self, reference: ObjRef, page: Option<u32>) -> Vec<usize> {
        match page {
            Some(page) => self.0.remove(&(reference, page)).unwrap_or_default(),
            None => {
                let pages = self.0.range((reference, 0)..=(reference, u32::MAX));
                let pages: Vec<(ObjRef, u32)> = pages.map(|(at, _)| *at).collect();
                let drawings = pages.iter().filter_map(|at| self.0.remove(at));
                drawings.flatten().collect()
            }
        }
    }

    /// The drawings that [`Objects::take`] would take.
    pub(crate) fn of(&self, reference: ObjRef, page: Option<u32>) -> Vec<usize> {
        let (first, last) = page.map_or((0, u32::MAX), |page| (page, page));
        let on = self.0.range((reference, first)..=(reference, last));
        on.flat_map(|(_, drawings)| drawings).copied().collect()
    }
}

impl<'a> Sheets<'a> {
    /// Reads the pages `pages` of `document`, whose structure tree is `tree`: that has
    /// `places`, and `says` this of the text.
    pub(crate) fn of(
        document: &Document,
        tree: &'a StructureTree,
        places: &'a Places,
        says: Says,
        pages: &Range<u32>,
    ) -> Sheets<'a> {
        let mut sheets = Sheets {
            places,
            formulas: Formulas::of(Some(tree)),
            drawn: Drawn::with(Links::of(says.linked)),
            objects: Objects::default(),
            sequences: BTreeMap::new(),
            warnings: Vec::new(),
            untagged: Vec::new(),
        };
        for number in pages.clone() {
            if let Some(page) = document.page(number) {
                sheets.read(&page);
            }
        }
        sheets.drawn.state(&places.stated, pages);
        sheets
    }

    fn read(&mut self, page: &Page) {
        let number = page.index();
        let text = page.text();
        let listed = page.images_undecoded();
        self.drawn.turn(page);
        let lines = || text.blocks().iter().flat_map(|block| &block.lines);
        let chars = || lines().flat_map(|line| &line.chars);
        let sequences = listed.iter().flat_map(|image| &image.sequences).flatten();
        let alone = structure::streams_alone(
            chars()
                .filter_map(|c| Some((c.mcid?, c.stream)))
                .chain(sequences.map(|(stream, mcid)| (*mcid, *stream))),
        );

        // The images first: one a sequence draws stands before the sequence's
        // characters.
        let (mut images, mut images_unclaimed) = (0usize, 0usize);
        for picture in pictures(number, &listed) {
            let place = picture
                .sequence
                .and_then(|(stream, mcid)| self.places.of(number, stream, mcid, &alone));
            let whole = picture.reference;
            let whole = whole.filter(|reference| self.places.objects.contains(reference));
            if place.is_none() && whole.is_none() {
                images_unclaimed += usize::from(!picture.cell);
                continue;
            }
            images += 1;
            let drawing = self.drawn.image(picture.at, picture.matrix);
            if let Some(place) = place {
                let atoms = self.drawn.at.entry(place.at).or_default();
                atoms.push(Atom::Image(drawing));
            }
            if let Some(reference) = whole {
                let whole = self.objects.0.entry((reference, number));
                whole.or_default().push(drawing);
            }
        }

        let mut zones = Vec::new();
        for (zone, glyphs) in self.formulas.on(page, &text) {
            if zone.tree.is_none() {
                self.warnings
                    .push(ExportWarning::FormulaUnread { page: number });
                continue;
            }
            zones.push((zone, glyphs));
        }
        let mut reader = self.drawn.page(number, zones);
        let of = |stream: u64, mcid: u32| self.places.of(number, stream, mcid, &alone);
        reader.match_formulas(chars(), |c| of(c.stream, c.mcid?));
        for lines in text.blocks() {
            let block = reader.block();
            for line in &lines.lines {
                reader.line(block, line, &mut |c| of(c.stream, c.mcid?));
            }
        }
        for ((stream, mcid), props) in &text.mcid_props {
            let Some(place) = of(*stream, *mcid) else {
                continue;
            };
            if props.alt.is_some() || props.expansion.is_some() {
                let says = self.sequences.entry(place.at);
                says.or_insert_with(|| SequenceSays {
                    alt: props.alt.clone(),
                    expansion: props.expansion.clone(),
                });
            }
            let Some(stated) = props
                .actual_text
                .as_ref()
                .filter(|_| place.stated.is_none())
            else {
                continue;
            };
            let reads = |c: &tinker_pdf_content::TextChar| {
                (c.stream, c.mcid) == (*stream, Some(*mcid)) && !c.text.is_empty()
            };
            if !chars().any(reads) {
                reader.stated(place, stated);
            }
        }
        let read = reader.finish();

        let owners = self.places.owners(number);
        for (owner, text) in page.owned_appearance_texts(&owners) {
            let mut reader = self.drawn.page(number, Vec::new());
            for lines in text.blocks() {
                let block = reader.block();
                for line in &lines.lines {
                    reader.line(block, line, &mut |c| {
                        self.places.of_owned(number, owner, c.stream, c.mcid?)
                    });
                }
            }
            // The rest of an appearance's text is the annotation's, not the
            // page's.
            reader.finish();
        }

        if read.placed + images > 0 {
            if read.nowhere + images_unclaimed > 0 {
                self.warnings.push(ExportWarning::Unclaimed {
                    page: number,
                    characters: read.nowhere,
                    images: images_unclaimed,
                });
            }
        } else if read.nowhere + images_unclaimed > 0 {
            self.warnings.push(ExportWarning::Untagged { page: number });
            self.untagged.push(number);
        }
    }
}

/// What an element is to the export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// It groups the blocks it holds (14.8.4.2).
    Group,
    /// It holds what its parent does.
    Through,
    /// A block of text.
    Block,
    /// A heading of this level.
    Heading(u8),
    /// A part of a text, or a text by itself where it stands in none.
    Inline,
    /// A text that stands in another and is no part of it.
    Note,
    List,
    Item,
    Label,
    Table,
    /// A row of a table, or a group of rows.
    Rows,
    Caption,
    Figure,
    Formula,
    /// It is no part of the document's text: an artifact, or what its producer
    /// keeps to itself (ISO 32000-2 14.8.4.7.3 and 14.8.4.8.3).
    LeftOut,
    /// A type of the producer's own that nothing maps: a block among blocks,
    /// and a part of a text in one.
    Unknown,
}

impl Class {
    /// What an element of the standard type `kind` is, `sects` `Sect` elements
    /// enclosing it.
    pub(crate) fn of(kind: &str, sects: u8) -> Class {
        match kind {
            "Document" | "DocumentFragment" | "Part" | "Art" | "Sect" | "Div" | "BlockQuote"
            | "Index" | "TOC" | "Aside" => Class::Group,
            "NonStruct" => Class::Through,
            "P" | "Title" | "TOCI" | "LBody" | "TH" | "TD" => Class::Block,
            // 14.8.4.3.2: the head of the division that holds it.
            "H" => Class::Heading(sects.saturating_add(1).min(6)),
            "Span" | "Quote" | "Reference" | "BibEntry" | "Code" | "Link" | "Annot" | "Form"
            | "Ruby" | "RB" | "RT" | "RP" | "Warichu" | "WT" | "WP" | "Em" | "Strong" | "Sub" => {
                Class::Inline
            }
            "Note" | "FENote" => Class::Note,
            "L" => Class::List,
            "LI" => Class::Item,
            "Lbl" => Class::Label,
            "Table" => Class::Table,
            "TR" | "THead" | "TBody" | "TFoot" => Class::Rows,
            "Caption" => Class::Caption,
            "Figure" => Class::Figure,
            "Formula" => Class::Formula,
            "Artifact" | "Private" => Class::LeftOut,
            other => match heading_level(other.as_bytes()) {
                Some(level) => Class::Heading(level.clamp(1, 6)),
                None => Class::Unknown,
            },
        }
    }
}

/// What text that no block of its own holds is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    /// A paragraph for each block of lines the page has it in.
    #[default]
    Loose,
    /// One paragraph.
    Paragraph,
    /// A heading of this level.
    Heading(u8),
}

/// Where the walk is.
#[derive(Clone, Copy, Debug, Default)]
struct Context {
    /// How many `Sect` elements enclose it.
    sects: u8,
    text: Kind,
    /// Whether an element's stated text says what is here, or a formula does.
    within: Within,
    /// Whether what is here is no part of the document's text.
    left_out: bool,
    /// The page of the element that holds it, where that names one.
    page: Option<u32>,
    /// What the elements round it mark it with.
    marks: Marks,
}

/// Blocks as they are read, and the text that has yet to end.
#[derive(Default)]
struct Flow {
    blocks: Vec<ExportBlock>,
    open: Option<(Kind, Composer)>,
    /// What stands in that text and is no part of it, which comes after it.
    after: Vec<ExportBlock>,
    /// In a figure, the drawings of images it claims and the text a property
    /// list states for one: they are the figure's and no part of a text.
    figure: Option<Claimed>,
}

impl Flow {
    /// The text being read, or a new one, which is a `kind`.
    fn text(&mut self, kind: Kind) -> &mut Composer {
        let (_, text) = self.open.get_or_insert_with(|| (kind, Composer::default()));
        text
    }
}

/// What a figure claims, as its elements are read.
#[derive(Default)]
struct Claimed {
    drawings: Vec<usize>,
    alt: Option<String>,
}

/// What [`Walk::enter`] found of an element.
struct Entered {
    /// A table's place among the tables.
    table: Option<usize>,
    /// What an element's stated text says, on the glyphs it replaces.
    said: Vec<Atom>,
    /// Whether the text an element round it states replaces it.
    replaced: bool,
    /// Where the walk of its kids is.
    inside: Context,
}

struct Walk<'a> {
    index: &'a StatedIndex,
    places: &'a Places,
    drawn: &'a Drawn,
    /// The images no element has claimed whole yet ([`Sheets::objects`]).
    objects: Objects,
    /// The drawings of images some element has, in [`Drawn::images`].
    shown: BTreeSet<usize>,
    sequences: &'a BTreeMap<u32, SequenceSays>,
    pages: &'a Range<u32>,
    /// Whether the tree marks any text: one that marks none says nothing of what is
    /// drawn as marked.
    marked: bool,
    /// How many pieces and images the export has so far, and the annotations of the
    /// `Link` elements that hold any of them.
    said: usize,
    linked: BTreeSet<ObjRef>,
    /// What no element has claimed yet, by its place.
    left: BTreeMap<u32, Vec<Atom>>,
    /// How many elements, stated texts and tables the walk has met.
    elements: u32,
    stated: usize,
    tables: usize,
    /// The formulas written, in [`Drawn::formulas`].
    formulas: BTreeSet<usize>,
    warnings: Vec<ExportWarning>,
}

impl Walk<'_> {
    /// Counts `element`, and says what its kids are walked with. Every element
    /// is entered once, in the tree's order.
    fn enter(&mut self, element: &StructElement, context: Context) -> Entered {
        self.elements = self.elements.saturating_add(1);
        let table = (element.standard_type == "Table").then_some(self.tables);
        self.tables += usize::from(table.is_some());
        let link = (element.standard_type == "Link")
            .then(|| self.drawn.links.of_element(element))
            .flatten();
        let own = Marks {
            link,
            ..marks_of(element)
        };
        let within = context.within.of(element);
        let mut inside = Context {
            within: within.inside(element),
            page: element.page.or(context.page),
            marks: context.marks.with(own),
            ..context
        };
        let mut said = Vec::new();
        if element.actual_text.is_some() && !within.stated {
            let at = self.places.stated.get(self.stated).map(|stated| stated.at);
            said = at.and_then(|at| self.left.remove(&at)).unwrap_or_default();
            self.stated += 1;
        }
        inside.sects = inside
            .sects
            .saturating_add(u8::from(element.standard_type == "Sect"));
        Entered {
            table,
            said,
            replaced: within.stated,
            inside,
        }
    }

    fn kids(&mut self, kids: &[StructKid], context: Context, flow: &mut Flow) {
        for kid in kids {
            match kid {
                StructKid::Element(element) => self.element(element, context, flow),
                StructKid::Content { .. } => self.content(kid, context, flow),
                StructKid::Object(reference) => {
                    let drawings = self.object(*reference, context.page);
                    self.show(&drawings, context, flow);
                }
            }
        }
    }

    /// The drawings of the image XObject `reference`, which an element holds
    /// as a whole object (14.7.4.3): those on the element's page.
    fn object(&mut self, reference: ObjRef, page: Option<u32>) -> Vec<usize> {
        self.objects.take(reference, page.or(self.places.unpaged()))
    }

    /// Shows the image `drawings` are the drawings of, but for those some
    /// element has already: as the figure's, or by itself where it is in none.
    fn show(&mut self, drawings: &[usize], context: Context, flow: &mut Flow) {
        let new = drawings.iter().copied().filter(|at| self.shown.insert(*at));
        let new: Vec<usize> = new.collect();
        if new.is_empty() || context.left_out {
            return;
        }
        self.said += new.len();
        match &mut flow.figure {
            Some(figure) => figure.drawings.extend(new),
            None => self.image(None, &new, None, context, flow),
        }
    }

    /// What the content reference `kid` claims, which nothing else does.
    fn take(&mut self, kid: &StructKid, flow: &mut Flow) -> Vec<Atom> {
        let Some(place) = self.places.at(kid) else {
            return Vec::new();
        };
        if let Some(figure) = &mut flow.figure {
            if figure.alt.is_none() {
                figure.alt = self
                    .sequences
                    .get(&place.at)
                    .and_then(|own| own.alt.clone());
            }
        }
        self.left.remove(&place.at).unwrap_or_default()
    }

    fn content(&mut self, kid: &StructKid, context: Context, flow: &mut Flow) {
        let atoms = self.take(kid, flow);
        self.say(&atoms, context, flow);
    }

    /// Adds `atoms` to the text at `context`.
    fn say(&mut self, atoms: &[Atom], context: Context, flow: &mut Flow) {
        if context.left_out {
            // A formula left out is not one that could not be written.
            let pieces = atoms.iter().filter_map(|atom| match atom {
                Atom::Piece(at) => self.drawn.formula_of(*at),
                Atom::Image(_) => None,
            });
            self.formulas.extend(pieces.map(|(number, _)| number));
            return;
        }
        for atom in atoms {
            match *atom {
                Atom::Piece(at) => {
                    let Some(piece) = self.drawn.pieces.get(at) else {
                        continue;
                    };
                    let block = flow.open.as_ref().and_then(|(_, text)| text.block);
                    if context.text == Kind::Loose && block != Some(piece.block) {
                        self.close(flow);
                    }
                    let drawn = self.drawn.drawn_as(at);
                    let marks = Marks {
                        link: context.marks.link.or(drawn.link),
                        ..if self.marked { context.marks } else { drawn }
                    };
                    self.said += 1;
                    flow.text(context.text).piece(self.drawn, at, marks);
                }
                Atom::Image(at) => self.show(&[at], context, flow),
            }
        }
    }

    /// Adds an image: to the text it stands in, or as a block where it stands
    /// in none.
    fn image(
        &mut self,
        alt: Option<String>,
        drawings: &[usize],
        page: Option<u32>,
        context: Context,
        flow: &mut Flow,
    ) {
        let placed = || drawings.iter().filter_map(|at| self.drawn.images.get(*at));
        let image = ExportImage {
            alt,
            placements: placed().map(|image| image.at).collect(),
        };
        let link = context.marks.link;
        let link = link.or_else(|| placed().find_map(|image| image.link));
        if context.text != Kind::Loose {
            flow.text(context.text).image(image, drawings, link);
            return;
        }
        self.close(flow);
        let mut alone = Composer::default();
        alone.image(image, drawings, link);
        if let Some(mut text) = alone.finish(self.drawn, false) {
            text.provenance.page = text.provenance.page.or(page);
            flow.blocks.push(text.block());
        }
    }

    /// Ends the text being read, as the block it is, with what stood in it
    /// after it.
    fn close(&mut self, flow: &mut Flow) {
        if let Some((kind, text)) = flow.open.take() {
            if let Some(text) = text.finish(self.drawn, false) {
                flow.blocks.push(self.block(kind, text));
            }
        }
        flow.blocks.append(&mut flow.after);
    }

    /// A text that has ended as the block it is.
    fn block(&mut self, kind: Kind, text: Composed) -> ExportBlock {
        self.formulas.extend(&text.formulas);
        match kind {
            Kind::Heading(level) => ExportBlock::Heading {
                level,
                content: if self.marked {
                    text.content
                } else {
                    marks::not_strong(text.content)
                },
                provenance: text.provenance,
            },
            Kind::Loose | Kind::Paragraph => text.block(),
        }
    }

    fn element(&mut self, element: &StructElement, context: Context, flow: &mut Flow) {
        let class = Class::of(&element.standard_type, context.sects);
        let before = self.said;
        let entered = self.enter(element, context);
        self.entered(element, class, entered, context, flow);
        if self.said > before && element.standard_type == "Link" {
            self.linked.extend(links::objects(element));
        }
    }

    fn entered(
        &mut self,
        element: &StructElement,
        class: Class,
        entered: Entered,
        context: Context,
        flow: &mut Flow,
    ) {
        let inside = entered.inside;
        if entered.replaced || context.left_out {
            self.kids(&element.kids, inside, flow);
            return;
        }
        let one = Context {
            text: Kind::Paragraph,
            ..inside
        };
        match (class, context.text) {
            (Class::LeftOut, _) => {
                let inside = Context {
                    left_out: true,
                    ..inside
                };
                self.kids(&element.kids, inside, flow);
            }
            (Class::Table, _) if entered.said.is_empty() => {
                self.table(element, &entered, flow);
            }
            (Class::List, _) if entered.said.is_empty() => self.list(element, &entered, flow),
            (Class::Figure, _) => self.figure(element, &entered, context, flow),
            (Class::Formula, _) if !self.holds_text(element, &entered.said) => {
                self.figure(element, &entered, context, flow);
            }
            // A heading's text is one whatever its parts are.
            (Class::Block | Class::Group | Class::Unknown, Kind::Heading(_))
            | (Class::Heading(_) | Class::Rows | Class::Item | Class::Caption, Kind::Heading(_)) => {
                if let Some((_, text)) = &mut flow.open {
                    text.apart();
                }
                self.whole(element, &entered, inside, flow);
                if let Some((_, text)) = &mut flow.open {
                    text.apart();
                }
            }
            (Class::Note, Kind::Paragraph | Kind::Heading(_)) => {
                let mut note = Flow::default();
                let one = Context {
                    marks: marks_of(element),
                    ..one
                };
                self.whole(element, &entered, one, &mut note);
                self.close(&mut note);
                flow.after.append(&mut note.blocks);
            }
            (Class::Group | Class::Rows, _) if entered.said.is_empty() => {
                self.close(flow);
                let inside = Context {
                    text: Kind::Loose,
                    ..inside
                };
                self.whole(element, &entered, inside, flow);
                self.close(flow);
            }
            (Class::Heading(level), _) => {
                self.close(flow);
                let inside = Context {
                    text: Kind::Heading(level),
                    ..inside
                };
                self.whole(element, &entered, inside, flow);
                self.close(flow);
            }
            (Class::Inline | Class::Label | Class::Through, _)
            | (Class::Unknown | Class::Formula, Kind::Paragraph | Kind::Heading(_)) => {
                self.whole(element, &entered, inside, flow);
            }
            _ => {
                self.close(flow);
                self.whole(element, &entered, one, flow);
                self.close(flow);
            }
        }
    }

    /// Adds what `element` says: its stated text, or what its kids hold.
    fn whole(
        &mut self,
        element: &StructElement,
        entered: &Entered,
        inside: Context,
        flow: &mut Flow,
    ) {
        self.say(&entered.said, inside, flow);
        self.kids(&element.kids, inside, flow);
    }

    /// Whether what `element` holds, or `said`, which its stated text says, is
    /// text on these pages, rather than drawn some other way.
    fn holds_text(&self, element: &StructElement, said: &[Atom]) -> bool {
        let text = |atoms: &[Atom]| atoms.iter().any(|atom| matches!(atom, Atom::Piece(_)));
        text(said)
            || element.kids.iter().any(|kid| match kid {
                StructKid::Element(inner) => self.holds_text(inner, &[]),
                StructKid::Content { .. } => {
                    let atoms = self
                        .places
                        .at(kid)
                        .and_then(|place| self.left.get(&place.at));
                    atoms.is_some_and(|atoms| text(atoms))
                }
                StructKid::Object(_) => false,
            })
    }

    /// A figure is an image, with its text and its caption after it.
    fn figure(
        &mut self,
        element: &StructElement,
        entered: &Entered,
        context: Context,
        flow: &mut Flow,
    ) {
        let mut own = Flow {
            figure: Some(Claimed::default()),
            ..Flow::default()
        };
        let inside = Context {
            text: Kind::Loose,
            marks: Marks::default(),
            ..entered.inside
        };
        // What a stated text says of it describes it, and is no text of its.
        for atom in &entered.said {
            if let Atom::Image(at) = atom {
                self.show(&[*at], inside, &mut own);
            }
        }
        self.kids(&element.kids, inside, &mut own);
        self.close(&mut own);
        let claimed = own.figure.take().unwrap_or_default();
        let page = first_content(element, self.places)
            .or(inside.page)
            .filter(|page| self.pages.contains(page));
        if !claimed.drawings.is_empty() || page.is_some() {
            if let Some(page) = page.filter(|_| claimed.drawings.is_empty()) {
                self.warnings.push(ExportWarning::FigureUnplaced { page });
            }
            let alt = element.alt.clone().or(claimed.alt);
            let alt = alt.or_else(|| element.actual_text.clone());
            self.image(alt, &claimed.drawings, page, context, flow);
        }
        if context.text == Kind::Loose {
            flow.blocks.append(&mut own.blocks);
        } else {
            flow.after.append(&mut own.blocks);
        }
    }

    fn list(&mut self, element: &StructElement, entered: &Entered, flow: &mut Flow) {
        self.close(flow);
        let mut list = Items::default();
        let inside = Context {
            text: Kind::Paragraph,
            ..entered.inside
        };
        self.items(&element.kids, inside, &mut list);
        self.close(&mut list.stray);
        list.settle();
        let (ordered, start) = list.number(element.list);
        flow.blocks.append(&mut list.before);
        if !list.items.is_empty() {
            flow.blocks.push(ExportBlock::List {
                ordered,
                start,
                items: list.items,
                inferred: false,
            });
        }
        flow.blocks.append(&mut list.after);
    }

    /// Reads the kids of a list, or of what groups some of its items.
    fn items(&mut self, kids: &[StructKid], inside: Context, list: &mut Items) {
        for kid in kids {
            let StructKid::Element(element) = kid else {
                self.kids(std::slice::from_ref(kid), inside, &mut list.stray);
                continue;
            };
            self.close(&mut list.stray);
            list.settle();
            let class = Class::of(&element.standard_type, inside.sects);
            match class {
                Class::Item => {
                    let entered = self.enter(element, inside);
                    self.item(element, &entered, list);
                }
                Class::Group | Class::Through if element.actual_text.is_none() => {
                    let entered = self.enter(element, inside);
                    self.items(&element.kids, entered.inside, list);
                }
                // A list nested in no item is of the item before it.
                Class::List | Class::LeftOut => self.element(element, inside, &mut list.stray),
                Class::Caption => {
                    let mut own = Flow::default();
                    self.element(element, inside, &mut own);
                    self.close(&mut own);
                    let beside = if list.items.is_empty() {
                        &mut list.before
                    } else {
                        &mut list.after
                    };
                    beside.append(&mut own.blocks);
                }
                // Any other is an item nothing says is one.
                _ => {
                    let mut own = Flow::default();
                    self.element(element, inside, &mut own);
                    self.close(&mut own);
                    list.push(
                        ExportItem {
                            blocks: own.blocks,
                            ..ExportItem::default()
                        },
                        None,
                    );
                }
            }
        }
    }

    fn item(&mut self, element: &StructElement, entered: &Entered, list: &mut Items) {
        let mut flow = Flow::default();
        let mut label = String::new();
        self.say(&entered.said, entered.inside, &mut flow);
        for kid in &element.kids {
            match kid {
                StructKid::Element(inner)
                    if inner.standard_type == "Lbl" && !entered.inside.within.stated =>
                {
                    let mut own = Flow::default();
                    self.element(inner, entered.inside, &mut own);
                    let text = own
                        .open
                        .and_then(|(_, text)| text.finish(self.drawn, false));
                    let text = text.map(|text| plain(&text.content).trim().to_string());
                    if let Some(text) = text.filter(|text| !text.is_empty()) {
                        if !label.is_empty() {
                            label.push(' ');
                        }
                        label.push_str(&text);
                    }
                }
                kid => self.kids(std::slice::from_ref(kid), entered.inside, &mut flow),
            }
        }
        self.close(&mut flow);
        let item = ExportItem {
            label: (!label.is_empty()).then_some(label),
            value: None,
            blocks: flow.blocks,
        };
        list.push(item, element.list.and_then(|list| list.value));
    }

    fn table(&mut self, element: &StructElement, entered: &Entered, flow: &mut Flow) {
        self.close(flow);
        let inside = Context {
            text: Kind::Paragraph,
            ..entered.inside
        };
        let Some(table) = entered.table.and_then(|at| self.index.stated_grid(at)) else {
            self.kids(&element.kids, inside, flow);
            self.close(flow);
            return;
        };
        let mut rows = Rows {
            cells: vec![Vec::new(); table.grid.cells.len()],
            elements: &table.cells,
            met: false,
            before: Flow::default(),
            after: Flow::default(),
        };
        self.rows(&element.kids, inside, &mut rows);
        self.close(&mut rows.before);
        self.close(&mut rows.after);
        let (mut before, mut after) = (rows.before.blocks, rows.after.blocks);
        flow.blocks.append(&mut before);
        // The rows these pages hold a part of: a table that goes on past them
        // has the others too.
        let here = table.rows_on(self.pages);
        if !here.is_empty() {
            let cells = table.grid.cells.iter().zip(rows.cells);
            let mut cells: Vec<ExportCell> = cells
                .filter_map(|(cell, mut blocks)| {
                    if cell.header && !self.marked {
                        marks::head(&mut blocks);
                    }
                    let mut end = cell.row.saturating_add(cell.row_span);
                    // A span past the table's last row is as it is stated.
                    if here.end < table.grid.rows {
                        end = end.min(here.end);
                    }
                    let start = cell.row.max(here.start);
                    Some(ExportCell {
                        row: start - here.start,
                        column: cell.column,
                        row_span: end.checked_sub(start).filter(|rows| *rows > 0)?,
                        col_span: cell.col_span,
                        header: cell.header,
                        blocks,
                    })
                })
                .collect();
            if here.start > 0 {
                // Those that come from the rows before these are of the first now.
                crate::sort::by_key(&mut cells, |cell| (cell.row, cell.column));
            }
            let block = ExportBlock::Table {
                cells,
                rows: here.len(),
                columns: table.grid.columns,
                inferred: false,
            };
            let page = first_page(&block).or_else(|| table.first_page_in(self.pages));
            if let Some(page) = page {
                let warnings = table.grid.warnings.iter().cloned();
                self.warnings
                    .extend(warnings.map(|warning| ExportWarning::Table { page, warning }));
            }
            flow.blocks.push(block);
        }
        flow.blocks.append(&mut after);
    }

    /// Reads the kids of a table, or of what groups some of its rows or cells.
    fn rows(&mut self, kids: &[StructKid], inside: Context, rows: &mut Rows<'_>) {
        for kid in kids {
            let StructKid::Element(element) = kid else {
                self.kids(std::slice::from_ref(kid), inside, rows.beside());
                continue;
            };
            let class = Class::of(&element.standard_type, inside.sects);
            if let Some(cell) = rows.elements.get(&self.elements).copied() {
                rows.met = true;
                let entered = self.enter(element, inside);
                let mut flow = Flow::default();
                self.whole(element, &entered, entered.inside, &mut flow);
                self.close(&mut flow);
                if let Some(blocks) = rows.cells.get_mut(cell) {
                    *blocks = flow.blocks;
                }
            } else if matches!(
                class,
                Class::Rows | Class::Group | Class::Through | Class::Unknown
            ) && element.actual_text.is_none()
            {
                let entered = self.enter(element, inside);
                self.rows(&element.kids, entered.inside, rows);
            } else {
                self.element(element, inside, rows.beside());
            }
        }
    }
}

/// The characters of `content`, an image and a formula apart.
fn plain(content: &[Inline]) -> String {
    let text = content.iter().map(|part| match part {
        Inline::Text(text) => text.clone(),
        Inline::Emphasis { content, .. } | Inline::Link { content, .. } => plain(content),
        Inline::Image(_) | Inline::Formula(_) => String::new(),
    });
    text.collect()
}

/// The page of the first content reference in `element`.
fn first_content(element: &StructElement, places: &Places) -> Option<u32> {
    element.kids.iter().find_map(|kid| match kid {
        StructKid::Element(inner) => first_content(inner, places),
        StructKid::Content { page, .. } => page.or(places.unpaged()),
        StructKid::Object(_) => None,
    })
}

/// A list as it is read.
#[derive(Default)]
struct Items {
    items: Vec<ExportItem>,
    /// The number each item is stated to have, one that has nothing on these
    /// pages among them, and whether it is one of `items`.
    numbers: Vec<(Option<i32>, bool)>,
    before: Vec<ExportBlock>,
    after: Vec<ExportBlock>,
    /// What stands in the list and in no item.
    stray: Flow,
}

impl Items {
    /// Adds an item, unless it has nothing.
    fn push(&mut self, item: ExportItem, value: Option<i32>) {
        let holds = item.label.is_some() || !item.blocks.is_empty();
        self.numbers.push((value, holds));
        self.items.extend(holds.then_some(item));
    }

    /// Puts what stood in no item in the one before it, or before the list.
    fn settle(&mut self) {
        let blocks = std::mem::take(&mut self.stray.blocks);
        match self.items.last_mut() {
            Some(item) => item.blocks.extend(blocks),
            None => self.before.extend(blocks),
        }
    }

    /// Whether the items are numbered, and from which number: as the list's
    /// attributes `stated` say (14.8.5.5), or as the labels the items are
    /// drawn with read. An item whose number is not the one after the one
    /// before it is given it.
    fn number(&mut self, stated: Option<ListAttributes>) -> (bool, i32) {
        let numbering = stated.and_then(|list| list.numbering);
        if numbering.is_some_and(|numbering| !numbering.is_ordered()) {
            return (false, 1);
        }
        let labels = self.items.iter().map(|item| item.label.as_deref());
        let labels: Vec<Option<&str>> = labels.collect();
        let mut read = numbered(&labels, numbering.and_then(Numbering::stated)).into_iter();
        if numbering.is_none() && read.as_slice().first().copied().flatten().is_none() {
            return (false, 1);
        }
        let mut next = stated.and_then(|list| list.start).unwrap_or(1);
        let mut numbers = Vec::with_capacity(self.items.len());
        for (value, holds) in &self.numbers {
            let drawn = if *holds { read.next().flatten() } else { None };
            let own = value.or(drawn).unwrap_or(next);
            next = own.saturating_add(1);
            numbers.extend(holds.then_some(own));
        }
        (true, number_items(&mut self.items, &numbers))
    }
}

/// A table as it is read.
struct Rows<'t> {
    /// Each cell's blocks.
    cells: Vec<Vec<ExportBlock>>,
    /// The cells, by their elements' places in the walk.
    elements: &'t BTreeMap<u32, usize>,
    /// Whether a cell was met.
    met: bool,
    /// What stands in the table and in no cell, before the first and after.
    before: Flow,
    after: Flow,
}

impl Rows<'_> {
    fn beside(&mut self) -> &mut Flow {
        if self.met {
            &mut self.after
        } else {
            &mut self.before
        }
    }
}

//! What an export says, and what a reader has of the Markdown it is written as, in one
//! form, so that a suite holds the one to the other whole ([`reads_back`]).
//!
//! The Markdown is read as whoever is given it reads it, by
//! [`tinker_pdf::markdown::to_html`] and the HTML of that by
//! [`tinker_pdf_xml::html::parse`], a table's cells placed as HTML places them.

use std::collections::BTreeSet;

use tinker_pdf::export::{ExportCell, ExportImage, Inline, LinkTarget};
use tinker_pdf::{markdown, Export, ExportBlock};
use tinker_pdf_xml::html::{self, Document, NodeData};
use tinker_pdf_xml::Limits;

/// A block, whoever says that it is one.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Where a page starts, by its number from 1.
    Page(u64),
    /// A heading, its level first.
    Heading(u8, Vec<Run>),
    Paragraph(Vec<Run>),
    /// A list: the number its first item has, where they are numbered, and what each of
    /// them holds.
    List(Option<i32>, Vec<Vec<Block>>),
    Table(Vec<Cell>),
}

/// A cell of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// The row and the column it starts in, and the rows and the columns it spans.
    place: [usize; 4],
    heads: bool,
    holds: Vec<Block>,
}

/// A part of what a block says that is marked alike throughout.
#[derive(Clone, PartialEq)]
pub struct Run {
    says: Says,
    marks: Marks,
}

impl std::fmt::Debug for Run {
    /// The run in one line, since there are many in a block.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Marks {
            strong,
            emphasis,
            link,
        } = &self.marks;
        let strong = if *strong { " strong" } else { "" };
        let emphasis = if *emphasis { " emphasised" } else { "" };
        write!(out, "{:?}{strong}{emphasis}", self.says)?;
        match link {
            Some(link) => write!(out, " to {link:?}"),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Says {
    Text(String),
    /// An image: what names it, and its words.
    Image(String, String),
    /// A formula, as its element.
    Formula(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Marks {
    strong: bool,
    emphasis: bool,
    /// Where the link goes that it is in.
    link: Option<String>,
}

impl Marks {
    /// What this has and `other` has too.
    fn shared(&self, other: &Marks) -> Marks {
        Marks {
            strong: self.strong && other.strong,
            emphasis: self.emphasis && other.emphasis,
            link: self.link.clone().filter(|_| self.link == other.link),
        }
    }
}

/// What a block says as it is put together: white space one space, marked with what both
/// its sides are, and none of it at an end.
#[derive(Default)]
struct Line {
    runs: Vec<Run>,
    space: bool,
}

impl Line {
    /// Adds `text`, of which `white` says what is white space.
    fn text(&mut self, text: &str, white: impl Fn(char) -> bool, marks: &Marks) {
        for c in text.chars() {
            if white(c) {
                self.space = true;
            } else {
                self.add(Says::Text(c.into()), marks);
            }
        }
    }

    fn add(&mut self, says: Says, marks: &Marks) {
        let space = std::mem::take(&mut self.space);
        if let Some(last) = self.runs.last().filter(|_| space) {
            let shared = last.marks.shared(marks);
            self.push(Says::Text(" ".into()), shared);
        }
        self.push(says, marks.clone());
    }

    fn push(&mut self, says: Says, marks: Marks) {
        let last = self.runs.last_mut().filter(|last| last.marks == marks);
        match (last.map(|last| &mut last.says), &says) {
            (Some(Says::Text(last)), Says::Text(more)) => last.push_str(more),
            _ => self.runs.push(Run { says, marks }),
        }
    }
}

/// Holds `export` to its Markdown: that read again is every block of it, in its place
/// and order, a list by its first number and its items, a table by its grid, and what
/// each says to the character, with its emphasis, its links, its images and its
/// formulas.
#[track_caller]
pub fn reads_back(export: &Export) {
    let written = export.markdown();
    let (says, read) = (of_export(export), of_markdown(&written));
    if let Some([says, read]) = apart(&says, &read) {
        panic!("{says:#?}\nis read as\n{read:#?}\nin\n{written}");
    }
}

/// The first block of `says` that is another in `read`, and that: one that holds others
/// itself where it holds as many and as those are held, or the one of those that is.
fn apart<'b>(says: &'b [Block], read: &'b [Block]) -> Option<[Option<&'b Block>; 2]> {
    let last = says.len().max(read.len());
    let at = (0..last).find(|at| says.get(*at) != read.get(*at))?;
    let (says, read) = (says.get(at), read.get(at));
    let held = match (says, read) {
        (Some(Block::List(first, says)), Some(Block::List(other, read))) => {
            let mut held = says.iter().zip(read);
            let alike = first == other && says.len() == read.len();
            alike.then(|| held.find_map(|(says, read)| apart(says, read)))
        }
        (Some(Block::Table(says)), Some(Block::Table(read))) => {
            let mut cells = says.iter().zip(read);
            let place = |cell: &Cell| (cell.place, cell.heads);
            let alike = says.iter().map(place).eq(read.iter().map(place));
            alike.then(|| cells.find_map(|(says, read)| apart(&says.holds, &read.holds)))
        }
        _ => None,
    };
    Some(held.flatten().unwrap_or([says, read]))
}

/// The blocks of `export` that say anything.
pub fn of_export(export: &Export) -> Vec<Block> {
    held(&export.blocks, false)
}

/// `blocks`, where `marked_up` says that a table holds them: HTML has any number for an
/// item, and Markdown none below nothing or of more than nine digits.
fn held(blocks: &[ExportBlock], marked_up: bool) -> Vec<Block> {
    let some = |runs: Vec<Run>| (!runs.is_empty()).then_some(Block::Paragraph(runs));
    let block = |block: &ExportBlock| match block {
        ExportBlock::PageStart { page } => Some(Block::Page(u64::from(*page) + 1)),
        ExportBlock::Heading { level, content, .. } => {
            Some(Block::Heading((*level).clamp(1, 6), line(content)))
        }
        ExportBlock::Paragraph { content, .. } => some(line(content)),
        ExportBlock::Image { image, .. } => some(line(&[Inline::Image(image.clone())])),
        ExportBlock::Formula { formula, .. } => some(line(&[Inline::Formula(formula.clone())])),
        ExportBlock::List {
            ordered,
            start,
            items,
            ..
        } => {
            let first = items.first()?.value.unwrap_or(*start);
            let first = if marked_up {
                first
            } else {
                first.clamp(0, 999_999_999)
            };
            let items = items.iter().map(|item| held(&item.blocks, marked_up));
            Some(Block::List(ordered.then_some(first), items.collect()))
        }
        ExportBlock::Table {
            cells,
            rows,
            columns,
            ..
        } => {
            let cell = |cell: &ExportCell| Cell {
                place: [
                    cell.row,
                    cell.column,
                    cell.row_span.clamp(1, rows - cell.row),
                    cell.col_span.clamp(1, columns - cell.column),
                ],
                heads: cell.header,
                holds: held(&cell.blocks, true),
            };
            Some(Block::Table(cells.iter().map(cell).collect()))
        }
        other => panic!("{other:?} is no block this reads"),
    };
    blocks.iter().filter_map(block).collect()
}

fn line(content: &[Inline]) -> Vec<Run> {
    let mut line = Line::default();
    say(content, &Marks::default(), &mut line);
    line.runs
}

fn say(content: &[Inline], marks: &Marks, line: &mut Line) {
    for part in content {
        match part {
            Inline::Text(text) => line.text(&carried(text), is_white, marks),
            Inline::Image(image) => {
                for (name, words) in shown(image) {
                    line.add(Says::Image(name, words), marks);
                }
            }
            Inline::Formula(formula) => {
                if let Some(markup) = formula.zone.mathml() {
                    line.add(Says::Formula(element(&markup)), marks);
                }
            }
            Inline::Emphasis {
                strong,
                emphasis,
                content,
            } => {
                let inside = Marks {
                    strong: marks.strong || *strong,
                    emphasis: marks.emphasis || *emphasis,
                    link: marks.link.clone(),
                };
                say(content, &inside, line);
            }
            Inline::Link { target, content } => {
                let inside = Marks {
                    link: marks.link.clone().or_else(|| Some(goes(target))),
                    ..marks.clone()
                };
                say(content, &inside, line);
            }
            other => panic!("{other:?} is nothing this reads"),
        }
    }
}

/// Whether a line of text has `c` only as space between two others.
fn is_white(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// `text` with U+FFFD for what HTML has no place for: a control character, and one that
/// Unicode has for none.
fn carried(text: &str) -> String {
    let text = text.chars().map(|c| match c {
        c if is_white(c) => c,
        c if c.is_control() => '\u{FFFD}',
        '\u{FDD0}'..='\u{FDEF}' => '\u{FFFD}',
        c if u32::from(c) & 0xFFFE == 0xFFFE => '\u{FFFD}',
        c => c,
    });
    text.collect()
}

/// What names each image that `image` is drawn with and what is said of it, once each:
/// its page from 1 and its place there from 0, or nothing where it names none.
fn shown(image: &ExportImage) -> Vec<(String, String)> {
    let mut words = Line::default();
    let alt = carried(image.alt.as_deref().unwrap_or_default());
    words.text(&alt, is_white, &Marks::default());
    let mut words = words.runs.into_iter().map(|run| match run.says {
        Says::Text(text) => text,
        other => panic!("{other:?} is not words"),
    });
    let mut met = BTreeSet::new();
    let placed = image.placements.iter().map(|at| (at.page, at.image));
    let mut names: Vec<String> = placed
        .filter(|at| met.insert(*at))
        .map(|(page, image)| format!("p{:04}-{image:03}", page + 1))
        .collect();
    if names.is_empty() {
        names.push(String::new());
    }
    let named = names.into_iter();
    named
        .map(|name| (name, words.next().unwrap_or_default()))
        .collect()
}

/// Where a link goes, with nothing percent-encoded that could be.
fn goes(target: &LinkTarget) -> String {
    match target {
        LinkTarget::Uri(uri) => decoded(uri),
        LinkTarget::Page { page, .. } => format!("#page-{}", u64::from(*page) + 1),
        LinkTarget::Remote { file, page, named } => match (named, page) {
            (Some(name), _) => format!("{file}#nameddest={name}"),
            (None, Some(page)) => format!("{file}#page={}", u64::from(*page) + 1),
            (None, None) => file.clone(),
        },
        other => panic!("{other:?} is nowhere this reads"),
    }
}

/// `uri` with each `%` and its two digits as the byte they are.
fn decoded(uri: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = uri.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let digits = after.get(..2).filter(|_| *first == b'%');
        let digits = digits.and_then(|digits| std::str::from_utf8(digits).ok());
        let byte = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(bytes).unwrap_or_else(|bad| format!("{:?}", bad.as_bytes()))
}

/// The blocks that a reader has of `written`.
pub fn of_markdown(written: &str) -> Vec<Block> {
    let document = html::parse(&markdown::to_html(written), &Limits::DEFAULT);
    assert_eq!(document.stopped(), None, "all of it is read");
    read(&document, named(&document, "body"))
}

/// The first element of `document` that is a `name`.
fn named(document: &Document, name: &str) -> usize {
    let is = |node: &html::Node| node.element().is_some_and(|element| element.name == name);
    let at = document.nodes().iter().position(is);
    at.unwrap_or_else(|| panic!("there is no {name}"))
}

fn kids(document: &Document, at: usize) -> &[usize] {
    &document.node(at).expect("a node").children
}

/// The blocks in the element `at`, a text that no element of its own is round among
/// them as a paragraph.
fn read(document: &Document, at: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut loose = Line::default();
    let says = |at: usize| {
        let mut line = Line::default();
        for kid in kids(document, at) {
            spoken(document, *kid, &Marks::default(), &mut line);
        }
        line.runs
    };
    for &kid in kids(document, at) {
        let element = document.node(kid).and_then(html::Node::element);
        let block = match element.map_or("", |element| element.name.as_str()) {
            "p" => Block::Paragraph(says(kid)),
            "div" => {
                assert!(kids(document, kid).is_empty(), "a page's start is empty");
                let page = element.and_then(|element| element.attribute("id"));
                let page = page.and_then(|page| page.strip_prefix("page-"));
                Block::Page(page.expect("a page's name").parse().expect("its number"))
            }
            "h1" => Block::Heading(1, says(kid)),
            "h2" => Block::Heading(2, says(kid)),
            "h3" => Block::Heading(3, says(kid)),
            "h4" => Block::Heading(4, says(kid)),
            "h5" => Block::Heading(5, says(kid)),
            "h6" => Block::Heading(6, says(kid)),
            name @ ("ul" | "ol") => {
                let start = element.and_then(|element| element.attribute("start"));
                let start = start.map_or(1, |start| start.parse().expect("a number"));
                let items = elements(document, kid).map(|(item, name)| {
                    assert_eq!(name, "li");
                    read(document, item)
                });
                Block::List((name == "ol").then_some(start), items.collect())
            }
            "table" => Block::Table(placed(document, kid)),
            _ => {
                spoken(document, kid, &Marks::default(), &mut loose);
                continue;
            }
        };
        let before = std::mem::take(&mut loose);
        out.extend((!before.runs.is_empty()).then_some(Block::Paragraph(before.runs)));
        out.push(block);
    }
    out.extend((!loose.runs.is_empty()).then_some(Block::Paragraph(loose.runs)));
    out
}

/// The elements in the element `at`, with their names, which nothing but white space
/// stands between.
fn elements(document: &Document, at: usize) -> impl Iterator<Item = (usize, &str)> {
    let kids = kids(document, at).iter();
    kids.filter_map(|kid| match &document.node(*kid)?.data {
        NodeData::Element(element) => Some((*kid, element.name.as_str())),
        NodeData::Text(text) if text.trim().is_empty() => None,
        other => panic!("{other:?} stands between"),
    })
}

/// The cells of the table `at`, each where HTML has it: in the first column of its row
/// that no cell before it is in.
fn placed(document: &Document, at: usize) -> Vec<Cell> {
    let mut taken = BTreeSet::new();
    let mut out = Vec::new();
    let parts = elements(document, at).flat_map(|(part, name)| {
        assert_eq!(name, "tbody");
        elements(document, part)
    });
    for (row, (at, name)) in parts.enumerate() {
        assert_eq!(name, "tr");
        let mut column = 0;
        for (cell, name) in elements(document, at) {
            while taken.contains(&(row, column)) {
                column += 1;
            }
            let element = document.node(cell).and_then(html::Node::element);
            let span = |name: &str| -> usize {
                let span = element.and_then(|element| element.attribute(name));
                span.map_or(1, |span| span.parse().expect("a number"))
            };
            let (rows, columns) = (span("rowspan"), span("colspan"));
            for row in row..row + rows {
                taken.extend((column..column + columns).map(|column| (row, column)));
            }
            assert!(matches!(name, "th" | "td"), "{name} is no cell");
            out.push(Cell {
                place: [row, column, rows, columns],
                heads: name == "th",
                holds: read(document, cell),
            });
            column += columns;
        }
    }
    out
}

fn spoken(document: &Document, at: usize, marks: &Marks, line: &mut Line) {
    let element = match &document.node(at).expect("a node").data {
        NodeData::Text(text) => return line.text(text, |c| c.is_ascii_whitespace(), marks),
        NodeData::Element(element) => element,
        other => panic!("{other:?} is nothing an export writes"),
    };
    let says = |name: &str| {
        element
            .attribute(name)
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let mut inside = marks.clone();
    match element.name.as_str() {
        "strong" => inside.strong = true,
        "em" => inside.emphasis = true,
        "a" => inside.link = Some(decoded(says("href"))),
        "img" => {
            let image = Says::Image(says("src").to_string(), says("alt").to_string());
            return line.add(image, marks);
        }
        "math" => return line.add(Says::Formula(spelled(document, at)), marks),
        // Nothing an export writes, so nothing one says is equal to it.
        other => return line.add(Says::Text(format!("<{other}>")), marks),
    }
    for kid in kids(document, at) {
        spoken(document, *kid, &inside, line);
    }
}

/// The `math` element `markup` as [`spelled`] has it.
fn element(markup: &str) -> String {
    let document = html::parse(markup, &Limits::DEFAULT);
    spelled(&document, named(&document, "math"))
}

/// The element `at` and all it holds.
fn spelled(document: &Document, at: usize) -> String {
    match &document.node(at).expect("a node").data {
        NodeData::Text(text) => text.split_ascii_whitespace().collect::<Vec<_>>().join(" "),
        NodeData::Element(element) => {
            let kids = kids(document, at).iter().map(|kid| spelled(document, *kid));
            let attributes = element.attributes.iter();
            let attributes = attributes.map(|one| format!(" {}={:?}", one.qualified(), one.value));
            format!(
                "<{}{}>{}</>",
                element.name,
                attributes.collect::<String>(),
                kids.collect::<String>()
            )
        }
        other => panic!("{other:?} is nothing a formula has"),
    }
}

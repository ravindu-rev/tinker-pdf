//! What an export says, and what a reader has of the Markdown it is written as, in one
//! form, so that a suite holds the one to the other whole ([`reads_back`]), and the
//! chunks an export is cut into to what it says ([`cut_well`]).
//!
//! The Markdown is read as whoever is given it reads it, by
//! [`tinker_pdf::markdown::to_html`] and the HTML of that by
//! [`tinker_pdf_xml::html::parse`], a table's cells placed as HTML places them.

use std::collections::BTreeSet;

use tinker_pdf::export::{
    Chunk, ChunkOptions, Chunks, ExportCell, ExportImage, Inline, LinkTarget, Provenance,
    CHUNK_FORMAT_VERSION,
};
use tinker_pdf::{markdown, Export, ExportBlock, Quad};
use tinker_pdf_content::sentence_boundaries;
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
            Some(link) => write!(out, " to {:?}", link.to),
            None => Ok(()),
        }
    }
}

impl Run {
    /// Whether it says nothing but white space.
    fn is_white(&self) -> bool {
        matches!(&self.says, Says::Text(text) if text.chars().all(char::is_whitespace))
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
    link: Option<Goes>,
}

/// Where a link goes: nowhere else than another that goes to the same place.
#[derive(Clone, Debug)]
struct Goes {
    to: String,
    /// What the link is known by among all those of what is read.
    own: usize,
    /// How many characters Markdown says it in, where an export has the link.
    takes: usize,
}

impl PartialEq for Goes {
    fn eq(&self, other: &Goes) -> bool {
        self.to == other.to
    }
}

impl Marks {
    /// What the link is known by that this is of.
    fn own(&self) -> Option<usize> {
        self.link.as_ref().map(|link| link.own)
    }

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
        let alike = |last: &Marks| *last == marks && last.own() == marks.own();
        let last = self.runs.last_mut().filter(|last| alike(&last.marks));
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
                let own = || Goes {
                    to: goes(target),
                    own: std::ptr::from_ref(target).addr(),
                    takes: takes(target),
                };
                let inside = Marks {
                    link: marks.link.clone().or_else(|| Some(own())),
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

/// How many characters a link of Markdown has between its parentheses that goes to
/// `target`.
fn takes(target: &LinkTarget) -> usize {
    let link = Inline::Link {
        target: target.clone(),
        content: vec![Inline::Text("a".into())],
    };
    let blocks = vec![ExportBlock::Paragraph {
        content: vec![link],
        provenance: Provenance::default(),
    }];
    let warnings = Vec::new();
    let written = Export { blocks, warnings }.markdown();
    written.chars().count() - "[a]()\n".len()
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
        "a" => {
            let to = decoded(says("href"));
            let (own, takes) = (at, 0);
            inside.link = Some(Goes { to, own, takes });
        }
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

/// What each paragraph and each heading of `blocks` says, one after another, with no
/// marks and with U+FFFC for an image and for a formula, and the level of a heading, but
/// of one in a table.
fn texts(blocks: &[Block]) -> Vec<(Option<u8>, String)> {
    let plain = |runs: &[Run]| -> String {
        let runs = runs.iter().map(|run| match &run.says {
            Says::Text(text) => text.as_str(),
            Says::Image(..) | Says::Formula(_) => "\u{FFFC}",
        });
        runs.collect()
    };
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Page(_) => {}
            Block::Heading(level, runs) => out.push((Some(*level), plain(runs))),
            Block::Paragraph(runs) => out.push((None, plain(runs))),
            Block::List(_, items) => out.extend(items.iter().flat_map(|item| texts(item))),
            Block::Table(cells) => {
                let held = cells.iter().flat_map(|cell| texts(&cell.holds));
                out.extend(held.map(|(_, text)| (None, text)));
            }
        }
    }
    out
}

/// What `blocks` say but white space, a character, an image or a formula a run, in their
/// order. White space has no marks here, and an image and a formula no emphasis: theirs is
/// that of the text round them, which a cut may part them from.
fn parts(blocks: &[Block]) -> Vec<Run> {
    let part = |run: &Run| -> Vec<Run> {
        let character = |c: char| Run {
            says: Says::Text(c.into()),
            marks: if c.is_whitespace() {
                Marks::default()
            } else {
                run.marks.clone()
            },
        };
        match &run.says {
            Says::Text(text) => {
                let shown = text.chars().filter(|c| *c != ' ');
                shown.map(character).collect()
            }
            object => vec![Run {
                says: object.clone(),
                marks: Marks {
                    link: run.marks.link.clone(),
                    ..Marks::default()
                },
            }],
        }
    };
    let held = |block: &Block| -> Vec<Run> {
        match block {
            Block::Page(_) => Vec::new(),
            Block::Heading(_, runs) | Block::Paragraph(runs) => {
                runs.iter().flat_map(part).collect()
            }
            Block::List(_, items) => items.iter().flat_map(|item| parts(item)).collect(),
            Block::Table(cells) => cells.iter().flat_map(|cell| parts(&cell.holds)).collect(),
        }
    };
    blocks.iter().flat_map(held).collect()
}

/// The cells of the table that `blocks` begin with, in whatever items of lists it is.
fn first_table(blocks: &mut [Block]) -> Option<&mut Vec<Cell>> {
    match blocks.first_mut()? {
        Block::Table(cells) => Some(cells),
        Block::List(_, items) => first_table(items.first_mut()?),
        _ => None,
    }
}

/// Whether `blocks` are one table, in whatever items of lists it is.
fn is_a_table(blocks: &[Block]) -> bool {
    match blocks {
        [Block::Table(_)] => true,
        [Block::List(_, items)] => matches!(&items[..], [item] if is_a_table(item)),
        _ => false,
    }
}

/// `texts` as one text, each a paragraph of it.
fn joined<'t>(texts: impl IntoIterator<Item = &'t str>) -> String {
    texts.into_iter().collect::<Vec<_>>().join("\u{2029}")
}

/// What `export` says under each of its headings, that heading first, and before the
/// first of them, with the headings that each is under, its own the last.
fn sections(export: &Export) -> Vec<(Vec<String>, String)> {
    let mut path: Vec<(u8, String)> = Vec::new();
    let mut out: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for (level, text) in texts(&of_export(export)) {
        if let Some(level) = level {
            path.retain(|(above, _)| *above < level);
            path.push((level, text.clone()));
        }
        if level.is_some() || out.is_empty() {
            let path = path.iter().map(|(_, text)| text.clone());
            out.push((path.collect(), Vec::new()));
        }
        let (_, said) = out.last_mut().expect("a section");
        said.push(text);
    }
    let whole = |said: Vec<String>| joined(said.iter().map(String::as_str));
    out.into_iter()
        .map(|(path, said)| (path, whole(said)))
        .collect()
}

/// Holds the chunks that `export` is cut into for `budget` to how they are cut, and hands
/// them back.
///
/// They say one after another what the export does under each of its headings, to the
/// character and its marks, but for the white space where they are cut, which is between
/// two sentences of it, the head of a table that one goes on with, said again, and a link
/// that one goes on with, which is none there where saying it takes more than half of the
/// budget; each has the headings it is under; each has no more characters than there is
/// room for, or is one sentence or one table and says that it has more; and as JSON they
/// are the same.
#[track_caller]
pub fn cut_well(export: &Export, budget: usize) -> Chunks {
    let chunks = export.chunks(&ChunkOptions { budget });
    let whole = parts(&of_export(export));
    // What of that the chunks are to say, and what they do.
    let mut wanted: Vec<Run> = Vec::new();
    let mut got: Vec<Run> = Vec::new();
    // An item with nothing in it may be a chunk, and says nothing.
    let read = chunks.chunks.iter();
    let read = read.map(|chunk| (chunk, of_markdown(&chunk.text)));
    let mut left = read
        .filter(|(_, blocks)| !texts(blocks).is_empty())
        .peekable();
    for (path, said) in sections(export) {
        let ends = sentence_boundaries(&said);
        let mut at = said.len() - said.trim_start_matches(is_white).len();
        loop {
            let (chunk, mut blocks) = left
                .next()
                .unwrap_or_else(|| panic!("no chunk has {:?}", &said[at..]));
            for (named, text) in chunk.headings.iter().zip(&path) {
                let whole = !text.contains('\u{FFFC}') && text.chars().count() <= 256;
                assert!(!whole || **named == **text, "{named:?} is {text:?}");
            }
            assert_eq!(chunk.headings.len(), path.len(), "{chunk:#?}");

            let says = |blocks: &[Block]| {
                let said = joined(texts(blocks).iter().map(|(_, text)| text.as_str()));
                said.trim_start_matches(is_white).to_string()
            };
            let mut own = says(&blocks);
            if !said[at..].starts_with(&own) {
                // The head of the table that it goes on with: the rows before the first
                // with a cell that is no header.
                let Some(cells) = first_table(&mut blocks) else {
                    panic!("{own:?} is not what comes next in {:?}", &said[at..]);
                };
                let rest = cells.iter().filter(|cell| !cell.heads);
                let first = rest.map(|cell| cell.place[0]).min().unwrap_or(0);
                let heads = cells.partition_point(|cell| cell.place[0] < first);
                let head: Vec<Cell> = cells.drain(..heads).collect();
                let head = says(&[Block::Table(head)]);
                assert!(said[..at].contains(&head), "{head:?} is no head of it");
                own = says(&blocks);
            }
            assert!(
                said[at..].starts_with(&own),
                "{own:?} is not what comes next in {:?}",
                &said[at..]
            );
            let runs = parts(&blocks);
            let from = got.len().min(whole.len());
            let to = whole.len().min(from + runs.len());
            let mut next = whole[from..to].to_vec();
            // The link that is round what stands before the cut may go on after it.
            let before = whole[..from].iter().rfind(|run| !run.is_white());
            let link = before.and_then(|run| run.marks.link.as_ref());
            if let Some(link) = link.filter(|link| link.takes > budget / 2) {
                let on = |run: &&mut Run| run.is_white() || run.marks.own() == Some(link.own);
                let on = next.iter_mut().take_while(on);
                on.for_each(|run| run.marks.link = None);
            }
            wanted.append(&mut next);
            got.extend(runs);
            let rest = said[at + own.len()..].trim_start_matches(is_white);
            at = said.len() - rest.len();
            let cut = ends.binary_search(&at).is_ok() || said.is_empty();
            assert!(cut, "{own:?} is cut in a sentence");

            let count = chunk.text.chars().count();
            assert_eq!(
                chunk.oversize,
                count > budget,
                "{count} of {budget}: {chunk:#?}"
            );
            let one = sentence_boundaries(&own).len() <= 2;
            let table = is_a_table(&blocks);
            assert!(
                !chunk.oversize || one || table,
                "{own:?} has several sentences"
            );
            // What says nothing may come last, and what has a heading first is of the next.
            let on = left.peek().map(|(_, blocks)| texts(blocks));
            if at == said.len() && on.is_none_or(|texts| texts[0].0.is_some()) {
                break;
            }
        }
    }
    assert_eq!(left.next(), None, "there is nothing more to say");
    wanted.extend_from_slice(&whole[wanted.len()..]);
    let at = (0..wanted.len().max(got.len())).find(|at| wanted.get(*at) != got.get(*at));
    if let Some(at) = at {
        let from = at.saturating_sub(9);
        let around = |runs: &[Run]| runs[from.min(runs.len())..runs.len().min(at + 9)].to_vec();
        panic!("{:#?}\nis cut as\n{:#?}", around(&wanted), around(&got));
    }
    assert_eq!(Json::of(&chunks.to_json()), as_json(&chunks));
    chunks
}

/// What [`Chunks::to_json`] writes for `chunks`.
fn as_json(chunks: &Chunks) -> Json {
    let number = |value: f64| Json::Number(format!("{value:.3}").parse().expect("a number"));
    let chunk = |(index, chunk): (usize, &Chunk)| {
        let headings = chunk
            .headings
            .iter()
            .map(|text| Json::Text(text.to_string()));
        let pages = chunk
            .pages
            .iter()
            .map(|page| Json::Number(f64::from(*page)));
        let boxes = chunk.boxes.iter().map(|at| {
            let Quad { ul, ur, ll, lr } = at.quad;
            let corners = [ul, ur, ll, lr].into_iter();
            let quad = corners.flat_map(|(x, y)| [number(x), number(y)]);
            Json::object([
                ("page", Json::Number(f64::from(at.page))),
                ("quad", Json::List(quad.collect())),
            ])
        });
        Json::object([
            ("index", Json::Number(index as f64)),
            ("headings", Json::List(headings.collect())),
            ("text", Json::Text(chunk.text.clone())),
            ("oversize", Json::Bool(chunk.oversize)),
            ("pages", Json::List(pages.collect())),
            ("boxes", Json::List(boxes.collect())),
        ])
    };
    Json::object([
        ("format", Json::Text("tinker-pdf/chunks".into())),
        ("version", Json::Number(f64::from(CHUNK_FORMAT_VERSION))),
        (
            "chunks",
            Json::List(chunks.chunks.iter().enumerate().map(chunk).collect()),
        ),
    ])
}

/// A value of a JSON text (RFC 8259).
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    /// The members, in the order they stand in.
    Object(Vec<(String, Json)>),
}

impl Json {
    fn object<const N: usize>(members: [(&str, Json); N]) -> Json {
        let members = members.into_iter();
        Json::Object(
            members
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
        )
    }

    /// The value that `text` is, and nothing else.
    #[track_caller]
    pub fn of(text: &str) -> Json {
        let mut rest = text;
        let value = Json::read(&mut rest);
        assert!(blank(rest).is_empty(), "{rest:?} comes after it");
        value
    }

    fn read(rest: &mut &str) -> Json {
        *rest = blank(rest);
        let words = [
            ("null", Json::Null),
            ("true", Json::Bool(true)),
            ("false", Json::Bool(false)),
        ];
        for (word, value) in words {
            if let Some(after) = rest.strip_prefix(word) {
                *rest = after;
                return value;
            }
        }
        if rest.starts_with('"') {
            return Json::Text(Json::string(rest));
        }
        for (open, close) in [('[', ']'), ('{', '}')] {
            let Some(after) = rest.strip_prefix(open) else {
                continue;
            };
            *rest = blank(after);
            let (mut list, mut members) = (Vec::new(), Vec::new());
            while !rest.starts_with(close) {
                if !(list.is_empty() && members.is_empty()) {
                    *rest = rest.strip_prefix(',').expect("a comma between two");
                }
                if open == '{' {
                    *rest = blank(rest);
                    let name = Json::string(rest);
                    *rest = blank(rest).strip_prefix(':').expect("a colon");
                    members.push((name, Json::read(rest)));
                } else {
                    list.push(Json::read(rest));
                }
                *rest = blank(rest);
            }
            *rest = &rest[1..];
            return if open == '{' {
                Json::Object(members)
            } else {
                Json::List(list)
            };
        }
        // `-`, an integer with no zero before it, a fraction and an exponent (section 6).
        let bytes = rest.as_bytes();
        let digits = |from: usize| {
            let digits = bytes[from..].iter().take_while(|b| b.is_ascii_digit());
            from + digits.count()
        };
        let start = usize::from(bytes.first() == Some(&b'-'));
        let mut end = digits(start);
        assert!(end > start, "{rest:?} is no value");
        assert!(
            end == start + 1 || bytes[start] != b'0',
            "{rest:?} opens with a zero"
        );
        if bytes.get(end) == Some(&b'.') {
            assert!(
                digits(end + 1) > end + 1,
                "{rest:?} has no digit after its point"
            );
            end = digits(end + 1);
        }
        assert!(
            !matches!(bytes.get(end), Some(b'e' | b'E')),
            "none is written so"
        );
        let (number, after) = rest.split_at(end);
        *rest = after;
        Json::Number(number.parse().expect("a number"))
    }

    fn string(rest: &mut &str) -> String {
        let mut chars = rest.strip_prefix('"').expect("a string").chars();
        let mut out = String::new();
        let mut high: Option<u32> = None;
        loop {
            let c = chars.next().expect("it ends");
            let unit = match c {
                '"' => break,
                '\\' => match chars.next().expect("an escape") {
                    c @ ('"' | '\\' | '/') => c,
                    'b' => '\u{8}',
                    'f' => '\u{C}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let digits: String = chars.by_ref().take(4).collect();
                        assert_eq!(digits.len(), 4, "four digits");
                        let unit = u32::from_str_radix(&digits, 16).expect("four digits");
                        match (high.take(), unit) {
                            (None, 0xD800..=0xDBFF) => {
                                high = Some(unit);
                                continue;
                            }
                            (Some(high), 0xDC00..=0xDFFF) => {
                                let c = 0x1_0000 + ((high - 0xD800) << 10) + (unit - 0xDC00);
                                char::from_u32(c).expect("a character")
                            }
                            (None, unit) => char::from_u32(unit).expect("a character"),
                            (Some(_), _) => panic!("half a character"),
                        }
                    }
                    other => panic!("{other:?} is no escape"),
                },
                c => {
                    assert!(c >= ' ', "{c:?} is to be escaped");
                    c
                }
            };
            assert_eq!(high, None, "half a character");
            out.push(unit);
        }
        *rest = chars.as_str();
        out
    }
}

/// `text` from its first character on that is no white space of JSON's.
fn blank(text: &str) -> &str {
    text.trim_start_matches([' ', '\t', '\n', '\r'])
}

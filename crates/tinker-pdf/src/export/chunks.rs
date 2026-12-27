//! An export cut into chunks, for a reader that takes a text in pieces of a size
//! (`docs/design/markdown-export.md`, "Sentences, and the chunks").
//!
//! The export is laid out once as the least parts that a chunk has whole ([`Unit`]): a
//! sentence of a block's text (UAX #29), an image or a formula standing alone, the rows
//! of a table that a cell's span holds together. A chunk is a run of them, up to the next
//! heading at the most, put together again as the blocks they are of ([`Laid::blocks`])
//! and written as those of the whole export are ([`super::markdown`]): what a cut is in
//! the middle of, a paragraph, an emphasis or an item of a list, is closed before it and
//! opened again after it.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_content::sentence_boundaries;
use tinker_pdf_content::serialize::{json_quad, json_string};

use super::marks::{self, Marks, Part};
use super::text::{boxes, collapses, OBJECT};
use super::{
    markdown, Export, ExportBlock, ExportBox, ExportCell, ExportItem, Inline, LinkTarget,
    Provenance,
};

/// The version of the JSON object that [`Chunks::to_json`] writes. It changes when a key
/// changes meaning or goes away; a new key does not change it.
pub const CHUNK_FORMAT_VERSION: u32 = 1;

/// The most characters of a heading that the path of a chunk under it has. A title is
/// shorter, and a text that is tagged as one would be in each chunk of what is under it.
const MAX_PATH_TEXT: usize = 256;

/// How [`Export::chunks`] cuts an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkOptions {
    /// The most characters that the [`text`](Chunk::text) of a chunk has, counted as
    /// Unicode scalar values, unless one sentence has more ([`Chunk::oversize`]).
    pub budget: usize,
}

/// An export in chunks ([`Export::chunks`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chunks {
    /// The chunks, in the export's order.
    pub chunks: Vec<Chunk>,
}

/// One chunk of an [`Export`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chunk {
    /// The headings it is under, the outermost first and the one that opens its section
    /// last, as text alone: an image is its words and a formula its LaTeX, and `…` stands
    /// for what a heading has past its first 256 characters.
    pub headings: Vec<Arc<str>>,
    /// What it says, as [`Export::markdown`] writes it, but for where pages start.
    pub text: String,
    /// Whether that is longer than the budget: it is one sentence, one image or formula,
    /// or the rows of a table that a cell spans, none of which is cut.
    pub oversize: bool,
    /// The pages it is drawn on, from 0, each once and in their order.
    pub pages: Vec<u32>,
    /// Where on them: for each block of it, the boxes of what it has of that
    /// ([`Provenance::boxes`]).
    pub boxes: Vec<ExportBox>,
}

impl Export {
    /// The export in chunks of [`ChunkOptions::budget`] characters at the most, each whole
    /// sentences (UAX #29) of one section, and each CommonMark by itself.
    ///
    /// Every heading starts a chunk, and what is under it is taken a sentence after
    /// another while there is room for the next, so the chunks one after another say what
    /// the document does, with no sentence cut and none left out. What a cut is in the
    /// middle of goes on in the next chunk as what it is, an item of a list with its
    /// number. A table is cut between rows that no cell spans, and has the rows that head
    /// it again in each part, unless they take more than half of the budget. A link goes
    /// on so too, unless where it goes takes that much to say: it is then round the first
    /// part of its text alone.
    ///
    /// ```
    /// # let markup = r#"<!DOCTYPE html><html lang="en"><body><h1>Rates</h1>
    /// # <p>Water is <b>31.20</b>, by <a href="https://a.example/">the board</a>.</p>
    /// # <h2>Appeals</h2><ol><li>Write to the office.</li><li>Wait for an answer.</li></ol>
    /// # <table><tr><th>Item</th><th>Rate</th></tr><tr><td>Water</td><td>31.20</td></tr></table>
    /// # </body></html>"#;
    /// # let document = tinker_pdf::Document::open(markup.as_bytes())?;
    /// use tinker_pdf::export::{ChunkOptions, ExportOptions};
    ///
    /// let export = document.export(&ExportOptions::default());
    /// let chunks = export.chunks(&ChunkOptions { budget: 2_000 });
    /// // All of a short document is in one for each of its headings, and none is cut.
    /// assert_eq!(chunks.chunks.len(), 2);
    /// assert!(chunks.to_json().contains("Wait for an answer."));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn chunks(&self, options: &ChunkOptions) -> Chunks {
        let budget = options.budget;
        let mut laid = Laid::default();
        laid.lay(&self.blocks, None, budget);
        let mut chunks = Vec::new();
        // The headings that what comes next is under, each of a level below the one
        // before it.
        let mut path: Vec<(u8, Arc<str>)> = Vec::new();
        let mut from = 0;
        while from < laid.units.len() {
            if let Some((level, name)) = laid.heading(from) {
                path.truncate(path.partition_point(|(above, _)| *above < level));
                path.push((level, name.into()));
            }
            let mut later = from + 1..laid.units.len();
            let end = later.find(|at| laid.heading(*at).is_some());
            let end = end.unwrap_or(laid.units.len());
            while from < end {
                let (to, text) = laid.fitting(from..end, budget);
                let Drawn { pages, boxes } = laid.drawn(from..to);
                chunks.push(Chunk {
                    headings: path.iter().map(|(_, name)| Arc::clone(name)).collect(),
                    oversize: !fits(&text, budget),
                    text,
                    pages: pages.into_iter().collect(),
                    boxes,
                });
                from = to;
            }
        }
        Chunks { chunks }
    }
}

impl Chunks {
    /// The chunks as JSON (RFC 8259): an object of `format`, `version` and `chunks`, each
    /// of them a line — its `index` from 0, its `headings`, its `text`, whether it is
    /// `oversize`, its `pages` from 0, and its `boxes`, each with its `page` and its
    /// `quad`, the upper left corner, the upper right, the lower left and the lower right
    /// as eight numbers at three decimal places, in the page's default user space.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\"format\":\"tinker-pdf/chunks\",\"version\":{CHUNK_FORMAT_VERSION},\"chunks\":["
        );
        for (index, chunk) in self.chunks.iter().enumerate() {
            out.push_str(if index > 0 { ",\n" } else { "\n" });
            out.push_str(&format!("{{\"index\":{index},\"headings\":["));
            listed(&mut out, &chunk.headings, |out, heading| {
                json_string(out, heading)
            });
            out.push_str("],\"text\":");
            json_string(&mut out, &chunk.text);
            out.push_str(&format!(",\"oversize\":{},\"pages\":[", chunk.oversize));
            listed(&mut out, &chunk.pages, |out, page| {
                out.push_str(&page.to_string())
            });
            out.push_str("],\"boxes\":[");
            listed(&mut out, &chunk.boxes, |out, at| {
                out.push_str(&format!("{{\"page\":{},\"quad\":", at.page));
                json_quad(out, &at.quad);
                out.push('}');
            });
            out.push_str("]}");
        }
        out.push_str("\n]}\n");
        out
    }
}

/// Writes each of `items` as `write` does, with a comma between two.
fn listed<T>(out: &mut String, items: &[T], write: impl Fn(&mut String, &T)) {
    for (at, item) in items.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        write(out, item);
    }
}

fn fits(text: &str, budget: usize) -> bool {
    text.chars().count() <= budget
}

/// What a chunk has whole or not at all, or several of one block, one after another.
#[derive(Clone)]
struct Unit<'e> {
    /// The item of a list it is in, in [`Laid::items`].
    item: Option<usize>,
    what: What<'e>,
}

#[derive(Clone)]
enum What<'e> {
    /// Sentences of a text of [`Laid::texts`].
    Sentences(usize, Range<usize>),
    /// Rows of a table of [`Laid::tables`].
    Rows(usize, Range<usize>),
    /// An image or a formula that stands alone.
    Alone(&'e ExportBlock),
    /// What an item holds that has nothing in it.
    Nothing,
}

impl What<'_> {
    /// Takes `next` with this, where the two are of one block, and says whether it did.
    fn take(&mut self, next: &What<'_>) -> bool {
        match (self, next) {
            (What::Sentences(of, range), What::Sentences(other, more))
            | (What::Rows(of, range), What::Rows(other, more))
                if of == other =>
            {
                range.end = more.end;
                true
            }
            _ => false,
        }
    }
}

/// An export as the units that it is cut into, in its order.
#[derive(Default)]
struct Laid<'e> {
    units: Vec<Unit<'e>>,
    texts: Vec<Text<'e>>,
    tables: Vec<Table<'e>>,
    items: Vec<Item>,
    /// How many lists there are.
    lists: usize,
}

/// What a heading or a paragraph says, to be cut at its sentences.
struct Text<'e> {
    /// The level of a heading, and what it is called in the path of what is under it.
    heading: Option<(u8, String)>,
    /// Its characters, with an [`OBJECT`] for each image and each formula.
    said: String,
    parts: Vec<Part>,
    /// Its links, by the numbers `parts` has for them.
    links: Vec<Link<'e>>,
    /// Where its sentences start, and where the last of them ends.
    bounds: Vec<usize>,
    provenance: &'e Provenance,
}

/// A link of a text.
struct Link<'e> {
    target: &'e LinkTarget,
    /// Where in the text the first thing it is round starts.
    from: usize,
    /// Whether it is round what goes on after a cut too.
    again: bool,
}

struct Table<'e> {
    cells: &'e [ExportCell],
    columns: usize,
    /// How many of its rows head it, and whether they head each part of it.
    head: usize,
    again: bool,
}

/// An item of a list.
struct Item {
    /// The item its list is in.
    around: Option<usize>,
    /// Which list it is of.
    list: usize,
    ordered: bool,
    number: i32,
}

impl<'e> Laid<'e> {
    /// Lays out `blocks`, which `item` holds where a list is round them, for chunks of
    /// `budget` characters.
    fn lay(&mut self, blocks: &'e [ExportBlock], item: Option<usize>, budget: usize) {
        for block in markdown::written(blocks) {
            match block {
                ExportBlock::PageStart { .. } => {}
                ExportBlock::Heading {
                    level,
                    content,
                    provenance,
                } => {
                    let heading = Some(((*level).clamp(1, 6), named(content)));
                    let text = Text::of(heading, content, provenance, budget);
                    self.text(text, item);
                }
                ExportBlock::Paragraph {
                    content,
                    provenance,
                } => self.text(Text::of(None, content, provenance, budget), item),
                ExportBlock::Image { .. } | ExportBlock::Formula { .. } => {
                    self.unit(item, What::Alone(block));
                }
                ExportBlock::List {
                    ordered,
                    start,
                    items,
                    ..
                } => {
                    let list = self.lists;
                    self.lists += 1;
                    for (held, number) in items.iter().zip(markdown::numbers(*start, items)) {
                        let own = Some(self.items.len());
                        self.items.push(Item {
                            around: item,
                            list,
                            ordered: *ordered,
                            number,
                        });
                        let before = self.units.len();
                        self.lay(&held.blocks, own, budget);
                        if self.units.len() == before {
                            self.unit(own, What::Nothing);
                        }
                    }
                }
                ExportBlock::Table {
                    cells,
                    rows,
                    columns,
                    ..
                } => {
                    let table = self.tables.len();
                    let (head, parts) = parted(cells, *rows);
                    let mut whole = Table {
                        cells,
                        columns: *columns,
                        head,
                        again: false,
                    };
                    // A head that took most of a chunk would be said over and over, and
                    // little of what it heads.
                    let written = markdown::write(&[whole.part(0..head)]);
                    whole.again = head > 0 && fits(&written, budget / 2);
                    self.tables.push(whole);
                    for rows in parts {
                        self.unit(item, What::Rows(table, rows));
                    }
                }
            }
        }
    }

    fn unit(&mut self, item: Option<usize>, what: What<'e>) {
        self.units.push(Unit { item, what });
    }

    fn text(&mut self, text: Text<'e>, item: Option<usize>) {
        // A heading that says nothing is one all the same.
        let sentences = text.bounds.len().saturating_sub(1).max(1);
        let number = self.texts.len();
        self.texts.push(text);
        for at in 0..sentences {
            self.unit(item, What::Sentences(number, at..at + 1));
        }
    }

    /// The heading that the unit `at` starts: its level, and what it is called.
    fn heading(&self, at: usize) -> Option<(u8, &str)> {
        let What::Sentences(text, Range { start: 0, .. }) = self.units.get(at)?.what else {
            return None;
        };
        let heading = self.texts.get(text)?.heading.as_ref();
        heading.map(|(level, name)| (*level, name.as_str()))
    }

    /// The units `range`, those of one block as one.
    fn joined(&self, range: Range<usize>) -> Vec<Unit<'e>> {
        let mut out: Vec<Unit<'e>> = Vec::new();
        for unit in self.units.get(range).unwrap_or_default() {
            let last = out.last_mut();
            if !last.is_some_and(|last| last.what.take(&unit.what)) {
                out.push(unit.clone());
            }
        }
        out
    }

    /// How many of the units `section`, by where they end, there is room for in `budget`
    /// characters, one of them at the least, and what those say.
    ///
    /// What is asked of is written out to be counted. Twice as many units are asked of
    /// each time while there is room, and then half as many more or fewer: what is
    /// written for a chunk is a small multiple of what it has, whatever the size of the
    /// units, and each of them is asked of for few chunks before its own.
    fn fitting(&self, section: Range<usize>, budget: usize) -> (usize, String) {
        let write = |end: usize| markdown::write(&self.blocks(section.start..end));
        let mut end = section.start + 1;
        let mut text = write(end);
        if !fits(&text, budget) {
            return (end, text);
        }
        // Where the first unit is past which there is known to be no room.
        let mut past: Option<usize> = None;
        while end + 1 < past.unwrap_or(section.end + 1) {
            let next = match past {
                Some(past) => end + (past - end) / 2,
                None => (2 * end - section.start).min(section.end),
            };
            let more = write(next);
            if fits(&more, budget) {
                (end, text) = (next, more);
            } else {
                past = Some(next);
            }
        }
        (end, text)
    }

    /// The blocks that the units `range` are of, with no more than those in them.
    fn blocks(&self, range: Range<usize>) -> Vec<ExportBlock> {
        let mut nest = Nest {
            items: &self.items,
            whole: Held::default(),
            open: Vec::new(),
        };
        for unit in self.joined(range) {
            nest.turn(unit.item);
            let block = match unit.what {
                What::Sentences(text, sentences) => {
                    self.texts.get(text).map(|text| text.part(sentences))
                }
                What::Rows(table, rows) => self.tables.get(table).map(|table| table.part(rows)),
                What::Alone(block) => Some(block.clone()),
                What::Nothing => None,
            };
            nest.put(block);
        }
        nest.turn(None);
        nest.whole.blocks
    }

    /// Where the units `range` are drawn.
    fn drawn(&self, range: Range<usize>) -> Drawn {
        let mut out = Drawn::default();
        for unit in self.joined(range) {
            match unit.what {
                What::Sentences(text, sentences) => {
                    if let Some(text) = self.texts.get(text) {
                        out.sentences(text.provenance, sentences);
                    }
                }
                What::Rows(table, rows) => {
                    let table = self.tables.get(table).into_iter();
                    for (cell, _) in table.flat_map(|table| table.cells(rows.clone())) {
                        out.blocks(&cell.blocks);
                    }
                }
                What::Alone(block) => out.blocks(std::slice::from_ref(block)),
                What::Nothing => {}
            }
        }
        out
    }
}

/// The rows of a table that `cells` are in, `rows` of them, as they are cut: the least
/// that no cell spans out of, one after another, those that head the table with the first
/// that do not. With how many head it: those before the first that has a cell which is no
/// header, and none where all do.
fn parted(cells: &[ExportCell], rows: usize) -> (usize, Vec<Range<usize>>) {
    let mut parts: Vec<Range<usize>> = Vec::new();
    let (mut head, mut heads) = (0, true);
    // The first row that no cell of those before it reaches.
    let mut free = 0;
    let mut left = cells.iter().peekable();
    for row in 0..rows {
        match parts.last_mut().filter(|_| row < free) {
            Some(part) => part.end = row + 1,
            None => parts.push(row..row + 1),
        }
        free = free.max(row + 1);
        while let Some(cell) = left.next_if(|cell| cell.row <= row) {
            free = free.max(cell.row.saturating_add(cell.row_span));
            heads &= cell.header;
        }
        if heads && free == row + 1 {
            head = row + 1;
        }
    }
    if head == rows {
        head = 0;
    }
    parts.retain(|part| part.start >= head);
    if let Some(first) = parts.first_mut() {
        first.start = 0;
    }
    (head, parts)
}

impl<'e> Text<'e> {
    /// The text that `content` is, to be cut into chunks of `budget` characters.
    fn of(
        heading: Option<(u8, String)>,
        content: &'e [Inline],
        provenance: &'e Provenance,
        budget: usize,
    ) -> Text<'e> {
        let mut text = Text {
            heading,
            said: String::new(),
            parts: Vec::new(),
            links: Vec::new(),
            bounds: Vec::new(),
            provenance,
        };
        text.read(content, Marks::default());
        text.bounds = sentence_boundaries(&text.said);
        // Where one goes would be said over and over where that took most of a chunk, and
        // little of what the link is round.
        for link in &mut text.links {
            link.again = fits(&markdown::destination(link.target), budget / 2);
        }
        text
    }

    /// Reads `content`, which stands in `marks`, at the end of what is read.
    fn read(&mut self, content: &'e [Inline], marks: Marks) {
        for part in content {
            let start = self.said.len();
            let object = match part {
                Inline::Text(text) => {
                    // A line's end is a space, as it is written, and ends no sentence.
                    let text = text.chars();
                    self.said
                        .extend(text.map(|c| if collapses(c) { ' ' } else { c }));
                    None
                }
                Inline::Image(_) | Inline::Formula(_) => {
                    self.said.push(OBJECT);
                    Some(part.clone())
                }
                Inline::Emphasis {
                    strong,
                    emphasis,
                    content,
                } => {
                    let own = Marks {
                        strong: *strong,
                        emphasis: *emphasis,
                        link: None,
                    };
                    self.read(content, marks.with(own));
                    continue;
                }
                // A link in a link is none, as it is written.
                Inline::Link { content, .. } if marks.link.is_some() => {
                    self.read(content, marks);
                    continue;
                }
                Inline::Link { target, content } => {
                    let place = self.links.len();
                    let own = Marks {
                        link: u32::try_from(place).ok(),
                        ..marks
                    };
                    self.links.push(Link {
                        target,
                        from: start,
                        again: false,
                    });
                    self.read(content, own);
                    let said = self.said.get(start..).unwrap_or_default();
                    let white = said.len() - said.trim_start().len();
                    if let Some(link) = self.links.get_mut(place) {
                        link.from += white;
                    }
                    continue;
                }
            };
            self.parts.push(Part {
                range: start..self.said.len(),
                marks,
                object,
            });
        }
    }

    /// The block with only its sentences `sentences`.
    fn part(&self, sentences: Range<usize>) -> ExportBlock {
        let bound = |at: usize| self.bounds.get(at).copied().unwrap_or(self.said.len());
        let (from, to) = (bound(sentences.start), bound(sentences.end));
        let first = self.parts.partition_point(|part| part.range.end <= from);
        let parts = self.parts.get(first..).unwrap_or_default().iter();
        let parts = parts.take_while(|part| part.range.start < to);
        let parts = parts.map(|part| Part {
            range: part.range.start.max(from) - from..part.range.end.min(to) - from,
            marks: part.marks,
            object: part.object.clone(),
        });
        let said = self.said.get(from..to).unwrap_or_default();
        let goes = |link: u32, _| {
            let link = self.links.get(usize::try_from(link).ok()?)?;
            (link.again || link.from >= from).then(|| link.target.clone())
        };
        let content = marks::marked(said, parts.collect(), goes);
        let provenance = Provenance::default();
        match &self.heading {
            Some((level, _)) => ExportBlock::Heading {
                level: *level,
                content,
                provenance,
            },
            None => ExportBlock::Paragraph {
                content,
                provenance,
            },
        }
    }
}

impl<'e> Table<'e> {
    /// The cells of the rows `rows`, after those of its head where they are to have that
    /// and not theirs, each with the row it is in among them.
    fn cells(&self, rows: Range<usize>) -> impl Iterator<Item = (&'e ExportCell, usize)> {
        let head = if self.again && rows.start > 0 {
            self.head
        } else {
            0
        };
        let up = rows.start - head;
        let cells = self.cells;
        let of = move |rows: Range<usize>, up: usize| {
            let first = cells.partition_point(|cell| cell.row < rows.start);
            let past = cells.partition_point(|cell| cell.row < rows.end);
            let cells = cells.get(first..past).unwrap_or_default().iter();
            cells.map(move |cell| (cell, cell.row - up))
        };
        of(0..head, 0).chain(of(rows, up))
    }

    /// The table with only its rows `rows`, and its head.
    fn part(&self, rows: Range<usize>) -> ExportBlock {
        let mut all = rows.len();
        if self.again && rows.start > 0 {
            all += self.head;
        }
        let cells = self.cells(rows).map(|(cell, row)| {
            let mut blocks = cell.blocks.clone();
            unpage(&mut blocks);
            ExportCell {
                row,
                blocks,
                ..*cell
            }
        });
        ExportBlock::Table {
            cells: cells.collect(),
            rows: all,
            columns: self.columns,
            inferred: false,
        }
    }
}

/// Takes out of `blocks` where pages start: a chunk has the pages it is on, and nothing to
/// lead to.
fn unpage(blocks: &mut Vec<ExportBlock>) {
    blocks.retain_mut(|block| {
        match block {
            ExportBlock::PageStart { .. } => return false,
            ExportBlock::List { items, .. } => {
                items.iter_mut().for_each(|item| unpage(&mut item.blocks));
            }
            ExportBlock::Table { cells, .. } => {
                cells.iter_mut().for_each(|cell| unpage(&mut cell.blocks));
            }
            _ => {}
        }
        true
    });
}

/// Blocks on their way into the items they are in.
struct Nest<'l> {
    items: &'l [Item],
    whole: Held,
    /// The items that are open, each in the one before it.
    open: Vec<(usize, Held)>,
}

/// What an item holds so far, or the whole.
#[derive(Default)]
struct Held {
    blocks: Vec<ExportBlock>,
    /// Which list the last of them is.
    list: Option<usize>,
}

impl Nest<'_> {
    /// Closes the open items that `item` is not in, and opens those it is in.
    fn turn(&mut self, item: Option<usize>) {
        let around = |at: &usize| self.items.get(*at)?.around;
        let mut within: Vec<usize> = std::iter::successors(item, around).collect();
        within.reverse();
        let open = self.open.iter().zip(&within);
        let stay = open.take_while(|((open, _), item)| open == *item).count();
        while self.open.len() > stay {
            self.close();
        }
        let opened = within.into_iter().skip(stay);
        self.open.extend(opened.map(|item| (item, Held::default())));
    }

    /// Closes the innermost item.
    fn close(&mut self) {
        let Some((at, held)) = self.open.pop() else {
            return;
        };
        let Some(item) = self.items.get(at) else {
            return;
        };
        let own = ExportItem {
            label: None,
            value: Some(item.number),
            blocks: held.blocks,
        };
        let around = self.innermost();
        match around.blocks.last_mut() {
            Some(ExportBlock::List { items, .. }) if around.list == Some(item.list) => {
                items.push(own);
            }
            _ => around.blocks.push(ExportBlock::List {
                ordered: item.ordered,
                start: item.number,
                items: vec![own],
                inferred: false,
            }),
        }
        around.list = Some(item.list);
    }

    fn put(&mut self, block: Option<ExportBlock>) {
        if let Some(block) = block {
            let held = self.innermost();
            held.blocks.push(block);
            held.list = None;
        }
    }

    fn innermost(&mut self) -> &mut Held {
        match self.open.last_mut() {
            Some((_, held)) => held,
            None => &mut self.whole,
        }
    }
}

/// Where a part of an export is drawn.
#[derive(Default)]
struct Drawn {
    pages: BTreeSet<u32>,
    boxes: Vec<ExportBox>,
}

impl Drawn {
    /// Adds where the sentences `sentences` are drawn of what is drawn where `provenance`
    /// says.
    fn sentences(&mut self, provenance: &Provenance, sentences: Range<usize>) {
        let drawn = &provenance.drawn;
        let before = |at: usize| drawn.partition_point(|part| (part.sentence as usize) < at);
        let own = drawn.get(before(sentences.start)..before(sentences.end));
        self.take(boxes(own.unwrap_or_default().iter()), provenance);
    }

    /// Adds where `blocks` are drawn.
    fn blocks(&mut self, blocks: &[ExportBlock]) {
        for block in blocks {
            match block {
                ExportBlock::PageStart { .. } => {}
                ExportBlock::Heading { provenance, .. }
                | ExportBlock::Paragraph { provenance, .. }
                | ExportBlock::Image { provenance, .. }
                | ExportBlock::Formula { provenance, .. } => {
                    self.take(provenance.boxes(), provenance);
                }
                ExportBlock::List { items, .. } => {
                    items.iter().for_each(|item| self.blocks(&item.blocks));
                }
                ExportBlock::Table { cells, .. } => {
                    cells.iter().for_each(|cell| self.blocks(&cell.blocks));
                }
            }
        }
    }

    /// Adds `boxes`, which are of what `provenance` is of: that is on its page where
    /// nothing of it is drawn.
    fn take(&mut self, boxes: Vec<ExportBox>, provenance: &Provenance) {
        if boxes.is_empty() {
            self.pages.extend(provenance.page);
        }
        self.pages.extend(boxes.iter().map(|at| at.page));
        self.boxes.extend(boxes);
    }
}

/// What a heading that says `content` is called in the path of what is under it.
fn named(content: &[Inline]) -> String {
    let mut name = String::new();
    call(content, &mut name);
    let name = markdown::one_line(&name);
    let name = name.trim_matches(' ');
    match name.char_indices().nth(MAX_PATH_TEXT) {
        Some((past, _)) => {
            let start = name.get(..past).unwrap_or_default();
            format!("{}\u{2026}", start.trim_end_matches(' '))
        }
        None => name.to_string(),
    }
}

fn call(content: &[Inline], out: &mut String) {
    for part in content {
        match part {
            Inline::Text(text) => out.push_str(text),
            Inline::Image(image) => out.push_str(image.alt.as_deref().unwrap_or_default()),
            Inline::Formula(formula) => {
                out.push_str(&formula.zone.latex().unwrap_or_default());
            }
            Inline::Emphasis { content, .. } | Inline::Link { content, .. } => call(content, out),
        }
    }
}

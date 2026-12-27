//! A plain text as a document: a file of letters and nothing else, set as a line
//! printer sets one.
//!
//! Feature documentation: `docs/features/opening.md`, "Plain text opens by name".
//!
//! [`Document::open_text`](crate::Document::open_text) is asked for by name, since a
//! text says of itself neither that it is one nor what it is written in. What this
//! module makes of its bytes is a tree of blocks and the sheet they are set by, and
//! the path that lays a loose XHTML file out makes the pages.
//!
//! # What the bytes are written in
//!
//! 1. What a byte-order mark says: UTF-8, UTF-16 or UTF-32, of either order (The
//!    Unicode Standard, 23.8). UTF-32's of the smaller end first begins as UTF-16's
//!    does, so it is asked first.
//! 2. UTF-8, where they are that throughout, which no text of letters past ASCII is
//!    by chance; and where more of its longer sequences are whole than are broken,
//!    which is one that was damaged or cut.
//! 3. windows-1252, which has a character for each byte: a guess, and said to be one
//!    ([`TranslationDefect::EncodingGuessed`]).
//!
//! # What a control character does
//!
//! - **A line ends** with a line feed, a carriage return, or the two of them, and with
//!   Unicode's own ends of a line (a vertical tab, U+0085, U+2028 and U+2029), and the
//!   last one with the file.
//! - **A form feed ends its page**, so *n* of them are *n* pages, however little is on
//!   each, and one more where text follows the last. Blank lines at the foot of a page
//!   take no room on it: a file that was padded to its printer's page would have a
//!   blank one after each wherever that page is not this one.
//! - **A tab** goes on to the next eighth column.
//! - **A backspace** goes back a column, and what follows is struck over what is there,
//!   which is how a printer was made to underline and to embolden: the letter stays, once.
//! - **A terminal's control sequence** (ECMA-48 5.4), which colours a log, is dropped
//!   whole; and so is every other control character by itself, NUL among them, and each
//!   code point that is no character. They are counted
//!   ([`TranslationDefect::ControlDropped`]).
//!
//! # What it is set in
//!
//! A cell to a character: Courier, whose every letter is three fifths of an em wide,
//! and a line of 1.2 em, so that a cell is twice as high as it is wide. A character
//! Courier lacks is set in the first face that has it, as in any document, and as wide
//! as it is there; those that draw boxes and blocks are drawn to the cell by a face
//! that is made for it ([`tinker_pdf_font::box_drawing`]), in every build alike.
//!
//! **A line that is longer than the page goes on below it**, broken where a word ends
//! and, in a word that is longer than a line, where the line does: nothing is cut and
//! nothing is set past the margin. The text is of the size asked for, or of a smaller
//! one that has more lines fit: a file that was written to eighty columns, or to the 66
//! lines of a printer's page, is set as small as has it keep them ([`Extent`]).

use std::borrow::Cow;

use tinker_pdf_font::box_drawing::{self, Cell};
use tinker_pdf_shape::unicode::{bidi_class, default_ignorable, script, BidiClass, Script};
use tinker_pdf_xml::encoding::SingleByte;

use crate::cbz::ArchiveRefusal;
use crate::epub::read::{Resources, Unavailable};
use crate::epub::xhtml::{Dom, XHTML_NAMESPACE};
use crate::epub::{BookLayout, Limits, PAGE_MARGIN};
use crate::standalone::{lossy_utf8, TranslationDefect};
use crate::DocumentLimits;

/// The most characters of one text that are set, the end of each line one of them
/// and a tab as many as it is wide; and of one mail, all its texts together and what
/// stands at the head of its messages.
///
/// | | Characters |
/// | --- | --- |
/// | The most any fixture in this repository spends | 16 000 001 (the text built past this cap) |
/// | The longest of the works that are published as one text, all of Shakespeare's | 5 600 000 |
/// | A novel of 400 pages | 900 000 |
/// | **This cap** | **16 000 000** |
///
/// What bounds it is what a page costs while it is laid out: a file of letters is as
/// long as its writer left it running, and one of a gigabyte is a third of a million
/// pages that nobody reads. Past the cap the text is refused, never cut
/// ([`ArchiveRefusal::TooLarge`]).
///
/// It stands in front of [`tinker_pdf_layout::limits::MAX_LINE_BREAK_WORK`], which is a
/// quarter of it: that one bounds what a small file can have the layout do again and
/// again, in boxes that are measured before they are set, and there is none here, so
/// each character is looked at once and a text is given as much of that work as it is
/// long.
///
/// Reachable: a file of 16 MB. `a_text_past_the_cap_is_refused` makes one.
///
/// How many parts a log has to be opened in:
///
/// ```
/// use tinker_pdf::MAX_TEXT_CHARACTERS;
///
/// let parts = |characters: usize| characters.div_ceil(MAX_TEXT_CHARACTERS).max(1);
/// assert_eq!((parts(5_600_000), parts(40_000_000)), (1, 3));
/// ```
pub const MAX_TEXT_CHARACTERS: usize = 16_000_000;

/// How far apart the tab stops are.
const TAB: usize = 8;

/// The columns and the lines of a printer's page, at ten characters and six lines to
/// the inch of letter paper, which a file with lines or pages of its own is laid out to.
const COLUMNS: usize = 80;
const ROWS: usize = 66;

/// The cell of a character, in thousandths of an em: as wide as Courier's are, and
/// Courier's letters, which reach 629 above the baseline and 157 below, in the middle
/// of a line of 1.2 em.
const CELL: Cell = Cell {
    width: 600,
    ascent: 836,
    descent: 364,
};

/// Lines in one block of the tree. The line breaker holds what it knows of a whole
/// paragraph at once, and one block is one, however many lines it has.
const LINES_IN_A_BLOCK: usize = 256;

/// What the face of the boxes is asked for by, and the family it is.
const BOXES: &str = "box-drawing";

/// A text ready to be laid out.
pub(crate) struct Set {
    pub(crate) tree: Dom,
    /// The sheet it is set by.
    pub(crate) sheet: String,
    /// The face that the sheet names, where the text has a character of it.
    pub(crate) face: Option<Face>,
    pub(crate) limits: Limits,
    /// What did not arrive as itself, and how much of it.
    pub(crate) defects: Vec<(TranslationDefect, usize)>,
}

/// The one resource of a text's sheet.
pub(crate) struct Face(Vec<u8>);

impl Resources for Face {
    fn fetch(
        &mut self,
        _referring: &str,
        reference: &str,
        _limits: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        if reference == BOXES {
            return Ok((BOXES.to_owned(), self.0.clone()));
        }
        Err(Unavailable::Missing)
    }
}

/// The face of the boxes for a sheet that sets text in the cell that is this module's,
/// and what it is asked for by.
#[cfg(feature = "mail")]
pub(crate) fn boxes() -> (&'static str, Vec<u8>) {
    (BOXES, box_drawing::face(CELL))
}

/// Reads `bytes` as a text and sets it for pages of `layout`.
///
/// # Errors
/// [`ArchiveRefusal::TooLarge`] past [`MAX_TEXT_CHARACTERS`].
pub(crate) fn set(
    bytes: &[u8],
    layout: &BookLayout,
    limits: &DocumentLimits,
) -> Result<Set, ArchiveRefusal> {
    let (text, defect) = decoded(bytes);
    let mut defects = Vec::from_iter(defect);
    let typed = Typed::of(&text, limits.formats.max_text_characters)?;
    if typed.dropped > 0 {
        defects.push((TranslationDefect::ControlDropped, typed.dropped));
    }

    let mut tree = Dom::default();
    let root = element(&mut tree, None, "html", None);
    let body = element(&mut tree, Some(root), "body", None);
    for page in &typed.pages {
        let around = element(&mut tree, Some(body), "div", Some("page"));
        for lines in &page.blocks {
            let block = element(&mut tree, Some(around), "div", None);
            tree.text(Some(block), lines);
        }
    }
    let size = typed.size(layout);

    let face = typed.has_boxes.then(|| Face(box_drawing::face(CELL)));
    let (rule, family) = match &face {
        Some(_) => (
            format!("@font-face {{ font-family: \"{BOXES}\"; src: url(\"{BOXES}\"); }}\n"),
            format!("\"{BOXES}\", "),
        ),
        None => Default::default(),
    };
    // A page of the text's own begins a page, and holds one where nothing is on it.
    let sheet = format!(
        "{rule}body {{ margin: 0; }}\n\
         .page {{ font-family: {family}monospace; font-size: {size:.2}pt; line-height: 1.2; \
         min-height: 1.2em; white-space: pre-wrap; overflow-wrap: anywhere; hyphens: none; \
         orphans: 1; widows: 1; }}\n\
         .page + .page {{ page-break-before: always; }}\n\
         .page div {{ unicode-bidi: plaintext; }}\n"
    );
    let limits = limits.texts(typed.characters);
    Ok(Set {
        tree: tree.whole(),
        sheet,
        face,
        limits,
        defects,
    })
}

/// Adds an XHTML element of `class` to the tree.
fn element(tree: &mut Dom, parent: Option<usize>, name: &str, class: Option<&str>) -> usize {
    let class = class.map(|class| ("class".to_owned(), class.to_owned()));
    let namespace = Some(XHTML_NAMESPACE.to_owned());
    tree.element(
        parent,
        name.to_owned(),
        namespace,
        class.into_iter().collect(),
    )
}

/// The text the bytes are, and what is wrong with them: see the module header.
fn decoded(bytes: &[u8]) -> (Cow<'_, str>, Option<(TranslationDefect, usize)>) {
    let marked = |(text, malformed): (String, usize)| {
        let defect = (TranslationDefect::MalformedText, malformed);
        (Cow::Owned(text), (malformed > 0).then_some(defect))
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE, 0, 0]) {
        return marked(utf_32(rest, u32::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0, 0, 0xFE, 0xFF]) {
        return marked(utf_32(rest, u32::from_be_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return marked(utf_16(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return marked(utf_16(rest, u16::from_be_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return marked(lossy_utf8(rest));
    }
    utf_8_or_guess(bytes)
}

/// Bytes that nothing says the encoding of: UTF-8 where more of their sequences past
/// ASCII are of it than are not, and windows-1252 where they are not; and what is wrong
/// with them, where anything is.
pub(crate) fn utf_8_or_guess(bytes: &[u8]) -> (Cow<'_, str>, Option<(TranslationDefect, usize)>) {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (Cow::Borrowed(text), None);
    }
    let (text, malformed) = lossy_utf8(bytes);
    let whole = text.chars().filter(|c| !c.is_ascii()).count() - malformed;
    if whole > malformed {
        let defect = (TranslationDefect::MalformedText, malformed);
        return (Cow::Owned(text), Some(defect));
    }
    let (text, _) = SingleByte::Windows1252.decode(bytes);
    let guessed = bytes.iter().filter(|byte| !byte.is_ascii()).count();
    let defect = (TranslationDefect::EncodingGuessed, guessed);
    (Cow::Owned(text), Some(defect))
}

/// UTF-16, each half of a pair that has no other half and a byte over at the end read
/// as U+FFFD, and how many there were.
pub(crate) fn utf_16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> (String, usize) {
    let units = bytes.chunks_exact(2).map(|unit| read([unit[0], unit[1]]));
    let over = usize::from(bytes.len() % 2 != 0);
    replaced(char::decode_utf16(units).map(Result::ok), over)
}

/// UTF-32, likewise.
fn utf_32(bytes: &[u8], read: fn([u8; 4]) -> u32) -> (String, usize) {
    let units = bytes.chunks_exact(4);
    let over = usize::from(!units.remainder().is_empty());
    let read = |unit: &[u8]| char::from_u32(read([unit[0], unit[1], unit[2], unit[3]]));
    replaced(units.map(read), over)
}

fn replaced(chars: impl Iterator<Item = Option<char>>, over: usize) -> (String, usize) {
    let mut malformed = over;
    let mut text: String = chars
        .map(|c| {
            c.unwrap_or_else(|| {
                malformed += 1;
                char::REPLACEMENT_CHARACTER
            })
        })
        .collect();
    text.extend(std::iter::repeat_n(char::REPLACEMENT_CHARACTER, over));
    (text, malformed)
}

/// A text as it is typed, a character at a time.
#[derive(Default)]
pub(crate) struct Typed {
    /// The pages that are done.
    pages: Vec<TextPage>,
    /// The one that is being typed.
    page: TextPage,
    /// The line that is being typed, tabs spaces already.
    line: Vec<char>,
    /// How many columns it is long.
    column: usize,
    /// How many characters back in it the next one goes.
    back: usize,
    /// How many characters all lines have, their ends among them.
    characters: usize,
    /// As many as they may.
    most: usize,
    /// How many control characters nothing was done for.
    dropped: usize,
    has_boxes: bool,
    /// How long the lines are, in columns, and the pages that end in a form feed, in
    /// lines.
    columns: Extent<COLUMNS>,
    rows: Extent<ROWS>,
}

/// One page of a text.
#[derive(Default)]
struct TextPage {
    /// Its lines, some of them in each block.
    blocks: Vec<String>,
    /// How many there are, and how many are in the last block.
    lines: usize,
    in_block: usize,
    /// How many blank lines were typed after them.
    blank: usize,
}

impl TextPage {
    fn line(&mut self, line: &str) {
        self.lines += 1;
        if self.blocks.is_empty() || self.in_block == LINES_IN_A_BLOCK {
            self.blocks.push(String::new());
            self.in_block = 0;
        }
        if let Some(block) = self.blocks.last_mut() {
            if self.in_block > 0 {
                block.push('\n');
            }
            block.push_str(line);
        }
        self.in_block += 1;
    }
}

impl Typed {
    /// A text, typed to its end.
    ///
    /// # Errors
    /// [`ArchiveRefusal::TooLarge`] past `most` characters, which are
    /// [`MAX_TEXT_CHARACTERS`] where nobody set another number.
    pub(crate) fn of(text: &str, most: usize) -> Result<Typed, ArchiveRefusal> {
        let mut typed = Typed {
            most,
            ..Typed::default()
        };
        typed.read(text)?;
        Ok(typed)
    }

    /// Its pages, each its lines, some of them in each of its blocks.
    #[cfg(feature = "mail")]
    pub(crate) fn pages(&self) -> impl Iterator<Item = &[String]> {
        self.pages.iter().map(|page| page.blocks.as_slice())
    }

    /// How many blank lines it ends in, which take no room on its pages.
    #[cfg(feature = "mail")]
    pub(crate) fn blank(&self) -> usize {
        self.pages.last().map_or(0, |page| page.blank)
    }

    /// How many characters all its lines have, their ends among them.
    #[cfg(feature = "mail")]
    pub(crate) fn characters(&self) -> usize {
        self.characters
    }

    /// How many control characters of it nothing was done for.
    #[cfg(feature = "mail")]
    pub(crate) fn dropped(&self) -> usize {
        self.dropped
    }

    /// Whether it has a character of the face of the boxes.
    #[cfg(feature = "mail")]
    pub(crate) fn has_boxes(&self) -> bool {
        self.has_boxes
    }

    fn read(&mut self, text: &str) -> Result<(), ArchiveRefusal> {
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '\r' => {
                    let mut after = chars.clone();
                    if after.next() == Some('\n') {
                        chars = after;
                    }
                    self.end_line()?;
                }
                '\n' | '\u{B}' | '\u{85}' | '\u{2028}' | '\u{2029}' => self.end_line()?,
                '\u{C}' => {
                    self.end_line()?;
                    self.rows.add(self.page.lines);
                    self.pages.push(std::mem::take(&mut self.page));
                }
                '\t' => {
                    self.back = 0;
                    let spaces = TAB - self.column % TAB;
                    self.line.extend(std::iter::repeat_n(' ', spaces));
                    self.column += spaces;
                }
                '\u{8}' => self.back = (self.back + 1).min(self.line.len()),
                '\u{1B}' | '\u{9B}' => {
                    self.dropped += 1;
                    if let Some(after) = control_sequence(c, &chars) {
                        chars = after;
                    }
                }
                _ if c.is_control() || is_no_character(c) => self.dropped += 1,
                _ => self.strike(c),
            }
            // A line is held to the cap while it is typed: a tab is eight characters.
            if self.characters + self.line.len() > self.most {
                return Err(ArchiveRefusal::TooLarge);
            }
        }
        self.end_line()?;
        // What stands behind the last form feed and is blank is no page of its own.
        if self.pages.is_empty() || self.page.lines > 0 {
            self.pages.push(std::mem::take(&mut self.page));
        }
        Ok(())
    }

    /// Types `c`, over what is there where the line went back.
    fn strike(&mut self, c: char) {
        self.has_boxes |= box_drawing::is_drawn(c);
        match self.line.len().checked_sub(self.back) {
            Some(at) if self.back > 0 => {
                self.back -= 1;
                // A low line under a letter and a letter over a low line are both that
                // letter, underlined.
                if let Some(there) = self.line.get_mut(at).filter(|_| c != '_' && c != ' ') {
                    *there = c;
                }
            }
            _ => {
                self.line.push(c);
                self.column += cells(c);
            }
        }
    }

    /// Ends the line, whose spaces at its end say nothing.
    fn end_line(&mut self) -> Result<(), ArchiveRefusal> {
        let end = self.line.iter().rposition(|c| *c != ' ');
        let line: String = self
            .line
            .drain(..)
            .take(end.map_or(0, |at| at + 1))
            .collect();
        self.back = 0;
        self.column = 0;
        if line.is_empty() {
            self.page.blank += 1;
            return Ok(());
        }
        // The blank lines before it have their room, now that it is there.
        for _ in 0..std::mem::take(&mut self.page.blank) {
            self.characters += 1;
            self.page.line("");
        }
        self.characters += line.chars().count() + 1;
        if self.characters > self.most {
            return Err(ArchiveRefusal::TooLarge);
        }
        self.columns.add(line.chars().map(cells).sum());
        self.page.line(&line);
        Ok(())
    }

    /// The size the text is set at, in points: the one asked for, or as small as has
    /// more of its lines keep to one line and more of its pages to one page.
    pub(crate) fn size(&self, layout: &BookLayout) -> f64 {
        let asked = layout.font_size;
        let (width, height) = layout.page;
        let across = (width - 2.0 * PAGE_MARGIN).max(0.0) / (f64::from(CELL.width) / 1_000.0);
        let down = (height - 2.0 * PAGE_MARGIN).max(0.0) / 1.2;
        let size = asked
            .min(self.columns.size(across, asked))
            .min(self.rows.size(down, asked));
        // Written to a hundredth, and never up: the last column has to fit.
        (size * 100.0).floor() / 100.0
    }
}

/// How long the lines of a text are, or its pages: how many there are of each length up
/// to `MOST`, which is as long as they are where they were laid out to be of one, and how
/// many are longer.
struct Extent<const MOST: usize> {
    of: [usize; MOST],
    longer: usize,
}

impl<const MOST: usize> Default for Extent<MOST> {
    fn default() -> Self {
        Extent {
            of: [0; MOST],
            longer: 0,
        }
    }
}

impl<const MOST: usize> Extent<MOST> {
    fn add(&mut self, length: usize) {
        match self.of.get_mut(length.saturating_sub(1)) {
            Some(count) => *count += 1,
            None => self.longer += 1,
        }
    }

    /// The size at which the longest of them that is no longer than `MOST` fits in
    /// `room`, which is as many ems as it is long; and `asked` where that would have
    /// fewer of them fit than are longer anyway, as where each line is a paragraph, or
    /// would be less than half of it, as on a page no wider than a hand.
    fn size(&self, room: f64, asked: f64) -> f64 {
        let fits = |length: usize| asked * length as f64 <= room;
        let lengths = || self.of.iter().zip(1..);
        let helped: usize = lengths()
            .filter(|&(_, length)| !fits(length))
            .map(|(count, _)| count)
            .sum();
        let longest = lengths()
            .filter(|&(count, _)| *count > 0)
            .map(|(_, length)| length);
        match longest.max().map(|longest| room / longest as f64) {
            Some(size) if helped > self.longer && size >= asked / 2.0 => size,
            _ => asked,
        }
    }
}

/// What follows an ECMA-48 control sequence whose introducer is `c`, ESC and a bracket or
/// the one character for both, in `rest`: parameters, then intermediates, then the byte
/// that ends it (5.4). `None` where there is no such sequence.
fn control_sequence<'t>(c: char, rest: &std::str::Chars<'t>) -> Option<std::str::Chars<'t>> {
    let mut after = rest.clone();
    if c == '\u{1B}' && after.next() != Some('[') {
        return None;
    }
    let mut c = after.next();
    while matches!(c, Some('0'..='?')) {
        c = after.next();
    }
    while matches!(c, Some(' '..='/')) {
        c = after.next();
    }
    matches!(c, Some('@'..='~')).then_some(after)
}

/// Whether `c` is one of the code points that are never a character (The Unicode
/// Standard, 23.7).
fn is_no_character(c: char) -> bool {
    let code = u32::from(c);
    (0xFDD0..=0xFDEF).contains(&code) || code & 0xFFFE == 0xFFFE
}

/// How many columns `c` takes: none for a mark on the letter before it and for what is
/// not seen, two for a character of the scripts that are written in squares, and one
/// for any other.
fn cells(c: char) -> usize {
    if (' '..='~').contains(&c) {
        return 1;
    }
    if bidi_class(c) == BidiClass::NSM || default_ignorable(c) {
        return 0;
    }
    let is_square = matches!(
        script(c),
        Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Hangul
            | Script::Bopomofo
            | Script::Yi
    );
    // The half-width forms of the same scripts, and the squares that are of none.
    match c {
        '\u{FF61}'..='\u{FFDC}' => 1,
        '\u{3000}'..='\u{303F}' | '\u{FF01}'..='\u{FF60}' | '\u{FFE0}'..='\u{FFE6}' => 2,
        _ if is_square => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text's own characters are its budget for breaking lines, past what a book is
    /// given, and a shorter one has a book's.
    #[test]
    fn a_long_text_is_given_the_work_that_it_is_long() {
        let default = Limits::DEFAULT.layout.max_break_work;
        let long = "0123456 89abcdef\n".repeat(default / 16);
        for (text, expected) in [("short", default), (long.as_str(), long.len())] {
            let limits = DocumentLimits::DEFAULT;
            let set =
                set(text.as_bytes(), &BookLayout::default(), &limits).expect("inside the cap");
            assert_eq!(set.limits.layout.max_break_work, expected);
        }
    }

    /// No block of a page has more lines than the breaker is to hold at once, and
    /// together they have all of them, the blank ones between others among them.
    #[test]
    fn a_long_page_is_in_blocks() {
        let lines: Vec<String> = (0..1_000).map(|at| format!("{at}\n\n")).collect();
        let typed = Typed::of(&lines.concat(), MAX_TEXT_CHARACTERS).expect("inside the cap");
        let [page] = &typed.pages[..] else {
            panic!("{} pages", typed.pages.len());
        };
        assert_eq!(page.lines, 1_999);
        assert!(page.blocks.len() > 1);
        let most = page
            .blocks
            .iter()
            .map(|block| block.split('\n').count())
            .max();
        assert_eq!(most, Some(LINES_IN_A_BLOCK));
        let all = page.blocks.join("\n");
        assert_eq!(all, lines.concat().trim_end());
    }

    /// Which size a text is set at, by how many of its lines each would have fit.
    #[test]
    fn a_text_is_set_smaller_where_more_of_it_fits() {
        // Fifty columns fit at twelve points: 600 ems at one.
        let size = |lengths: &[(usize, usize)]| {
            let mut extent = Extent::<COLUMNS>::default();
            for &(length, count) in lengths {
                (0..count).for_each(|_| extent.add(length));
            }
            extent.size(600.0, 12.0)
        };
        assert_eq!(size(&[]), 12.0);
        assert_eq!(size(&[(0, 9), (50, 3)]), 12.0);
        assert_eq!(size(&[(51, 1)]), 600.0 / 51.0);
        assert_eq!(size(&[(60, 1), (80, 1), (90, 1)]), 7.5);
        // As many are too long whatever the size: they are paragraphs.
        assert_eq!(size(&[(60, 1), (90, 1)]), 12.0);
        assert_eq!(size(&[(40, 100), (90, 1)]), 12.0);
        // Less than half of what was asked for is not asked for.
        let mut extent = Extent::<COLUMNS>::default();
        extent.add(80);
        assert_eq!(extent.size(480.0, 12.0), 6.0);
        assert_eq!(extent.size(479.0, 12.0), 12.0);
    }

    /// The columns a character takes, over scripts, marks and what is not seen.
    #[test]
    fn a_character_takes_its_columns() {
        for (text, columns) in [
            ("a~ é", 4),
            ("e\u{301}\u{200D}\u{FEFF}", 1),
            ("日本語", 6),
            ("カナ｡ｶﾅ", 7),
            ("한글", 4),
            ("Ａ￥　", 6),
            ("שלום", 4),
            ("─█", 2),
        ] {
            assert_eq!(text.chars().map(cells).sum::<usize>(), columns, "{text}");
        }
    }
}

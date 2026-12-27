//! Text laid in the lines of a box: [`TextStyle::fill`].
//!
//! # Where a line ends
//!
//! The text is paragraphs, each ended by a separator (UAX #9's class `B`) or
//! by the end of the text, and a paragraph is broken into the longest lines
//! the box holds: at the last of UAX #14's opportunities, the algorithm as it
//! stands, at which the line is no wider than the box. The white space a line
//! ends with is not counted, nor seen: it hangs outside the box, drawn all
//! the same, since a word break the text has is one the page says (14.8.2.5).
//! A word wider than the box by itself is broken between its grapheme
//! clusters (UAX #29).
//!
//! # What a line does at its end
//!
//! A line broken at a soft hyphen is drawn with a hyphen, which reads as the
//! soft hyphen it stands for (14.8.2.2.3). A justified line opens up at its
//! word separators, and either side of an ideograph, a kana or a letter of a
//! script written with no space between its words, by the same amount each
//! (`css-text-3` §6.4.5). A line that ends its paragraph, or at a break the
//! text states, is not justified.

use core::ops::Range;
use std::borrow::Cow;

use tinker_pdf_cos::build::{DocumentBuilder, PageBuilder};
use tinker_pdf_shape::unicode::{bidi_class, script, BidiClass, Script};
use tinker_pdf_unicode::uax14::{self, Tailoring};
use tinker_pdf_unicode::{grapheme, unicode::is_east_asian};

use super::{Line, Runs, TextStyle, SOFT_HYPHEN};
use crate::shaping::Placed;
use crate::Alignment;

/// How far past the box a line may reach, across it or down, and still be in
/// it, in points: what advances summed in another order come to more.
const ROUNDING: f64 = 1e-6;

/// Text laid in a box by [`TextStyle::fill`], measured and ready to draw.
///
/// The box hangs from its top left corner: a line's place is how far right of
/// that corner it starts and how far below it its baseline is.
///
/// How high a text comes to is found first, and then it is drawn on a ground of
/// that size:
///
/// ```
/// # use tinker_pdf::typeset::TextFont;
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// use tinker_pdf::typeset::{TextBox, TextStyle};
/// use tinker_pdf::{Alignment, DocumentBuilder};
///
/// let style = TextStyle::new(&font, 10.0);
/// let text: TextBox =
///     style.fill("三月九日までにお支払いください。", 80.0, f64::INFINITY, Alignment::Center);
/// assert_eq!((text.lines().len(), text.width(), text.height()), (2, 80.0, 25.0));
/// assert!(text.missing().is_empty());
///
/// let mut builder = DocumentBuilder::new();
/// let mut page = builder.begin_page(200.0, 100.0);
/// let (left, top) = (20.0, 80.0);
/// page.fill_rect(left, top - text.height(), text.width(), text.height(), 0.9);
/// assert!(text.draw(&mut builder, &mut page, [1.0, 0.0, 0.0, 1.0, left, top]));
/// builder.push_page(page);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct TextBox {
    lines: Vec<BoxLine>,
    overflow: Option<usize>,
}

/// One line of a [`TextBox`].
///
/// A mark to the left of each line, and which part of the text the line has:
///
/// ```
/// # use tinker_pdf::typeset::TextFont;
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// use tinker_pdf::typeset::{BoxLine, TextStyle};
/// use tinker_pdf::Alignment;
///
/// let text = "三月九日まで\nお支払い";
/// let set = TextStyle::new(&font, 10.0).fill(text, 80.0, 60.0, Alignment::Right);
/// let mut marks = Vec::new();
/// for line in set.lines() {
///     let line: &BoxLine = line;
///     assert_eq!(&text[line.range()], line.line().text());
///     assert_eq!(line.x() + line.width(), 80.0);
///     marks.push((line.x() - 8.0, line.baseline()));
/// }
/// assert_eq!(marks, [(12.0, 8.8), (32.0, 23.8)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct BoxLine {
    line: Line,
    range: Range<usize>,
    x: f64,
    baseline: f64,
}

/// The box being filled, and how its lines are set in it.
struct Frame {
    width: f64,
    height: f64,
    alignment: Alignment,
    leading: Option<f64>,
}

impl TextStyle {
    /// `text` laid in a box `width` points wide and `height` high, its lines
    /// from the top, each set as `alignment` says.
    ///
    /// A paragraph separator ends a paragraph, whose direction is its own
    /// where the style's is [`super::BaseDirection::Auto`], and one that ends
    /// the text begins no other; a line separator, a vertical tab and a form
    /// feed end a line; and a tab is set as a space. The first baseline is
    /// its line's ascent below the top of the box, and each after it
    /// [`TextStyle::leading`] below the one before. A line is in the box where
    /// its descent is, and the first that is not says where the text the box
    /// has no room for starts ([`TextBox::overflow`]). So does a character
    /// wider than the box.
    ///
    /// A height of [`f64::INFINITY`] holds every line, which is how the
    /// height a text comes to is found ([`TextBox::height`]). A width of it
    /// breaks no line the text does not, and sets each at the left.
    #[must_use]
    pub fn fill(&self, text: &str, width: f64, height: f64, alignment: Alignment) -> TextBox {
        self.fill_from(text, 0, width, height, alignment)
    }

    /// The same, for the text from byte `from` on: what another box of
    /// `text` had no room for ([`TextBox::overflow`]), laid in the paragraph
    /// it is in, so that one that goes on from box to box keeps its
    /// direction. The lines' places in the text are of the whole of it.
    #[must_use]
    pub fn fill_from(
        &self,
        text: &str,
        from: usize,
        width: f64,
        height: f64,
        alignment: Alignment,
    ) -> TextBox {
        let frame = Frame {
            width,
            height,
            alignment,
            leading: self.leading,
        };
        let readers = self.readers();
        let mut filled = TextBox {
            lines: Vec::new(),
            overflow: None,
        };
        let mut at = (from..text.len())
            .find(|at| text.is_char_boundary(*at))
            .unwrap_or(text.len());
        while at < text.len() {
            let paragraph = Paragraph::around(text, at);
            let body = untabbed(text.get(paragraph.text.clone()).unwrap_or(""));
            let runs = Runs::of(self, &readers, &body);
            if let Some(overflow) = filled.set(&paragraph, &runs, at, &frame) {
                filled.overflow = Some(overflow);
                break;
            }
            at = paragraph.next;
        }
        filled
    }
}

impl TextBox {
    /// The lines, from the top.
    #[must_use]
    pub fn lines(&self) -> &[BoxLine] {
        &self.lines
    }

    /// Where the text the box has no room for starts, by its byte: `None`
    /// where it holds all of it.
    #[must_use]
    pub fn overflow(&self) -> Option<usize> {
        self.overflow
    }

    /// How wide the widest line is, in points.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.lines.iter().map(BoxLine::width).fold(0.0, f64::max)
    }

    /// How far below the top of the box the last line reaches, in points: how
    /// high a box of these lines is.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.lines
            .last()
            .map_or(0.0, |line| line.baseline + line.line.descent())
    }

    /// The characters none of the style's fonts has a glyph for, each once
    /// ([`Line::missing`]).
    #[must_use]
    pub fn missing(&self) -> Vec<char> {
        let mut missing = Vec::new();
        for c in self.lines.iter().flat_map(|line| line.line.missing()) {
            if !missing.contains(c) {
                missing.push(*c);
            }
        }
        missing
    }

    /// Draws the lines on a page being built, in the page's fill colour, the
    /// top left corner of the box where `matrix` (9.4.2) puts the origin.
    ///
    /// Returns false, drawing nothing, where [`Line::draw`] refuses one.
    pub fn draw(
        &self,
        builder: &mut DocumentBuilder,
        page: &mut PageBuilder,
        matrix: [f64; 6],
    ) -> bool {
        let mut content = Vec::new();
        self.write(builder, &mut content, matrix)
            && (content.is_empty() || builder.draw_on(page, &content))
    }

    /// Writes the lines into a content stream the caller assembles, as
    /// [`Line::write`] writes one.
    ///
    /// Returns false, writing nothing, where it refuses one.
    pub fn write(
        &self,
        builder: &mut DocumentBuilder,
        out: &mut Vec<u8>,
        matrix: [f64; 6],
    ) -> bool {
        let mut written = Vec::new();
        let mut lines = self.lines.iter();
        let drawn = lines.all(|line| line.write(builder, &mut written, matrix));
        if drawn {
            out.extend_from_slice(&written);
        }
        drawn
    }

    /// Sets `paragraph`, cut into `runs`, from byte `from` of the text on.
    /// Where the first line the box has no room for starts, if one is.
    fn set(
        &mut self,
        paragraph: &Paragraph,
        runs: &Runs<'_>,
        from: usize,
        frame: &Frame,
    ) -> Option<usize> {
        let start = paragraph.text.start;
        let end = runs.text.len();
        let places = Places::of(runs.text);
        let mut from = from - start;
        loop {
            let broken = places.line(runs, from, frame.width);
            let set = broken.map(|broken| {
                let ended = (broken.next, broken.stated);
                let line = places.align(runs.text, broken, start, frame);
                (ended, self.add(line, frame))
            });
            let Some(((next, stated), true)) = set else {
                return Some(start + from);
            };
            from = next;
            // A break the text states right before the separator leaves a line
            // with nothing on it between the two.
            if next >= end && !(stated && paragraph.next > paragraph.text.end) {
                return None;
            }
        }
    }

    /// Adds `line` under the last, where the box has room for it.
    fn add(&mut self, mut line: BoxLine, frame: &Frame) -> bool {
        line.baseline = match self.lines.last() {
            None => line.line.ascent,
            Some(above) => {
                let solid = above.line.descent + above.line.gap + line.line.ascent;
                above.baseline + frame.leading.unwrap_or(solid)
            }
        };
        let fits = line.baseline + line.line.descent <= frame.height + ROUNDING;
        if fits {
            self.lines.push(line);
        }
        fits
    }
}

impl BoxLine {
    /// The line itself.
    #[must_use]
    pub fn line(&self) -> &Line {
        &self.line
    }

    /// Which bytes of the text the box was filled with it sets: those of the
    /// white space that ends it among them, and not the separator's that
    /// does.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// How far right of the box's left side it starts, in points. The white
    /// space that ends a right-to-left line is left of that.
    #[must_use]
    pub fn x(&self) -> f64 {
        self.x
    }

    /// How far below the top of the box its baseline is, in points.
    #[must_use]
    pub fn baseline(&self) -> f64 {
        self.baseline
    }

    /// How wide it is, in points, without the white space that ends it.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.line.shown()
    }

    /// Writes the line as [`TextBox::write`] writes every line of its box.
    pub(crate) fn write(
        &self,
        builder: &mut DocumentBuilder,
        out: &mut Vec<u8>,
        [a, b, c, d, e, f]: [f64; 6],
    ) -> bool {
        let (x, y) = (self.origin(), -self.baseline);
        let matrix = [a, b, c, d, a * x + c * y + e, b * x + d * y + f];
        self.line.write(builder, out, matrix)
    }

    /// Where its first glyph stands.
    fn origin(&self) -> f64 {
        if self.line.rtl {
            self.x - self.line.ending.width
        } else {
            self.x
        }
    }
}

/// A paragraph of a text.
struct Paragraph {
    /// Its text, without the separator that ends it.
    text: Range<usize>,
    /// Where the next starts.
    next: usize,
}

impl Paragraph {
    /// The paragraph of `text` that byte `at` is in: a carriage return and
    /// the line feed after it are one separator.
    fn around(text: &str, at: usize) -> Paragraph {
        let separates = |c: char| bidi_class(c) == BidiClass::B;
        let (before, after) = text.split_at_checked(at).unwrap_or((text, ""));
        let start = before
            .char_indices()
            .rev()
            .find(|(_, c)| separates(*c))
            .map_or(0, |(at, c)| at + c.len_utf8());
        let Some((end, separator)) = after.char_indices().find(|(_, c)| separates(*c)) else {
            return Paragraph {
                text: start..text.len(),
                next: text.len(),
            };
        };
        let rest = after.get(end..).unwrap_or("");
        let length = if rest.starts_with("\r\n") {
            2
        } else {
            separator.len_utf8()
        };
        Paragraph {
            text: start..at + end,
            next: at + end + length,
        }
    }
}

/// `text` with each tab a space, which is as long.
fn untabbed(text: &str) -> Cow<'_, str> {
    if text.contains(is_tab) {
        Cow::Owned(text.replace(is_tab, " "))
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether `c` moves to a stop, which a line has none of: the two characters
/// of UAX #9's class `S` that end no line.
fn is_tab(c: char) -> bool {
    matches!(c, '\t' | '\u{1F}')
}

/// Whether a line ends after `c` whatever fits, within a paragraph: UAX
/// #14's class `BK` but for the paragraph separator.
fn ends_line(c: char) -> bool {
    matches!(c, '\u{B}' | '\u{C}' | '\u{2028}')
}

/// Where a paragraph's lines may end.
struct Places {
    /// UAX #14's opportunities that part no grapheme cluster, the end of the
    /// text the last.
    words: Vec<usize>,
    /// Those of them the text states, where a line ends whatever fits.
    stated: Vec<usize>,
    /// Where each grapheme cluster ends.
    clusters: Vec<usize>,
}

/// A line broken off its paragraph.
struct Broken {
    line: Line,
    /// Its text, without the character that states its end.
    text: Range<usize>,
    /// Where the next line starts.
    next: usize,
    /// Whether the text states its end.
    stated: bool,
}

impl Places {
    fn of(text: &str) -> Places {
        let clusters = grapheme::boundaries(text);
        let words: Vec<usize> = uax14::opportunities(text, Tailoring::UAX14)
            .into_iter()
            .map(|opportunity| opportunity.at)
            .filter(|at| clusters.binary_search(at).is_ok())
            .collect();
        let stated = words
            .iter()
            .copied()
            .filter(|at| stated_end(text, *at).is_some())
            .collect();
        Places {
            words,
            stated,
            clusters,
        }
    }

    /// The longest line from `from` that is no wider than `width`: `None`
    /// where not one grapheme cluster is.
    fn line(&self, runs: &Runs<'_>, from: usize, width: f64) -> Option<Broken> {
        let words = after(&self.words, from);
        let words = match after(&self.stated, from).first() {
            Some(stated) => {
                let last = words.partition_point(|end| end < stated);
                words.get(..=last).unwrap_or(words)
            }
            None => words,
        };
        let Some(&word) = words.first() else {
            return Some(Broken {
                line: runs.line(from..from),
                text: from..from,
                next: from,
                stated: false,
            });
        };
        self.longest(runs, from, width, words).or_else(|| {
            let clusters = after(&self.clusters, from);
            let inside = clusters.partition_point(|end| *end < word);
            self.longest(runs, from, width, clusters.get(..inside)?)
        })
    }

    /// The line from `from` to the last of `ends` it is no wider than `width`
    /// at.
    ///
    /// A line is measured by being set, and to set one for every end it might
    /// have is work in the square of them. So the text is shaped from `from`
    /// once, as far as a line is likely to reach, and the ends the pen is at
    /// no more than an em past the box are the ones tried: what is shaped on
    /// past an end differs from the line that ends there by what stands at
    /// that end, a kern or a ligature cut, which comes to less. Where all of
    /// it is in the box it is shaped twice as far.
    fn longest(&self, runs: &Runs<'_>, from: usize, width: f64, ends: &[usize]) -> Option<Broken> {
        let last = *ends.last()?;
        let room = width + runs.style.size;
        let mut reach = likely_length(width / runs.style.size);
        let mut found: Option<Broken> = None;
        let mut tried = 0usize;
        loop {
            let to = after(&self.clusters, from.saturating_add(reach))
                .first()
                .map_or(last, |end| last.min(*end));
            let pens = runs.pens(from..to);
            let pen_at = |end: usize| {
                let next = pens.partition_point(|(at, _)| *at < end);
                pens.get(next).map_or(0.0, |(_, pen)| *pen)
            };
            let within = ends.partition_point(|end| *end <= to);
            let near = ends
                .iter()
                .take(within)
                .take_while(|end| pen_at(runs.line_end(&(from..**end))) <= room)
                .count();
            let untried = ends.get(tried..near).unwrap_or_default();
            if let Some((index, broken)) = last_that_fits(runs, from, width, untried) {
                tried += index + 1;
                found = Some(broken);
            }
            // The next end is past what was shaped, all of which is in the
            // box, by the pen and as it is set.
            let goes_on = tried == within
                && to < last
                && pen_at(to) <= room
                && broken_at(runs, from, to).line.shown() <= room;
            if !goes_on {
                return found;
            }
            reach = reach.saturating_mul(2);
        }
    }

    /// `broken`, of a paragraph that is `text` and starts at `start`, set
    /// across the box as `frame` has its lines, and yet to be set down it.
    fn align(&self, text: &str, broken: Broken, start: usize, frame: &Frame) -> BoxLine {
        let last = broken.stated || broken.next >= text.len();
        let mut line = broken.line;
        let spare = if frame.width.is_finite() {
            (frame.width - line.shown()).max(0.0)
        } else {
            0.0
        };
        let justified = frame.alignment == Alignment::Justify
            && !last
            && line.stretch(spare, |one, next| self.opens(text, one, next));
        let x = match frame.alignment {
            Alignment::Right => spare,
            Alignment::Center => spare / 2.0,
            // The side a paragraph starts at.
            Alignment::Justify if line.rtl && !justified => spare,
            Alignment::Left | Alignment::Justify => 0.0,
        };
        BoxLine {
            line,
            range: start + broken.text.start..start + broken.text.end,
            x,
            baseline: 0.0,
        }
    }

    /// Whether a justified line of the paragraph `text` opens up between two
    /// glyphs beside each other on it, the left one first: right of a word
    /// separator, and between two grapheme clusters one of which stands apart
    /// ([`stands_apart`]), a hyphen drawn after its letter never from it.
    fn opens(&self, text: &str, one: &Placed, next: &Placed) -> bool {
        let cluster_of = |glyph: &Placed| {
            let at = usize::try_from(glyph.cluster).unwrap_or(usize::MAX);
            self.clusters.partition_point(|end| *end <= at)
        };
        // A cluster is what its first character is.
        let base = |cluster: usize| {
            let start = match cluster.checked_sub(1) {
                Some(before) => *self.clusters.get(before)?,
                None => 0,
            };
            text.get(start..)?.chars().next()
        };
        let clusters = [one, next].map(cluster_of);
        let [Some(one), Some(next)] = clusters.map(base) else {
            return false;
        };
        clusters[0] != clusters[1]
            && (separates_words(one)
                || (stands_apart(one) || stands_apart(next))
                    && !separates_words(next)
                    && ![one, next].contains(&SOFT_HYPHEN))
    }
}

/// About how many bytes of text a line `ems` wide holds, on the long side: an
/// em is two letters, or an ideograph of three bytes.
fn likely_length(ems: f64) -> usize {
    // What is past the integer's range is its end, and no number is none.
    ((ems * 4.0) as usize).saturating_add(16)
}

/// The first of `places` past `at`, and the rest.
fn after(places: &[usize], at: usize) -> &[usize] {
    let first = places.partition_point(|place| *place <= at);
    places.get(first..).unwrap_or_default()
}

/// The character that ends the line up to `end` whatever fits, where one
/// does.
fn stated_end(text: &str, end: usize) -> Option<char> {
    let last = text.get(..end)?.chars().next_back()?;
    ends_line(last).then_some(last)
}

/// How many ends are tried one by one before they are taken for a sequence
/// that fits as far as some end and no further. It is one but for the
/// hyphens: a line that ends at a soft hyphen may be wider than one that goes
/// on to the letter after it.
const CLOSE: usize = 8;

/// The last of `ends` the line from `from` is no wider than `width` at, by
/// its place, and the line: looked for from the last back.
fn last_that_fits(
    runs: &Runs<'_>,
    from: usize,
    width: f64,
    ends: &[usize],
) -> Option<(usize, Broken)> {
    let mut found = None;
    let (mut fits, mut over) = (0usize, ends.len());
    let mut step = 1usize;
    while fits < over {
        let at = if found.is_none() {
            over.saturating_sub(step)
        } else {
            fits + (over - fits) / 2
        };
        let broken = broken_at(runs, from, *ends.get(at)?);
        if broken.line.shown() <= width + ROUNDING {
            found = Some((at, broken));
            fits = at + 1;
        } else {
            over = at;
            if ends.len() - over >= CLOSE {
                step = step.saturating_mul(2);
            }
        }
    }
    found
}

/// The line from `from` that ends at `end`.
fn broken_at(runs: &Runs<'_>, from: usize, end: usize) -> Broken {
    let stated = stated_end(runs.text, end);
    let to = end - stated.map_or(0, char::len_utf8);
    let divided = stated.is_none()
        && end < runs.text.len()
        && runs
            .text
            .get(from..to)
            .is_some_and(|line| line.ends_with(SOFT_HYPHEN));
    Broken {
        line: runs.lay(from..to, divided),
        text: from..to,
        next: end,
        stated: stated.is_some(),
    }
}

impl Line {
    /// How wide the line is without the white space that ends it.
    fn shown(&self) -> f64 {
        self.width - self.ending.width
    }

    /// Makes the line `slack` points longer, by the same at each place it
    /// `opens` up between two glyphs before the white space that ends it.
    /// False, changing nothing, where there is none.
    fn stretch(&mut self, slack: f64, opens: impl Fn(&Placed, &Placed) -> bool) -> bool {
        let glyphs: Vec<&Placed> = self
            .segments
            .iter()
            .flat_map(|segment| &segment.glyphs)
            .collect();
        let shown = if self.rtl {
            self.ending.glyphs..glyphs.len()
        } else {
            0..glyphs.len().saturating_sub(self.ending.glyphs)
        };
        // For each glyph of the line, whether it opens up after it.
        let opened: Vec<bool> = glyphs
            .windows(2)
            .enumerate()
            .map(|(at, pair)| match pair {
                [one, next] => at >= shown.start && at + 1 < shown.end && opens(one, next),
                _ => false,
            })
            .collect();
        let places = opened.iter().filter(|opens| **opens).count();
        if places == 0 {
            return false;
        }
        let share = slack / places as f64;
        let mut passed = 0usize;
        let mut opened = opened.into_iter();
        for glyph in self
            .segments
            .iter_mut()
            .flat_map(|segment| &mut segment.glyphs)
        {
            glyph.x += share * passed as f64;
            passed += usize::from(opened.next().unwrap_or(false));
        }
        self.width += slack;
        true
    }
}

/// Whether `c` stands between two words and nothing else, so that a line may
/// widen it: `css-text-3` §7.1's word-separator characters. The fixed spaces,
/// U+3000 among them, are as wide as they say.
fn separates_words(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{A0}' | '\u{1361}' | '\u{10100}' | '\u{10101}' | '\u{1039F}' | '\u{1091F}'
    )
}

/// Whether a line may open up either side of `c`: `css-text-3`'s block
/// scripts, whose characters are each an em box, and its clustered ones,
/// which part their words with no space (Appendix D). Not Korean's letters,
/// whose words spaces part, and whose lines open up at those.
fn stands_apart(c: char) -> bool {
    match script(c) {
        Script::Hangul => false,
        Script::Khmer
        | Script::Lao
        | Script::Myanmar
        | Script::NewTaiLue
        | Script::TaiLe
        | Script::TaiTham
        | Script::TaiViet
        | Script::Thai => true,
        _ => is_east_asian(c),
    }
}

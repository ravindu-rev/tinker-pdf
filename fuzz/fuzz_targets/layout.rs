//! Layout: the box model, margin collapsing, line breaking and fragmentation.
//!
//! The repository's **twenty-fourth** target, and the first whose input is not
//! bytes. Gap 31 argued for two crates rather than one partly on this: `css` is
//! a **parser** — untrusted bytes, a byte corpus, a target in the shape `xml`
//! and `zip_archive` established — and `layout` is an **algorithm**, whose
//! inputs are already-validated structures and whose failure mode is unbounded
//! work rather than a panic on a malformed field. *"A merged crate gets one
//! target that can only exercise the first, and the second is where the
//! quadratic blowups live."*
//!
//! So the body is a **structured generator**: the bytes name a tree of boxes,
//! their styles, their text and their formulas, and the layout engine is
//! driven over it. A target that handed these bytes to a parser would spend
//! its whole session being refused at the door.
//!
//! The control byte picks the **bounds** rather than the input, for gap 18a
//! milestone 8's reason and `css`'s: a target whose limits are all at their
//! shipped defaults never explores a refusal, because a two-hundred-thousand
//! box cap cannot fire inside one iteration.
//!
//! What is asserted beyond "it did not panic":
//!
//! - **Text is conserved.** Every non-whitespace character of the tree appears
//!   on some page, exactly once, in document order — with the text under a
//!   `display: none` excluded, which is the one legitimate way to lose some.
//!   This is gap 31's fourth honesty device and the invariant that survives
//!   every level of CSS partiality: a float that pushed content off the page
//!   bottom, a fragmentation bug that repeated a paragraph, a spine item that
//!   was skipped — every one of them renders beautifully and every one of them
//!   fails here.
//! - **Every budget holds rather than being exceeded and reported.** Boxes,
//!   layout operations and break evaluations, each against the cap the control
//!   byte chose rather than against the shipped one.
//! - **Every number that reaches a page is finite.** A `NaN` width propagates
//!   silently through every comparison it touches and comes out as a page of
//!   nothing.
//! - **Pagination terminates and makes progress.** A page cap that fires is a
//!   refusal; a fragmenter that cut at a position it had already passed would
//!   hang, and libFuzzer's `-timeout` is what reports that.
//! - **Layout is deterministic**, which is ruling 4 asserted on an algorithm
//!   rather than on a rendered page — and it is not free here, because the
//!   warning set is built in a hash map before it is sorted.
//! - **UAX #14's own shape.** Break opportunities are strictly increasing, land
//!   on character boundaries, and end at the end of the text.
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion above is **structural**: a book lays out into at least one
//! page and every run's x, y and width is a finite number. None of them asks
//! whether the result is the one the input describes, so an answer that is
//! well-formed and *wrong* passes exactly as a correct one does.
//!
//! Finite is a long way from right: a layout that put every line in the same
//! place satisfies it. Correctness lives in `crates/tinker-pdf-
//! unicode/tests/uax14_conformance.rs` for line breaking and in the EPUB
//! reftests for the rest.
//!
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_css::cascade::{ComputedStyle, Language};
use tinker_pdf_css::property::{
    BorderStyle, BoxSizing, CaseTransform, Clear, Direction, Display, Float, Hyphens, LengthPercentage,
    LineBreakStrictness,
    LineHeight, ListStyleType, MarginValue, MathShift, MathStyle, Overflow, OverflowWrap,
    PageBreak, PageBreakInside, Sides, Size,
    TextAlign, TextTransform, UnicodeBidi, Visibility, WhiteSpace, WordBreak,
};
use tinker_pdf_layout::limits::MAX_MATH_ASSEMBLY_GLYPHS;
use tinker_pdf_layout::math::{MathChild, MathElement, MathNode, Operator};
use tinker_pdf_layout::metrics::{
    Assembly, AssemblyPart, Construction, FaceMeasures, FixedPitch, FontRequest, Growth,
    MathConstants, MathGlyph, MathInk, MathMetrics, Metrics, StretchAxis, Vertical,
};
use tinker_pdf_layout::uax14::{self, opportunities, Tailoring};
use tinker_pdf_layout::{
    layout_with, BoxNode, Budget, CellSpan, Content, Limits, MathRun, Options,
};

/// The alphabet the generator writes text out of.
///
/// Not `from_utf8_lossy` over the input, and the difference is the point: a
/// mutator that had to discover valid UTF-8 by chance would spend its session
/// on the decoder. These are the characters the line breaker's rules are
/// **about** — an ideograph, a small kana whose class the tailoring decides, a
/// no-break space, a word joiner, a zero-width space, a joiner, a soft hyphen,
/// an opening bracket that must not end a line and a full-width one that may.
const ALPHABET: [char; 25] = [
    'a', 'b', ' ', ' ', '\n', '\t', '-', '.', '0', '9', '(', ')', '\u{6771}', '\u{4eac}',
    '\u{3041}', '\u{3001}', '\u{ff08}', '\u{a0}', '\u{2060}', '\u{200b}', '\u{200d}', '\u{2010}',
    '\u{05d0}', '\u{1f469}', '\u{ad}',
];

/// The elements a formula is written in (MathML Core 2.1): the tokens, which
/// hold characters, and the rest, which hold elements.
const TOKENS: [&str; 5] = ["mi", "mn", "mo", "mtext", "ms"];
const NOTATIONS: [&str; 17] = [
    "math", "mrow", "mspace", "mpadded", "mfrac", "msqrt", "mroot", "msub", "msup", "msubsup",
    "munder", "mover", "munderover", "mmultiscripts", "mprescripts", "menclose", "mstyle",
];

/// What a formula's tokens are written out of: a letter and a digit, and the
/// characters the operator dictionary, the stretching and the invisible
/// operators are about.
const SYMBOLS: [char; 16] = [
    'a', '0', ' ', '+', '(', ')', '|', '{', '\u{221a}', '\u{2211}', '\u{222b}', '\u{2192}',
    '\u{23de}', '\u{302}', '\u{2062}', '\u{5d0}',
];

/// What a formula's attributes that are lengths say, a value that is none
/// among them.
const LENGTHS: [&str; 8] = ["-1em", "0", "2px", "50%", "1.5em", "40px", "thickmathspace", "x"];

/// The bytes, one at a time, wrapping when they run out.
struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
    /// Whether a leaf of the tree may be a formula.
    formulas: bool,
}

impl Bytes<'_> {
    fn next(&mut self) -> u8 {
        if self.data.is_empty() {
            return 0;
        }
        let byte = self.data[self.at % self.data.len()];
        self.at += 1;
        byte
    }

    fn spent(&self) -> bool {
        self.at >= self.data.len()
    }
}

/// A style built out of four bytes.
fn style(bytes: &mut Bytes<'_>, block: bool) -> ComputedStyle {
    let mut style = ComputedStyle::initial();
    let a = bytes.next();
    let b = bytes.next();
    let c = bytes.next();
    let d = bytes.next();
    style.font_size = 4.0 + f64::from(a & 15);
    style.display = if block {
        match a >> 6 {
            0 => Display::Block,
            1 => Display::ListItem,
            2 => Display::InlineBlock,
            _ => Display::Block,
        }
    } else {
        match a >> 6 {
            0 => Display::None,
            _ => Display::Inline,
        }
    };
    let margin = |value: u8| {
        MarginValue::Length(LengthPercentage::Px(f64::from(value as i8) / 4.0))
    };
    style.margin = Sides {
        top: margin(b),
        right: margin(c),
        bottom: margin(c),
        left: margin(b),
    };
    if b & 1 != 0 {
        style.margin.left = MarginValue::Auto;
        style.margin.right = MarginValue::Auto;
    }
    style.padding = Sides::all(LengthPercentage::Px(f64::from(c & 7)));
    style.border_width = Sides::all(f64::from(d & 3));
    style.border_style = Sides::all(if d & 4 != 0 {
        BorderStyle::Solid
    } else {
        BorderStyle::None
    });
    style.box_sizing = if d & 8 != 0 {
        BoxSizing::BorderBox
    } else {
        BoxSizing::ContentBox
    };
    style.width = if b & 2 != 0 {
        Size::Length(LengthPercentage::Percent(f64::from(c) / 2.0))
    } else {
        Size::Auto
    };
    style.height = if b & 4 != 0 {
        Size::Length(LengthPercentage::Px(f64::from(c)))
    } else {
        Size::Auto
    };
    style.line_height = match d >> 6 {
        0 => LineHeight::Normal,
        1 => LineHeight::Number(1.0 + f64::from(c & 3)),
        _ => LineHeight::Px(f64::from(c & 63)),
    };
    style.text_align = match (c >> 6, d & 1) {
        (0, 0) => TextAlign::Left,
        (0, _) => TextAlign::Start,
        (1, 0) => TextAlign::Right,
        (1, _) => TextAlign::End,
        (2, _) => TextAlign::Center,
        _ => TextAlign::Justify,
    };
    // `direction` moves where a line starts and which side a marker stands
    // on, and `unicode-bidi` makes an inline box an embedding every piece
    // inside it carries: a stack the generator's nesting deepens.
    style.direction = if (a ^ b) & 1 != 0 {
        Direction::Rtl
    } else {
        Direction::Ltr
    };
    // A soft hyphen is a break that measures nothing until it is taken and
    // a hyphen's width when it is, and `hyphens: none` takes it away;
    // `hyphens: auto` adds a dictionary's points where the language has a
    // table (this target builds with the tables), and none where it has not.
    style.hyphens = match (a ^ d) & 6 {
        2 | 6 => Hyphens::None,
        4 => Hyphens::Auto,
        _ => Hyphens::Manual,
    };
    style.language = match (c ^ d) & 3 {
        0 => None,
        1 => Language::new("en-GB"),
        2 => Language::new("nl"),
        _ => Language::new("xx"),
    };
    style.unicode_bidi = match (b ^ c) & 3 {
        0 => UnicodeBidi::Normal,
        1 => UnicodeBidi::Embed,
        2 => UnicodeBidi::Isolate,
        _ => UnicodeBidi::Plaintext,
    };
    style.text_indent = LengthPercentage::Px(f64::from(d as i8));
    style.white_space = match (b >> 3) & 7 {
        0 | 1 | 2 => WhiteSpace::Normal,
        3 => WhiteSpace::NoWrap,
        4 => WhiteSpace::Pre,
        5 => WhiteSpace::PreWrap,
        _ => WhiteSpace::PreLine,
    };
    style.page_break_before = match (d >> 4) & 3 {
        0 | 1 => PageBreak::Auto,
        2 => PageBreak::Always,
        _ => PageBreak::Avoid,
    };
    style.page_break_after = match (c >> 4) & 3 {
        0 | 1 => PageBreak::Auto,
        2 => PageBreak::Always,
        _ => PageBreak::Avoid,
    };
    style.page_break_inside = if a & 16 != 0 {
        PageBreakInside::Avoid
    } else {
        PageBreakInside::Auto
    };
    style.orphans = 1 + u16::from(a & 3);
    style.widows = 1 + u16::from(b & 3);
    style.overflow_wrap = match (a >> 2) & 3 {
        0 | 1 => OverflowWrap::Normal,
        2 => OverflowWrap::BreakWord,
        _ => OverflowWrap::Anywhere,
    };
    style.line_break = match (b >> 6) & 3 {
        0 => LineBreakStrictness::Auto,
        1 => LineBreakStrictness::Loose,
        2 => LineBreakStrictness::Strict,
        _ => LineBreakStrictness::Anywhere,
    };
    style.word_break = match (c >> 2) & 3 {
        0 | 1 => WordBreak::Normal,
        2 => WordBreak::BreakAll,
        _ => WordBreak::KeepAll,
    };
    style.list_style_type = match (d >> 2) & 3 {
        0 => ListStyleType::Disc,
        1 => ListStyleType::Decimal,
        2 => ListStyleType::LowerRoman,
        _ => ListStyleType::None,
    };
    style.visibility = if a & 32 != 0 {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };
    // `text-transform` changes how many characters a run has, so every length
    // a line breaker holds about its text can be wrong after it — the reason it
    // is in the generator.
    style.text_transform = TextTransform {
        case: match (a >> 6) & 3 {
            0 => CaseTransform::None,
            1 => CaseTransform::Uppercase,
            2 => CaseTransform::Lowercase,
            _ => CaseTransform::Capitalize,
        },
        full_width: (a ^ d) & 15 == 5,
        full_size_kana: (b ^ d) & 7 == 5,
    };
    // `overflow` takes what a block-axis clip cuts out of the column and keeps
    // it as runs laid out and not painted, and makes every `hidden` box a
    // formatting context of its own: the conservation equality below is the
    // assertion that the clip hides the text and loses none of it.
    let overflow = match (c ^ d) & 3 {
        0 => Overflow::Hidden,
        1 => Overflow::Clip,
        _ => Overflow::Visible,
    };
    style.overflow_x = overflow;
    style.overflow_y = overflow;
    style.float = match (d >> 4) & 3 {
        1 => Float::Left,
        2 => Float::Right,
        _ => Float::None,
    };
    style.clear = match (c >> 4) & 3 {
        1 => Clear::Left,
        2 => Clear::Both,
        _ => Clear::None,
    };
    style
}

/// A subtree. The generator's own depth is capped well below the layout crate's
/// so that a hostile input exercises the crate's cap rather than this file's
/// stack.
///
/// # Nine rather than twelve, and gap 31 milestone 13's session is why
///
/// **Layout work is exponential in nesting depth**, and the first campaign this
/// target ever ran measured it: a **107-byte** input built a tree of about
/// twenty elements and cost **443 137 boxes, 3 899 421 break evaluations and
/// 354 618 float examinations**, on a single page, in **22 seconds**. The
/// mechanism is the one `MAX_LAYOUT_WORK`'s ledger already names for tables —
/// a shrink-to-fit container lays its contents out three times, twice to
/// measure and once to set — applied at every level, so twelve levels is 3^12
/// and 3^12 is 531 441. The measured box count is within a fifth of it.
///
/// The engine is not wrong here and the caps are not either: the work **is**
/// bounded, and the input above is refused by name if any of the three totals
/// is lowered. What twelve levels bought was a session that spent its whole
/// budget on a handful of inputs, which is gap 24 milestone 5's finding about
/// `crypt` arriving in a different crate — a target that survives without
/// executing anything has not been fuzzed.
///
/// Nine keeps every branch reachable. `Refusal::TooDeep` fires from the
/// `max_depth` knob's two small values, exactly as it did at twelve — the
/// knob's roomiest value is 256 and this generator could never reach that from
/// either number — and 3^9 is twenty-seven times cheaper.
///
/// **What is not fixed is that the multiplier exists**, and it is written down
/// in `MAX_LAYOUT_WORK`'s own ledger rather than here: a hostile chapter can
/// still buy the whole work budget out of a few hundred bytes of deeply nested
/// markup, and what stands between that and an unbounded engine is the budget
/// alone. Memoising a sublayout's measurement is the fix and it is not this
/// milestone's.
fn node(bytes: &mut Bytes<'_>, depth: usize) -> BoxNode {
    let shape = bytes.next();
    let block = depth == 0 || shape & 1 != 0;
    if bytes.formulas && shape & 6 == 6 {
        return BoxNode::math(formula(bytes, depth + 1));
    }
    let style = style(bytes, block);
    if depth >= 9 || shape & 2 != 0 || bytes.spent() {
        let count = usize::from(shape >> 3) + 1;
        let mut text = String::new();
        for _ in 0..count {
            text.push(ALPHABET[usize::from(bytes.next()) % ALPHABET.len()]);
        }
        return BoxNode::text(style, text);
    }
    let count = usize::from((shape >> 2) & 7) + 1;
    let mut children = Vec::new();
    for _ in 0..count {
        children.push(node(bytes, depth + 1));
        if bytes.spent() {
            break;
        }
    }
    BoxNode::element(style, children)
}

/// A formula, or an element of one: a token, or a notation round children that
/// are elements again or, one in eight, a box of the flow: what an `mtext` with
/// markup in it is, or a table.
fn formula(bytes: &mut Bytes<'_>, depth: usize) -> MathNode {
    let shape = bytes.next();
    let mut style = style(bytes, true);
    let more = bytes.next();
    style.display = if more & 1 != 0 {
        Display::Math
    } else {
        Display::InlineMath
    };
    style.math_style = if more & 2 != 0 {
        MathStyle::Normal
    } else {
        MathStyle::Compact
    };
    style.math_shift = if more & 4 != 0 {
        MathShift::Normal
    } else {
        MathShift::Compact
    };
    let length = LENGTHS[usize::from(more >> 4) % LENGTHS.len()];
    let flag = if more & 8 != 0 { "true" } else { "false" };
    let attribute = |name: &str| match name {
        "width" | "height" | "depth" | "lspace" | "rspace" | "voffset" | "linethickness"
        | "minsize" | "maxsize" => Some(length),
        "accent" | "accentunder" | "stretchy" | "symmetric" | "largeop" | "movablelimits" => {
            // Absent as often as stated, for the dictionary to answer.
            (more & 128 != 0).then_some(flag)
        }
        _ => None,
    };
    if depth >= 9 || shape & 1 != 0 || bytes.spent() {
        let name = TOKENS[usize::from(shape >> 1) % TOKENS.len()];
        let mut text = String::new();
        for _ in 0..usize::from(shape >> 6) + 1 {
            text.push(SYMBOLS[usize::from(bytes.next()) % SYMBOLS.len()]);
        }
        let element = MathElement::read(name, attribute, &text, None);
        return MathNode::new(element, style, Vec::new());
    }
    let name = NOTATIONS[usize::from(shape >> 3) % NOTATIONS.len()];
    let mut children = Vec::new();
    for _ in 0..usize::from((shape >> 1) & 3) + 1 {
        children.push(match bytes.next() & 15 {
            7 => MathChild::Box {
                node: Box::new(node(bytes, depth + 1)),
                space_like: false,
                centred: false,
            },
            15 => MathChild::Box {
                node: Box::new(table(bytes, depth + 1)),
                space_like: false,
                centred: true,
            },
            _ => formula(bytes, depth + 1).into(),
        });
        if bytes.spent() {
            break;
        }
    }
    MathNode::new(MathElement::read(name, attribute, "", None), style, children)
}

/// A table in a formula: up to four rows of up to four entries, an entry round
/// a row of the formula, over as many columns and rows as a byte says.
fn table(bytes: &mut Bytes<'_>, depth: usize) -> BoxNode {
    let styled = |bytes: &mut Bytes<'_>, display: Display| {
        let mut style = style(bytes, true);
        style.display = display;
        style
    };
    let shape = bytes.next();
    let whole = styled(bytes, Display::Table);
    let mut rows = Vec::new();
    for _ in 0..usize::from(shape & 3) + 1 {
        let row = styled(bytes, Display::TableRow);
        let mut entries = Vec::new();
        for _ in 0..usize::from((shape >> 2) & 3) + 1 {
            let entry = styled(bytes, Display::TableCell);
            let span = bytes.next();
            let content = vec![BoxNode::math(formula(bytes, depth + 1))];
            entries.push(BoxNode {
                span: CellSpan {
                    columns: u32::from(span & 3),
                    rows: u32::from((span >> 2) & 3),
                },
                ..BoxNode::element(entry, content)
            });
            if bytes.spent() {
                break;
            }
        }
        rows.push(BoxNode::element(row, entries));
        if bytes.spent() {
            break;
        }
    }
    BoxNode::element(whole, rows)
}

/// The text a correct layout must produce: everything but what a
/// `display: none` removed, with the white space taken out.
///
/// A second walk of the tree rather than a call to `BoxNode::source_text`, and
/// deliberately so: the crate's own function includes the hidden subtrees,
/// because the *facade* compares against the spine and needs it to. Here the
/// comparison is against what layout produced, so the one legitimate way to
/// lose text has to be modelled — and modelling it in six lines beside the
/// assertion is what keeps the assertion an equality.
fn expected(node: &BoxNode, out: &mut String) {
    if node.style.display == Display::None {
        return;
    }
    match &node.content {
        Content::Text(text) => out.extend(text.chars().filter(|c| !c.is_whitespace())),
        Content::Children(children) => {
            for child in children {
                expected(child, out);
            }
        }
        // CSS 2.2 §3.1: a replaced element's content is "outside the scope of
        // the CSS formatting model", so it contributes no characters and the
        // conservation equality must not expect any. Written out rather than
        // caught by a wildcard, because a wildcard here is what would let the
        // *next* variant be added without anyone deciding what it conserves.
        Content::Replaced(_) => {}
        Content::Math(formula) => expected_of(formula, out),
    }
}

/// The one of the characters that `text-transform` makes of one another which stands for
/// them all, of those that [`ALPHABET`] has.
fn folded(c: char) -> char {
    let narrow = match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
        '\u{3042}' => '\u{3041}',
        _ => c,
    };
    narrow.to_ascii_lowercase()
}

/// [`expected`] of a formula: its tokens' characters, in the order they are
/// written, and before what a radical covers its sign. A token holds what
/// `text-transform` made of them, which is folded back here as it is on the
/// page.
fn expected_of(element: &MathNode, out: &mut String) {
    if let MathElement::Token { text, .. } | MathElement::Operator(Operator { text, .. }) =
        element.element()
    {
        let drawn = text.chars().filter(|c| !c.is_whitespace());
        out.extend(drawn.map(folded));
    }
    // An `mroot` that is not a base and an index is a row (MathML Core 3.3.3).
    let radical = match element.element() {
        MathElement::SquareRoot => true,
        MathElement::Root => element.children().len() == 2,
        _ => false,
    };
    if radical {
        out.push('\u{221a}');
    }
    for child in element.children() {
        match child {
            MathChild::Math(element) => expected_of(element, out),
            MathChild::Box { node, .. } => expected(node, out),
        }
    }
}

/// [`FixedPitch`], and where there are bytes for it a face with a word on how
/// its glyphs grow, made of the input's own: sizes in no order, parts whose
/// connectors are longer than they are, an assembly that repeating does not
/// lengthen, whatever a damaged table states.
struct Face<'a> {
    plain: FixedPitch,
    grows_by: &'a [u8],
}

impl Face<'_> {
    /// From the last byte back, which the tree is made of last.
    fn byte(&self, at: usize) -> u8 {
        let last = self.grows_by.len() - 1;
        self.grows_by[last - at % self.grows_by.len()]
    }

    /// Up to four ems.
    fn length(&self, at: usize, font: &FontRequest<'_>) -> f64 {
        f64::from(self.byte(at)) * font.size / 64.0
    }
}

impl Metrics for Face<'_> {
    fn advance(&self, ch: char, font: &FontRequest<'_>) -> f64 {
        self.plain.advance(ch, font)
    }

    fn vertical(&self, font: &FontRequest<'_>) -> Vertical {
        self.plain.vertical(font)
    }

    fn math(&self) -> Option<&dyn MathMetrics> {
        (!self.grows_by.is_empty()).then_some(self)
    }
}

impl MathMetrics for Face<'_> {
    fn constants(&self, font: &FontRequest<'_>) -> MathConstants {
        let em = font.size;
        MathConstants {
            display_operator_min_height: self.length(0, font),
            ..MathConstants::fallback(&FaceMeasures {
                em,
                x_height: em * 0.5,
                rule: em * 0.05,
                subscript_offset: em * 0.15,
                superscript_offset: em * 0.35,
            })
        }
    }

    fn width(&self, text: &str, font: &FontRequest<'_>) -> f64 {
        self.measure(text, font)
    }

    fn ink(&self, text: &str, font: &FontRequest<'_>) -> MathInk {
        let line = self.vertical(font);
        MathInk {
            ascent: line.ascent,
            descent: line.descent,
            italic: self.length(text.len(), font),
            accent: None,
        }
    }

    fn glyph(&self, glyph: MathGlyph, font: &FontRequest<'_>) -> (f64, MathInk) {
        match glyph {
            MathGlyph::Char(c) => {
                let mut text = [0; 4];
                let text = c.encode_utf8(&mut text);
                (self.width(text, font), self.ink(text, font))
            }
            MathGlyph::Glyph { id, .. } => {
                let at = usize::from(id);
                let ink = MathInk {
                    ascent: self.length(at + 1, font),
                    descent: self.length(at + 2, font) - font.size,
                    italic: self.length(at + 3, font),
                    accent: (self.byte(at) & 1 != 0).then(|| self.length(at + 4, font)),
                };
                (self.length(at, font), ink)
            }
        }
    }

    fn growth(&self, glyph: MathGlyph, axis: StretchAxis, font: &FontRequest<'_>) -> Growth {
        let MathGlyph::Char(of) = glyph else {
            return Growth::Fixed;
        };
        let at = of as usize + usize::from(axis == StretchAxis::Block);
        let shape = self.byte(at);
        let glyph = |n: u8| MathGlyph::Glyph {
            of,
            id: u16::from(n),
        };
        match shape & 3 {
            0 => return Growth::Unstated,
            1 => return Growth::Fixed,
            _ => {}
        }
        let parts = usize::from(shape >> 5);
        Growth::Stated(Construction {
            sizes: (0..usize::from((shape >> 2) & 3))
                .map(|n| (glyph(self.byte(at + n)), self.length(at + n + 1, font)))
                .collect(),
            assembly: (parts > 0).then(|| Assembly {
                parts: (0..parts)
                    .map(|n| at + n * 5)
                    .map(|at| AssemblyPart {
                        glyph: glyph(self.byte(at)),
                        measure: self.length(at + 1, font),
                        start: self.length(at + 2, font),
                        end: self.length(at + 3, font),
                        extender: self.byte(at + 4) & 1 != 0,
                    })
                    .collect(),
                min_overlap: self.length(at + 9, font),
                italic: self.length(at + 10, font),
            }),
        })
    }

    fn covers(&self, ch: char, _: &FontRequest<'_>) -> bool {
        self.byte(ch as usize) & 1 != 0
    }

    fn mirrored(&self, ch: char, _: &FontRequest<'_>) -> MathGlyph {
        match self.byte(ch as usize) & 3 {
            0 => MathGlyph::Char(ch),
            1 => MathGlyph::Char(')'),
            _ => MathGlyph::Glyph { of: ch, id: 9 },
        }
    }
}

// **Two control bytes, not one, and that is milestone 13's correction.**
//
// This target took one byte and read five two-bit fields out of it. Five
// two-bit fields need ten bits, and the fifth was written `(knobs >> 8) & 3` —
// a `u8` shifted right by eight, which `#[deny(arithmetic_overflow)]` refuses.
// **So this target never compiled**, and nothing said so: `cargo fuzz build`
// needs libFuzzer, which is unavailable on `x86_64-pc-windows-msvc`, and the
// `cargo check` job that stands in for it does not reach the body of a
// `fuzz_target!` without `--cfg fuzzing`. Gap 29 found four of eleven targets
// in the same state and made `cargo check` on this crate a CI job for it; this
// is the hole that check still has, found by the first session that ran the
// target on Linux.
fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(2));
    let knobs = control.first().copied().unwrap_or(0);
    let more = control.get(1).copied().unwrap_or(0);

    // Small enough that every cap is crossable inside one iteration, and varied
    // enough that both sides of each are reachable from one corpus.
    let (max_depth, max_boxes) = match knobs & 3 {
        0 => (2, 4),
        1 => (8, 32),
        2 => (64, 4_096),
        _ => (256, 2_097_152),
    };
    let max_break_work = match (knobs >> 2) & 3 {
        0 => 8,
        1 => 128,
        2 => 8_192,
        _ => 4_000_000,
    };
    let max_pages = match (knobs >> 4) & 3 {
        0 => 1,
        1 => 4,
        2 => 256,
        _ => 65_536,
    };
    // Milestone 10's third work total. The small values are the interesting
    // ones: a book of floats past this refuses, and the assertion that matters
    // is that it refuses **by name** rather than by running for ever.
    let max_layout_work = match more & 3 {
        0 => 0,
        1 => 64,
        2 => 4_096,
        _ => 16_000_000,
    };
    let (width, height) = match (knobs >> 6) & 3 {
        // A page one point wide is where `overflow-wrap`, the last-resort
        // character break and the "nothing fits" warning all live.
        0 => (1.0, 1.0),
        1 => (12.0, 20.0),
        2 => (200.0, 60.0),
        _ => (432.0, 648.0),
    };
    let limits = Limits {
        max_depth,
        max_boxes,
        max_break_work,
        max_layout_work,
        max_pages,
        ..Limits::DEFAULT
    };

    let mut bytes = Bytes {
        data: body,
        at: 0,
        // One value of four, so that a tree of boxes alone stays reachable by
        // the shape of its bytes.
        formulas: (more >> 2) & 3 == 2,
    };
    let tree = node(&mut bytes, 0);
    let options = Options::new(width, height);
    let metrics = Face {
        plain: FixedPitch::COURIER,
        // The next bit, where there are formulas.
        grows_by: if bytes.formulas && more & 16 != 0 {
            body
        } else {
            &[]
        },
    };

    let mut budget = Budget::new(&limits);
    let Ok(laid) = layout_with(&tree, &metrics, &options, &limits, &mut budget) else {
        return;
    };

    assert!(budget.boxes() <= limits.max_boxes, "the box total was exceeded rather than refused");
    assert!(
        budget.breaks() <= limits.max_break_work,
        "the break total was exceeded rather than refused"
    );
    assert!(
        budget.layout() <= limits.max_layout_work,
        "the float total was exceeded rather than refused"
    );
    assert!(
        laid.pages.len() <= limits.max_pages,
        "the page cap was exceeded rather than refused"
    );
    assert!(!laid.pages.is_empty(), "a book laid out into no pages at all");

    // Gap 31's fourth honesty device, on trees nobody wrote.
    let mut wanted = String::new();
    expected(&tree, &mut wanted);
    // Folded because `text-transform` is in the generator, and it is the one
    // legitimate way for a character to change: `a` and `b` are the only cased
    // letters in `ALPHABET`, so their capitals, the full-width forms of its
    // ASCII and the full size of its one small kana are the only things a
    // transform can produce, and folding both sides keeps this an equality.
    let wanted: String = wanted.chars().map(folded).collect();
    let got: String = laid
        .text()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(folded)
        .collect();
    assert!(
        got == wanted,
        "text conservation failed: {} characters in, {} out",
        wanted.chars().count(),
        got.chars().count()
    );

    for page in &laid.pages {
        for run in &page.runs {
            assert!(run.x.is_finite(), "a run's x is not finite");
            assert!(run.y.is_finite(), "a run's y is not finite");
            assert!(run.width.is_finite(), "a run's width is not finite");
            assert!(run.font_size.is_finite() && run.font_size > 0.0);
            if let Some(MathRun::Grown {
                parts,
                ascent,
                descent,
            }) = &run.math
            {
                assert!(ascent.is_finite() && descent.is_finite());
                assert!((1..=MAX_MATH_ASSEMBLY_GLYPHS).contains(&parts.len()));
                assert!(parts.iter().all(|part| part.x.is_finite() && part.y.is_finite()));
            }
        }
        for fragment in &page.boxes {
            assert!(fragment.x.is_finite() && fragment.y.is_finite());
            assert!(fragment.width.is_finite() && fragment.width >= 0.0);
            assert!(fragment.height.is_finite() && fragment.height >= 0.0);
        }
    }

    // Ruling 10's shape: one entry per warning, with a count.
    for (index, (warning, count)) in laid.warnings.iter().enumerate() {
        assert!(*count > 0, "a warning was recorded zero times");
        assert!(
            !laid.warnings[..index]
                .iter()
                .any(|(earlier, _)| earlier == warning),
            "a warning was recorded twice instead of counted"
        );
    }

    // Ruling 4, on the algorithm. The warning list is built in a hash map and
    // sorted afterwards, so this is a real assertion rather than a tautology.
    let mut again_budget = Budget::new(&limits);
    let again = layout_with(&tree, &metrics, &options, &limits, &mut again_budget)
        .expect("the same tree refused on a second run");
    assert!(again.warnings == laid.warnings, "layout is not deterministic");
    assert_eq!(again.pages.len(), laid.pages.len());
    assert_eq!(again.text(), laid.text());

    // UAX #14's own shape, over the text this tree happens to hold.
    let source = tree.source_text();
    for tailoring in [
        Tailoring::default(),
        Tailoring::UAX14,
        Tailoring {
            strictness: uax14::LineBreakStrictness::Anywhere,
            word_break: uax14::WordBreak::Normal,
        },
    ] {
        let at = opportunities(&source, tailoring);
        let mut previous = 0usize;
        for opportunity in &at {
            assert!(opportunity.at > previous, "break opportunities are not increasing");
            assert!(
                source.is_char_boundary(opportunity.at),
                "a break opportunity is inside a character"
            );
            previous = opportunity.at;
        }
        if !source.is_empty() {
            assert_eq!(
                at.last().map(|o| o.at),
                Some(source.len()),
                "the end of the text is not a break opportunity"
            );
        }
    }
});

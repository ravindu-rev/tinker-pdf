//! A rich text set in the box of a look: what an editor draws a free text annotation and a
//! field of rich text by (`docs/design/annotation-looks.md`, *Rich text*).
//!
//! It is laid out as markup in a box is ([`crate::HtmlBox`]), by the one reader, cascade,
//! layout and painter there are, over a style sheet that says what a rich text is over:
//! what the `/DA` and the `/Q` beside it have for what neither it nor its `/DS` says, and
//! the faces that 12.7.3.4 has it look for first, which are the document's own.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_cos::appearance::{
    nearest_standard, RichTextAsked, RichTextFault, RichTextLine, RichTextLines, RichTextSet,
    RichTexts, StandInAsked,
};
use tinker_pdf_cos::build::DocumentBuilder;
use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::property::{Display, FontFamily, FontStyle, WhiteSpace};
use tinker_pdf_font::{face_of, glyph_name_for_char, Cff, Sfnt};
use tinker_pdf_layout::grapheme::Units;
use tinker_pdf_layout::TextRun;
use tinker_pdf_shape::unicode::canonical_composite;

use super::declared::written;
use super::form_fonts::{family_of, FormFonts, REACH};
use super::{keyword_of, warn_of_sheets, FontStretch, Readied, RichTextWarning, NAME, STYLESHEET};
use crate::cbz::ArchiveWarning;
use crate::epub::read::{NoResources, Reading, Resources, Unavailable};
use crate::epub::typeface::{style_distance, weight_distance};
use crate::epub::xhtml::{Child, Dom, Node};
use crate::epub::{self, BookLayout, Composed, Limits, Loose, Sheet, MAX_PAGE_SIDE};
use crate::standalone::DataUrls;
use crate::typography::Typography;

/// What sets the rich text of the editors that this crate hands out.
#[derive(Debug)]
pub(crate) struct Setter;

/// Where the text says nothing of its direction, each paragraph goes the way that its first
/// letter does, as the plain text beside it does.
const BY_FIRST_LETTER: &str = "address, blockquote, body, center, dd, div, dt, h1, h2, h3, h4, \
     h5, h6, li, p, pre, td, th { unicode-bidi: plaintext }";

/// A page that no text fits, which is the least that there is.
const TO_MEASURE_ON: (f64, f64) = (1.0, 1.0);

/// How far past an edge of its box what fits may go, in points.
const NEAR: f64 = 1e-6;

impl RichTexts for Setter {
    fn set(&self, asked: &RichTextAsked<'_>) -> Result<RichTextSet, RichTextFault> {
        if asked.width.max(asked.height) > MAX_PAGE_SIDE {
            return Err(RichTextFault::Unset);
        }
        let limits = Limits::DEFAULT;
        let mut text = Text::read(asked, &limits)?;
        let (size, smaller) = asked.sizes.split_first().ok_or(RichTextFault::Unset)?;
        let mut composed = text.composed(*size, &limits)?;
        if text.stand_in(asked, &composed.undrawn())? {
            composed = text.composed(*size, &limits)?;
            if let Some((run, at)) = composed.undrawn().first() {
                return Err(RichTextFault::Undrawn(first_of(run, at)));
            }
        }
        if asked.lines == RichTextLines::Own {
            text.fit_the_page_to(&composed)?;
            composed = text.composed(*size, &limits)?;
        } else if let Some(shrunk) = text.shrunk(&composed, smaller, &limits)? {
            composed = shrunk;
        }
        // What it says may all be in what is not shown.
        let ends = composed.outer_lines().ok_or(RichTextFault::Empty)?;
        let [first, last] = ends.map(|(baseline, size)| RichTextLine { baseline, size });
        let mut builder = DocumentBuilder::new();
        let laid = composed.write(&mut DataUrls(&text.faces), &mut builder, &limits);
        Ok(RichTextSet {
            faults: faults_of(&text.warnings, text.unstretched(), &laid.warnings),
            first,
            last,
            page: builder.finish(),
        })
    }
}

/// A rich text that is being set.
struct Text<'d> {
    dom: Dom,
    /// What each element of it asks for its letters.
    asks: Vec<Ask>,
    lines: RichTextLines,
    /// The white space that each element is given, where the lines are broken nowhere.
    white_space: Vec<&'static str>,
    faces: Faces<'d>,
    /// The style sheet, but for the faces and the size.
    sheet: String,
    page: (f64, f64),
    warnings: Vec<RichTextWarning>,
}

/// What an element asks for its letters.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    families: Vec<FontFamily>,
    weight: u16,
    style: FontStyle,
    stretch: FontStretch,
}

impl<'d> Text<'d> {
    fn read(asked: &RichTextAsked<'d>, limits: &Limits) -> Result<Text<'d>, RichTextFault> {
        let Readied {
            mut dom,
            stretches,
            mut warnings,
            counted,
            ..
        } = Readied::of(asked.text, asked.default_style, limits)
            .map_err(|_| RichTextFault::Unread)?;
        if warnings.contains(&RichTextWarning::Truncated) {
            return Err(RichTextFault::Unread);
        }
        if !texts_of(&dom).any(|text| text.chars().any(|c| !c.is_whitespace())) {
            return Err(RichTextFault::Empty);
        }
        clear_blank_paragraphs(&mut dom);
        if let (Some(language), Some(outermost)) = (asked.language, dom.nodes.first_mut()) {
            let lang = ("lang".to_owned(), language.to_owned());
            outermost.attributes.push(lang);
        }
        let mut sheet = STYLESHEET.to_owned() + &over(asked);
        if !dom.nodes.iter().any(states_direction) {
            sheet.push_str(BY_FIRST_LETTER);
        }
        let page = match asked.lines {
            RichTextLines::Own => TO_MEASURE_ON,
            RichTextLines::Broken | RichTextLines::One => (asked.width, asked.height),
        };
        let styled = epub::styled(&mut NoResources, NAME, dom, &on(page, &sheet), limits);
        let mut reading = styled.map_err(|_| RichTextFault::Unset)?;
        warn_of_sheets(&reading, &counted, &mut warnings);
        let styles = &reading.styles.styles;
        match asked.lines {
            RichTextLines::Broken => {}
            RichTextLines::One => {
                if !cut_to_a_line(&mut reading.dom, styles) {
                    return Err(RichTextFault::Empty);
                }
            }
            RichTextLines::Own => {
                if !break_at_line_feeds(&mut reading.dom, styles, limits.layout.max_boxes) {
                    return Err(RichTextFault::Unset);
                }
            }
        }
        let mut white_space = Vec::new();
        if asked.lines != RichTextLines::Broken {
            white_space.extend(styles.iter().map(|style| match style.white_space {
                WhiteSpace::Pre | WhiteSpace::PreWrap => "pre",
                WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine => "nowrap",
            }));
        }
        let asks = asks_of(&reading, &stretches);
        let mut faces = Faces {
            form: FormFonts::of(asked.doc, asked.font),
            characters: characters_of(&reading.dom),
            families: BTreeMap::new(),
            declared: Vec::new(),
        };
        for ask in &asks {
            faces.lend(ask);
        }
        Ok(Text {
            dom: reading.dom,
            asks,
            lines: asked.lines,
            white_space,
            faces,
            sheet,
            page,
            warnings,
        })
    }

    /// It laid out with `size` points where nothing in it says a size.
    fn composed(&self, size: f64, limits: &Limits) -> Result<Composed, RichTextFault> {
        let mut dom = self.dom.clone();
        // An element's families are its parent's where it says none.
        let mut lists: Vec<String> = Vec::with_capacity(self.asks.len());
        for (node, ask) in dom.nodes.iter_mut().zip(&self.asks) {
            let list = self.faces.list(ask);
            let around = node.parent.and_then(|parent| lists.get(parent));
            if around != Some(&list) {
                let style = node.style.get_or_insert_with(String::new);
                *style += &format!(";font-family:{list}!important");
            }
            lists.push(list);
        }
        for (node, white_space) in dom.nodes.iter_mut().zip(&self.white_space) {
            let style = node.style.get_or_insert_with(String::new);
            *style += &format!(";white-space:{white_space}!important");
        }
        let mut author = format!("{}html{{font-size:{size}pt}}", self.sheet);
        self.faces.declare(&mut author);
        let mut resources = DataUrls(&self.faces);
        let markup = Loose::Markup(dom);
        let sheet = on(self.page, &author);
        let composed = epub::compose(&mut resources, NAME, markup, &sheet, limits);
        match composed.defect() {
            Some(_) => Err(RichTextFault::Unset),
            None => Ok(composed),
        }
    }

    /// Makes its page as large as `composed`, it laid out in lines that are broken nowhere.
    fn fit_the_page_to(&mut self, composed: &Composed) -> Result<(), RichTextFault> {
        let [left, foot, right, top] = composed.overflow();
        self.page.0 += left + right;
        self.page.1 += foot + top;
        match self.page.0.max(self.page.1) > MAX_PAGE_SIDE {
            true => Err(RichTextFault::Unset),
            false => Ok(()),
        }
    }

    /// How far `composed`, it laid out, goes past the left, the right, the foot and the head of
    /// its box. How high one line is alters nothing of where it is.
    fn past(&self, composed: &Composed) -> [f64; 4] {
        let [left, foot, right, top] = composed.overflow();
        let (foot, top) = match self.lines {
            RichTextLines::One => (0.0, 0.0),
            RichTextLines::Broken | RichTextLines::Own => (foot, top),
        };
        [left, right, foot, top].map(|past| past.max(NEAR))
    }

    /// It laid out at the first of `sizes`, the larger before the smaller, at which all of it is
    /// in its box, or no more of it is past an edge than at the last. `None` where that is so
    /// of `composed`, which it is at a size before those.
    fn shrunk(
        &self,
        composed: &Composed,
        sizes: &[f64],
        limits: &Limits,
    ) -> Result<Option<Composed>, RichTextFault> {
        let now = self.past(composed);
        let Some((last, mut between)) = sizes.split_last().filter(|_| now != [NEAR; 4]) else {
            return Ok(None);
        };
        let mut found = self.composed(*last, limits)?;
        let least = self.past(&found);
        let is_as_good =
            |past: [f64; 4]| past.iter().zip(least).all(|(past, least)| *past <= least);
        if is_as_good(now) {
            return Ok(None);
        }
        loop {
            let (larger, rest) = between.split_at(between.len() / 2);
            let Some((size, smaller)) = rest.split_first() else {
                return Ok(Some(found));
            };
            let at_size = self.composed(*size, limits)?;
            if is_as_good(self.past(&at_size)) {
                found = at_size;
                between = larger;
            } else {
                between = smaller;
            }
        }
    }

    /// Has faces stand in for what of the text no other draws, and says whether there is
    /// any.
    fn stand_in(
        &mut self,
        asked: &RichTextAsked<'_>,
        undrawn: &[(&TextRun, Range<usize>)],
    ) -> Result<bool, RichTextFault> {
        for (run, at) in undrawn {
            if !self.faces.stand_in(asked, run, at.clone()) {
                return Err(RichTextFault::Undrawn(first_of(run, at)));
            }
        }
        Ok(!undrawn.is_empty())
    }

    /// How many elements ask for a width that the face they are set in has not.
    fn unstretched(&self) -> usize {
        let mut count = 0;
        for (ask, node) in self.asks.iter().zip(&self.dom.nodes) {
            let around = node.parent.and_then(|parent| self.asks.get(parent));
            let is_said = around.is_none_or(|around| {
                (around.stretch, &around.families) != (ask.stretch, &ask.families)
            });
            count += usize::from(is_said && self.faces.width_of(ask) != ask.stretch);
        }
        count
    }
}

/// `author` over a page of the size of the box.
fn on(page: (f64, f64), author: &str) -> Sheet<'_> {
    Sheet {
        author,
        layout: BookLayout {
            page,
            ..BookLayout::default()
        },
        typography: Typography::default(),
        margin: 0.0,
        paginated: false,
    }
}

/// What the text is over where neither it nor its default style says: the rule of the root.
fn over(asked: &RichTextAsked<'_>) -> String {
    let family = written(&FontFamily::Named(family_of(asked.base_font).to_owned()));
    let weight = if asked.bold { "bold" } else { "normal" };
    let style = if asked.italic { "italic" } else { "normal" };
    let [r, g, b] = asked
        .color
        .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    let align = match asked.quadding {
        1 => "center",
        2 => "right",
        _ => "left",
    };
    format!(
        "html{{font-family:{family};font-weight:{weight};font-style:{style};\
         color:rgb({r},{g},{b});text-align:{align}}}"
    )
}

/// Whether an element says which way its text goes.
fn states_direction(node: &Node) -> bool {
    let style = node.style.as_deref().unwrap_or_default();
    node.attr("dir").is_some() || style.to_ascii_lowercase().contains("direction")
}

fn texts_of(dom: &Dom) -> impl Iterator<Item = &str> {
    let children = dom.nodes.iter().flat_map(|node| &node.children);
    children.filter_map(|child| match child {
        Child::Text(text) => Some(text.as_str()),
        Child::Element(_) => None,
    })
}

/// Has nothing be in a paragraph that has white space alone, which is a line then
/// ([`STYLESHEET`]): some of what writes rich text ends each paragraph with a line end of its
/// own, and has no more in one that is a blank line.
fn clear_blank_paragraphs(dom: &mut Dom) {
    const OF_TEXT: [&str; 11] = [
        "a", "b", "em", "font", "i", "p", "span", "strong", "sub", "sup", "u",
    ];
    let is_blank = |text: &str| text.bytes().all(|byte| byte.is_ascii_whitespace());
    let mut has_none = vec![false; dom.nodes.len()];
    // What is in an element is after it.
    for (at, node) in dom.nodes.iter_mut().enumerate().rev() {
        let is_none = OF_TEXT.contains(&node.name.as_str())
            && node.children.iter().all(|child| match child {
                Child::Text(text) => is_blank(text),
                Child::Element(inner) => has_none.get(*inner).is_some_and(|none| *none),
            });
        if is_none && node.name == "p" {
            node.children.clear();
        }
        has_none[at] = is_none;
    }
}

/// Leaves of `dom`, whose elements are of `styles`, what is on its first line, and says whether
/// there is any text in that.
///
/// A line is ended by a `<br>`, by a line feed where they are kept, by the end of a paragraph,
/// and, once there is something on it, by the edge of anything else that is not set in a line.
fn cut_to_a_line(dom: &mut Dom, styles: &[ComputedStyle]) -> bool {
    const PICTURES: [&str; 4] = ["img", "image", "svg", "math"];
    let is_set_in_a_line = |element: usize| {
        let display = styles.get(element).map(|style| style.display);
        matches!(
            display,
            Some(
                Display::Inline
                    | Display::InlineBlock
                    | Display::InlineFlex
                    | Display::InlineMath
                    | Display::None
            )
        )
    };
    let is_there = |element: usize| {
        let style = styles.get(element);
        style.is_some_and(|style| style.display != Display::None)
    };
    let (mut has_begun, mut has_text) = (false, false);
    // Each element that is open, and which of what is in it is next.
    let mut open: Vec<(usize, usize)> = dom.root.map(|root| (root, 0)).into_iter().collect();
    while let Some((element, next)) = open.last().copied() {
        let Some(node) = dom.nodes.get(element) else {
            break;
        };
        match node.children.get(next) {
            None => {
                let is_paragraph = node.name == "p";
                open.pop();
                if is_paragraph || (has_begun && !is_set_in_a_line(element)) {
                    break;
                }
            }
            Some(Child::Text(text)) => {
                let keeps = styles.get(element).map(|style| style.white_space);
                let keeps_feeds = !matches!(keeps, Some(WhiteSpace::Normal | WhiteSpace::NoWrap));
                let end = text.find('\n').filter(|_| keeps_feeds);
                let line = text.get(..end.unwrap_or(text.len())).unwrap_or_default();
                has_begun |= line.bytes().any(|byte| !byte.is_ascii_whitespace());
                has_text |= line.chars().any(|c| !c.is_whitespace());
                open.last_mut().into_iter().for_each(|(_, next)| *next += 1);
                if let Some(end) = end {
                    let node = dom.nodes.get_mut(element);
                    let text = node.and_then(|node| node.children.get_mut(next));
                    if let Some(Child::Text(text)) = text {
                        text.truncate(end);
                    }
                    break;
                }
            }
            Some(Child::Element(inner)) => {
                let inner = *inner;
                let name = dom.nodes.get(inner).map_or("", |node| node.name.as_str());
                if name == "br" || (has_begun && !is_set_in_a_line(inner)) {
                    break;
                }
                has_begun |= PICTURES.contains(&name);
                open.last_mut().into_iter().for_each(|(_, next)| *next += 1);
                if is_there(inner) {
                    open.push((inner, 0));
                }
            }
        }
    }
    for (element, next) in open {
        if let Some(node) = dom.nodes.get_mut(element) {
            node.children.truncate(next);
        }
    }
    has_text
}

/// Has a `<br>` be where each line feed is in an element of `dom` that keeps those without its
/// spaces, as its style in `styles` has it: no line that is broken nowhere else would. Says
/// whether `dom` has no more than `most` elements then.
fn break_at_line_feeds(dom: &mut Dom, styles: &[ComputedStyle], most: usize) -> bool {
    for (element, style) in styles.iter().enumerate() {
        let mut next = dom.nodes.len();
        let Some(node) = dom.nodes.get_mut(element) else {
            break;
        };
        if style.white_space != WhiteSpace::PreLine {
            continue;
        }
        let feeds = node.children.iter().map(|child| match child {
            Child::Text(text) => text.matches('\n').count(),
            Child::Element(_) => 0,
        });
        let feeds: usize = feeds.sum();
        if next.saturating_add(feeds) > most {
            return false;
        }
        for child in std::mem::take(&mut node.children) {
            let Child::Text(text) = child else {
                node.children.push(child);
                continue;
            };
            for (at, line) in text.split('\n').enumerate() {
                if at > 0 {
                    node.children.push(Child::Element(next));
                    next += 1;
                }
                node.children.push(Child::Text(line.to_owned()));
            }
        }
        let line_break = Node {
            name: "br".to_owned(),
            parent: Some(element),
            ..Node::default()
        };
        dom.nodes.extend(std::iter::repeat_n(line_break, feeds));
    }
    true
}

fn asks_of(reading: &Reading, stretches: &[FontStretch]) -> Vec<Ask> {
    let mut asks = Vec::with_capacity(reading.dom.nodes.len());
    for (style, stretch) in reading.styles.styles.iter().zip(stretches) {
        asks.push(Ask {
            families: style.font_family.clone(),
            weight: style.font_weight,
            style: style.font_style,
            stretch: *stretch,
        });
    }
    asks
}

/// The characters that a face may be asked for by setting the text: its own, in either case,
/// the letter that one and the marks on it are, and what is drawn that no text says, which
/// is a hyphen, a quotation mark or the mark of a list.
fn characters_of(dom: &Dom) -> BTreeSet<char> {
    let mut out = BTreeSet::new();
    for text in texts_of(dom) {
        for c in text.chars() {
            out.insert(c);
            out.extend(c.to_lowercase());
            out.extend(c.to_uppercase());
        }
        for cluster in clusters(text) {
            let cluster: Vec<char> = text.get(cluster).unwrap_or_default().chars().collect();
            out.extend(canonical_composite(&cluster));
        }
    }
    out.extend('\u{20}'..='\u{7E}');
    out.extend('\u{A0}'..='\u{FF}');
    out.extend('\u{2010}'..='\u{2026}');
    out.extend(['\u{25AA}', '\u{25CF}', '\u{25E6}']);
    out
}

/// The extended grapheme clusters of `text`, by their bytes.
fn clusters(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0;
    Units::clusters(text).skip(1).map(move |end| {
        let cluster = start..end;
        start = end;
        cluster
    })
}

/// The first of the characters at `at` of `run`.
fn first_of(run: &TextRun, at: &Range<usize>) -> char {
    let text = run.text.get(at.clone()).unwrap_or_default();
    text.chars().next().unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// What of the text is not as it says.
fn faults_of(
    warnings: &[RichTextWarning],
    unstretched: usize,
    laid: &[ArchiveWarning],
) -> Vec<RichTextFault> {
    let mut faults = Vec::new();
    let mut unhonoured = unstretched;
    for warning in warnings {
        match warning {
            RichTextWarning::NotXml => faults.push(RichTextFault::NotXml),
            RichTextWarning::Truncated => {}
            RichTextWarning::PropertyUnsupported { declarations, .. }
            | RichTextWarning::DeclarationUnreadable { declarations, .. } => {
                unhonoured += declarations;
            }
        }
    }
    let mut missing = 0;
    for warning in laid {
        missing += match warning {
            ArchiveWarning::ImageNotDrawn { images, .. }
            | ArchiveWarning::SvgImageUnresolved { images, .. } => *images,
            ArchiveWarning::BackgroundImageNotDrawn { elements, .. } => *elements,
            _ => 0,
        };
    }
    let count = |many: usize| u32::try_from(many).unwrap_or(u32::MAX);
    if unhonoured > 0 {
        faults.push(RichTextFault::Styles(count(unhonoured)));
    }
    if missing > 0 {
        faults.push(RichTextFault::Pictures(count(missing)));
    }
    faults
}

/// The faces that a text is set in beside those that the build has: the document's own, and
/// the ones that stand in for what neither draws.
struct Faces<'d> {
    form: FormFonts<'d>,
    characters: BTreeSet<char>,
    /// The document's faces of each family, by what a style calls it and how wide a face it
    /// asks for.
    families: BTreeMap<(String, FontStretch), Family>,
    declared: Vec<Declared>,
}

/// The document's faces of a family, by their places among those that are declared.
struct Family {
    faces: Vec<usize>,
    /// How wide they are.
    stretch: FontStretch,
}

/// A face as the style sheet declares it: by its own name, which is the one that the look
/// then has it under.
struct Declared {
    name: String,
    weight: u16,
    italic: bool,
    program: Arc<Vec<u8>>,
    /// Whether it stands in for what the faces asked for do not draw.
    stands_in: bool,
}

impl Faces<'_> {
    /// Declares the document's faces of the families that `ask` names.
    fn lend(&mut self, ask: &Ask) {
        for family in &ask.families {
            let FontFamily::Named(name) = family else {
                continue;
            };
            let key = (name.clone(), ask.stretch);
            if self.families.contains_key(&key) {
                continue;
            }
            let found = self.form.family(name, ask.stretch, &self.characters);
            let (stretch, found) = found.unwrap_or_default();
            let mut faces = Vec::with_capacity(found.len());
            for face in found {
                faces.push(self.declared.len());
                self.declared.push(Declared {
                    name: face.name,
                    weight: face.weight,
                    italic: face.italic,
                    program: Arc::new(face.program),
                    stands_in: false,
                });
            }
            self.families.insert(key, Family { faces, stretch });
        }
    }

    /// The families that letters asked for as `ask` are set in, as a style sheet has them:
    /// before each that the document has faces of, those, the nearest first; after them,
    /// where none is a kind of family, the standard one nearest to the first by its name; and
    /// then the ones that stand in.
    fn list(&self, ask: &Ask) -> String {
        let mut list: Vec<String> = Vec::with_capacity(ask.families.len() + 2);
        let (mut first, mut is_kind) = (None, false);
        for family in &ask.families {
            match family {
                FontFamily::Named(name) => {
                    let own = self.families.get(&(name.clone(), ask.stretch));
                    self.add_nearest(own.map_or(&[][..], |own| &own.faces), ask, &mut list);
                    first = first.or(Some(name.as_str()));
                    list.push(written(family));
                }
                kind => {
                    is_kind = true;
                    list.push(keyword_of(kind).to_owned());
                }
            }
        }
        if !is_kind {
            let nearest = nearest_standard(first.unwrap_or("Helvetica"));
            list.push(written(&FontFamily::Named(nearest.to_owned())));
        }
        let declared = self.declared.iter().enumerate();
        let others: Vec<usize> = declared
            .filter_map(|(at, face)| face.stands_in.then_some(at))
            .collect();
        self.add_nearest(&others, ask, &mut list);
        list.join(",")
    }

    /// Adds the names of `faces` to `list`, the nearest to the slope and the weight that
    /// `ask` has first (`css-fonts-4` 5.2).
    fn add_nearest(&self, faces: &[usize], ask: &Ask, list: &mut Vec<String>) {
        let mut ranked: Vec<((u32, u32), &str)> = Vec::with_capacity(faces.len());
        for face in faces.iter().filter_map(|at| self.declared.get(*at)) {
            let style = if face.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            };
            let slope = style_distance(style, ask.style);
            let weight = weight_distance((face.weight, face.weight), ask.weight);
            ranked.push(((slope, weight), &face.name));
        }
        crate::sort::by_key(&mut ranked, |(distance, _)| *distance);
        for (_, name) in ranked {
            let name = written(&FontFamily::Named(name.to_owned()));
            if !list.contains(&name) {
                list.push(name);
            }
        }
    }

    /// How wide the face is that letters asked for as `ask` are set in: one that is not the
    /// document's is as wide as usual.
    fn width_of(&self, ask: &Ask) -> FontStretch {
        let Some(FontFamily::Named(name)) = ask.families.first() else {
            return FontStretch::Normal;
        };
        let own = self.families.get(&(name.clone(), ask.stretch));
        own.map_or(FontStretch::Normal, |own| own.stretch)
    }

    /// Has a face stand in for the characters at `at` of `run`, or one for each cluster of
    /// them, and says whether there is one.
    fn stand_in(&mut self, asked: &RichTextAsked<'_>, run: &TextRun, at: Range<usize>) -> bool {
        if self.stood_in(asked, run, at.clone()) {
            return true;
        }
        let drawn = run.text.get(at.clone()).unwrap_or_default();
        clusters(drawn).all(|cluster| {
            let cluster = at.start + cluster.start..at.start + cluster.end;
            self.stood_in(asked, run, cluster)
        })
    }

    fn stood_in(&mut self, asked: &RichTextAsked<'_>, run: &TextRun, at: Range<usize>) -> bool {
        let declared = &self.declared;
        let mut named = run.families.iter().filter_map(|family| match family {
            FontFamily::Named(name) => Some(name.as_str()),
            _ => None,
        });
        // What was asked for, and not what was put before it.
        let named = named.find(|name| declared.iter().all(|face| face.name != **name));
        let base_font = named.unwrap_or("Helvetica");
        let nearest = nearest_standard(base_font);
        let (bold, italic) = (run.weight >= 600, run.style != FontStyle::Normal);
        let found = asked.doc.stand_ins().and_then(|faces| {
            faces.stand_in(&StandInAsked {
                drawn: run.text.get(at.clone())?,
                text: &run.text,
                at: at.start,
                language: run
                    .language
                    .as_ref()
                    .map(|tag| tag.as_str())
                    .or(asked.language),
                collection: None,
                base_font,
                serif: nearest.starts_with("Times"),
                fixed_pitch: nearest.starts_with("Courier"),
                bold,
                italic,
            })
        });
        let Some(found) = found else {
            return false;
        };
        let known = |face: &Declared| face.stands_in && face.name == found.base_font;
        if self.declared.iter().any(known) {
            return true;
        }
        let Some(program) = as_opentype(found.program, &self.characters) else {
            return false;
        };
        self.declared.push(Declared {
            name: found.base_font,
            weight: if bold { 700 } else { 400 },
            italic,
            program,
            stands_in: true,
        });
        true
    }

    /// Adds the rules that declare them to a style sheet.
    fn declare(&self, sheet: &mut String) {
        for (at, face) in self.declared.iter().enumerate() {
            let style = if face.italic { "italic" } else { "normal" };
            *sheet += &format!(
                "@font-face{{font-family:{};font-weight:{};font-style:{style};\
                 src:url({ADDRESS}{at})}}",
                written(&FontFamily::Named(face.name.clone())),
                face.weight,
            );
        }
    }
}

/// `program`, a face that stands in, as an OpenType font. A bare CFF has no `cmap`: it knows
/// its glyphs by their names, and those that are named otherwise by its own encoding.
fn as_opentype(program: Arc<Vec<u8>>, characters: &BTreeSet<char>) -> Option<Arc<Vec<u8>>> {
    if Sfnt::parse(&program).is_some() {
        return Some(program);
    }
    let face = Cff::parse(&program)?;
    let mut glyphs = BTreeMap::new();
    for c in characters {
        let named = glyph_name_for_char(*c).and_then(|name| face.gid_for_name(&name));
        let coded = || {
            let code = u8::try_from(u32::from(*c)).ok()?;
            face.gid_for_code(code)
        };
        if let Some(glyph) = named.or_else(coded).filter(|glyph| *glyph != 0) {
            glyphs.insert(*c, glyph);
        }
    }
    face_of(&program, &glyphs, REACH).map(Arc::new)
}

/// What the address of a face is before its place among them.
const ADDRESS: &str = "rich-text-face:";

/// The faces are all that there is to fetch: nothing that a text names is looked for outside
/// of it.
impl Resources for &Faces<'_> {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let at = reference
            .strip_prefix(ADDRESS)
            .and_then(|at| at.parse().ok());
        let face = at.and_then(|at: usize| self.declared.get(at));
        let face = face.ok_or(Unavailable::Missing)?;
        Ok((reference.to_owned(), face.program.as_ref().clone()))
    }
}

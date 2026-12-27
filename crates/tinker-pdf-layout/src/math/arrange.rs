//! Placing a formula's parts: MathML Core's box model (3.1) and the layout of
//! its elements.
//!
//! Two passes over the tree. The first, [`Engine::lay`], makes each element's
//! box from its children's, bottom up: [`Engine::settle`] is one element's own
//! arrangement, a function of the boxes its children already have, and is asked
//! again where an operator in it is stretched. The second, [`Engine::emit`],
//! turns offsets into places on the formula's own line and writes down what is
//! drawn, in document order.
//!
//! Within an element, `x` runs from the left edge of its content box and `y`
//! down from its baseline, both to the left edge and the baseline of a child's
//! margin box. An offset the specification gives from the inline-start edge is
//! turned round where the element reads right to left (3.1.1).

mod notation;
mod operator;
mod scripts;
mod stretch;

use std::rc::Rc;

use tinker_pdf_css::property::{
    BorderStyle, BoxSizing, Direction, Display, LengthPercentage, Position, Side, Size as CssSize,
};

use self::operator::{Grown, Stretch};
use super::operators::{self, Form};
use super::{
    is_grouping, is_invisible_operator, Core, MathChild, MathElement, MathLength, MathNode,
    Operator, Padding,
};
use crate::flow::InlineBox;
use crate::metrics::{
    FaceMeasures, FontRequest, Growth, MathConstants, MathGlyph, MathInk, MathMetrics, Metrics,
    StretchAxis,
};
use crate::position::{relative_offset, Containing};
use crate::style::{clamp_size, consume, max_length, min_length, Consumed};
use crate::text;
use crate::uax14;
use crate::{BoxFragment, BoxNode, MathRun, Refusal, TextRun, Warning};

/// What a formula needs of the flow it is laid out in.
pub(crate) trait Host {
    /// The face's measures.
    fn metrics(&self) -> &dyn Metrics;
    /// The advance of one token's text, set by itself.
    fn advance(&self, text: &str, style: &Consumed) -> f64;
    /// Charges a node to the budget the document's boxes are charged to.
    fn spend(&mut self) -> Result<(), Refusal>;
    /// Lays a box out as an atomic inline is, at its max-content width where
    /// it states none.
    fn boxed(&mut self, node: &BoxNode, depth: usize) -> Result<Boxed, Refusal>;
    /// Reports what could not be honoured.
    fn warn(&mut self, warning: Warning);
    /// How deep a tree may nest.
    fn max_depth(&self) -> usize;
    /// How many glyphs a stretched operator may be put together of.
    fn max_assembly_glyphs(&self) -> usize;
}

/// A box the flow laid out for a formula.
pub(crate) struct Boxed {
    /// Its content, as a line holds an atomic inline's: `dy` and the unit's
    /// place are the formula's to set.
    pub inline: InlineBox,
    /// Its margin box's width.
    pub width: f64,
    /// From the margin box's top to its baseline.
    pub ascent: f64,
    /// From its baseline to the bottom.
    pub descent: f64,
}

/// A laid-out formula, its left edge at nought and its baseline at nought,
/// `y` growing downwards.
#[derive(Clone, Debug, Default)]
pub(crate) struct Formula {
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
    /// Its characters and its rules, in document order, stamped from one.
    pub runs: Vec<TextRun>,
    /// The boxes the flow laid out for it, stamped among the runs.
    pub boxes: Vec<InlineBox>,
    /// Its elements' backgrounds and borders, an element's before its
    /// children's.
    pub decorations: Vec<BoxFragment>,
    /// The stamps handed out.
    pub stamps: usize,
}

/// The metrics of a box (3.1.1), in CSS pixels. Each ascent and descent is
/// measured outwards from the baseline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Size {
    width: f64,
    ascent: f64,
    descent: f64,
    ink_ascent: f64,
    ink_descent: f64,
    /// The italic correction, nought where there is none.
    italic: f64,
    /// The top accent attachment, from the inline-start edge.
    accent: Option<f64>,
}

impl Size {
    /// A box whose ink is not told apart from its edges.
    fn plain(width: f64, ascent: f64, descent: f64) -> Size {
        Size {
            width,
            ascent,
            descent,
            ink_ascent: ascent,
            ink_descent: descent,
            ..Size::default()
        }
    }

    /// The box of what is set `width` wide with this ink.
    fn of(width: f64, ink: MathInk) -> Size {
        Size {
            italic: ink.italic,
            accent: ink.accent,
            ..Size::plain(width, ink.ascent, ink.descent)
        }
    }
}

/// An embellished operator's properties (3.2.4.2), lengths in CSS pixels at its
/// core's own size.
#[derive(Clone, Copy, Debug)]
struct Properties {
    stretchy: bool,
    symmetric: bool,
    largeop: bool,
    movablelimits: bool,
    lspace: f64,
    rspace: f64,
    /// Which way it stretches.
    axis: StretchAxis,
}

/// One element's box.
struct Laid<'n> {
    node: &'n MathNode,
    style: Rc<Consumed>,
    /// Whether this is the formula itself, whose own width, margin, border and
    /// padding are the flow's.
    whole: bool,
    /// The margin box.
    size: Size,
    /// The content box.
    content: Size,
    /// The margin box's edges to the content box's.
    edges: Edges,
    /// Whether a content box of a width of its own keeps the middle of its
    /// content where it is, and not its inline-start edge.
    centred: bool,
    kids: Vec<Kid<'n>>,
    ink: Vec<Ink>,
    /// What it is an embellished operator of.
    core: Option<Properties>,
}

/// A child in its place.
struct Kid<'n> {
    item: Item<'n>,
    x: f64,
    y: f64,
}

enum Item<'n> {
    Math(Laid<'n>),
    Box {
        node: &'n BoxNode,
        boxed: Boxed,
        size: Size,
    },
}

impl Item<'_> {
    fn size(&self) -> Size {
        match self {
            Item::Math(laid) => laid.size,
            Item::Box { size, .. } => *size,
        }
    }

    fn core(&self) -> Option<&Properties> {
        match self {
            Item::Math(laid) => laid.core.as_ref(),
            Item::Box { .. } => None,
        }
    }
}

/// Something an element draws itself, `x` from its content box's left edge and
/// `y` down from its baseline.
struct Ink {
    x: f64,
    y: f64,
    width: f64,
    drawn: Drawn,
}

/// What an [`Ink`] is.
enum Drawn {
    /// Characters, set as text is with their baseline at `y`.
    Text(String),
    /// The characters of an operator nothing draws, which a reader still has.
    Unseen(String),
    /// A character whose glyph has grown, its baseline at `y`.
    Grown(String, Grown),
    /// A rule this tall, its lower edge at `y`.
    Rule(f64),
}

/// The distances from a content box's edges to its margin box's.
#[derive(Clone, Copy, Debug, Default)]
struct Edges {
    margin: [f64; 4],
    border: [f64; 4],
    padding: [f64; 4],
}

/// The sides in the order [`Edges`] holds them.
const SIDES: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];
const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

impl Edges {
    /// Percentages, which 3.1.2 leaves undefined (its issue 76), are of
    /// nothing.
    fn of(style: &Consumed) -> Edges {
        Edges {
            margin: SIDES.map(|side| style.margin_px(side, 0.0)),
            border: SIDES.map(|side| style.border_width.get(side)),
            padding: SIDES.map(|side| style.padding_px(side, 0.0)),
        }
    }

    /// The whole of one side.
    fn side(&self, at: usize) -> f64 {
        self.margin[at] + self.border[at] + self.padding[at]
    }

    /// The margin box round a content box (3.1.2): the ink edges are the
    /// content's own but where a border is drawn, which is then the ink, and
    /// the italic correction and the accent's place are carried out by what is
    /// on their sides.
    fn around(&self, content: Size, rtl: bool) -> Size {
        let (start, end) = if rtl { (RIGHT, LEFT) } else { (LEFT, RIGHT) };
        let ink = |ink: f64, whole: f64, at: usize| {
            if self.border[at] > 0.0 {
                whole + self.padding[at] + self.border[at]
            } else {
                ink
            }
        };
        Size {
            width: self.side(LEFT) + content.width + self.side(RIGHT),
            ascent: content.ascent + self.side(TOP),
            descent: content.descent + self.side(BOTTOM),
            ink_ascent: ink(content.ink_ascent, content.ascent, TOP),
            ink_descent: ink(content.ink_descent, content.descent, BOTTOM),
            italic: if content.italic == 0.0 {
                0.0
            } else {
                content.italic + self.side(end)
            },
            accent: content.accent.map(|accent| accent + self.side(start)),
        }
    }
}

/// Lays a formula out: the content of the element at its root, whose own box
/// is the flow's.
pub(crate) fn lay_out(
    node: &MathNode,
    host: &mut dyn Host,
    depth: usize,
) -> Result<Formula, Refusal> {
    let mut engine = Engine { host };
    let laid = engine.lay(node, None, true, depth)?;
    let mut out = Formula {
        width: laid.content.width,
        ascent: laid.content.ascent,
        descent: laid.content.descent,
        ..Formula::default()
    };
    engine.emit(laid, 0.0, 0.0, &mut out);
    Ok(out)
}

struct Engine<'h> {
    host: &'h mut dyn Host,
}

/// The face's measures where the provider has no mathematics of its own: 5.1's
/// fallbacks over its line box.
struct Plain<'m>(&'m dyn Metrics);

impl MathMetrics for Plain<'_> {
    fn width(&self, text: &str, font: &FontRequest<'_>) -> f64 {
        self.0.measure(text, font)
    }

    fn constants(&self, font: &FontRequest<'_>) -> MathConstants {
        // An x-height of half an em is CSS's own fallback for a face that
        // states none; the offsets and the rule are the ones a face that does
        // state them is drawn with.
        MathConstants::fallback(&FaceMeasures {
            em: font.size,
            x_height: font.size * 0.5,
            rule: font.size * 0.05,
            subscript_offset: font.size * 0.15,
            superscript_offset: font.size * 0.35,
        })
    }

    fn ink(&self, _text: &str, font: &FontRequest<'_>) -> MathInk {
        let line = self.0.vertical(font);
        MathInk {
            ascent: line.ascent,
            descent: line.descent,
            ..MathInk::default()
        }
    }

    fn glyph(&self, glyph: MathGlyph, font: &FontRequest<'_>) -> (f64, MathInk) {
        let (MathGlyph::Char(c) | MathGlyph::Glyph { of: c, .. }) = glyph;
        let text = c.to_string();
        (self.width(&text, font), self.ink(&text, font))
    }

    fn growth(&self, _: MathGlyph, _: StretchAxis, _: &FontRequest<'_>) -> Growth {
        Growth::Unstated
    }

    fn covers(&self, _: char, _: &FontRequest<'_>) -> bool {
        false
    }

    fn mirrored(&self, ch: char, _: &FontRequest<'_>) -> MathGlyph {
        MathGlyph::Char(ch)
    }
}

impl Engine<'_> {
    /// Asks the face something.
    fn face<T>(&self, ask: impl FnOnce(&dyn MathMetrics) -> T) -> T {
        let metrics = self.host.metrics();
        match metrics.math() {
            Some(math) => ask(math),
            None => ask(&Plain(metrics)),
        }
    }

    /// The constants of the face an element is set in, at its size.
    fn constants(&self, style: &Consumed) -> MathConstants {
        self.face(|face| face.constants(&style.font()))
    }

    /// The box of a glyph.
    fn glyph(&self, glyph: MathGlyph, style: &Consumed) -> Size {
        let (width, ink) = self.face(|face| face.glyph(glyph, &style.font()));
        Size::of(width, ink)
    }

    /// One element and everything in it.
    ///
    /// `form` is the form of the outermost operator this element embellishes,
    /// which every element of the chain down to the `mo` shares: where the
    /// whole of it stands is what the operator is spaced by.
    fn lay<'n>(
        &mut self,
        node: &'n MathNode,
        form: Option<Form>,
        whole: bool,
        depth: usize,
    ) -> Result<Laid<'n>, Refusal> {
        if depth > self.host.max_depth() {
            return Err(Refusal::TooDeep { depth });
        }
        self.host.spend()?;
        let mut kids = Vec::with_capacity(node.children.len());
        for (at, child) in node.children.iter().enumerate() {
            let item = match child {
                MathChild::Math(inner) => {
                    let form = (inner.core != Core::None).then(|| match (node.core, form) {
                        // `math` spaces what it holds whether or not it is all
                        // one operator (3.3.1.2), so a chain ends below it.
                        (Core::Child(core), Some(form))
                            if core == at && node.element != MathElement::Math =>
                        {
                            form
                        }
                        _ => form_of(node, at),
                    });
                    Item::Math(self.lay(inner, form, false, depth + 1)?)
                }
                MathChild::Box { node, centred, .. } => {
                    let boxed = self.host.boxed(node, depth + 1)?;
                    let size = if *centred {
                        self.on_the_axis(node, &boxed)
                    } else {
                        Size::plain(boxed.width, boxed.ascent, boxed.descent)
                    };
                    Item::Box { node, boxed, size }
                }
            };
            kids.push(Kid {
                item,
                x: 0.0,
                y: 0.0,
            });
        }
        let style = Rc::new(consume(&node.style));
        if !whole
            && (matches!(style.position, Position::Absolute | Position::Fixed)
                || style.float != tinker_pdf_css::property::Float::None)
        {
            self.host.warn(Warning::OutOfFlowInFormula);
        }
        if node.element == MathElement::Notation {
            self.host.warn(Warning::NotationNotDrawn);
        }
        let core = match (&node.element, node.core) {
            (MathElement::Operator(operator), _) => {
                Some(properties(operator, form.unwrap_or(Form::Infix), &style))
            }
            (_, Core::Child(at)) => kids.get(at).and_then(|kid| kid.item.core()).copied(),
            _ => None,
        };
        let mut laid = Laid {
            node,
            whole,
            edges: if whole {
                Edges::default()
            } else {
                Edges::of(&style)
            },
            style,
            size: Size::default(),
            content: Size::default(),
            centred: false,
            kids,
            ink: Vec::new(),
            core,
        };
        self.settle(&mut laid, None)?;
        Ok(laid)
    }

    /// Arranges an element from its children's boxes, `stretch` the size its
    /// operator is asked to cover where it is an embellished one that is asked
    /// to: again, then, and in place of what it was.
    fn settle(&mut self, laid: &mut Laid<'_>, stretch: Option<Stretch>) -> Result<(), Refusal> {
        let node = laid.node;
        laid.ink.clear();
        laid.centred = node.element == MathElement::Math && node.style.display == Display::Math;
        let content = match (&node.element, laid.kids.len()) {
            (MathElement::Token { text, .. }, _) => self.token(laid, text),
            (MathElement::Operator(operator), _) => self.operator(laid, operator, stretch)?,
            (MathElement::Space(space), _) => blank(space, laid.style.font_size),
            (MathElement::Padded(padding), _) => {
                self.stretch_row(laid, stretch)?;
                let inner = row(laid);
                padded(laid, padding, inner)
            }
            (MathElement::Fraction { thickness }, 2) => {
                self.stretch_first(laid, stretch)?;
                self.fraction(laid, *thickness)
            }
            (MathElement::SquareRoot | MathElement::Root, _) => match node.sign() {
                Some(sign) => self.radical(laid, sign)?,
                None => {
                    self.stretch_row(laid, stretch)?;
                    row(laid)
                }
            },
            (MathElement::Sub, 2) => {
                self.stretch_first(laid, stretch)?;
                self.scripts(laid, Some(1), None)
            }
            (MathElement::Super, 2) => {
                self.stretch_first(laid, stretch)?;
                self.scripts(laid, None, Some(1))
            }
            (MathElement::SubSuper, 3) => {
                self.stretch_first(laid, stretch)?;
                self.scripts(laid, Some(1), Some(2))
            }
            (MathElement::Under { accent }, 2) => {
                self.limits(laid, stretch, Some((1, *accent)), None)?
            }
            (MathElement::Over { accent }, 2) => {
                self.limits(laid, stretch, None, Some((1, *accent)))?
            }
            (MathElement::UnderOver { under, over }, 3) => {
                self.limits(laid, stretch, Some((1, *under)), Some((2, *over)))?
            }
            (MathElement::MultiScripts, _) if scripts::are_paired(laid) => {
                self.stretch_first(laid, stretch)?;
                self.multiscripts(laid)
            }
            // A row, and an element with another number of children than its
            // notation has, which 3.3.2, 3.3.3 and 3.4 each lay out as one.
            _ => {
                self.stretch_row(laid, stretch)?;
                row(laid)
            }
        };
        laid.content = if laid.whole {
            content
        } else {
            sized(laid, content)
        };
        let rtl = laid.style.direction == Direction::Rtl;
        laid.size = laid.edges.around(laid.content, rtl);
        Ok(())
    }

    /// 3.5.1, a table: *"the center of the table is aligned with the math
    /// axis"*, the centre of its border box, which its margins are round.
    fn on_the_axis(&self, node: &BoxNode, boxed: &Boxed) -> Size {
        let style = consume(&node.style);
        let axis = self.constants(&style).axis_height;
        let (over, under) = (
            style.margin_px(Side::Top, 0.0),
            style.margin_px(Side::Bottom, 0.0),
        );
        let half = (boxed.ascent + boxed.descent - over - under) / 2.0;
        Size::plain(boxed.width, over + half + axis, half - axis + under)
    }

    /// 3.2.1.1, a token's text.
    ///
    /// Text a line could be broken in is a block of one line, whose height is
    /// its line box's — nothing in a formula wraps; any other takes its ink's.
    fn token(&self, laid: &mut Laid<'_>, text: &str) -> Size {
        if text.is_empty() {
            return Size::default();
        }
        let ink = |width: f64, drawn: Drawn| Ink {
            x: 0.0,
            y: 0.0,
            width,
            drawn,
        };
        if text.chars().all(is_invisible_operator) {
            laid.ink.push(ink(0.0, Drawn::Unseen(text.to_owned())));
            return Size::default();
        }
        let style = laid.style.clone();
        let width = self.host.advance(text, &style);
        let size = if wraps(text, &style) {
            let line = self.host.metrics().vertical(&style.font());
            let leading = (style.line_height - line.height()) / 2.0;
            Size::plain(width, line.ascent + leading, line.descent + leading)
        } else {
            let own = Size::of(width, self.face(|face| face.ink(text, &style.font())));
            Size {
                // A glyph's own is from its left.
                accent: own.accent.map(|accent| match style.direction {
                    Direction::Ltr => accent,
                    Direction::Rtl => width - accent,
                }),
                ..own
            }
        };
        laid.ink.push(ink(width, Drawn::Text(text.to_owned())));
        size
    }

    /// Writes down what an element draws and then what its children do, `x`
    /// the left edge of its margin box and `y` its baseline.
    fn emit(&mut self, laid: Laid<'_>, x: f64, y: f64, out: &mut Formula) {
        let Laid {
            node,
            style,
            whole,
            content,
            edges,
            kids,
            ink,
            ..
        } = laid;
        let (dx, dy) = if whole { (0.0, 0.0) } else { moved(&style) };
        let (x, y) = (x + edges.side(LEFT) + dx, y + dy);
        if !whole {
            decorate(node, &style, content, &edges, (x, y), out);
        }
        for ink in ink {
            let run = |text: String| TextRun {
                decorations: crate::flow::own_decoration(&style),
                ..crate::flow::run_of(&style, text, ink.width)
            };
            let (run, math) = match ink.drawn {
                Drawn::Text(text) => (run(text), MathRun::Text),
                Drawn::Unseen(text) => {
                    let painted = false;
                    let run = run(text);
                    (TextRun { painted, ..run }, MathRun::Text)
                }
                Drawn::Grown(text, grown) => self.grown(run(text), grown),
                Drawn::Rule(height) if ink.width > 0.0 => {
                    (run(String::new()), MathRun::Rule { height })
                }
                Drawn::Rule(_) => continue,
            };
            out.stamps += 1;
            out.runs.push(TextRun {
                x: x + ink.x,
                y: y + ink.y,
                paragraph_rtl: Some(style.direction == Direction::Rtl),
                painted: run.painted && style.visible,
                anchor: node.anchor,
                order: out.stamps,
                math: Some(math),
                ..run
            });
        }
        for kid in kids {
            let (x, y) = (x + kid.x, y + kid.y);
            match kid.item {
                Item::Math(laid) => self.emit(laid, x, y, out),
                Item::Box { node, boxed, size } => {
                    let Boxed { mut inline, .. } = boxed;
                    // Its own stamps follow what came before it, and the box's
                    // follows them, as an atomic inline's do on its line.
                    out.stamps += crate::flow::restamp(&mut inline, out.stamps) + 1;
                    crate::flow::translate(&mut inline.items, &mut inline.blocks, x, 0.0);
                    inline.dy = y - size.ascent;
                    inline.unit.x = x;
                    inline.unit.y = y;
                    inline.unit.order = out.stamps;
                    inline.unit.anchor = node.anchor;
                    out.boxes.push(inline);
                }
            }
        }
    }
}

/// CSS 2.2 §9.4.3's offset of a relatively positioned element. A percentage
/// is of nothing, as [`Edges::of`]'s are.
fn moved(style: &Consumed) -> (f64, f64) {
    if !matches!(style.position, Position::Relative | Position::Sticky) {
        return (0.0, 0.0);
    }
    let nothing = Containing {
        left: 0.0,
        top: 0.0,
        width: 0.0,
        height: None,
    };
    relative_offset(&style.inset, &nothing)
}

/// 3.1.2: *"if a different size is specified for the content box (via width,
/// height or related properties), that size is used instead"*, its block-start
/// and inline-start edges kept, or its middle for the elements that say so.
///
/// `mspace`'s and `mpadded`'s own `width` is their content's, which a `width`
/// in a style is over, as it is over the presentational hint 3.2.5 and 3.3.6.1
/// call the attribute.
fn sized(laid: &mut Laid<'_>, content: Size) -> Size {
    let style = laid.style.clone();
    let mut out = content;
    let used = |size: CssSize, own: f64, min: Option<f64>, max: Option<f64>, extra: f64| {
        let to_content = |px: f64| match style.box_sizing {
            BoxSizing::ContentBox => px,
            BoxSizing::BorderBox => (px - extra).max(0.0),
        };
        let stated = match size {
            CssSize::Length(LengthPercentage::Px(px)) => to_content(px.max(0.0)),
            _ => own,
        };
        clamp_size(stated, min.map(to_content), max.map(to_content))
    };
    let across = |one: usize, other: usize| {
        let Edges {
            border, padding, ..
        } = &laid.edges;
        border[one] + padding[one] + border[other] + padding[other]
    };
    out.width = used(
        style.width,
        content.width,
        min_length(style.min_width, None),
        max_length(style.max_width, None),
        across(LEFT, RIGHT),
    );
    let height = content.ascent + content.descent;
    let tall = used(
        style.height,
        height,
        min_length(style.min_height, None),
        max_length(style.max_height, None),
        across(TOP, BOTTOM),
    );
    if tall != height {
        out.descent = tall - content.ascent;
    }
    let slack = out.width - content.width;
    if slack != 0.0 {
        let by = match (laid.centred, style.direction) {
            (true, _) => slack / 2.0,
            (false, Direction::Rtl) => slack,
            (false, Direction::Ltr) => 0.0,
        };
        for kid in &mut laid.kids {
            kid.x += by;
        }
        for ink in &mut laid.ink {
            match (&laid.node.element, &ink.drawn) {
                // A fraction's bar is as wide as its content box (3.3.2.1).
                (MathElement::Fraction { .. }, Drawn::Rule(_)) => ink.width = out.width,
                _ => ink.x += by,
            }
        }
    }
    out
}

/// Puts a child of an element whose content is `width` wide at an offset from
/// its inline-start edge, with its baseline `y` down from the element's.
fn put(laid: &mut Laid<'_>, at: usize, offset: f64, y: f64, width: f64) {
    let rtl = laid.style.direction == Direction::Rtl;
    let kid = &mut laid.kids[at];
    kid.x = if rtl {
        width - offset - kid.item.size().width
    } else {
        offset
    };
    kid.y = y;
}

/// The greatest ascent and descent among some boxes, by `of`; nought where
/// there are none.
fn extents(sizes: impl Iterator<Item = Size>, of: impl Fn(&Size) -> (f64, f64)) -> (f64, f64) {
    sizes
        .map(|size| of(&size))
        .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
        .unwrap_or((0.0, 0.0))
}

/// 3.3.1.2, a row: the children one after another on one baseline, an operator
/// with its spaces, and a slanted child's lean cleared before an upright one.
///
/// The spaces are the operator's own; an element that is itself an operator
/// gives them to the row it stands in, and `math` stands in none.
fn row(laid: &mut Laid<'_>) -> Size {
    let spaced = laid.node.element == MathElement::Math || laid.core.is_none();
    let mut at = 0.0;
    let mut lean = 0.0;
    for kid in &mut laid.kids {
        let size = kid.item.size();
        let space = kid.item.core().map(|core| {
            if spaced {
                (core.lspace, core.rspace)
            } else {
                (0.0, 0.0)
            }
        });
        let slanted = space.is_none() && size.italic != 0.0;
        let (before, after) = space.unwrap_or((0.0, 0.0));
        if !slanted {
            at += lean;
        }
        at += before;
        kid.x = at;
        kid.y = 0.0;
        at += size.width + after;
        lean = if slanted { size.italic } else { 0.0 };
    }
    let width = at + lean;
    if laid.style.direction == Direction::Rtl {
        for kid in &mut laid.kids {
            kid.x = width - kid.x - kid.item.size().width;
        }
    }
    let sizes = || laid.kids.iter().map(|kid| kid.item.size());
    let (ascent, descent) = extents(sizes(), |size| (size.ascent, size.descent));
    let (ink_ascent, ink_descent) = extents(sizes(), |size| (size.ink_ascent, size.ink_descent));
    Size {
        width,
        ascent,
        descent,
        ink_ascent,
        ink_descent,
        // *"the italic correction of the last in-flow child"*, an operator's
        // too where the row is one: its scripts are set by it. `lean` is
        // nought after an operator.
        italic: match (laid.node.core, laid.kids.last()) {
            (Core::Child(at), Some(last)) if at + 1 == laid.kids.len() => last.item.size().italic,
            _ => lean,
        },
        accent: None,
    }
}

/// 3.2.5, a blank: as wide as stated, its height above the baseline and its
/// depth below, each no less than nought.
fn blank(space: &Padding, em: f64) -> Size {
    let of = |length: Option<MathLength>| length.map_or(0.0, |l| l.resolve(em, 0.0));
    let ascent = of(space.height).max(0.0);
    // Its height property is the two added up as they are written, and its
    // ascent the first of them held at nought.
    let tall = (of(space.height) + of(space.depth)).max(0.0);
    Size::plain(of(space.width).max(0.0), ascent, tall - ascent)
}

/// 3.3.6.2, `mpadded`: its content placed in a box of the size its attributes
/// ask for, or the content's own where they do not.
fn padded(laid: &mut Laid<'_>, padding: &Padding, inner: Size) -> Size {
    let em = laid.style.font_size;
    let of = |length: Option<MathLength>, own: f64| {
        length.map_or(own, |length| length.resolve(em, 0.0).max(0.0))
    };
    let width = of(padding.width, inner.width);
    let start = of(padding.lspace, 0.0);
    let x = if laid.style.direction == Direction::Rtl {
        width - start - inner.width
    } else {
        start
    };
    let up = padding
        .voffset
        .map_or(0.0, |length| length.resolve(em, 0.0));
    for kid in &mut laid.kids {
        kid.x += x;
        kid.y -= up;
    }
    Size::plain(
        width,
        of(padding.height, inner.ascent),
        of(padding.depth, inner.descent),
    )
}

/// The form of the embellished operator that is child `at` of `node`, from
/// where it stands (3.2.4.2).
fn form_of(node: &MathNode, at: usize) -> Form {
    if is_grouping(&node.element) || node.element == MathElement::SquareRoot {
        let solid = || {
            node.children
                .iter()
                .enumerate()
                .filter(|(_, child)| !child.is_space_like())
                .map(|(at, _)| at)
        };
        let (first, last) = (solid().next(), solid().next_back());
        return if first == last {
            Form::Infix
        } else if first == Some(at) {
            Form::Prefix
        } else if last == Some(at) {
            Form::Postfix
        } else {
            Form::Infix
        };
    }
    let scripted = matches!(
        node.element,
        MathElement::Sub
            | MathElement::Super
            | MathElement::SubSuper
            | MathElement::Under { .. }
            | MathElement::Over { .. }
            | MathElement::UnderOver { .. }
            | MathElement::MultiScripts
    );
    if scripted && at > 0 {
        Form::Postfix
    } else {
        Form::Infix
    }
}

/// An operator's properties in `form` (3.2.4.2): what its attributes state,
/// and the dictionary for the rest.
fn properties(operator: &Operator, form: Form, style: &Consumed) -> Properties {
    let em = style.font_size;
    let entry = operators::lookup(
        &operator.text,
        operator.form.unwrap_or(form),
        operator.form.is_some(),
    );
    let space = |stated: Option<MathLength>, eighteenths: u8| {
        let own = f64::from(eighteenths) * em / 18.0;
        stated.map_or(own, |length| length.resolve(em, own))
    };
    let mut chars = operator.text.chars();
    let axis = match (chars.next(), chars.next()) {
        (Some(only), None) => operators::axis(only),
        _ => StretchAxis::Block,
    };
    Properties {
        stretchy: operator.stretchy.unwrap_or(entry.stretchy),
        symmetric: operator.symmetric.unwrap_or(entry.symmetric),
        largeop: operator.largeop.unwrap_or(entry.largeop),
        movablelimits: operator.movablelimits.unwrap_or(entry.movablelimits),
        lspace: space(operator.lspace, entry.lspace),
        rspace: space(operator.rspace, entry.rspace),
        axis,
    }
}

/// Whether a line of text in `style` could be broken inside `text`: whether it
/// has a soft wrap opportunity.
fn wraps(text: &str, style: &Consumed) -> bool {
    // The last opportunity is the end of the text, which breaks nothing.
    text::wraps(style.white_space)
        && uax14::opportunities(text, style.tailoring)
            .iter()
            .any(|opportunity| opportunity.at < text.len())
}

/// An element's background and borders, if it has any to paint, round the
/// content box whose left edge is at `x` and baseline at `y`.
fn decorate(
    node: &MathNode,
    style: &Consumed,
    content: Size,
    edges: &Edges,
    (x, y): (f64, f64),
    out: &mut Formula,
) {
    let bordered = SIDES.into_iter().any(|side| {
        style.border_width.get(side) > 0.0 && style.border_style.get(side) != BorderStyle::None
    });
    if !style.visible || (style.background_color.a == 0 && !bordered && style.paint.is_none()) {
        return;
    }
    let inset = |at: usize| edges.border[at] + edges.padding[at];
    let width = inset(LEFT) + content.width + inset(RIGHT);
    let height = inset(TOP) + content.ascent + content.descent + inset(BOTTOM);
    if width < 0.0 || height < 0.0 {
        return;
    }
    let paint = style.paint.as_deref();
    out.decorations.push(BoxFragment {
        x: x - inset(LEFT),
        y: y - content.ascent - inset(TOP),
        width,
        height,
        background: style.background_color,
        border_width: style.border_width,
        border_style: style.border_style,
        border_color: style.border_color,
        radius: crate::fragment::corner_radii(paint, width, height, false, false),
        outline: paint.and_then(|paint| paint.outline),
        image: paint.and_then(|paint| paint.image.clone()),
        shadows: paint.map_or_else(Vec::new, |paint| paint.shadows.clone()),
        anchor: node.anchor,
    });
}

//! The layout attributes of an element (14.8.5.4) as CSS.
//!
//! What an attribute says of a box is measured in the page's default user space, whose
//! unit is a point where the page states no other, and `pt` in CSS is one. What is
//! handed down in the structure tree and not by CSS is kept as the tree is walked
//! ([`Inherited`]): an indent, which is from the reference area and not from the
//! element round it, how a table's cells are set, and how a border or a line is drawn
//! that an element further in has.

use std::fmt::Write as _;

use super::attributes::{Edge, Edges, Key, Stated};

/// What an element is to its layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// A block, or a text on lines of its own.
    Block,
    /// A table.
    Table,
    /// A row of one, or a group of those.
    Rows,
    /// A cell of one.
    Cell,
    /// A part of a line.
    Line,
}

/// What an element has of what those round it state, but for what CSS hands down by
/// itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Inherited {
    /// The word for the `WritingMode`; `None` for the default's. And whether an element
    /// states it, or it is what most of the text is written in.
    mode: Option<&'static str>,
    is_stated: bool,
    /// How far in the box round it is, in points.
    start: f64,
    end: f64,
    border_colour: Option<Edges>,
    border_thickness: Option<Edges>,
    cell_border: Option<Edges>,
    cell_padding: Option<Edges>,
    block_align: Option<&'static str>,
    inline_align: Option<&'static str>,
    line_colour: Option<[u8; 3]>,
    line_thickness: Option<f64>,
}

impl Inherited {
    /// Of a document that is read from the right.
    pub(super) fn read_from_the_right(self) -> Inherited {
        Inherited {
            mode: Some("rtl"),
            ..self
        }
    }

    /// Whether lines here are read from the right, where no element says how they are.
    pub(super) fn base(&self) -> Option<bool> {
        (!self.is_stated).then_some(self.mode == Some("rtl"))
    }
}

/// How an element is laid out.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Style {
    /// Its declarations, without a `style` round them.
    pub(super) css: String,
    /// Its `dir`, where that is not what it is in.
    pub(super) dir: Option<&'static str>,
    /// What the elements in it have of it.
    pub(super) inside: Inherited,
}

/// How an element is laid out that states `stated` and stands in what states `outer`, a
/// unit of its page being `unit` points.
pub(super) fn of(stated: Option<&Stated>, shape: Shape, unit: f64, outer: &Inherited) -> Style {
    let mut style = Style {
        inside: *outer,
        ..Style::default()
    };
    let nothing = Stated::default();
    let own = stated.unwrap_or(&nothing);
    let mut css = Css {
        out: String::new(),
        unit,
    };
    let inside = &mut style.inside;

    if let Some(mode) = own.word(Key::WritingMode) {
        let was = outer.mode.unwrap_or("ltr");
        if mode != was {
            let is_upright = |mode: &str| mode.starts_with("vertical");
            if is_upright(mode) {
                css.word("writing-mode", mode);
            } else {
                if is_upright(was) {
                    css.word("writing-mode", "horizontal-tb");
                }
                style.dir = Some(mode);
            }
        }
        (inside.mode, inside.is_stated) = (Some(mode), true);
    }
    match own.word(Key::Placement) {
        Some(side @ ("inline-start" | "inline-end")) => css.word("float", side),
        Some("block") if shape == Shape::Line => css.word("display", "block"),
        _ => {}
    }

    // 14.8.5.4.2: what any element may have.
    if let Some(colour) = own.colour(Key::BackgroundColor) {
        css.colour("background-color", colour);
    }
    if let Some(colour) = own.colour(Key::Color) {
        css.colour("color", colour);
    }
    inside.border_colour = own.edges(Key::BorderColor).or(outer.border_colour);
    inside.border_thickness = own.edges(Key::BorderThickness).or(outer.border_thickness);
    inside.cell_border = own.edges(Key::TBorderStyle).or(outer.cell_border);
    inside.cell_padding = own.edges(Key::TPadding).or(outer.cell_padding);
    let is_cell = shape == Shape::Cell;
    let of_cell = |edges: Option<Edges>| edges.filter(|_| is_cell);
    let border = own.edges(Key::BorderStyle).or(of_cell(inside.cell_border));
    if let Some(border) = border {
        css.border(&border, inside.border_colour, inside.border_thickness);
    }
    let padding = own.edges(Key::Padding).or(of_cell(inside.cell_padding));
    if let Some(padding) = padding {
        css.edges("padding", &padding);
    }

    // 14.8.5.4.3: what blocks have.
    if matches!(shape, Shape::Block | Shape::Table) {
        if let Some(space) = own.number(Key::SpaceBefore) {
            css.length("margin-block-start", space.max(0.0));
        }
        if let Some(space) = own.number(Key::SpaceAfter) {
            css.length("margin-block-end", space.max(0.0));
        }
        for (key, property, kept) in [
            (Key::StartIndent, "margin-inline-start", &mut inside.start),
            (Key::EndIndent, "margin-inline-end", &mut inside.end),
        ] {
            if let Some(indent) = own.number(key) {
                let further = indent * unit - *kept;
                if further != 0.0 {
                    css.points(property, further);
                }
                *kept = indent * unit;
            }
        }
    }
    if is_cell {
        // Its content rectangle is the reference area of all that it holds.
        (inside.start, inside.end) = (0.0, 0.0);
    }
    if shape != Shape::Line {
        if let Some(indent) = own.number(Key::TextIndent) {
            css.length("text-indent", indent);
        }
    }
    inside.block_align = own.word(Key::BlockAlign).or(outer.block_align);
    inside.inline_align = own.word(Key::InlineAlign).or(outer.inline_align);
    let align = own.word(Key::TextAlign).filter(|_| shape != Shape::Line);
    if let Some(align) = align.or(inside.inline_align.filter(|_| is_cell)) {
        css.word("text-align", align);
    }
    if is_cell {
        if let Some(align) = inside.block_align {
            css.word("vertical-align", align);
        }
    }
    if matches!(shape, Shape::Table | Shape::Cell) {
        for (key, property) in [(Key::Width, "width"), (Key::Height, "height")] {
            if let Some(side) = own.number(key).filter(|side| *side > 0.0) {
                css.length(property, side);
            }
        }
    }

    // 14.8.5.4.4: what a part of a line has, or the text of a block.
    if shape == Shape::Line {
        if let Some(shift) = own.number(Key::BaselineShift).filter(|shift| *shift != 0.0) {
            css.length("vertical-align", shift);
        } else if let Some(position) = own.word(Key::TextPosition) {
            css.word("vertical-align", position);
        }
    }
    if let Some(height) = own.number(Key::LineHeight).filter(|height| *height > 0.0) {
        css.length("line-height", height);
    } else if let Some(height) = own.word(Key::LineHeight) {
        css.word("line-height", height);
    }
    inside.line_colour = own.colour(Key::TextDecorationColor).or(outer.line_colour);
    inside.line_thickness = own
        .number(Key::TextDecorationThickness)
        .or(outer.line_thickness);
    if let Some(line) = own.word(Key::TextDecorationType) {
        css.word("text-decoration-line", line);
        if line != "none" {
            if let Some(colour) = inside.line_colour {
                css.colour("text-decoration-color", colour);
            }
            if let Some(thickness) = inside.line_thickness.filter(|line| *line > 0.0) {
                css.length("text-decoration-thickness", thickness);
            }
        }
    }
    for (key, property) in [
        (Key::RubyAlign, "ruby-align"),
        (Key::RubyPosition, "ruby-position"),
    ] {
        if let Some(word) = own.word(key) {
            css.word(property, word);
        }
    }
    let turned = match own.number(Key::GlyphOrientationVertical) {
        Some(0.0 | 360.0) => Some("upright"),
        Some(90.0) => Some("sideways"),
        _ => own.word(Key::GlyphOrientationVertical),
    };
    if let Some(turned) = turned {
        css.word("text-orientation", turned);
    }

    // 14.8.5.4.7: the columns of a group.
    if let Some(count) = own.number(Key::ColumnCount) {
        if (2.0..=MAX_COLUMNS).contains(&count) {
            let _ = write!(css.out, "column-count:{};", count.floor());
            for (key, property) in [
                (Key::ColumnGap, "column-gap"),
                (Key::ColumnWidths, "column-width"),
            ] {
                if let Some(width) = own.number(key).filter(|width| *width > 0.0) {
                    css.length(property, width);
                }
            }
        }
    }

    // 14.8.5.3: what is stated for CSS itself is said last, and is what counts.
    for (property, value) in own.properties() {
        let _ = write!(css.out, "{property}:{value};");
    }
    style.css = css.out;
    if style.css.ends_with(';') {
        style.css.pop();
    }
    style
}

/// The most columns that are read: more stand side by side on no page.
const MAX_COLUMNS: f64 = 1_000.0;

/// The longest length that is written, in points: past it there is no page.
const LONGEST: f64 = 100_000.0;

/// Declarations as they are written.
struct Css {
    out: String,
    unit: f64,
}

impl Css {
    fn word(&mut self, property: &str, word: &str) {
        let _ = write!(self.out, "{property}:{word};");
    }

    /// `units` of default user space.
    fn length(&mut self, property: &str, units: f64) {
        self.points(property, units * self.unit);
    }

    fn points(&mut self, property: &str, points: f64) {
        self.out.push_str(property);
        self.out.push(':');
        self.pt(points);
        self.out.push(';');
    }

    fn pt(&mut self, points: f64) {
        let points = points.clamp(-LONGEST, LONGEST);
        // A thousandth of a point is seen by nobody.
        let points = (points * 1_000.0).round() / 1_000.0;
        // A negative zero is none.
        let _ = write!(self.out, "{}pt", if points == 0.0 { 0.0 } else { points });
    }

    fn colour(&mut self, property: &str, colour: [u8; 3]) {
        self.out.push_str(property);
        self.out.push(':');
        self.rgb(colour);
        self.out.push(';');
    }

    fn rgb(&mut self, [r, g, b]: [u8; 3]) {
        let _ = write!(self.out, "#{r:02x}{g:02x}{b:02x}");
    }

    /// A border of the style `style`, with the colour and the thickness of each edge
    /// where they are stated: one that is said not to be drawn by any of the three is
    /// none.
    fn border(&mut self, style: &Edges, colour: Option<Edges>, thickness: Option<Edges>) {
        let words = std::array::from_fn(|at: usize| {
            let is_out = |edges: Option<Edges>| {
                let edge = edges.and_then(|edges| edges.get(at).copied());
                matches!(edge, Some(Edge::Null)) || edge == Some(Edge::Number(0.0))
            };
            match style.get(at) {
                Some(own @ Edge::Word(_)) if !(is_out(colour) || is_out(thickness)) => *own,
                _ => Edge::Word("none"),
            }
        });
        self.each("border", "-style", &words);
        if let Some(thickness) = thickness {
            self.each("border", "-width", &thickness);
        }
        if let Some(colour) = colour {
            self.each("border", "-color", &colour);
        }
    }

    fn edges(&mut self, property: &str, edges: &Edges) {
        self.each(property, "", edges);
    }

    /// The property `before` and `after` of each edge, in one declaration where they are
    /// alike.
    fn each(&mut self, before: &str, after: &str, edges: &Edges) {
        const NAMES: [&str; 4] = ["-block-start", "-block-end", "-inline-start", "-inline-end"];
        let is_one = edges.iter().all(|edge| Some(edge) == edges.first());
        let names = if is_one { &[""][..] } else { &NAMES[..] };
        for (name, edge) in names.iter().zip(edges) {
            if *edge == Edge::Null {
                continue;
            }
            let _ = write!(self.out, "{before}{name}{after}:");
            match *edge {
                Edge::Null => {}
                Edge::Number(units) => self.pt((units * self.unit).max(0.0)),
                Edge::Word(word) => self.out.push_str(word),
                Edge::Colour(colour) => self.rgb(colour),
            }
            self.out.push(';');
        }
    }
}

//! Text to outlines: what a document shows as text drawn as the outlines of its
//! glyphs, so that it holds no text and asks for no font (ROADMAP row ED-05).
//!
//! Feature documentation: `docs/features/editing.md`, "Text to outlines".
//!
//! [`apply`] converts every page of a [`DocumentEditor`] and all that the pages
//! draw, and [`page`] one page. Each glyph is painted as the path of its outline
//! where the text had it, filled or stroked as its rendering mode says (9.3.6)
//! in the state in force there.
//!
//! ```
//! use tinker_pdf::outline_text::{self, OutlineOptions};
//! use tinker_pdf::{Document, DocumentBuilder};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_base_font(b"F0", b"Helvetica");
//! builder.add_page(200.0, 100.0, |page| {
//!     page.raw(b"BT /F0 24 Tf 3 Tr 20 40 Td (seen by nobody) Tj ET 20 20 50 9 re f");
//! });
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! let report = outline_text::apply(&mut editor, &OutlineOptions::default())?;
//! assert_eq!((report.dropped, report.left.len()), (14, 0));
//! let page = editor.page_ref(0).expect("the page");
//! let content = editor.stream_bytes(editor.page_contents(page)[0]).expect("its content");
//! assert_eq!(content.trim_ascii(), b"20 20 50 9 re f");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::filter::{Edits, Place};
use tinker_pdf_content::splice::MAX_REPLACED_BYTES;
use tinker_pdf_content::{
    write_number, write_operation, BlendMode, FontSource, Glyph, GraphicsState, Matrix, Operation,
    TextObjects, TextRenderMode, Token, MAX_PATH_SEGMENTS, MAX_SAVED_STATES,
};
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve};
use tinker_pdf_font::{Outline, Segment};
use tinker_pdf_render::GlyphSource;

use crate::content_filter::{
    bounds_of, constructs, corners, ends_path, inverse, is_bounded, takes_numbers, without, Bounds,
    CameTo, Drawn, DrawnFilter, FilterError, Flat, How, Moved, Objects, Pass, Running, EVERYWHERE,
    MAX_OPEN_SAVES,
};
use crate::drawers::Way;
use crate::fonts::{Faces, FontProvider};
use crate::nested::Nested;
use crate::DocumentEditor;

/// How text is converted ([`apply`]).
#[derive(Clone, Default)]
pub struct OutlineOptions {
    /// Faces for the text whose font the document does not embed, as
    /// [`crate::OpenOptions::fonts`] gives them to a document that is opened.
    /// Text that no face is found for stays text ([`WhyLeft::NoOutline`]).
    pub fonts: Option<Arc<dyn FontProvider>>,
    /// Whether those glyphs are fitted to the font they stand for, as
    /// [`crate::OpenOptions::metric_matching`] has a render draw them.
    pub metric_matching: bool,
}

impl fmt::Debug for OutlineOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fonts = self.fonts.as_ref().map(|_| "FontProvider");
        f.debug_struct("OutlineOptions")
            .field("fonts", &fonts)
            .field("metric_matching", &self.metric_matching)
            .finish()
    }
}

/// What a conversion did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutlineReport {
    /// The objects written: each content stream that changed, or the copy made of
    /// one that is drawn in more ways than one; and each page and each resource
    /// dictionary that names something else than it did.
    pub written: Vec<ObjRef>,
    /// How many glyphs are drawn as their outlines now, or by the operators of their
    /// procedures where the font is a Type 3 font; those of a stream that is drawn more
    /// than once counted once.
    pub outlined: usize,
    /// How many glyphs are gone that were shown and painted nothing: those of the
    /// invisible rendering mode, as a scanned page's text layer has them.
    pub dropped: usize,
    /// The text that stays text.
    pub left: Vec<TextLeft>,
}

/// Text that a conversion left as it was.
///
/// Text whose font is nowhere stays text, and what is told of it says where:
///
/// ```
/// # use tinker_pdf::outline_text::{self, OutlineOptions, TextLeft, WhyLeft};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"BT /Gone 12 Tf 20 40 Td (Dear Ada) Tj ET"));
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// let left: Vec<TextLeft> = outline_text::apply(&mut editor, &OutlineOptions::default())?.left;
/// assert_eq!((left.len(), left[0].why), (1, WhyLeft::NoOutline));
/// let page = editor.page_ref(0).ok_or("no page")?;
/// let holds = [editor.page_contents(page), vec![page]].concat();
/// assert!(holds.contains(&left[0].within));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextLeft {
    /// The page or the content stream it is in.
    pub within: ObjRef,
    /// Why it stays.
    pub why: WhyLeft,
}

/// Why text stays text.
///
/// ```
/// # use tinker_pdf::outline_text::{self, OutlineOptions, WhyLeft};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"BT /Gone 12 Tf 20 40 Td (Dear Ada) Tj ET"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // Whether all of a document's text would be outlines if its fonts were at hand.
/// let left = outline_text::apply(&mut editor, &OutlineOptions::default())?.left;
/// let lacks_a_font = left.iter().filter(|text| text.why == WhyLeft::NoOutline).count();
/// assert_eq!(lacks_a_font, left.len());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WhyLeft {
    /// A glyph of it has no outline: its font has no program and no face stands in
    /// for it, or the program draws the glyph with something else. Or it is a procedure
    /// of a Type 3 font that is not run: it does not decode, or stands deeper in other
    /// streams than any is run.
    ///
    /// Remedy: hand the document the font with `Document::with_fonts`, or embed
    /// it first.
    NoOutline,
    /// Its rendering mode adds it to the clipping path in a way that no path written
    /// at the `ET` repeats: it is shown at another flatness than is in force there, or
    /// that is under a transformation matrix without an inverse.
    ///
    /// Remedy: none in the engine: a clip of that text cannot be written as
    /// paths.
    Clips,
    /// It lets through what is under it, and its glyphs overlap in a way no paths
    /// of their own repeat, or something else is painted among them: a text object is
    /// painted as one (9.3.8).
    ///
    /// Remedy: none in the engine: the text would look otherwise as paths.
    Overlaps,
    /// It is shown while a path is under construction, which another would end.
    ///
    /// Remedy: have the program that made the document end the path before the
    /// text.
    InPath,
    /// Something on the page goes on from where it ends: text that stays and is
    /// shown outside a text object, where the last one left the text matrix, or a
    /// path begun from the current point.
    ///
    /// Remedy: turn the text that follows into paths too, or leave both.
    Follows,
    /// A stream the page draws draws itself, which is drawn once (8.10): the procedure
    /// of a glyph that stays would draw it once more where what is around it is drawn by
    /// another stream.
    ///
    /// Remedy: none in the engine: that text is drawn by itself over again.
    DrawsItself,
    /// It is not read: a stream of the page does not decode, or it is shown with
    /// more operands than are read of an operator.
    ///
    /// Remedy: get a whole copy of the file, or have the program that made it
    /// write the stream again.
    Unread,
    /// The page or the stream, with what it draws, would come out larger than it
    /// may: [`tinker_pdf_content::splice::MAX_REPLACED_BYTES`] more in one stream,
    /// or [`crate::content_filter::MAX_DRAWN_BYTES`] in all. Or a stream has more text
    /// than places of it are told apart, [`tinker_pdf_content::filter::MAX_PLACES`], four
    /// of them for each of its operators; or a text object asks
    /// for a path of more than [`tinker_pdf_content::MAX_PATH_SEGMENTS`], or shows
    /// more glyphs at once than are held of one, which is a million.
    ///
    /// Remedy: turn a part of the document's pages into paths at a time.
    TooLarge,
}

impl fmt::Display for TextLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TextLeft { within, why } = self;
        write!(f, "{} {} R keeps text: {why}", within.num, within.gen)
    }
}

impl fmt::Display for WhyLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WhyLeft::NoOutline => "a glyph of it has no outline",
            WhyLeft::Clips => "no path at the end of its text object clips as it does",
            WhyLeft::Overlaps => {
                "it lets through what is under it where it is painted twice (9.3.8)"
            }
            WhyLeft::InPath => "it is shown while a path is under construction",
            WhyLeft::Follows => "something goes on from where it ends",
            WhyLeft::DrawsItself => "what draws it draws itself",
            WhyLeft::Unread => "it is not read whole",
            WhyLeft::TooLarge => "it would come out larger than it may",
        })
    }
}

/// Draws the text of every page as outlines, and that of everything the pages
/// draw: their forms, their soft masks' groups, the cells of their tiling patterns
/// and their annotations' appearances, at any remove.
///
/// Where no text is left the fonts go too: no resource dictionary of what was
/// converted names one any more, so a save that collects what nothing names
/// ([`crate::WriteOptions::garbage_collect`]) writes none.
///
/// # Errors
///
/// [`FilterError::Unreadable`] where the editor's document does not read back, and
/// [`FilterError::TooLarge`] where appearances that bring no resources are on pages whose
/// names have so many meanings that a copy for each would be more than may be written
/// ([`crate::content_filter::MAX_DRAWN_BYTES`]), or where what stays as it was would take
/// more copies than that of what it draws. Nothing is changed then.
pub fn apply(
    editor: &mut DocumentEditor,
    options: &OutlineOptions,
) -> Result<OutlineReport, FilterError> {
    let _entry = editor.enter("outline_text::apply");
    let faces = Faces::of(options.fonts.clone(), options.metric_matching);
    let mut outlines = Outlines::default();
    let applied = Pass::new(editor).filter_drawn(faces.as_ref(), &mut outlines)?;
    let mut report = outlines.report(applied.written);
    if report.left.is_empty() {
        name_no_font(editor, &mut report.written);
        let mut seen = BTreeSet::new();
        report.written.retain(|object| seen.insert(*object));
    }
    Ok(report)
}

/// Draws the text of page `index` as outlines, as [`apply`] does, and leaves the
/// fonts named: what other pages draw too is copied for this one.
///
/// ```
/// # use tinker_pdf::outline_text::{self, OutlineOptions};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"Two", &program);
/// # for _ in 0..2 {
/// #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 24.0, 20.0, 40.0, "AAA"));
/// # }
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // The cover alone, so that what it says can be laid out by nobody.
/// let done = outline_text::page(&mut editor, 0, &OutlineOptions::default())?;
/// assert_eq!((done.outlined, done.left.len()), (3, 0));
/// let document = Document::open(editor.save(&Default::default()))?;
/// let texts: Vec<String> = document.pages().iter().map(|page| page.text().plain_text()).collect();
/// assert_eq!((texts[0].trim(), texts[1].trim()), ("", "AAA"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// Those of [`apply`], and [`FilterError::NoSuchPage`] past the last page.
pub fn page(
    editor: &mut DocumentEditor,
    index: u32,
    options: &OutlineOptions,
) -> Result<OutlineReport, FilterError> {
    let _entry = editor.enter("outline_text::page");
    let faces = Faces::of(options.fonts.clone(), options.metric_matching);
    let mut outlines = Outlines::default();
    let applied = Pass::new(editor).filter_drawn_on(index, faces.as_ref(), &mut outlines)?;
    Ok(outlines.report(applied.written))
}

/// Has no resource dictionary of a page, or of what one draws, name a font, nor a
/// graphics state in one.
fn name_no_font(editor: &mut DocumentEditor, written: &mut Vec<ObjRef>) {
    let mut nested = Nested::default();
    let mut brings: BTreeSet<ObjRef> = BTreeSet::new();
    for page in editor.page_refs() {
        brings.extend(nested.resources_of(editor, page).map(|(node, _)| node));
        let reached = nested.reached(editor, page).into_iter();
        let drawn = reached.filter(|reached| reached.way != Way::Glyph);
        brings.extend(drawn.map(|reached| reached.stream));
    }
    for holder in brings {
        let held = editor.get(holder);
        let Some(mut dict) = held.as_ref().and_then(Object::as_dict).cloned() else {
            continue;
        };
        let stated = dict.get(Name::RESOURCES).cloned().unwrap_or(Object::Null);
        let resources = Resolve::resolve(editor, &stated);
        let Some(without) = resources.as_dict().and_then(|own| fontless(editor, own)) else {
            continue;
        };
        let (object, dict) = match stated {
            Object::Ref(shared) => (shared, without),
            _ => {
                dict.insert(Name::RESOURCES, Object::Dict(without));
                (holder, dict)
            }
        };
        if editor.put_dict_stated(object, dict) {
            written.push(object);
        }
    }
}

/// `resources` with no font in them, nor in a graphics state of theirs (Table 57);
/// `None` where there is none.
fn fontless(editor: &DocumentEditor, resources: &Dict) -> Option<Dict> {
    let mut made = without(resources, Name::FONT);
    let category = editor.intern(b"ExtGState");
    let states = Resolve::resolve_key(editor, resources, category);
    let mut states = states.as_dict().cloned().unwrap_or_default();
    let mut has_changed = false;
    for state in states.values_mut() {
        let own = Resolve::resolve(editor, state);
        if let Some(own) = own.as_dict().filter(|own| own.contains_key(Name::FONT)) {
            *state = Object::Dict(without(own, Name::FONT));
            has_changed = true;
        }
    }
    if has_changed {
        made.insert(category, Object::Dict(states));
    }
    (has_changed || made.len() < resources.len()).then_some(made)
}

/// How many glyphs of a text object are held: of one operator, of those that clip
/// together at its `ET` (9.3.6), and of those told apart where it is painted as one
/// (9.3.8); and how many pairs of these are compared.
const MAX_BOXES: usize = 1 << 20;
const MAX_COMPARED: usize = 1 << 24;

/// The units an em is divided into by the faces there are, most common first.
const UNITS: [f64; 13] = [
    1000.0, 2048.0, 1024.0, 4096.0, 2000.0, 500.0, 256.0, 512.0, 2500.0, 3000.0, 5000.0, 8192.0,
    16384.0,
];

/// A glyph's outline as a path has it.
struct Shape {
    segments: Vec<Segment>,
    /// How many units an em has, where every point of the path stands on whole
    /// ones, those of its quadratics raised to cubics too.
    units: Option<f64>,
    /// The box of its points, in ems.
    bounds: Bounds,
    /// Which way round it is filled: whether its contours run counter-clockwise,
    /// but for those that cut something out of another. `None` where neither way
    /// can be told.
    turns: Option<bool>,
}

impl Shape {
    /// `None` of an outline that draws nothing.
    fn of(outline: Outline) -> Option<Shape> {
        let segments: Vec<Segment> = outline.drawn().collect();
        let mut contours: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut raised = 1.0;
        for segment in &segments {
            let points: &[(f64, f64)] = match *segment {
                Segment::MoveTo { x, y } => {
                    contours.push(Vec::new());
                    &[(x, y)]
                }
                Segment::LineTo { x, y } => &[(x, y)],
                Segment::QuadTo { cx, cy, x, y } => {
                    raised = 3.0;
                    &[(cx, cy), (x, y)]
                }
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => &[(c1x, c1y), (c2x, c2y), (x, y)],
                Segment::Close => &[],
            };
            // An outline begins with a point to go from.
            contours.last_mut()?.extend_from_slice(points);
        }
        let points = || contours.iter().flatten().copied();
        let is_whole = |units: &f64| {
            let near = |v: f64| (v * units - (v * units).round()).abs() < 1e-6;
            points().all(|(x, y)| near(x) && near(y))
        };
        if !points().all(|(x, y)| x.is_finite() && y.is_finite()) {
            return None;
        }
        Some(Shape {
            units: UNITS
                .iter()
                .find(|units| is_whole(units))
                .map(|u| u * raised),
            bounds: bounds_of(points())?,
            turns: turns(&contours),
            segments,
        })
    }

    /// Writes the path, each point of the em square where `to` has it.
    fn write(&self, out: &mut Vec<u8>, to: impl Fn(f64, f64) -> (f64, f64)) {
        let point = |out: &mut Vec<u8>, x: f64, y: f64| {
            let (x, y) = to(x, y);
            for v in [x, y] {
                write_number(out, v);
                out.push(b' ');
            }
        };
        let (mut pen, mut start) = ((0.0, 0.0), (0.0, 0.0));
        for segment in &self.segments {
            match *segment {
                Segment::MoveTo { x, y } => {
                    (pen, start) = ((x, y), (x, y));
                    point(out, x, y);
                    out.extend_from_slice(b"m\n");
                }
                Segment::LineTo { x, y } => {
                    pen = (x, y);
                    point(out, x, y);
                    out.extend_from_slice(b"l\n");
                }
                Segment::QuadTo { cx, cy, x, y } => {
                    // The one cubic it is: each control two thirds of the way
                    // from an end to its own.
                    point(out, (pen.0 + 2.0 * cx) / 3.0, (pen.1 + 2.0 * cy) / 3.0);
                    point(out, (x + 2.0 * cx) / 3.0, (y + 2.0 * cy) / 3.0);
                    pen = (x, y);
                    point(out, x, y);
                    out.extend_from_slice(b"c\n");
                }
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => {
                    pen = (x, y);
                    point(out, c1x, c1y);
                    point(out, c2x, c2y);
                    point(out, x, y);
                    out.extend_from_slice(b"c\n");
                }
                Segment::Close => {
                    pen = start;
                    out.extend_from_slice(b"h\n");
                }
            }
        }
    }
}

/// Which way round `contours` are filled together ([`Shape::turns`]).
fn turns(contours: &[Vec<(f64, f64)>]) -> Option<bool> {
    // Twice the area each control polygon goes round, and its box.
    let each = contours.iter().filter_map(|points| {
        let next = points.iter().skip(1).chain(points.first());
        let area = points.iter().zip(next);
        let area: f64 = area.map(|((x0, y0), (x1, y1))| x0 * y1 - x1 * y0).sum();
        Some((area, bounds_of(points.iter().copied())?))
    });
    let each: Vec<(f64, Bounds)> = each.collect();
    let whole: f64 = each.iter().map(|(area, _)| area).sum();
    // What runs the other way cuts something out only inside what it cuts.
    let is_cut = |(_, inner): &(f64, Bounds)| {
        let holds = |(area, outer): &(f64, Bounds)| {
            area * whole > 0.0
                && outer[0] <= inner[0]
                && outer[1] <= inner[1]
                && outer[2] >= inner[2]
                && outer[3] >= inner[3]
        };
        each.iter().any(holds)
    };
    let is_told = each.iter().all(|one| one.0 * whole >= 0.0 || is_cut(one));
    (is_told && whole != 0.0).then_some(whole > 0.0)
}

/// How a glyph is painted: its rendering mode, and what the mode paints with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Paint {
    pub(crate) fills: bool,
    pub(crate) strokes: bool,
}

impl Paint {
    /// How text is painted in `state` (9.3.6).
    pub(crate) fn of_text(state: &GraphicsState) -> Paint {
        Paint {
            fills: state.text.render_mode.fills(),
            strokes: state.text.render_mode.strokes(),
        }
    }

    /// Whether it paints anything: the mode that only clips does not.
    pub(crate) fn paints(self) -> bool {
        self.fills || self.strokes
    }

    /// The operator that paints a path so.
    fn operator(self) -> &'static [u8] {
        match (self.fills, self.strokes) {
            (true, true) => b"B\n",
            (false, true) => b"S\n",
            _ => b"f\n",
        }
    }
}

/// A glyph to be drawn: its outline, and where the text puts its em square.
#[derive(Clone)]
struct Placed {
    shape: Rc<Shape>,
    to_user: Matrix,
}

impl Placed {
    /// Whether every point of it is somewhere.
    fn is_there(&self) -> bool {
        let points = corners(self.shape.bounds).map(|(x, y)| self.to_user.apply(x, y));
        points.iter().all(|(x, y)| x.is_finite() && y.is_finite())
    }

    /// Writes its path in the space of the stream.
    fn write(&self, out: &mut Vec<u8>) {
        self.shape.write(out, |x, y| self.to_user.apply(x, y));
    }

    /// Writes it painted by itself, where `saves` saves are open.
    fn paint(&self, out: &mut Vec<u8>, paint: Paint, saves: usize) {
        let is_flat = inverse(&self.to_user).is_none();
        if is_flat && !paint.strokes {
            // It has no area to fill.
            return;
        }
        // A pen is as wide as the space of the stream has it, so what is stroked
        // is written in that.
        let units = self.shape.units.filter(|_| !paint.strokes);
        match units.filter(|_| saves <= MAX_OPEN_SAVES) {
            Some(units) => {
                let Matrix { a, b, c, d, e, f } = self.to_user;
                let to_user = [a / units, b / units, c / units, d / units, e, f];
                out.extend_from_slice(b"q\n");
                write_operation(out, &to_user.map(Token::Number), b"cm");
                let whole = |v: f64| (v * units).round();
                self.shape.write(out, |x, y| (whole(x), whole(y)));
                out.extend_from_slice(paint.operator());
                out.extend_from_slice(b"Q\n");
            }
            None => {
                self.write(out);
                out.extend_from_slice(paint.operator());
            }
        }
    }
}

/// Whether one path holds the outlines of `glyphs`: a longer one is not read whole.
fn is_one_path<'g>(glyphs: impl Iterator<Item = &'g Placed>) -> bool {
    let segments: u64 = glyphs.map(|glyph| glyph.shape.segments.len() as u64).sum();
    segments <= MAX_PATH_SEGMENTS as u64
}

/// What the glyphs a text object shows in the clipping modes clip by at its `ET`, all
/// of them together (9.3.6).
#[derive(Default)]
struct Clipping {
    /// Whether there was any, whether or not it had an outline: where none had,
    /// everything is clipped away.
    is_asked: bool,
    /// Those with one, each with the transformation matrix it was shown under.
    glyphs: Vec<(Placed, Matrix)>,
    /// The flatness they were shown at (10.7.2).
    flatness: Option<f64>,
}

/// A box in the space a text object is compared in, and the path it is a part of.
type Boxed = (Bounds, usize);

/// Whether two of `boxes` that are no parts of one path overlap; taken for so where
/// there are more pairs than are compared.
fn overlap(boxes: &mut [Boxed]) -> bool {
    crate::sort::by(boxes, |(a, _), (b, _)| a[0].total_cmp(&b[0]));
    let mut open: Vec<&Boxed> = Vec::new();
    let mut compared = 0usize;
    for boxed in boxes.iter() {
        let ([x0, y0, _, y1], path) = boxed;
        open.retain(|(other, _)| other[2] > *x0);
        compared = compared.saturating_add(open.len());
        let meets = |(other, of): &&Boxed| of != path && other[1] < *y1 && *y0 < other[3];
        if compared > MAX_COMPARED || open.iter().any(meets) {
            return true;
        }
        open.push(boxed);
    }
    false
}

/// What came of a text object, or of what is shown outside every one: how many
/// glyphs of it are outlines now and how many are gone.
#[derive(Default)]
struct TextObject {
    is_open: bool,
    /// Whether anything is shown in it.
    is_text: bool,
    /// Why all of it stays as it is.
    whole: Option<WhyLeft>,
    /// Whether some of it is converted, and why some is not.
    converts: bool,
    left: Option<WhyLeft>,
    outlined: usize,
    dropped: usize,
    /// Whether it is painted as one (9.3.8) in a way that shows, and whether there
    /// is something in it that is no part of a text object (8.2, Figure 9): another
    /// begun, a save, a space set, a painted path.
    knocks_out: bool,
    is_mixed: bool,
    /// What takes the space of the stream to the one the boxes are in, which the
    /// first glyph stands upright in.
    upright: Option<Matrix>,
    boxes: Vec<Boxed>,
    /// Whether there were more than are kept.
    is_crowded: bool,
    /// How many paths it is painted in so far.
    paths: usize,
    /// The forms that draw glyphs of it, and what is in those.
    forms: Vec<ObjRef>,
    below: Tally,
}

impl TextObject {
    /// Takes the box `bounds` in the space of a glyph that `to_user` puts in its
    /// place, drawn with a pen that reaches `pen` from it, as one of a path of its own.
    fn take(&mut self, bounds: Bounds, to_user: &Matrix, pen: f64) {
        if self.boxes.len() >= MAX_BOXES {
            self.is_crowded = true;
            return;
        }
        self.paths += 1;
        if !is_bounded(&bounds) {
            self.boxes.push((EVERYWHERE, self.paths));
            return;
        }
        let upright = *self.upright.get_or_insert_with(|| {
            let turned = Matrix {
                e: 0.0,
                f: 0.0,
                ..*to_user
            };
            inverse(&turned).unwrap_or(Matrix::IDENTITY)
        });
        let to = to_user.then(&upright);
        let points = corners(bounds).map(|(x, y)| to.apply(x, y));
        let long = |x: f64, y: f64| (x * x + y * y).sqrt();
        let across = pen * long(upright.a, upright.c);
        let up = pen * long(upright.b, upright.d);
        if let Some([x0, y0, x1, y1]) = bounds_of(points) {
            let bounds = [x0 - across, y0 - up, x1 + across, y1 + up];
            self.boxes.push((bounds, self.paths));
        }
    }
}

/// The glyphs an operator shows of a Type 3 font, as what draws them draws them.
#[derive(Default)]
struct Flats {
    count: usize,
    /// The operators that do.
    content: Vec<u8>,
    /// The boxes of what they paint, each with where its glyph stands.
    boxes: Vec<(Bounds, Matrix)>,
    /// Whether one of them is painted in more than one paint.
    is_mixed: bool,
    forms: Vec<ObjRef>,
    below: Tally,
}

/// What the operator at hand shows.
#[derive(Default)]
struct Shown {
    glyphs: Vec<Placed>,
    flats: Flats,
    paint: Paint,
    /// Whether they clip too, and the transformation matrix and the flatness they
    /// are shown under.
    clips: bool,
    ctm: Matrix,
    flatness: Option<f64>,
    /// How far from a path the pen reaches that strokes it.
    pen: f64,
    /// Whether what is under it shows through, and its object is painted as one.
    knocks_out: bool,
    dropped: usize,
    /// Whether anything was drawn for it, and whether it asks for something.
    is_drawn: bool,
    asks: bool,
    /// Why it stays text, where it does; then what shows it, and where.
    left: Option<WhyLeft>,
    stays: Vec<u8>,
    matrix: Matrix,
}

/// What an operator is to the text of its stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// It begins or ends a text object, moves in one or shows something: it goes
    /// with the object.
    Text,
    /// It sets a parameter of the text state (9.3), which outlives the object: it
    /// goes where no text is left.
    State,
    /// Neither: it stays.
    Other,
}

/// What an operator ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    Object,
    Stream,
}

/// An operator that something is to be done of once it is known what comes of its
/// text object.
struct Mark {
    kind: Kind,
    /// The place of its object among those of the stream.
    object: usize,
    /// The operator itself.
    own: Place,
    /// The same with what was written beside it that outlives its object.
    gone: Place,
    /// What was written there for the object, without the operator: before it, and
    /// after it once it had run.
    written: Place,
    after: Option<Place>,
}

impl Mark {
    /// How many places one holds.
    const PLACES: usize = 4;
}

/// What a conversion came to, of one stream and those it draws.
#[derive(Default)]
struct Tally {
    /// By each page and each stream, how many glyphs in it are outlines now, and how
    /// many are gone.
    glyphs: BTreeMap<ObjRef, (usize, usize)>,
    left: BTreeSet<TextLeft>,
}

impl Tally {
    fn add(&mut self, other: Tally) {
        self.glyphs.extend(other.glyphs);
        self.left.extend(other.left);
    }
}

/// What is held of one stream.
#[derive(Default)]
pub(crate) struct Held {
    /// How many saves are open where the operator at hand stands.
    saves: usize,
    /// How many `BT` are open, and how many were at each save open here. A restore
    /// ends the text objects begun since its save.
    texts: usize,
    saved: Vec<usize>,
    /// Whether a text object is open in what draws the stream, whose elements what
    /// it paints are too.
    is_within: bool,
    /// Whether it is the group of a soft mask, which paints nothing where it is set.
    is_mask: bool,
    /// Whether something was painted that shows an object to be painted as one.
    knocks_out: bool,
    /// Whether a path is under construction, and whether a clip waits for one to
    /// be painted (8.5.4).
    is_path: bool,
    is_clip: bool,
    /// Whether the current point is one that an outline left.
    moved: Moved,
    /// What the glyphs of the operator at hand leave of both that stay as their procedures
    /// draw them.
    passed: Option<(bool, Moved)>,
    /// What each text object open clips by.
    clips: TextObjects<Clipping>,
    /// The text object at hand, and what came of each before it.
    object: TextObject,
    objects: Vec<TextObject>,
    marks: Vec<Mark>,
    /// Whether there were more marks than may be held, and the stream stays as it is.
    is_over: bool,
    /// The operator at hand, what it ends, and whether it is one that does nothing
    /// inside a text object, and is written in one of its own to do nothing where its
    /// object goes.
    now: Option<Mark>,
    ends: Option<Ends>,
    is_enclosed: bool,
    shown: Option<Shown>,
    /// Glyphs of a text object that is painted as one, until something else is
    /// said than text, and how they are painted.
    waiting: Vec<Placed>,
    paint: Paint,
    shapes: HashMap<(u64, u32), Option<Option<Rc<Shape>>>>,
    /// Whether something stays that goes on from where a text object leaves the
    /// text matrix or an outline the current point: nothing is converted of what it
    /// may be.
    follows: bool,
    /// Whether text stays that may draw once more what draws itself: likewise.
    repeats: bool,
    /// Whether text is left in something it draws.
    is_left_below: bool,
    below: Tally,
}

/// The conversion, as the run over what is drawn hears it.
#[derive(Default)]
pub(crate) struct Outlines {
    tally: Tally,
}

impl Outlines {
    /// Whether text stays of all that it was run over.
    pub(crate) fn leaves_text(&self) -> bool {
        !self.tally.left.is_empty()
    }

    fn report(self, written: Vec<ObjRef>) -> OutlineReport {
        let each = self.tally.glyphs.values();
        OutlineReport {
            written,
            outlined: each.clone().map(|(outlined, _)| outlined).sum(),
            dropped: each.map(|(_, dropped)| dropped).sum(),
            left: self.tally.left.into_iter().collect(),
        }
    }
}

/// Whether the glyphs of a text object are painted as one in `state` in a way that
/// shows (9.3.8): where `/TK` has them and the paint lets through what is under it.
pub(crate) fn knocks_out(state: &GraphicsState, paint: Paint) -> bool {
    paint.paints() && lets_through(state, paint) && state.stored_parameters().text_knockout
}

/// Whether what is painted so in `state` lets through what is under it.
pub(crate) fn lets_through(state: &GraphicsState, paint: Paint) -> bool {
    state.soft_masked
        || state.blend != BlendMode::Normal
        || paint.fills && state.fill_alpha < 1.0
        || paint.strokes && state.stroke_alpha < 1.0
}

/// Whether `operation` names a graphics state that says another way of painting a text
/// object than the one in force. Inside a text object that does nothing (9.3.8).
fn sets_knockout(
    operation: &Operation<'_>,
    state: &GraphicsState,
    names: &impl FontSource,
) -> bool {
    let (b"gs", Some(Token::Name(name))) = (operation.operator, operation.operands.last()) else {
        return false;
    };
    let set = names.ext_g_state(name).and_then(|set| set.text_knockout);
    set.is_some_and(|set| set != state.stored_parameters().text_knockout)
}

/// What `operation` paints that is no text; `None` where it paints nothing itself.
fn paints(operation: &Operation<'_>) -> Option<Paint> {
    let (fills, strokes) = match operation.operator {
        b"f" | b"F" | b"f*" | b"sh" | b"Do" | b"BI" => (true, false),
        b"S" | b"s" => (false, true),
        b"B" | b"B*" | b"b" | b"b*" => (true, true),
        _ => return None,
    };
    Some(Paint { fills, strokes })
}

/// Whether nothing is drawn of `glyph` whatever face draws it: it is known to
/// stand for a space.
fn is_space(glyph: &Glyph) -> bool {
    !glyph.text.is_empty() && glyph.text.trim().is_empty()
}

impl Held {
    /// Paints the glyphs that wait, where the operator at hand stands: each by
    /// itself where they are apart, and where they are not as one path of those
    /// that go round alike, which covers what they cover. Whether any is painted.
    fn flush(&mut self, edits: &mut Edits) -> bool {
        let (waiting, paint) = (std::mem::take(&mut self.waiting), self.paint);
        let object = &mut self.object;
        if waiting.is_empty() || object.whole.is_some() {
            return false;
        }
        self.moved = Moved::BOTH;
        // The last boxes taken are theirs.
        let from = object.boxes.len().saturating_sub(waiting.len());
        let own = object.boxes.get_mut(from..).unwrap_or_default();
        let saves = self.saves;
        if !overlap(&mut own.to_vec()) {
            let each = |out: &mut Vec<u8>| waiting.iter().for_each(|g| g.paint(out, paint, saves));
            edits.write_with(each);
            return true;
        }
        if !is_one_path(waiting.iter()) {
            object.whole = Some(WhyLeft::TooLarge);
            return false;
        }
        for way in [Some(true), Some(false), None] {
            // Strokes cover what they cover whichever way round they run.
            let is_of = |glyph: &Placed| match paint {
                Paint { fills: false, .. } => way.is_none(),
                _ => glyph.shape.turns == way,
            };
            let is_one = !paint.fills || way.is_some() && !paint.strokes;
            let mut path = None;
            for (glyph, (_, of)) in waiting.iter().zip(own.iter_mut()) {
                if is_of(glyph) && is_one {
                    *of = *path.get_or_insert(*of);
                }
            }
            edits.write_with(|out| {
                for glyph in waiting.iter().filter(|glyph| is_of(glyph)) {
                    match is_one {
                        true => glyph.write(out),
                        false => glyph.paint(out, paint, saves),
                    }
                }
                if path.is_some() {
                    out.extend_from_slice(paint.operator());
                }
            });
        }
        true
    }

    /// Has the `ET` at hand, which runs in `state`, clip by what its text object
    /// showed in the clipping modes: by one path of all those glyphs (8.5.4). Whether
    /// it does.
    fn clip(&mut self, state: &GraphicsState, edits: &mut Edits) -> bool {
        let Clipping {
            is_asked,
            mut glyphs,
            flatness,
        } = self.clips.end();
        let object = &mut self.object;
        if !is_asked || object.whole.is_some() {
            return false;
        }
        if self.is_path || self.is_clip {
            object.whole = Some(WhyLeft::InPath);
            return false;
        }
        let back = inverse(&state.ctm);
        let mut is_told = flatness == state.stored_parameters().flatness;
        for (glyph, ctm) in glyphs.iter_mut().filter(|(_, ctm)| *ctm != state.ctm) {
            match back {
                Some(back) => glyph.to_user = glyph.to_user.then(ctm).then(&back),
                None => is_told = false,
            }
            is_told &= glyph.is_there();
        }
        if !is_told {
            object.whole = Some(WhyLeft::Clips);
            return false;
        }
        if !is_one_path(glyphs.iter().map(|(glyph, _)| glyph)) {
            object.whole = Some(WhyLeft::TooLarge);
            return false;
        }
        self.moved = Moved::BOTH;
        edits.write_with(|out| {
            for (glyph, _) in &glyphs {
                glyph.write(out);
            }
            if glyphs.is_empty() {
                // A path with no area clips everything away, as they do.
                out.extend_from_slice(b"0 0 m\n");
            }
            out.extend_from_slice(b"W\nn\n");
        });
        true
    }

    /// `shown` was shown in a clipping mode.
    fn clips_by(&mut self, shown: &Shown) {
        let clipping = self.clips.gathered();
        let is_other = clipping.is_asked && clipping.flatness != shown.flatness;
        clipping.is_asked = true;
        clipping.flatness = shown.flatness;
        if self.texts == 0 || is_other {
            self.object.whole.get_or_insert(WhyLeft::Clips);
        }
        if clipping.glyphs.len() + shown.glyphs.len() > MAX_BOXES {
            self.object.whole.get_or_insert(WhyLeft::TooLarge);
        }
        if self.object.whole.is_none() {
            let glyphs = shown.glyphs.iter().cloned();
            let glyphs = glyphs.map(|glyph| (glyph, shown.ctm));
            clipping.glyphs.extend(glyphs);
        }
    }

    /// What was shown has run: it is painted, or waits to be, or stays text.
    fn show(&mut self, shown: Shown, edits: &mut Edits) {
        if self.is_path || self.is_clip {
            self.object.whole.get_or_insert(WhyLeft::InPath);
        }
        if shown.paint.paints() && self.paint != shown.paint {
            self.flush(edits);
            self.paint = shown.paint;
        }
        self.knocks_out |= shown.knocks_out;
        let object = &mut self.object;
        object.is_text |= shown.asks || shown.is_drawn;
        object.knocks_out |= shown.knocks_out && (object.is_open || self.is_within);
        let left = match shown.asks && !shown.is_drawn {
            // No font is known for it, or no glyph in it.
            true => Some(WhyLeft::NoOutline),
            false => shown.left,
        };
        if let Some(why) = left {
            object.left.get_or_insert(why);
            if shown.clips {
                // It clips together with what else its object shows so.
                object.whole.get_or_insert(why);
            }
            if object.whole.is_none() && !object.knocks_out {
                let m = shown.matrix;
                let matrix = [m.a, m.b, m.c, m.d, m.e, m.f].map(Token::Number);
                edits.write_with(|out| {
                    out.extend_from_slice(b"BT\n");
                    write_operation(out, &matrix, b"Tm");
                    out.extend_from_slice(&shown.stays);
                    out.extend_from_slice(b"\nET\n");
                });
            }
            return;
        }
        let clips = shown.clips && shown.is_drawn;
        let glyphs = shown.glyphs.len() + shown.flats.count;
        object.converts |= clips || shown.dropped > 0 || glyphs > 0;
        object.dropped += shown.dropped;
        object.outlined += glyphs;
        if clips {
            self.clips_by(&shown);
        }
        if shown.flats.count > 0 {
            self.draw(shown.flats, edits);
            return;
        }
        let object = &mut self.object;
        if !shown.paint.paints() || shown.glyphs.is_empty() {
            return;
        }
        for glyph in &shown.glyphs {
            object.take(glyph.shape.bounds, &glyph.to_user, shown.pen);
        }
        if object.knocks_out && object.is_crowded {
            object.whole.get_or_insert(WhyLeft::Overlaps);
        }
        if object.whole.is_some() {
            return;
        }
        if object.knocks_out {
            self.waiting.extend(shown.glyphs);
            return;
        }
        self.moved = Moved::BOTH;
        let saves = self.saves;
        edits.write_with(|out| {
            for glyph in &shown.glyphs {
                glyph.paint(out, shown.paint, saves);
            }
        });
    }

    /// Has what draws `flats` stand where they were shown.
    fn draw(&mut self, flats: Flats, edits: &mut Edits) {
        self.flush(edits);
        let object = &mut self.object;
        // What it paints is painted together, and each paint of its own alone.
        object.is_mixed |= flats.is_mixed;
        for (bounds, to_user) in flats.boxes {
            object.take(bounds, &to_user, 0.0);
        }
        object.forms.extend(flats.forms);
        object.below.add(flats.below);
        if object.whole.is_none() {
            edits.write_bytes(&flats.content);
        }
    }

    /// `operation` adds to the path under construction, where its operands are there.
    fn goes_on(&mut self, operation: &Operation<'_>) {
        if constructs(operation) {
            self.follows |= self.moved.goes_on(operation.operator);
            self.is_path = true;
        }
    }

    /// Something is painted that is no glyph of a text object here, and lets through
    /// what is under it: one that is open is painted as one with it.
    fn paints_through(&mut self) {
        self.knocks_out = true;
        self.object.knocks_out |= self.object.is_open;
        self.object.is_mixed |= self.object.is_open;
    }

    /// The text object ends, or the stream does: what comes of it is known.
    fn close(&mut self) {
        let mut object = std::mem::take(&mut self.object);
        if !object.converts || object.knocks_out {
            object.whole = object.whole.or(object.left);
        }
        let is_mixed = object.is_mixed || object.is_crowded || self.is_within;
        let is_one = object.knocks_out && object.whole.is_none();
        if is_one && (is_mixed || overlap(&mut object.boxes)) {
            object.whole = Some(WhyLeft::Overlaps);
        }
        if object.whole.is_some() && !object.is_open {
            // Where it stands is what the objects before it leave.
            self.follows = true;
        }
        object.boxes = Vec::new();
        if !self.is_over {
            self.objects.push(object);
        }
    }

    /// Whether text is left that something set here is read by.
    fn is_left(&self) -> bool {
        let is_left = |object: &TextObject| object.whole.is_some() || object.left.is_some();
        self.is_left_below || self.objects.iter().any(is_left)
    }

    /// The stream has ended: what stands of its operators and of what was written
    /// for them is known. The forms that draw what stands.
    fn finish(&mut self, edits: &mut Edits) -> Vec<ObjRef> {
        let is_left = self.is_left();
        for mark in std::mem::take(&mut self.marks) {
            let object = self.objects.get(mark.object);
            let is_whole = object.is_some_and(|object| object.whole.is_some());
            match (mark.kind, is_whole, is_left) {
                (Kind::Text, false, true) => edits.take_back(mark.own),
                (Kind::Text | Kind::State, false, false) => edits.take_back(mark.gone),
                (Kind::Text | Kind::Other, true, _) => {
                    let places = [Some(mark.written), mark.after];
                    places
                        .into_iter()
                        .flatten()
                        .for_each(|p| edits.take_back(p));
                }
                (Kind::State, _, _) | (Kind::Other, false, _) => {}
            }
        }
        let converted = self.objects.iter_mut();
        let converted = converted.filter(|object| object.whole.is_none());
        converted
            .flat_map(|o| std::mem::take(&mut o.forms))
            .collect()
    }

    /// What it came to, by itself and with what it draws, where it is `within`.
    fn tally(self, within: ObjRef) -> Tally {
        let mut tally = self.below;
        let (mut outlined, mut dropped) = (0, 0);
        for object in self.objects {
            if let Some(why) = object.whole.or(object.left).filter(|_| object.is_text) {
                tally.left.insert(TextLeft { within, why });
            }
            if object.whole.is_none() {
                outlined += object.outlined;
                dropped += object.dropped;
                tally.add(object.below);
            }
        }
        tally.glyphs.insert(within, (outlined, dropped));
        tally
    }
}

/// What `operation`, one of a text object, sets of the text state beside what it
/// does there, by operators that do nothing else (9.4.2, 9.4.3).
pub(crate) fn sets(operation: &Operation<'_>) -> Vec<u8> {
    let is_number = |token: &Token| matches!(token, Token::Number(v) if v.is_finite());
    let mut out = Vec::new();
    match (operation.operator, operation.operands) {
        (b"TD", [.., Token::Number(up)]) if takes_numbers(operation, 2) => {
            write_operation(&mut out, &[Token::Number(-up)], b"TL");
        }
        (b"\"", [.., word, char, _]) if is_number(word) && is_number(char) => {
            write_operation(&mut out, std::slice::from_ref(word), b"Tw");
            write_operation(&mut out, std::slice::from_ref(char), b"Tc");
        }
        _ => {}
    }
    out
}

/// Which of its operands `operation` shows (9.4.3): a string, or an array; `None` where it
/// is no operator that shows anything.
pub(crate) fn shown<'a>(operation: &Operation<'a>) -> Option<&'a [Token]> {
    let operands = operation.operands;
    let from = match operation.operator {
        b"Tj" | b"'" | b"\"" => operands.len().saturating_sub(1),
        b"TJ" => {
            let is_open = |token: &Token| matches!(token, Token::ArrayOpen);
            operands.iter().rposition(is_open).unwrap_or(0)
        }
        _ => return None,
    };
    operands.get(from..)
}

/// Whether anything is to be drawn of what an operator shows.
pub(crate) fn asks(shown: &[Token]) -> bool {
    let asks = |token: &Token| matches!(token, Token::String(bytes) if !bytes.is_empty());
    shown.iter().any(asks)
}

/// What `operation` is about to show; `None` where it is no operator that shows anything.
fn shows(operation: &Operation<'_>, state: &GraphicsState) -> Option<Shown> {
    let shown = shown(operation)?;
    let text = &state.text;
    let moves = matches!(operation.operator, b"'" | b"\"");
    let line = moves.then(|| text.next_line(&operation.line_matrix));
    let mut stays = Vec::new();
    match line {
        // What moves to the next line is written where that is.
        Some(_) => write_operation(&mut stays, shown, b"Tj"),
        None => stays.extend_from_slice(operation.written),
    }
    Some(Shown {
        paint: Paint::of_text(state),
        clips: text.render_mode.clips(),
        ctm: state.ctm,
        flatness: state.stored_parameters().flatness,
        // A join reaches the miter limit's share of the pen (8.4.3.5).
        pen: match text.render_mode.strokes() {
            true => state.line_width.abs() * state.miter_limit.max(1.0) / 2.0,
            false => 0.0,
        },
        asks: asks(shown),
        stays,
        matrix: line.unwrap_or(operation.text_matrix),
        ..Shown::default()
    })
}

impl DrawnFilter for Outlines {
    type Held = Held;

    fn begin(&mut self, how: How, around: Option<&mut Running<Held>>) -> Held {
        let around = around.map(|around| &around.held);
        let is_mask = how == How::Mask;
        let is_within = |around: &Held| !is_mask && (around.is_within || around.object.is_open);
        Held {
            is_mask,
            is_within: around.is_some_and(is_within),
            is_clip: around.is_some_and(|around| around.is_clip),
            moved: around.map(|around| around.moved).unwrap_or_default(),
            ..Held::default()
        }
    }

    fn operation(
        &mut self,
        at: &mut Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        _objects: &mut Objects<'_>,
    ) {
        at.held.saves = at.saves();
        let (held, edits) = (&mut at.held, &mut at.edits);
        let own = edits.place();
        let mut gone = own.clone();
        let mut written = own.clone().written();
        let kind = match operation.operator {
            b"BT" | b"ET" | b"Td" | b"TD" | b"Tm" | b"T*" | b"Tj" | b"TJ" | b"'" | b"\"" => {
                Kind::Text
            }
            b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tf" | b"Tr" | b"Ts" => Kind::State,
            _ => Kind::Other,
        };
        let is_end = operation.operator == b"ET";
        let mut is_written = (is_end || kind == Kind::Other) && held.flush(edits);
        is_written |= is_end && held.clip(state, edits);
        held.is_enclosed = held.texts > 0 && sets_knockout(operation, state, &*at.names);
        if held.is_enclosed {
            edits.write_bytes(b"BT\n");
            is_written = true;
        }
        if is_written {
            written = edits.place().written();
            edits.keep();
        }
        if paints(operation).is_some_and(|paint| knocks_out(state, paint)) {
            held.paints_through();
        }
        let texts = held.texts;
        match operation.operator {
            b"BT" => {
                if texts == 0 {
                    held.close();
                }
                held.clips.begin();
                held.object.is_mixed |= texts > 0;
                held.object.is_open = true;
                held.texts += 1;
            }
            b"ET" => held.texts = texts.saturating_sub(1),
            b"q" if held.saved.len() < MAX_SAVED_STATES => {
                held.saved.push(texts);
                held.clips.save();
                held.object.is_mixed |= texts > 0;
            }
            b"Q" => {
                held.texts = held.saved.pop().map_or(texts, |at| texts.min(at));
                held.clips.restore();
            }
            // What its glyphs' boxes stand in is another from here on.
            b"cm" => held.object.is_mixed |= texts > 0,
            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => held.goes_on(operation),
            b"W" | b"W*" => held.is_clip = true,
            operator if ends_path(operator) => (held.is_path, held.is_clip) = (false, false),
            _ => {}
        }
        held.ends = match operation.operator {
            b"" => Some(Ends::Stream),
            _ => (held.texts == 0 && texts > 0).then_some(Ends::Object),
        };
        let sets = sets(operation);
        held.shown = shows(operation, state);
        if let Some(shown) = held.shown.as_mut().filter(|shown| shown.clips) {
            // No rendering mode has an effect on the text of a Type 3 font (9.3.6).
            let font = state.text.font.as_deref().unwrap_or_default();
            shown.clips = FontSource::type3_matrix(&*at.names, font).is_none();
        }
        if !sets.is_empty() || held.shown.is_some() {
            edits.keep();
        }
        if !sets.is_empty() {
            edits.write_bytes(&sets);
            gone = edits.place();
        }
        if held.shown.is_some() && !operation.complete {
            held.object.whole.get_or_insert(WhyLeft::Unread);
        }
        held.now = Some(Mark {
            kind,
            object: held.objects.len(),
            own,
            gone,
            written,
            after: None,
        });
    }

    fn passes(&mut self, at: &mut Running<Held>, operation: &Operation<'_>) {
        let held = &mut at.held;
        let as_it_was = (held.is_clip, held.moved);
        let (is_clip, moved) = held.passed.get_or_insert(as_it_was);
        match operation.operator {
            b"W" | b"W*" => *is_clip = true,
            operator if ends_path(operator) => *is_clip = false,
            // The path is the procedure's own, and not where it goes on from.
            _ if constructs(operation) => held.follows |= moved.goes_on(operation.operator),
            _ => {}
        }
    }

    fn draws(&mut self, at: &mut Running<Held>, drawn: Drawn<'_>) {
        let held = &mut at.held;
        let Some(shown) = &mut held.shown else {
            return;
        };
        shown.is_drawn = true;
        let (glyph, to_user, state) = match drawn {
            Drawn::Glyph(glyph, to_user, state) => (glyph, to_user, state),
            Drawn::Procedure => {
                shown.left = Some(WhyLeft::NoOutline);
                return;
            }
            Drawn::Nothing => return,
        };
        if state.text.render_mode == TextRenderMode::Invisible {
            shown.dropped += 1;
            return;
        }
        if shown.glyphs.len() >= MAX_BOXES {
            held.object.whole.get_or_insert(WhyLeft::TooLarge);
        }
        if held.object.whole.is_some() {
            return;
        }
        let key = (glyph.font_id, glyph.code);
        let shape = held.shapes.entry(key).or_insert_with(|| {
            let outline = at.names.outline(glyph.font_id, glyph.code)?;
            Some(Shape::of(outline).map(Rc::new))
        });
        let shape = match shape {
            Some(shape) => shape.clone(),
            None if is_space(glyph) => None,
            None if at.names.lacks_procedure(glyph.font_id, glyph.code) => None,
            None => {
                shown.left = Some(WhyLeft::NoOutline);
                None
            }
        };
        let placed = shape.map(|shape| Placed { shape, to_user });
        if let Some(placed) = placed.filter(Placed::is_there) {
            shown.knocks_out |= knocks_out(state, shown.paint);
            shown.glyphs.push(placed);
        }
    }

    fn enters(&self, at: &Running<Held>) -> bool {
        let held = &at.held;
        let is_let = held.object.whole.is_none() && !held.is_path && !held.is_clip;
        is_let
            && held
                .shown
                .as_ref()
                .is_some_and(|shown| shown.left.is_none())
    }

    fn keeps_glyphs(&self) -> bool {
        !self.tally.left.is_empty()
    }

    fn flattened(&mut self, held: Held, flat: Flat, around: &mut Running<Held>) {
        let around = &mut around.held;
        // Text that stays in it takes the state of what shows it, and what it leaves of
        // the current point and of a clip that waits stays.
        around.is_left_below |= held.is_left();
        around.follows |= held.follows;
        around.is_clip = held.is_clip;
        around.moved = held.moved;
        let Some(shown) = &mut around.shown else {
            return;
        };
        shown.is_drawn = true;
        shown.knocks_out |= held.knocks_out;
        let flats = &mut shown.flats;
        flats.is_mixed |= flat.paints > 1;
        flats
            .boxes
            .extend(flat.bounds.map(|bounds| (bounds, flat.to_user)));
        if let Some(within) = flat.form {
            flats.below.add(held.tally(within));
        }
        if !flat.content.is_empty() {
            flats.count += 1;
            flats.forms.extend(flat.form);
            flats.content.extend_from_slice(&flat.content);
        }
        if flats.count > MAX_BOXES || flats.content.len() > MAX_REPLACED_BYTES {
            around.object.whole.get_or_insert(WhyLeft::TooLarge);
        }
    }

    fn ran(&mut self, at: &mut Running<Held>, passed_over: bool) {
        let (held, edits) = (&mut at.held, &mut at.edits);
        // What was not run may be where nothing bounds what is.
        held.is_left_below |= passed_over;
        if let Some(shown) = held.shown.take() {
            held.show(shown, edits);
        }
        if let Some((is_clip, moved)) = held.passed.take() {
            (held.is_clip, held.moved) = (is_clip, moved);
        }
        if let Some(mut mark) = held.now.take() {
            let nothing = mark.own.clone().written();
            if mark.kind == Kind::Text {
                mark.written = edits.place().written();
            }
            if held.is_enclosed {
                let before = edits.place();
                edits.write_bytes(b"ET\n");
                mark.after = Some(edits.place().since(&before));
            }
            if mark.kind != Kind::Other || mark.written != nothing {
                held.is_over |= !edits.hold(Mark::PLACES);
                if !held.is_over {
                    held.marks.push(mark);
                }
            }
        }
        let ends = held.ends.take();
        if ends.is_some() {
            held.close();
        }
        if ends == Some(Ends::Stream) {
            let forms = held.finish(edits);
            forms.into_iter().for_each(|form| at.keeps(form));
        }
    }

    fn declines(&self, held: &mut Held, repeats: bool) -> bool {
        held.repeats = repeats && held.is_left();
        held.repeats || held.follows
    }

    fn ended(&mut self, held: Held, came_to: CameTo, around: Option<&mut Running<Held>>) {
        if let Some(around) = around {
            let around = &mut around.held;
            around.is_left_below |= held.is_left();
            if held.knocks_out && !held.is_mask {
                around.paints_through();
            }
            // A clip that waits goes into a form and comes out of it, and so does the
            // current point.
            around.is_clip = held.is_clip;
            around.moved = held.moved;
            around.follows |= held.follows;
            if let CameTo::This(within) = came_to {
                around.below.add(held.tally(within));
            }
            return;
        }
        let stays = |within, why| Tally {
            left: BTreeSet::from([TextLeft { within, why }]),
            ..Tally::default()
        };
        self.tally.add(match came_to {
            CameTo::This(within) => held.tally(within),
            CameTo::Refused(within) if held.repeats => stays(within, WhyLeft::DrawsItself),
            CameTo::Refused(within) if held.follows => stays(within, WhyLeft::Follows),
            CameTo::Refused(within) => stays(within, WhyLeft::TooLarge),
            CameTo::Unread(within) => stays(within, WhyLeft::Unread),
        });
    }
}

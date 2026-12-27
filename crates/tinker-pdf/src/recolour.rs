//! Recolouring: what a document draws, stated in one device space (ROADMAP row
//! ED-06a).
//!
//! Feature documentation: `docs/features/editing.md`, "Recolouring".
//!
//! [`apply`] converts the colours of every page of a [`DocumentEditor`] and of all
//! that the pages draw, images and shadings among it, to DeviceGray, DeviceRGB or
//! DeviceCMYK by the relations of the device spaces (8.6.4): a colour becomes the one that
//! is drawn as it is, and in grey the one that is as light.
//!
//! ```
//! use tinker_pdf::recolour::{self, DeviceSpace, RecolourOptions};
//! use tinker_pdf::{Document, DocumentBuilder};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(200.0, 100.0, |page| {
//!     page.raw(b"0.1 0.2 0.3 rg 0 0 50 50 re f 0 0.5 1 0 K 60 0 50 50 re S");
//! });
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! recolour::apply(&mut editor, &RecolourOptions::to(DeviceSpace::Gray))?;
//! let page = editor.page_ref(0).expect("the page");
//! let content = editor.stream_bytes(editor.page_contents(page)[0]).expect("its content");
//! let content = String::from_utf8(content)?;
//! let words: Vec<&str> = content.split_whitespace().collect();
//! assert_eq!(words.join(" "), "0.181 g 0 0 50 50 re f 0.595 G 60 0 50 50 re S");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod annotations;
mod colour;
mod functions;
pub(crate) use functions::weight;
mod images;
mod meshes;
mod shadings;
mod spots;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use tinker_pdf_color::{icc, ColorSpace};
use tinker_pdf_content::filter::{Edits, Place};
use tinker_pdf_content::{
    ColorSource, FontSource, GraphicsState, Operation, RenderingIntent, Rgb16, Token,
    MAX_SAVED_STATES,
};
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve};
use tinker_pdf_crypto::sha2::sha256;

use crate::content_filter::{CameTo, Drawn, DrawnFilter, FilterError, How, Objects, Pass, Running};
use crate::DocumentEditor;

pub use colour::DeviceSpace;
use colour::Light;
use images::{Images, Kept};
use shadings::{Came, Place as At, Shadings};

/// How a document is recoloured ([`apply`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecolourOptions {
    /// The space its colours are stated in then.
    pub to: DeviceSpace,
    /// Whether its output intents go (14.11.5), and those of its pages: each says what device
    /// the colours that it had were made for.
    pub remove_output_intents: bool,
}

impl RecolourOptions {
    /// A recolouring to `space`, which leaves the output intents.
    #[must_use]
    pub fn to(space: DeviceSpace) -> RecolourOptions {
        RecolourOptions {
            to: space,
            remove_output_intents: false,
        }
    }
}

/// What a recolouring did.
///
/// What to tell whoever asked for a document in the four inks of a press:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::recolour::{apply, DeviceSpace, RecolourOptions, RecolourReport};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.1 0.2 0.3 rg 0 0 50 50 re f"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let report: RecolourReport = apply(&mut editor, &RecolourOptions::to(DeviceSpace::Cmyk))?;
/// let told = match report.left.len() {
///     0 => format!("{} colours and {} pictures.", report.colours, report.images),
///     left => format!("All but {left} of its parts."),
/// };
/// assert_eq!(told, "1 colours and 0 pictures.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecolourReport {
    /// The objects written: each content stream, image and shading that changed, or the
    /// copy made of one that is drawn in more ways than one, what masks an image now and
    /// what gives a shading its colours; and each page, annotation and resource that states
    /// another colour than it did or names something else.
    pub written: Vec<ObjRef>,
    /// How many times a colour is set to one that was converted; what is set in a
    /// stream that is drawn more than once counts once.
    pub colours: usize,
    /// How many images state their samples, or the colours that those choose among, in
    /// another space than they did, or in one whose colorants others stand for.
    pub images: usize,
    /// How many shadings do so of their colours, or patterns that hold one: each object once,
    /// and of those that are written into resources each in what brings them.
    pub shadings: usize,
    /// How many colour spaces state what stands for their colorants, where there is no plate
    /// for one, in another space than they did: each once, however many streams name it.
    pub colorants: usize,
    /// How far a colour of any of those two is at most from what it was in the space asked
    /// for, in levels of 255: none wherever a function can say what it comes to, and no more
    /// than one where that is stated by its samples, or at the vertices of a mesh.
    pub deviation: f64,
    /// How many output intents were taken out.
    pub output_intents: usize,
    /// What stays in the colours it had.
    pub left: Vec<ColourLeft>,
}

/// Colours that a recolouring left as they were.
///
/// What of a document stayed in its own colours, by the objects that somebody can look at:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::recolour::{apply, ColourLeft, DeviceSpace, RecolourOptions};
///
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R
/// #   /Resources << /Shading << /S 5 0 R >> >> >> endobj
/// # 4 0 obj << /Length 27 >> stream
/// # 1 0 0 rg 0 0 9 9 re f /S sh
/// # endstream endobj
/// # 5 0 obj << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 9 0] >> endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let mut editor = Document::open(&file[..])?.editor();
/// let report = apply(&mut editor, &RecolourOptions::to(DeviceSpace::Gray))?;
/// let object = |left: &ColourLeft| left.within.num;
/// assert_eq!(report.left.iter().map(object).collect::<Vec<_>>(), [5]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ColourLeft {
    /// The page, the content stream or the object they are in.
    pub within: ObjRef,
    /// Why they stay.
    pub why: WhyLeft,
}

/// Why colours stay as they were.
///
/// What to tell whoever asked for a document in grey, some of which is in colour still:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::recolour::{apply, DeviceSpace, RecolourOptions, WhyLeft};
///
/// let told = |why: WhyLeft| match why {
///     WhyLeft::Unread => "It cannot be read. Is there a whole copy of the file?",
///     WhyLeft::TooLarge => "It is too large. Try fewer pages at a time.",
///     _ => "It has to stay as it is.",
/// };
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R
/// #   /Resources << /Shading << /S 5 0 R >> >> >> endobj
/// # 4 0 obj << /Length 27 >> stream
/// # 1 0 0 rg 0 0 9 9 re f /S sh
/// # endstream endobj
/// # 5 0 obj << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 9 0] >> endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let mut editor = Document::open(&file[..])?.editor();
/// let report = apply(&mut editor, &RecolourOptions::to(DeviceSpace::Gray))?;
/// let left = report.left.first().ok_or("nothing stayed")?;
/// assert_eq!(told(left.why), "It cannot be read. Is there a whole copy of the file?");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WhyLeft {
    /// It is not read: a stream of the page does not decode, or a shading, or a colorant, has
    /// no function that gives its colours.
    ///
    /// Remedy: get a whole copy of the file, or have the program that made it
    /// write that stream again.
    Unread,
    /// The page or the stream, with what it draws, would come out larger than it
    /// may: [`tinker_pdf_content::splice::MAX_REPLACED_BYTES`] more in one stream, or
    /// [`crate::content_filter::MAX_DRAWN_BYTES`] in all; or changed in more places than are
    /// told apart ([`tinker_pdf_content::filter::MAX_PLACES`]); or it is an image with more samples
    /// than are converted, or a shading, or names a colorant, that would take more of them to
    /// state.
    ///
    /// Remedy: convert the colours of a part of the document's pages at a time.
    TooLarge,
    /// It is an image with a mask that no other could have: what the samples of a JPEG 2000
    /// codestream say of its opacity beside an `/SMask`, of which an image has one or the
    /// other (Table 89), or of an inline image, which has neither (8.9.7).
    ///
    /// Remedy: write the image with an `/SMask` in place of the mask it has,
    /// and convert it then.
    Masked,
}

impl fmt::Display for ColourLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ColourLeft { within, why } = self;
        write!(
            f,
            "{} {} R keeps its colours: {why}",
            within.num, within.gen
        )
    }
}

impl fmt::Display for WhyLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WhyLeft::Unread => "it is not read whole",
            WhyLeft::TooLarge => "it would come out larger than it may",
            WhyLeft::Masked => "it is masked in a way that another image cannot be",
        })
    }
}

/// Converts the colours of every page, and those of everything the pages draw: their
/// forms, their soft masks' groups, the cells of their tiling patterns, the procedures
/// of their Type 3 fonts and their annotations' appearances, at any remove; and what
/// an annotation and a field state of the appearance that is made of them.
///
/// A colour of a space with the components of the one asked for stays as it is stated,
/// a CIE-based one (8.6.5) too, and what is drawn of it.
///
/// What nothing names any more, a profile or the image that another stands for, is in the
/// file until it is saved with [`crate::WriteOptions::garbage_collect`].
///
/// # Errors
///
/// [`FilterError::Unreadable`] where the editor's document does not read back, and
/// [`FilterError::TooLarge`] where tiling patterns, Type 3 fonts and appearances that bring
/// no resources are named with so many meanings that a copy for each would be more than may
/// be written ([`crate::content_filter::MAX_DRAWN_BYTES`]), or where what stays as it was
/// would take more copies than that of what it draws. Nothing is changed then.
pub fn apply(
    editor: &mut DocumentEditor,
    options: &RecolourOptions,
) -> Result<RecolourReport, FilterError> {
    let _entry = editor.enter("recolour::apply");
    let to = options.to;
    let mut pass = Pass::new(editor);
    let view = pass.view()?;
    let mut recolours = Recolours {
        to,
        tally: Tally::default(),
        images: Images::of(pass.editor(), view, to),
        shadings: Shadings::new(to),
    };
    let mut applied = pass.filter_drawn(None, &mut recolours)?;
    let Recolours {
        mut tally, images, ..
    } = recolours;
    images.sweep(editor, &mut tally, &mut applied.written);
    let mut report = tally.report(applied.written);
    annotations::recolour(editor, to, &mut report);
    if options.remove_output_intents {
        remove_output_intents(editor, &mut report);
    }
    let mut seen = BTreeSet::new();
    report.written.retain(|object| seen.insert(*object));
    Ok(report)
}

/// Takes out what the document and each of its pages, which hold them themselves alone, say of
/// the device that they were made for.
fn remove_output_intents(editor: &mut DocumentEditor, report: &mut RecolourReport) {
    let key = editor.intern(b"OutputIntents");
    let catalog = Resolve::trailer(editor).get_ref(Name::ROOT);
    for holder in catalog.into_iter().chain(editor.page_refs()) {
        let object = Resolve::resolve(editor, &Object::Ref(holder));
        let dict = object.as_dict().filter(|dict| dict.get(key).is_some());
        let Some(dict) = dict else {
            continue;
        };
        let stated = Resolve::resolve_key(editor, dict, key);
        report.output_intents += stated.as_array().map_or(0, <[Object]>::len);
        editor.put_stated(holder, Object::Dict(images::but_for(dict, &[key])));
        report.written.push(holder);
    }
}

/// What came of the streams that ran.
#[derive(Default)]
struct Tally {
    /// By each page and each stream, how many times a colour is set in it that was
    /// converted.
    colours: BTreeMap<ObjRef, usize>,
    /// The images that were, and by each page and each stream how many it has in it.
    images: BTreeSet<ObjRef>,
    inline: BTreeMap<ObjRef, usize>,
    /// The same of shadings.
    shadings: BTreeSet<ObjRef>,
    direct: BTreeMap<ObjRef, usize>,
    /// The colour spaces that lead to a colorant which looks otherwise ([`Came::spots`]).
    spots: BTreeSet<[u8; 32]>,
    /// How far one of them is off at most.
    off: f64,
    left: BTreeSet<ColourLeft>,
}

impl Tally {
    /// Of a stream that stays as it was.
    fn left(within: ObjRef, why: WhyLeft) -> Tally {
        Tally {
            left: BTreeSet::from([ColourLeft { within, why }]),
            ..Tally::default()
        }
    }

    fn add(&mut self, other: Tally) {
        self.colours.extend(other.colours);
        self.images.extend(other.images);
        self.inline.extend(other.inline);
        self.shadings.extend(other.shadings);
        self.direct.extend(other.direct);
        self.spots.extend(other.spots);
        self.off = self.off.max(other.off);
        self.left.extend(other.left);
    }

    fn report(self, written: Vec<ObjRef>) -> RecolourReport {
        RecolourReport {
            written,
            colours: self.colours.values().sum(),
            images: self.images.len() + self.inline.values().sum::<usize>(),
            shadings: self.shadings.len() + self.direct.values().sum::<usize>(),
            colorants: self.spots.len(),
            deviation: self.off,
            output_intents: 0,
            left: self.left.into_iter().collect(),
        }
    }
}

/// Where a colour goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// What is filled.
    Fill,
    /// What is stroked.
    Stroke,
}

const SIDES: [Side; 2] = [Side::Fill, Side::Stroke];

/// How deep a colour space may name another: a pattern's, an indexed one's, a spot's.
const MAX_SPACE_DEPTH: u32 = 8;

/// The colour of a side in a graphics state.
struct Seen<'s> {
    space: Option<&'s [u8]>,
    pattern: Option<&'s [u8]>,
    light: Rgb16,
    source: Option<&'s ColorSource>,
}

impl Side {
    /// The side whose colour `operator` states.
    fn of(operator: &[u8]) -> Option<Side> {
        match operator {
            b"g" | b"rg" | b"k" | b"cs" | b"sc" | b"scn" => Some(Side::Fill),
            b"G" | b"RG" | b"K" | b"CS" | b"SC" | b"SCN" => Some(Side::Stroke),
            _ => None,
        }
    }

    /// The operator that states a colour of `space`, the one that selects a space by
    /// its name and the one that states a colour in that.
    fn operators(self, space: DeviceSpace) -> [&'static [u8]; 3] {
        let device: [&[u8]; 2] = match space {
            DeviceSpace::Gray => [b"g", b"G"],
            DeviceSpace::Rgb => [b"rg", b"RG"],
            DeviceSpace::Cmyk => [b"k", b"K"],
        };
        match self {
            Side::Fill => [device[0], b"cs", b"scn"],
            Side::Stroke => [device[1], b"CS", b"SCN"],
        }
    }

    fn seen(self, state: &GraphicsState) -> Seen<'_> {
        match self {
            Side::Fill => Seen {
                space: state.fill_space.as_deref(),
                pattern: state.fill_pattern.as_deref(),
                light: state.fill_wide,
                source: state.fill_source.as_deref(),
            },
            Side::Stroke => Seen {
                space: state.stroke_space.as_deref(),
                pattern: state.stroke_pattern.as_deref(),
                light: state.stroke_wide,
                source: state.stroke_source.as_deref(),
            },
        }
    }
}

/// A colour as a stream states it.
#[derive(Clone, Debug, PartialEq)]
struct Paint {
    /// The space it selects by its name; `None` where a device operator states it.
    space: Option<Vec<u8>>,
    /// None where nothing followed the space, which has it be its first (8.6.8).
    components: Vec<f64>,
    pattern: Option<Vec<u8>>,
    /// Whether it is that of what draws the stream, which has other names or is not known:
    /// none that the stream states is the same.
    is_around: bool,
}

impl Paint {
    /// Black in DeviceGray, as a page's content begins (8.4.1).
    fn initial() -> Paint {
        Paint {
            space: None,
            components: vec![0.0],
            pattern: None,
            is_around: false,
        }
    }

    /// Whether it is stated in the space `other` is, by the same name.
    fn is_in_the_space_of(&self, other: &Paint) -> bool {
        self.space == other.space && !self.is_around && !other.is_around
    }

    /// Writes what states it where `was` is in force on `side`.
    fn write(&self, was: &Paint, side: Side, to: DeviceSpace, edits: &mut Edits) {
        let [device, selects, sets] = side.operators(to);
        let components = self.components.iter().copied().map(Token::Number);
        let mut operands: Vec<Token> = components.collect();
        let pattern = self.pattern.clone().map(Token::Name);
        let Some(space) = &self.space else {
            edits.write(&operands, device);
            if let Some(pattern) = pattern {
                edits.write(&[pattern], sets);
            }
            return;
        };
        // A pattern of its own colours leaves those of its space what they are.
        let is_pattern_alone = self.pattern.is_some() && was.components.is_empty();
        let is_first = operands.is_empty() && !is_pattern_alone;
        if is_first || !self.is_in_the_space_of(was) {
            edits.write(&[Token::Name(space.clone())], selects);
        }
        operands.extend(pattern);
        if !operands.is_empty() {
            edits.write(&operands, sets);
        }
    }
}

/// The colour of one side of a stream.
struct Slot {
    /// The one in force in what is written.
    written: Paint,
    /// The operators that stated one since the last that states none, and whether each
    /// selects a space, whatever was in force.
    said: Vec<(Place, bool)>,
    /// Whether the last of them that turns on it gave components, and not a space alone.
    gives: Option<bool>,
    /// What the last of them states in a device space, by its operands.
    stated: Option<(DeviceSpace, Vec<f64>)>,
    /// What the colour in force was drawn in before an operator that may have it, and what
    /// a pattern in force paints, be drawn in something else (8.6.5.8).
    before: Option<Rgb16>,
}

impl Slot {
    fn begin(written: Paint) -> Slot {
        Slot {
            written,
            said: Vec::new(),
            gives: None,
            stated: None,
            before: None,
        }
    }

    /// Hears that the operator at `place` states `stated`.
    fn hears(&mut self, stated: Stated, place: Place) {
        let (selects, colour) = match stated {
            Stated::Space => {
                self.gives = Some(false);
                (true, None)
            }
            Stated::Device(space, components) => (true, Some((space, components))),
            Stated::Colour(space, components) => (false, Some((space, components))),
            Stated::Pattern => (false, None),
        };
        if colour.is_some() {
            self.stated = colour;
            self.gives = Some(true);
        }
        self.said.push((place, selects));
    }
}

/// What an operator that states a colour says, as the run reads it (8.6.8).
enum Stated {
    /// A space, in its first colour.
    Space,
    /// A colour of a device space, whatever is in force.
    Device(DeviceSpace, Vec<f64>),
    /// A colour of the space in force, which the number of its components has be of a
    /// device space where none is, and a pattern where it names one.
    Colour(DeviceSpace, Vec<f64>),
    /// A pattern, and no colour.
    Pattern,
}

impl Stated {
    /// What `operation` says where the space in force has `wanted` components, or none is
    /// known. Nothing, where it is short of its operands.
    fn by(operation: &Operation<'_>, wanted: Option<usize>) -> Option<Stated> {
        let named = match operation.operands.split_last() {
            Some((Token::Name(_), others)) => Some(others),
            _ => None,
        };
        match operation.operator {
            b"cs" | b"CS" => named.map(|_| Stated::Space),
            b"sc" | b"SC" | b"scn" | b"SCN" => {
                let taken = match wanted {
                    Some(wanted) => {
                        let operands = named.unwrap_or(operation.operands).iter().rev();
                        let mut taken: Vec<f64> = operands.take(wanted).map_while(number).collect();
                        taken.reverse();
                        taken
                    }
                    // What is before a pattern is of no space then.
                    None if named.is_some() => Vec::new(),
                    None => numbers(operation.operands),
                };
                match taken.len() {
                    0 => named.map(|_| Stated::Pattern),
                    count if wanted.is_some_and(|wanted| count < wanted) => None,
                    _ => {
                        let (space, components) = DeviceSpace::by_count(taken);
                        Some(Stated::Colour(space, components))
                    }
                }
            }
            _ => {
                let (space, components) = device_colour(operation)?;
                Some(Stated::Device(space, components))
            }
        }
    }
}

/// `operand` where it is a number, and finite.
fn number(operand: &Token) -> Option<f64> {
    match operand {
        Token::Number(number) if number.is_finite() => Some(*number),
        _ => None,
    }
}

fn numbers(operands: &[Token]) -> Vec<f64> {
    operands.iter().filter_map(number).collect()
}

/// The colour that `operation` states where it is one of the operators of a device space
/// (8.6.8): its last operands, as many as that has components.
fn device_colour(operation: &Operation<'_>) -> Option<(DeviceSpace, Vec<f64>)> {
    let space = match operation.operator {
        b"g" | b"G" => DeviceSpace::Gray,
        b"rg" | b"RG" => DeviceSpace::Rgb,
        b"k" | b"K" => DeviceSpace::Cmyk,
        _ => return None,
    };
    let wanted = space.components();
    let first = operation.operands.len().checked_sub(wanted)?;
    let components = numbers(operation.operands.get(first..)?);
    (components.len() == wanted).then_some((space, components))
}

/// What a colour space is to a recolouring.
#[derive(Clone, Debug, PartialEq)]
enum Space {
    /// Its colours stay, and it is selected by this name.
    Stays(Vec<u8>),
    /// It has no colours: `/Pattern` by itself (8.7.3.1).
    Plain,
    /// Its colours are the light they are drawn in.
    Light,
    /// They are of this device space.
    Device(DeviceSpace),
    /// It has the colours of an uncoloured pattern (8.7.3.3), and is selected by this name
    /// where they are of the space asked for; they were of the device space given, or are
    /// the light they are drawn in.
    Under(Vec<u8>, Option<DeviceSpace>),
}

/// A shading, a pattern or a colour space of the resources, by what they call it, in an
/// intent.
type Shaded = (&'static [u8], Vec<u8>, icc::Intent);

/// What is held of one stream.
struct Held {
    fill: Slot,
    stroke: Slot,
    /// What was in force at each save open here.
    saved: Vec<[Paint; 2]>,
    has_begun: bool,
    /// What the resources its names stand in have the space asked for be (8.6.5.6).
    default: Option<Object>,
    /// What each space it names is.
    spaces: HashMap<Vec<u8>, Space>,
    /// The names that its shadings, its patterns and the spaces of colorants go by in another
    /// intent than the default, by the name each had and that intent.
    shades: HashMap<Shaded, Vec<u8>>,
    /// Whether it gives a shape alone, whose colour is that of the text (9.6.5).
    is_shape: bool,
    colours: usize,
    /// How many images in it were converted, and how many shadings in its resources.
    images: usize,
    shadings: usize,
    left: BTreeSet<WhyLeft>,
    below: Tally,
}

impl Held {
    fn slot(&mut self, side: Side) -> &mut Slot {
        match side {
            Side::Fill => &mut self.fill,
            Side::Stroke => &mut self.stroke,
        }
    }

    /// Hears what came of the shadings and the spaces that it names.
    fn hears(&mut self, came: &Came) {
        self.below.shadings.extend(&came.shadings);
        self.below.spots.extend(&came.spots);
        self.below.off = self.below.off.max(came.off);
        for (within, why) in &came.left {
            match *within {
                Some(within) => {
                    self.below.left.insert(ColourLeft { within, why: *why });
                }
                None => {
                    self.left.insert(*why);
                }
            }
        }
    }
}

/// The recolouring, as the run over what is drawn hears it.
struct Recolours {
    to: DeviceSpace,
    tally: Tally,
    images: Images,
    shadings: Shadings,
}

impl DrawnFilter for Recolours {
    type Held = Held;

    fn begin(&mut self, how: How, around: Option<&mut Running<Held>>) -> Held {
        let around = around.map(|around| &around.held);
        let begins = |slot: fn(&Held) -> &Slot| {
            let written = around.map(|around| slot(around).written.clone());
            Slot::begin(written.unwrap_or_else(|| Paint {
                is_around: how != How::Page,
                ..Paint::initial()
            }))
        };
        Held {
            fill: begins(|held| &held.fill),
            stroke: begins(|held| &held.stroke),
            saved: Vec::new(),
            has_begun: false,
            default: around.and_then(|around| around.default.clone()),
            spaces: HashMap::new(),
            shades: HashMap::new(),
            // The colours a mask is made of are its own.
            is_shape: around.is_some_and(|around| around.is_shape) && how != How::Mask,
            colours: 0,
            images: 0,
            shadings: 0,
            left: BTreeSet::new(),
            below: Tally::default(),
        }
    }

    fn operation(
        &mut self,
        at: &mut Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) {
        if !at.held.has_begun {
            at.held.has_begun = true;
            self.begins(at, objects);
        }
        let is_shape = at.held.is_shape;
        if let Some(side) = Side::of(operation.operator) {
            let space = side.seen(state).space;
            let wanted = space.and_then(|space| at.names().color_components(space));
            let stated = Stated::by(operation, wanted).filter(|_| !is_shape);
            if let (Some(Stated::Pattern), [_, .., pattern]) = (&stated, operation.operands) {
                at.edits
                    .write(std::slice::from_ref(pattern), operation.operator);
            }
            let place = at.edits.place();
            match stated {
                Some(stated) => at.held.slot(side).hears(stated, place),
                // It does nothing, and might where another space is in force.
                None => at.edits.remove(),
            }
            return;
        }
        let mut has_written = false;
        for side in SIDES.into_iter().filter(|_| !is_shape) {
            let seen = side.seen(state);
            let slot = at.held.slot(side);
            let before = slot.before.take();
            let is_said = !slot.said.is_empty();
            if !is_said && before.is_none() {
                continue;
            }
            let painted = seen
                .pattern
                .map(|name| self.painted(name, at, state, objects));
            let slot = at.held.slot(side);
            let is_another = before.is_some_and(|before| {
                before != seen.light || (!is_said && painted != slot.written.pattern)
            });
            if is_said && !is_another && slot.gives.is_none() {
                // Patterns by themselves, which leave the colour what it was.
                let mut said = std::mem::take(&mut slot.said);
                if painted.as_deref() == seen.pattern {
                    said.pop();
                } else if let Some(name) = &painted {
                    let [.., sets] = side.operators(self.to);
                    at.edits.write(&[Token::Name(name.clone())], sets);
                    has_written = true;
                }
                slot.written.pattern = painted;
                for (place, _) in said {
                    at.edits.take_back(place);
                }
            } else if is_said || is_another {
                has_written |= self.settle(side, at, state, objects);
            }
        }
        let is_another = match (operation.operator, operation.operands) {
            (b"sh", [.., Token::Name(name)]) => self.shading(name, at, state, objects),
            (b"Do", [.., Token::Name(name)]) => self.image(name, at, state, objects),
            (b"BI", _) => self.inline_image(operation, at, state, objects),
            _ => false,
        };
        if has_written && !is_another {
            at.edits.keep();
        }
        let how = at.how();
        let held = &mut at.held;
        match operation.operator {
            b"q" if held.saved.len() < MAX_SAVED_STATES => {
                let paints = [&held.fill, &held.stroke].map(|slot| slot.written.clone());
                held.saved.push(paints);
            }
            b"Q" => {
                if let Some([fill, stroke]) = held.saved.pop() {
                    held.fill.written = fill;
                    held.stroke.written = stroke;
                }
            }
            b"gs" | b"ri" => {
                for side in SIDES {
                    held.slot(side).before = Some(side.seen(state).light);
                }
            }
            b"d1" => held.is_shape |= how == How::Procedure,
            _ => {}
        }
    }

    fn draws(&mut self, _at: &mut Running<Held>, _drawn: Drawn<'_>) {}

    fn ran(&mut self, _at: &mut Running<Held>, _passed_over: bool) {}

    fn reaches_all(&self) -> bool {
        true
    }

    fn stays(&mut self, objects: &[ObjRef]) {
        for image in objects {
            self.images.is_drawn(*image);
        }
    }

    fn ended(&mut self, held: Held, came_to: CameTo, around: Option<&mut Running<Held>>) {
        let mut tally = held.below;
        match came_to {
            CameTo::This(within) => {
                if held.colours > 0 {
                    tally.colours.insert(within, held.colours);
                }
                if held.images > 0 {
                    tally.inline.insert(within, held.images);
                }
                if held.shadings > 0 {
                    tally.direct.insert(within, held.shadings);
                }
                let left = held.left.into_iter();
                tally
                    .left
                    .extend(left.map(|why| ColourLeft { within, why }));
            }
            CameTo::Refused(within) => tally = Tally::left(within, WhyLeft::TooLarge),
            CameTo::Unread(within) => tally = Tally::left(within, WhyLeft::Unread),
        }
        let below = around.map_or(&mut self.tally, |around| &mut around.held.below);
        below.add(tally);
    }
}

impl Recolours {
    /// The stream at hand begins. What its resources have the space asked for be goes from
    /// them, for what is converted is of the space itself, and what is of that names it; and
    /// the shadings they name are converted, whatever paints them, with what stands for the
    /// colorants of their colour spaces.
    fn begins(&mut self, at: &mut Running<Held>, objects: &mut Objects<'_>) {
        if !at.brings() {
            return;
        }
        for side in SIDES {
            let written = &mut at.held.slot(side).written;
            written.is_around |= written.space.is_some() || written.pattern.is_some();
        }
        let defaults = at.names().device_defaults();
        let is_another = match self.to {
            DeviceSpace::Gray => defaults.gray,
            DeviceSpace::Rgb => defaults.rgb,
            DeviceSpace::Cmyk => defaults.cmyk,
        };
        let entry = (&b"ColorSpace"[..], self.to.default());
        let default = objects.drop_name(at, entry).filter(|_| is_another);
        let names = Arc::clone(at.names());
        let intent = RenderingIntent::default();
        let default = default.map(|default| {
            // One may be of colorants, and have others stand for them.
            let place = At {
                names: &names,
                intent,
                default: None,
            };
            let mut came = Came::default();
            let new = self.shadings.space(&default, &place, objects, &mut came);
            at.takes(&came.draws);
            at.held.hears(&came);
            new.unwrap_or(default)
        });
        // What stands for another device space is never read in it (8.6.5.6).
        let defaults = DeviceSpace::ALL.map(|space| objects.intern(space.default()));
        let mut in_full = HashMap::new();
        if let Some(default) = &default {
            for (name, space) in objects.entries(at, b"ColorSpace") {
                let space = self::in_full(self.to, &space, default, objects, 0);
                in_full.extend(space.map(|space| (name, space)));
            }
        }
        let categories = [&b"ColorSpace"[..], b"Shading", b"Pattern"];
        let mut entries = categories.map(|category| objects.entries(at, category));
        entries[0].retain(|(name, _)| !defaults.contains(name) && !in_full.contains_key(name));
        in_full.retain(|name, _| !defaults.contains(name));
        if !in_full.is_empty() {
            objects.replace_each(at, b"ColorSpace", |name, _| in_full.get(&name).cloned());
        }
        if entries.iter().any(|entries| !entries.is_empty()) {
            let place = At {
                names: &names,
                intent,
                default: default.as_ref(),
            };
            let named = self.shadings.named(at.drawn(), entries, &place, objects);
            for (category, new) in
                categories
                    .into_iter()
                    .zip([&named.spaces, &named.shadings, &named.patterns])
            {
                if !new.is_empty() {
                    objects.replace_each(at, category, |name, _| new.get(&name).cloned());
                }
            }
            at.takes(&named.came.draws);
            at.held.hears(&named.came);
            at.held.shadings = named.came.direct;
        }
        at.held.default = default;
    }

    /// The name that the shading, the pattern or the colour space of `entry` goes by where it
    /// is painted in `intent`: its own, unless that has its colours be others than the default
    /// does.
    fn in_intent(
        &mut self,
        (category, name): (&'static [u8], &[u8]),
        intent: RenderingIntent,
        at: &mut Running<Held>,
        objects: &mut Objects<'_>,
    ) -> Vec<u8> {
        let conversion = intent.conversion();
        if conversion == icc::Conversion::default() {
            return name.to_vec();
        }
        let key = (category, name.to_vec(), conversion.intent);
        if let Some(name) = at.held.shades.get(&key) {
            return name.clone();
        }
        let names = Arc::clone(at.names());
        let is_another = |value: &Object| {
            let object = objects.resolve(value);
            let object = match category {
                b"Pattern" => objects.resolve(shadings::painted(object.as_dict()?, objects)?),
                _ => object,
            };
            let turns_on = |intent| match category {
                b"ColorSpace" => Some(names.spaced_in(&object, intent)?.2),
                _ => Some(names.shaded_in(object.as_dict()?, intent).1),
            };
            Some(turns_on(intent)? != turns_on(RenderingIntent::default())?)
        };
        let value = objects.own(at, (category, name));
        let value = value.filter(|value| is_another(value).unwrap_or(false));
        let name = value.map_or_else(
            || name.to_vec(),
            |value| {
                let default = at.held.default.clone();
                let place = At {
                    names: &names,
                    intent,
                    default: default.as_ref(),
                };
                let mut came = Came::default();
                let new = match category {
                    b"ColorSpace" => self.shadings.space(&value, &place, objects, &mut came),
                    b"Pattern" => self.shadings.pattern(&value, &place, objects, &mut came),
                    _ => self.shadings.shading(&value, &place, objects, &mut came),
                };
                at.takes(&came.draws);
                at.held.hears(&came);
                at.held.shadings += came.direct;
                match new {
                    // It stays by the name of what stands for it, which may be of a default.
                    None if category == b"ColorSpace" => name.to_vec(),
                    new => objects.bind(at, (category, name), new.unwrap_or(value)),
                }
            },
        );
        at.held.shades.insert(key, name.clone());
        name
    }

    /// The name that the pattern `name` goes by where it paints in `state`.
    fn painted(
        &mut self,
        name: &[u8],
        at: &mut Running<Held>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) -> Vec<u8> {
        let intent = state.stored_parameters().rendering_intent;
        self.in_intent((b"Pattern", name), intent, at, objects)
    }

    /// Has the shading `name` be painted as it is in the space asked for. Whether the operator
    /// at hand is written with another name for that.
    fn shading(
        &mut self,
        name: &[u8],
        at: &mut Running<Held>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) -> bool {
        let intent = state.stored_parameters().rendering_intent;
        let new = self.in_intent((b"Shading", name), intent, at, objects);
        let is_another = new != name;
        if is_another {
            at.edits.write(&[Token::Name(new)], b"sh");
        }
        is_another
    }

    /// Has the colour of `side` that is in force be in force in what is written, before
    /// the operator at hand. Whether something is written there.
    fn settle(
        &mut self,
        side: Side,
        at: &mut Running<Held>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) -> bool {
        let (paint, is_stated) = self.wanted(side, at, state, objects);
        let slot = at.held.slot(side);
        (slot.gives, slot.stated) = (None, None);
        let said = std::mem::take(&mut slot.said);
        let selects = said.iter().rposition(|(_, selects)| *selects);
        let is_in_its_space = paint.is_in_the_space_of(&slot.written);
        let stays = is_stated && !said.is_empty() && (selects.is_some() || is_in_its_space);
        let was = std::mem::replace(&mut slot.written, paint.clone());
        let gone = match stays {
            true => selects.unwrap_or(0),
            false => said.len(),
        };
        for (place, _) in said.into_iter().take(gone) {
            at.edits.take_back(place);
        }
        if stays || was == paint {
            return false;
        }
        paint.write(&was, side, self.to, &mut at.edits);
        at.held.colours += 1;
        true
    }

    /// The colour of `side` in `state` as it is to be stated, and whether the operators
    /// that stated it did so.
    fn wanted(
        &mut self,
        side: Side,
        at: &mut Running<Held>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) -> (Paint, bool) {
        let seen = side.seen(state);
        let pattern = seen
            .pattern
            .map(|name| self.painted(name, at, state, objects));
        let is_named = pattern.as_deref() == seen.pattern;
        let paint = |space: Option<Vec<u8>>, components: Vec<f64>| Paint {
            space,
            components,
            pattern: pattern.clone(),
            is_around: false,
        };
        // An operator of a device space whose colours are of what stands for that states
        // its components in the same.
        let family = seen.source.and_then(|source| source.family);
        let family = family.filter(|family| *family == self.to.name());
        let space = seen.space.or(family);
        let space = space.map(|name| (name, self.space(name, at, objects)));
        // What stands for a colorant may be another colour in another intent.
        let intent = state.stored_parameters().rendering_intent;
        let space = space.map(|(name, space)| match space {
            Space::Stays(its) => {
                let its = self.in_intent((b"ColorSpace", &its), intent, at, objects);
                (name, Space::Stays(its))
            }
            space => (name, space),
        });
        let slot = at.held.slot(side);
        let is_bare = slot
            .gives
            .map_or(slot.written.components.is_empty(), |gives| !gives);
        let components = seen.source.map(|source| match source.family {
            Some(_) => DeviceSpace::by_count(source.components.clone()).1,
            None => source.components.clone(),
        });
        let (name, stated) = match space {
            Some((name, Space::Stays(new))) => {
                let is_stated = seen.space == Some(name) && new == name && is_named;
                let components = components.filter(|_| !is_bare).unwrap_or_default();
                return (paint(Some(new), components), is_stated);
            }
            Some((name, Space::Plain)) => {
                return (paint(Some(name.to_vec()), Vec::new()), is_named);
            }
            Some((_, Space::Under(new, _))) if is_bare => {
                return (paint(Some(new), Vec::new()), false);
            }
            Some((_, Space::Under(new, under))) => (Some(new), under.zip(components)),
            Some((_, Space::Device(space))) => (None, Some(space).zip(components)),
            Some((_, Space::Light)) => (None, None),
            None => (None, slot.stated.clone().filter(|_| seen.source.is_none())),
        };
        let stated =
            stated.filter(|(space, components)| Light::of(*space, components).is_drawn(seen.light));
        let light = match stated {
            Some((space, components)) if name.is_none() && space == self.to => {
                return (paint(None, components), seen.space.is_none() && is_named);
            }
            Some((space, components)) => Light::of(space, &components),
            None => Light::drawn(seen.light),
        };
        (paint(name, self.to.colour(&light)), false)
    }

    /// Has the image `name`, where that is one, be drawn in the space asked for. Whether the
    /// operator at hand is written with another name for that.
    fn image(
        &mut self,
        name: &[u8],
        at: &mut Running<Held>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) -> bool {
        let names = Arc::clone(at.names());
        let Some((dict, reference)) = names.coloured_image(name) else {
            return false;
        };
        let is_own = self.images.is_drawn(reference);
        let intent = state.stored_parameters().rendering_intent;
        let kept = self.kept(&dict, intent, at, objects);
        let (conversion, turns_on) = names.drawn_in(&dict, intent);
        let mut left = None;
        let make = |editor: &DocumentEditor| {
            let image = (&dict, reference);
            let made = self.images.another(editor, &names, image, conversion, kept);
            made.unwrap_or_else(|why| {
                left = Some(why);
                None
            })
        };
        let entry = (&b"XObject"[..], name);
        let given = objects.another(at, entry, Some(sha256(&turns_on)), is_own, make);
        let below = &mut at.held.below;
        below.left.extend(left.map(|why| ColourLeft {
            within: reference,
            why,
        }));
        let Some(given) = given else {
            return false;
        };
        if given.is_made {
            below.images.insert(given.object);
        }
        let is_another = given.name != name;
        if is_another {
            at.edits.write(&[Token::Name(given.name)], b"Do");
        }
        is_another
    }

    /// Has the inline image that is the operator at hand be in the space asked for. Whether it
    /// is written anew for that.
    fn inline_image(
        &mut self,
        operation: &Operation<'_>,
        at: &mut Running<Held>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) -> bool {
        let names = Arc::clone(at.names());
        let Some((entries, data)) = operation.inline_image_parts() else {
            return false;
        };
        let dict = names.inline_dict(entries);
        let Some(dict) = dict.filter(|dict| !names.is_stencil(dict)) else {
            return false;
        };
        let intent = state.stored_parameters().rendering_intent;
        let kept = kept(self.to, &dict, at.held.default.as_ref(), objects);
        let kept = match (kept, dict.get(Name::COLOR_SPACE)) {
            // It may name a space of the resources, and state none that names one.
            (Kept::As(_), Some(Object::Name(_))) => match self.space(self.to.name(), at, objects) {
                Space::Stays(name) => Kept::As(Object::Name(objects.intern(&name))),
                _ => Kept::Not,
            },
            (Kept::As(_), _) => Kept::Not,
            (kept, Some(Object::Name(name))) => {
                let stated = objects.editor().document().name_bytes(*name);
                let stated = stated.map(|name| name.to_vec()).unwrap_or_default();
                let name = self.in_intent((b"ColorSpace", &stated), intent, at, objects);
                match name == stated {
                    true => kept,
                    false => Kept::As(Object::Name(objects.intern(&name))),
                }
            }
            (kept, _) => kept,
        };
        let (conversion, _) = names.drawn_in(&dict, intent);
        // A page's content runs once.
        let known = (operation.depth > 0).then_some((operation.stream, operation.span.start));
        let image = (&dict, data);
        let editor = objects.editor();
        match self
            .images
            .inline(editor, &names, image, known, conversion, kept)
        {
            Ok(Some(image)) => {
                at.edits.write_bytes(&image);
                at.held.images += 1;
                return true;
            }
            Ok(None) => {}
            Err(why) => {
                at.held.left.insert(why);
            }
        }
        false
    }

    /// What the space of `dict`, an image that is drawn in `intent`, is to be where its colours
    /// stay: what [`kept`] has it be, or that with other colours for its colorants.
    fn kept(
        &mut self,
        dict: &Dict,
        intent: RenderingIntent,
        at: &mut Running<Held>,
        objects: &mut Objects<'_>,
    ) -> Kept {
        let default = at.held.default.clone();
        let kept = kept(self.to, dict, default.as_ref(), objects);
        let (Kept::Itself, Some(space)) = (&kept, dict.get(Name::COLOR_SPACE)) else {
            return kept;
        };
        let place = At {
            names: &Arc::clone(at.names()),
            intent,
            default: default.as_ref(),
        };
        let mut came = Came::default();
        let new = self.shadings.space(space, &place, objects, &mut came);
        at.takes(&came.draws);
        at.held.hears(&came);
        new.map_or(Kept::Itself, Kept::As)
    }

    /// What the space is that the stream at hand names `name`.
    fn space(&self, name: &[u8], at: &mut Running<Held>, objects: &mut Objects<'_>) -> Space {
        if let Some(space) = at.held.spaces.get(name) {
            return space.clone();
        }
        let read = |space: &ColorSpace| self.kind(space, name);
        let read = at.names().painted_space(name, read);
        let space = match (read.unwrap_or(Space::Light), at.held.default.clone()) {
            // The space asked for by its own name, which is that of what it was read as.
            (Space::Stays(_), Some(default)) if name == self.to.name() => {
                let entry = (&b"ColorSpace"[..], &b"CS0"[..]);
                Space::Stays(objects.bind(at, entry, default))
            }
            (Space::Under(_, under), _) => {
                let names = [&b"Pattern"[..], self.to.name()];
                let space = names.map(|name| Object::Name(objects.intern(name)));
                let space = Object::Array(space.to_vec());
                Space::Under(objects.bind(at, (b"ColorSpace", name), space), under)
            }
            (space, _) => space,
        };
        at.held.spaces.insert(name.to_vec(), space.clone());
        space
    }

    /// What `space` is, which goes by `name`.
    fn kind(&self, space: &ColorSpace, name: &[u8]) -> Space {
        let stays = || Space::Stays(name.to_vec());
        match space {
            ColorSpace::Pattern { base: None } => Space::Plain,
            ColorSpace::Pattern { base: Some(base) } => match self.kind(base, name) {
                Space::Stays(_) => stays(),
                Space::Device(under) => Space::Under(name.to_vec(), Some(under)),
                _ => Space::Under(name.to_vec(), None),
            },
            // The colorants are what they are, whatever stands in for them.
            space if colour::is_spot(space) => stays(),
            space if DeviceSpace::of(space) == Some(self.to) => stays(),
            space => DeviceSpace::is(space).map_or(Space::Light, Space::Device),
        }
    }
}

/// What the space of `dict`, an image or a shading, is to be where its colours stay: what it
/// is, or that with `default`, which the resources had the space asked for be, in its place.
fn kept(to: DeviceSpace, dict: &Dict, default: Option<&Object>, objects: &Objects<'_>) -> Kept {
    let full = dict
        .get(Name::COLOR_SPACE)
        .and_then(|space| in_full(to, space, default?, objects, 0));
    full.map_or(Kept::Itself, Kept::As)
}

/// The colour space `space` with `default` in the place of `to`, the space asked for, where
/// that would stand for it (8.6.5.6); `None` where it does nowhere.
fn in_full(
    to: DeviceSpace,
    space: &Object,
    default: &Object,
    objects: &Objects<'_>,
    depth: u32,
) -> Option<Object> {
    let space = objects.resolve(space);
    let is = |name: &Object, bytes: &[u8]| name.as_name() == Some(objects.intern(bytes));
    let Some(items) = space.as_array().filter(|_| depth < MAX_SPACE_DEPTH) else {
        return is(&space, to.name()).then(|| default.clone());
    };
    let any = |item: Option<&Object>, names: &[&[u8]]| {
        item.is_some_and(|item| names.iter().any(|name| is(item, name)))
    };
    let family = items.first();
    // What `/All` and `/None` paint turns on no other space (8.6.6.4).
    let is_spot =
        any(family, &[b"Separation", b"DeviceN"]) && !any(items.get(1), &[b"All", b"None"]);
    let base = match any(family, &[b"Indexed", b"I", b"Pattern"]) {
        true => 1,
        false if is_spot => 2,
        false => return None,
    };
    let full = in_full(to, items.get(base)?, default, objects, depth + 1)?;
    let mut items = items.to_vec();
    *items.get_mut(base)? = full;
    Some(Object::Array(items))
}

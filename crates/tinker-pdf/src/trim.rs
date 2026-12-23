//! Trimming: what stands outside a rectangle of a page taken out of what the page draws
//! (ROADMAP row ED-07).
//!
//! Feature documentation: `docs/features/editing.md`, "Trimming".
//!
//! [`apply`] trims every page of a [`DocumentEditor`], and [`page`] one page. An object
//! that is wholly outside the rectangle goes, and one that crosses its edge stays under a
//! clip to it, so that the page draws inside what it drew.
//!
//! ```
//! use tinker_pdf::trim::{self, TrimOptions};
//! use tinker_pdf::{Document, DocumentBuilder, Rect};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(200.0, 100.0, |page| {
//!     page.raw(b"10 10 30 30 re f 90 10 30 30 re f 150 10 30 30 re f");
//! });
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! let left_half = Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 100.0 };
//! let report = trim::apply(&mut editor, &TrimOptions::to(left_half))?;
//! assert_eq!((report.removed, report.clipped), (1, 1));
//! let page = editor.page_ref(0).expect("the page");
//! let content = editor.stream_bytes(editor.page_contents(page)[0]).expect("its content");
//! assert_eq!(content, b"q\n0 0 100 100 re\nW\nn\n10 10 30 30 re f 90 10 30 30 re f\nQ\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use tinker_pdf_content::{FontSource, GraphicsState, Operation, Token};
use tinker_pdf_cos::{ObjRef, Object};

use crate::content_filter::{
    is_bounded, paints_path, Bounds, CameTo, Drawn, DrawnFilter, FilterError, How, Mark, Marked,
    Objects, Pass, Running,
};
use crate::fonts::{Faces, FontProvider};
use crate::outline_text::{knocks_out, Paint};
use crate::{DocumentEditor, Rect};

mod held;
mod names;
mod runs;

use held::{Held, Now, Show, Stands, Tally};
use runs::{Image, Kind};

/// How pages are trimmed ([`apply`]).
#[derive(Clone)]
pub struct TrimOptions {
    /// What is kept of each page: a rectangle in the space its content begins in
    /// (8.3.2.3), as [`crate::Page::crop_box`] states one, before the page is rotated.
    pub keep: Rect,
    /// Faces for the text whose font the document does not embed, as
    /// [`crate::OpenOptions::fonts`] gives them to a document that is opened: how far a
    /// glyph reaches is read from its outline. One that no face is found for is taken to
    /// reach a fifth of an em past its em box.
    pub fonts: Option<Arc<dyn FontProvider>>,
    /// Whether those glyphs are fitted to the font they stand for, as
    /// [`crate::OpenOptions::metric_matching`] has a render draw them.
    pub metric_matching: bool,
}

impl TrimOptions {
    /// Those that keep `keep`, with no faces for text without a program.
    #[must_use]
    pub fn to(keep: Rect) -> TrimOptions {
        TrimOptions {
            keep,
            fonts: None,
            metric_matching: false,
        }
    }
}

impl fmt::Debug for TrimOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fonts = self.fonts.as_ref().map(|_| "FontProvider");
        f.debug_struct("TrimOptions")
            .field("keep", &self.keep)
            .field("fonts", &fonts)
            .field("metric_matching", &self.metric_matching)
            .finish()
    }
}

/// What a trimming did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrimReport {
    /// The objects written: each content stream that changed, or the copy made of one that
    /// is drawn in more ways than one; and each page and each resource dictionary that
    /// names something else than it did, or less.
    pub written: Vec<ObjRef>,
    /// How many objects are gone: paths, runs of text, images and shadings, each once for
    /// every place it was drawn at, and a form with the last of what it drew.
    pub removed: usize,
    /// How many of those stay that cross the edge of what is kept: all of each is still in
    /// the page, under a clip.
    pub clipped: usize,
    /// What stays that was not looked at.
    pub left: Vec<TrimLeft>,
}

/// Something that a trimming left as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrimLeft {
    /// The page or the content stream it is in.
    pub within: ObjRef,
    /// Why it stays.
    pub why: WhyLeft,
}

/// Why something stays that may be outside what is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WhyLeft {
    /// Not all of it is read. Text in no font that is found, or shown with more operands
    /// than are read of an operator; a form that stands deeper in others than any is run;
    /// and an image written into the content which that ends inside: it stays, under the
    /// clip. Or a page has a stream that does not decode, beside which it is trimmed.
    Unread,
    /// Something goes on from where a path ends that is outside, or from where nothing is
    /// drawn yet: the page stays as it was.
    Follows,
    /// What stays would be painted another way without something that is outside: an image
    /// that is put together with others, on the edge between which a render has both, stays
    /// under the clip; and a page stays as it was where that does not do, or where text that
    /// is painted as one (9.3.8) goes on past some that is outside.
    Together,
    /// A stream the page draws draws itself, which is drawn once (8.10), and the procedure
    /// of a glyph would draw it once more where what is around it is drawn by another
    /// stream: the page stays as it was.
    DrawsItself,
    /// The page would come out larger than it may
    /// ([`tinker_pdf_content::splice::MAX_REPLACED_BYTES`]), and stays as it was.
    TooLarge,
}

impl fmt::Display for TrimLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TrimLeft { within, why } = self;
        write!(f, "{} {} R is not trimmed: {why}", within.num, within.gen)
    }
}

impl fmt::Display for WhyLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WhyLeft::Unread => "not all of it is read",
            WhyLeft::Follows => "something goes on from where a path ends that is outside",
            WhyLeft::Together => "something in it is painted together with what is outside",
            WhyLeft::DrawsItself => "something it draws draws itself",
            WhyLeft::TooLarge => "it would come out larger than it may",
        })
    }
}

/// Trims every page to what [`TrimOptions::keep`] says: the objects of its content that are
/// wholly outside are taken out of the streams they are written in, and where one crosses
/// the edge the content of the page is put under a clip to what is kept.
///
/// What a page draws by forms and by the groups of soft masks is trimmed where it is drawn,
/// so that a form shared by pages, or drawn in two places, is another for each that it comes
/// to something else for. What it draws again and again is as it was, the cell of a tiling
/// pattern and the procedure of a glyph, and so are its annotations and its boxes.
///
/// # Errors
///
/// [`FilterError::NoArea`] for a rectangle that has none, and [`FilterError::Unreadable`]
/// where the editor's document does not read back.
pub fn apply(
    editor: &mut DocumentEditor,
    options: &TrimOptions,
) -> Result<TrimReport, FilterError> {
    trimmed(editor, options, None)
}

/// Trims page `index` as [`apply`] does every page: what other pages draw too is copied for
/// this one.
///
/// # Errors
///
/// Those of [`apply`], and [`FilterError::NoSuchPage`] past the last page.
pub fn page(
    editor: &mut DocumentEditor,
    index: u32,
    options: &TrimOptions,
) -> Result<TrimReport, FilterError> {
    trimmed(editor, options, Some(index))
}

fn trimmed(
    editor: &mut DocumentEditor,
    options: &TrimOptions,
    index: Option<u32>,
) -> Result<TrimReport, FilterError> {
    let Rect { x0, y0, x1, y1 } = options.keep;
    let keep = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    if !is_bounded(&[x0, y0, x1, y1]) || keep[0] >= keep[2] || keep[1] >= keep[3] {
        return Err(FilterError::NoArea);
    }
    let faces = Faces::of(options.fonts.clone(), options.metric_matching);
    let mut trims = Trims {
        keep,
        tally: Tally::default(),
    };
    let pass = Pass::new(editor);
    let applied = match index {
        Some(index) => pass.filter_drawn_on(index, faces.as_ref(), &mut trims),
        None => pass.filter_drawn(faces.as_ref(), &mut trims),
    }?;
    let Tally {
        removed,
        clipped,
        left,
        gone,
    } = trims.tally;
    let mut written = applied.written;
    written.extend(names::forget(editor, &gone));
    let mut seen = BTreeSet::new();
    written.retain(|object| seen.insert(*object));
    Ok(TrimReport {
        written,
        removed,
        clipped,
        left: left.into_iter().collect(),
    })
}

/// The path of `bounds` (8.5.2.1), whose sides are where they are to the bit.
fn rectangle([x0, y0, x1, y1]: Bounds) -> Vec<(Vec<Token>, &'static [u8])> {
    let written = |operands: &[f64], operator: &'static [u8]| {
        let operands = operands.iter().map(|side| Token::Number(*side));
        (operands.collect(), operator)
    };
    let (width, height) = (x1 - x0, y1 - y0);
    if x0 + width == x1 && y0 + height == y1 {
        return vec![written(&[x0, y0, width, height], b"re")];
    }
    vec![
        written(&[x0, y0], b"m"),
        written(&[x1, y0], b"l"),
        written(&[x1, y1], b"l"),
        written(&[x0, y1], b"l"),
        written(&[], b"h"),
    ]
}

/// The trimming, as the run over what is drawn hears it.
struct Trims {
    keep: Bounds,
    tally: Tally,
}

impl Trims {
    /// Where what is painted in `bounds` stands: outside is what has no area in common with
    /// what is kept, or is a point or a line on its edge.
    fn stands(&self, [x0, y0, x1, y1]: Bounds) -> Stands {
        let [left, bottom, right, top] = self.keep;
        if x0 >= right || left >= x1 || y0 >= top || bottom >= y1 {
            Stands::Outside
        } else if left <= x0 && bottom <= y0 && x1 <= right && y1 <= top {
            Stands::Inside
        } else {
            Stands::Across
        }
    }

    /// What `operation` is to what is drawn, one of the stream at hand, which runs in
    /// `state`.
    fn now(
        at: &Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &Objects<'_>,
    ) -> Now {
        let named = |category: &'static [u8]| match operation.operands.last() {
            Some(Token::Name(name)) => objects.own(at, (category, name)),
            _ => None,
        };
        let object = |named: Option<Object>| named.as_ref().and_then(Object::as_objref);
        match operation.operator {
            b"" => Now::Ends,
            operator if paints_path(operator) => Now::Paints,
            b"sh" => Now::Shades(object(named(b"Shading"))),
            b"Do" => {
                let image = named(b"XObject");
                let kind = image.as_ref().map(|image| objects.resolve(image));
                let kind = kind.map_or(Kind::Unknown, |image| kind_of(at, &image, objects));
                Now::Draws(object(image), kind)
            }
            b"BI" => {
                let parts = operation.inline_image_parts();
                let dict = parts.and_then(|(dict, _)| at.names().inline_dict(dict));
                let kind = dict.map(|dict| kind_of(at, &Object::Dict(dict), objects));
                Now::Draws(None, kind.unwrap_or(Kind::Unknown))
            }
            _ => {
                // No rendering mode has an effect on the text of a Type 3 font (9.3.6).
                let font = state.text.font.as_deref().unwrap_or_default();
                let is_filled = || FontSource::type3_matrix(&**at.names(), font).is_some();
                let clips = || state.text.render_mode.clips() && !is_filled();
                Show::of(operation, clips).map_or(Now::Nothing, Now::Shows)
            }
        }
    }
}

/// What kind of image `image` is, which the stream at hand draws.
fn kind_of(at: &Running<Held>, image: &Object, objects: &Objects<'_>) -> Kind {
    let Some(image) = image.as_dict() else {
        return Kind::Unknown;
    };
    let masks: [&[u8]; 3] = [b"SMask", b"SMaskInData", b"Mask"];
    if at.names().is_stencil(image) {
        Kind::Stencil
    } else if masks
        .iter()
        .any(|key| image.contains_key(objects.intern(key)))
    {
        Kind::Masked
    } else {
        Kind::Whole
    }
}

impl DrawnFilter for Trims {
    type Held = Held;

    fn begin(&mut self, how: How, around: Option<&mut Running<Held>>) -> Held {
        match around {
            Some(around) => around.held.of_nested(how),
            None => Held::of_root(how != How::Page),
        }
    }

    fn operation(
        &mut self,
        at: &mut Running<Held>,
        operation: &Operation<'_>,
        state: &GraphicsState,
        objects: &mut Objects<'_>,
    ) {
        if at.held.is_apart {
            return;
        }
        at.held.begins(at.how() != How::Form || at.is_boxed());
        let is_kept = |clip| self.stands(clip) == Stands::Inside;
        let is_hidden = at.clip().is_none_or(is_kept);
        let now = Trims::now(at, operation, state, objects);
        let now = (now, at.saves(), is_hidden);
        at.held.reads(operation, now, &mut at.edits);
    }

    fn draws(&mut self, at: &mut Running<Held>, drawn: Drawn<'_>) {
        at.held.shows_procedure |= matches!(drawn, Drawn::Procedure);
    }

    fn passes(&mut self, at: &mut Running<Held>, operation: &Operation<'_>) {
        at.held.passes(operation);
    }

    fn reads_marks(&self) -> bool {
        true
    }

    fn marks(&mut self, at: &mut Running<Held>, mark: &Mark<'_>) {
        let held = &mut at.held;
        if held.is_apart {
            return;
        }
        held.painted.reach(mark.bounds, mark.shows);
        let (fills, strokes) = (mark.what != Marked::Stroked, mark.what == Marked::Stroked);
        let (image, paint) = match mark.what {
            // What it paints is told each by itself.
            Marked::Procedure => return,
            Marked::Glyph => (None, Paint::of_text(mark.state)),
            Marked::Image => {
                let kind = held.now.kind();
                let image = Image::of(mark.state, kind);
                (image, Paint { fills, strokes })
            }
            Marked::Filled | Marked::Stroked | Marked::Shading => (None, Paint { fills, strokes }),
        };
        let knocks_out = paint.paints().then(|| knocks_out(mark.state, paint));
        held.painted.add(held::Paint { image, knocks_out });
    }

    fn ran(&mut self, at: &mut Running<Held>, passed_over: bool) {
        if at.held.is_apart {
            return;
        }
        let stands = at.held.painted.stands(|bounds| self.stands(bounds));
        let has_ended = matches!(at.held.now, Now::Ends);
        at.held.has_run(stands, passed_over, &mut at.edits);
        if has_ended && at.how() == How::Page && at.held.crosses {
            let mut clip = rectangle(self.keep);
            clip.extend([(Vec::new(), &b"W"[..]), (Vec::new(), &b"n"[..])]);
            let saves = at.saves();
            at.held.enclose(&clip, saves, &mut at.edits);
        }
    }

    fn goes(&self, held: &Held) -> bool {
        held.goes(|bounds| self.stands(bounds))
    }

    fn declines(&self, held: &mut Held, repeats: bool) -> bool {
        held.repeats = repeats && held.has_procedures;
        held.repeats || held.path.follows || held.is_lost
    }

    fn ended(&mut self, held: Held, came_to: CameTo, around: Option<&mut Running<Held>>) {
        if held.is_apart {
            return;
        }
        if let (Some(around), CameTo::This(within)) = (around, came_to) {
            let goes = self.goes(&held);
            around.held.ended(held, goes, within);
            return;
        }
        let (within, why) = match came_to {
            CameTo::This(within) => return self.tally.add(held.tally(within)),
            CameTo::Refused(within) if held.repeats => (within, WhyLeft::DrawsItself),
            CameTo::Refused(within) if held.path.follows => (within, WhyLeft::Follows),
            CameTo::Refused(within) if held.is_lost => (within, WhyLeft::Together),
            CameTo::Refused(within) => (within, WhyLeft::TooLarge),
            CameTo::Unread(within) => (within, WhyLeft::Unread),
        };
        self.tally.left.insert(TrimLeft { within, why });
    }
}

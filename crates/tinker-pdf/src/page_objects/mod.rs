//! What a page draws, read as objects and edited (`docs/design/page-objects.md`,
//! ROADMAP row ED-01).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! [`read`] hands back a page of a [`DocumentEditor`] as the things its content
//! draws — paths, text runs, images, shadings and forms with what they draw
//! inside them — each with its matrix, its colours, its line, its clip and its
//! marked content. [`Reader`] reads any number of pages from one view of the
//! editor, and [`apply`] makes a list of edits to one and writes back the
//! streams they change. [`PageObjects::paragraphs`] has a page's text as the
//! paragraphs its runs are of, and [`edit_paragraphs`] has them say other texts
//! (`docs/design/text-editing.md`, ROADMAP row ED-02).
//!
//! The objects are the interpreter's own reading
//! ([`tinker_pdf_content::objects`]), over the resources a render resolves
//! names in, so a page reads here as it draws (ruling 7). Everything handed
//! back is a value: nothing borrows the editor and nothing is left open.
//!
//! [`DocumentEditor`]: crate::DocumentEditor

mod blocks;
mod carry;
mod claims;
mod clipped;
mod clusters;
mod codes;
mod compared;
mod cuts;
mod edges;
mod edits;
mod elements;
mod faces;
mod forms;
mod gains;
mod hosts;
mod insert;
mod layered;
mod leaves;
mod lines;
mod outlines;
mod own;
mod paragraph;
mod parameters;
mod pieces;
mod placeholders;
mod plan;
mod read;
mod read_back;
mod readings;
mod reflow;
mod remove;
mod rewrite;
mod room;
pub(crate) mod scope;
mod sequence;
mod setting;
mod shaped;
mod stands_for;
mod state;
mod statements;
mod stretch;
mod text;
pub(crate) mod words;
pub(crate) mod write;

use std::fmt;

use tinker_pdf_content::MarkedProps;
use tinker_pdf_cos::{FontKind, ObjRef, OpenError};

pub(crate) use codes::marks_nothing;
pub use edits::{edit_paragraphs, ParagraphEdit, WhichParagraph};
pub use faces::FaceWarning;
pub use insert::ObjectCopy;
pub(crate) use leaves::{Leaf, Leaves};
pub(crate) use paragraph::{ideographic, together};
pub use paragraph::{Paragraph, ParagraphElement, ParagraphLine, ParagraphRun};
pub use placeholders::{
    replace_placeholders, Placeholder, PlaceholderAlign, PlaceholderPlace, Replaced,
};
pub use read::{read, PageObjects, Reader};
pub use shaped::{ParagraphGlyph, Shaped};
/// How a run's glyphs are painted (9.3.6): re-exported so a caller can name
/// what it is handed (ruling 11).
pub use tinker_pdf_content::TextRenderMode;
pub use write::{apply, apply_with_faces};

use crate::vector::{ColorFamily, LineState, PathSegment};
use crate::{BlendMode, Quad};

/// Where an object stands on its page: its place among what the page's own
/// content draws, or, for something a form draws, the form's place and then
/// its own inside the form.
///
/// ```
/// use tinker_pdf::page_objects::ObjectId;
///
/// // The first thing the page's fifth object draws.
/// let inside = ObjectId::from(4).child(0);
/// assert_eq!(inside.path(), [4, 0]);
/// assert_eq!(inside.to_string(), "4/0");
/// assert_eq!(ObjectId::from_path(vec![4, 0]), Some(inside));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(Vec<usize>);

impl ObjectId {
    /// The object whose places are `path`, outermost first, as
    /// [`ObjectId::path`] has them. `None` for no place at all.
    #[must_use]
    pub fn from_path(path: Vec<usize>) -> Option<ObjectId> {
        (!path.is_empty()).then_some(ObjectId(path))
    }

    /// The object at `place` among what this one, a form, draws.
    #[must_use]
    pub fn child(&self, place: usize) -> ObjectId {
        let mut path = self.0.clone();
        path.push(place);
        ObjectId(path)
    }

    /// The form this is drawn inside; `None` for one of the page's own.
    #[must_use]
    pub fn parent(&self) -> Option<ObjectId> {
        let (_, around) = self.0.split_last()?;
        (!around.is_empty()).then(|| ObjectId(around.to_vec()))
    }

    /// The places, outermost first: never empty.
    #[must_use]
    pub fn path(&self) -> &[usize] {
        &self.0
    }

    /// The object at `place` among what the form at `form` draws, or for no place
    /// at all what the page's own content does.
    fn within(form: &[usize], place: usize) -> ObjectId {
        ObjectId([form, &[place]].concat())
    }
}

impl From<usize> for ObjectId {
    /// One of the page's own objects, by its place among them.
    fn from(place: usize) -> ObjectId {
        ObjectId(vec![place])
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, place) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str("/")?;
            }
            write!(f, "{place}")?;
        }
        Ok(())
    }
}

/// One thing a page draws, in the state it is drawn with.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PageObject {
    /// What it is.
    pub kind: ObjectKind,
    /// The matrix it is drawn under, `[a, b, c, d, e, f]`, from the space of
    /// the content it is written in: the page's default user space, or its
    /// form's, `/Matrix` applied.
    pub matrix: [f64; 6],
    /// The same to the page's default user space: [`PageObject::matrix`] for
    /// one of the page's own.
    pub placement: [f64; 6],
    /// The box of what it draws, `(x0, y0, x1, y1)` in the page's default user
    /// space: a path's points, its curves' control points among them, grown on
    /// every side by half a stroke's width; a run's em boxes; an image's unit
    /// square. `None` for a shading, which paints whatever clips it, for a
    /// form, whose children have their own, and where no point is finite.
    pub bbox: Option<(f64, f64, f64, f64)>,
    /// [`PageObject::bbox`], or a shading's or a form's clip, cut to the box
    /// of each clip in force: what can show of it. `None` where nothing can,
    /// and for a shading or a form under no clip, which nothing bounds.
    pub visible: Option<(f64, f64, f64, f64)>,
    /// The colour it fills with, and `ca`.
    pub fill: ObjectPaint,
    /// The colour it strokes with, and `CA`.
    pub stroke: ObjectPaint,
    /// The line parameters in force.
    pub line: LineState,
    /// The blend mode in force (11.3.5): its own, inside any group.
    pub blend: BlendMode,
    /// Whether a soft mask is in force (11.6.5.1).
    pub soft_masked: bool,
    /// The innermost clip it is drawn under, by its index in
    /// [`PageObjects::clips`].
    pub clip: Option<usize>,
    /// The innermost marked-content sequence it stands in, by its index in
    /// [`PageObjects::scopes`].
    pub scope: Option<usize>,
    /// The layer that hides it, by name: its own `/OC`'s, or that of a
    /// sequence around it (8.11.4.4).
    pub hidden_by: Option<String>,
}

/// What an object is.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ObjectKind {
    /// A path filled, stroked or both (8.5.3).
    Path {
        /// Its segments, in the page's default user space.
        segments: Vec<PathSegment>,
        /// The rule it is filled by, where it is.
        fill: Option<FillRule>,
        /// Whether it is stroked.
        stroke: bool,
        /// The rule it goes on to clip by, where it does (8.5.4).
        clip: Option<FillRule>,
    },
    /// What one text-showing operator shows (9.4.3).
    Text(Box<TextRun>),
    /// An image XObject (8.9.5).
    Image {
        /// Its resource name.
        name: Vec<u8>,
        /// The XObject; `None` where the resources name none so.
        reference: Option<ObjRef>,
    },
    /// An image written in the content itself (8.9.7).
    InlineImage,
    /// A shading painted over the clip (8.7.4.2).
    Shading {
        /// Its resource name.
        name: Vec<u8>,
    },
    /// A form XObject (8.10), with what it draws here.
    Form {
        /// Its resource name.
        name: Vec<u8>,
        /// The XObject.
        reference: Option<ObjRef>,
        /// What it draws, in order. Empty where it was passed over.
        children: Vec<PageObject>,
        /// Whether it was passed over, for nesting too deep, drawing itself or
        /// asking for more work than a page may (8.10).
        passed_over: bool,
    },
}

/// Which points are inside a path (8.5.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// The nonzero winding number rule.
    NonZero,
    /// The even-odd rule.
    EvenOdd,
}

/// A colour as content writes it (8.6.8).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ObjectColor {
    /// `g`, `G`: DeviceGray.
    Gray(f64),
    /// `rg`, `RG`: DeviceRGB.
    Rgb([f64; 3]),
    /// `k`, `K`: DeviceCMYK.
    Cmyk([f64; 4]),
    /// `cs` and `scn`: a colour of a space the resources name.
    In {
        /// The space's name, a resource's or a device space's.
        space: Vec<u8>,
        /// The components; for a pattern that brings its own colour, none.
        components: Vec<f64>,
        /// The pattern's resource name, where one is selected (8.7.3).
        pattern: Option<Vec<u8>>,
    },
}

/// A fill's or a stroke's paint: the colour as written, and as resolved.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ObjectPaint {
    /// The colour, as the content sets it.
    pub color: ObjectColor,
    /// The same as light.
    pub light: [u8; 3],
    /// The same at sixteen bits a channel.
    pub wide: [u16; 3],
    /// Its own DeviceCMYK components, where it was set in DeviceCMYK.
    pub ink: Option<[u8; 4]>,
    /// The device family its values are in.
    pub family: ColorFamily,
    /// `ca` for a fill, `CA` for a stroke: the object's own, inside any group.
    pub alpha: f64,
}

/// What one text-showing operator shows, and how.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextRun {
    /// Its text, as extraction reads it.
    pub text: String,
    /// Its glyphs, in the order shown.
    pub glyphs: Vec<ShownGlyph>,
    /// The font it is shown in.
    pub font: RunFont,
    /// `Tf`'s size.
    pub size: f64,
    /// `Tc`.
    pub char_spacing: f64,
    /// `Tw`.
    pub word_spacing: f64,
    /// `Tz`, as a fraction: 1 for the 100 of the operator.
    pub horizontal_scale: f64,
    /// `Ts`.
    pub rise: f64,
    /// `Tr`.
    pub render_mode: TextRenderMode,
    /// Whether the font writes vertically (9.7.4.3).
    pub vertical: bool,
    /// The text matrix its first glyph is placed by (9.4.2).
    pub text_matrix: [f64; 6],
}

/// One glyph a run shows.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShownGlyph {
    /// Its character code.
    pub code: u32,
    /// What it stands for; empty where nothing says.
    pub text: String,
    /// Its em box in the page's default user space, as extraction measures it:
    /// the advance wide, from 0.2 of an em below the baseline to 0.8 above.
    pub quad: Quad,
}

/// The font a run is shown in.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RunFont {
    /// Its resource name; `None` where a graphics state selected a font the
    /// resources name nowhere, and where none was ever selected.
    pub name: Option<Vec<u8>>,
    /// The font's object; `None` for one written into the resources.
    pub reference: Option<ObjRef>,
    /// `/BaseFont`, where it states one.
    pub base_font: Option<String>,
    /// What kind of font it is; `None` where nothing resolves it.
    pub kind: Option<FontKind>,
}

/// A clip something on the page is drawn under (8.5.4).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ObjectClip {
    /// The clip it was made inside, by its index in [`PageObjects::clips`]:
    /// what it bounds is bounded by that one too.
    pub inside: Option<usize>,
    /// What it clips to.
    pub shape: ClipShape,
    /// The box of what it and every clip around it let through, in the page's
    /// default user space; `None` where that is nothing.
    pub visible: Option<(f64, f64, f64, f64)>,
}

/// What a clip clips to.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ClipShape {
    /// A path marked by `W` or `W*`, or a form's `/BBox` (8.10.2).
    Path {
        /// Its segments, in the page's default user space.
        segments: Vec<PathSegment>,
        /// Its rule.
        rule: FillRule,
        /// Whether it is a form's `/BBox`, which no operator wrote.
        form_box: bool,
    },
    /// The outlines of text shown in a mode that clips (9.3.6), which
    /// [`ObjectClip::visible`] bounds by what is around them alone.
    Text,
    /// One past what a page's objects may hold, and not kept.
    NotKept,
}

/// A marked-content sequence something on the page stands in (14.6).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ObjectScope {
    /// The sequence around it, by its index in [`PageObjects::scopes`].
    pub inside: Option<usize>,
    /// Its tag.
    pub tag: Vec<u8>,
    /// What its property list says: its `/MCID`, its `/ActualText`.
    pub props: Option<MarkedProps>,
    /// The layer that hides it, by name, exactly where one does (8.11.3.2).
    pub hidden_by: Option<String>,
}

/// Why a page could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadError {
    /// The document has no such page.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage {
        /// The page asked for.
        page: u32,
        /// How many there are.
        pages: u32,
    },
    /// The editor's document could not be read back with its edits.
    Unreadable(OpenError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::NoSuchPage { page, pages } => {
                write!(f, "there is no page {page}: the document has {pages}")
            }
            ReadError::Unreadable(why) => {
                write!(f, "the edited document does not read back: {why}")
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// One change to a page that was read, for [`apply`].
///
/// What a form draws is changed as what the page draws is, by the name it has
/// inside the form ([`ObjectId::child`]): there, and wherever else the form is
/// drawn not at all. Matrices and names are of the stream the object is written
/// in: the form's space, `/Matrix` applied, and its resources, or where it brings
/// none those of whatever draws it (8.10.1).
///
/// ```
/// use tinker_pdf::page_objects::{self, Edit};
/// use tinker_pdf::{Document, DocumentBuilder};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 100.0, |page| {
///     page.raw(b"1 0 0 rg 10 20 50 30 re f");
///     page.raw(b"0 0 1 rg 80 20 50 30 re f");
/// });
/// let mut editor = Document::open(builder.finish())?.editor();
///
/// let page = page_objects::read(&editor, 0)?;
/// let red = Edit::Remove { object: 0.into() };
/// page_objects::apply(&mut editor, &page, &[red])?;
///
/// let page = page_objects::read(&editor, 0)?;
/// assert_eq!(page.objects().len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Edit {
    /// Takes an object off the page, and leaves everything else drawn where it
    /// was: a path that also clips goes on clipping, and what shows after a run
    /// in its text object stays in its place. The marked content it stood in
    /// stays, so a structure element's sequence still exists, and says nothing of
    /// the text that goes any more.
    Remove {
        /// The object.
        object: ObjectId,
    },
    /// Draws an object under another matrix, moving, scaling or turning it. What
    /// it is clipped by and masked by stay where they are.
    Matrix {
        /// The object.
        object: ObjectId,
        /// The matrix it is to be drawn under, as [`PageObject::matrix`] gives
        /// the one it is: from its stream's own space, whatever is in force.
        matrix: [f64; 6],
    },
    /// Fills an object with another colour.
    Fill {
        /// The object.
        object: ObjectId,
        /// The colour, whose space and pattern are names the resources of its
        /// stream hold.
        color: ObjectColor,
    },
    /// Strokes an object with another colour.
    Stroke {
        /// The object.
        object: ObjectId,
        /// The colour, as [`Edit::Fill`]'s.
        color: ObjectColor,
    },
    /// Draws an object in another blend mode (11.3.5).
    Blend {
        /// The object.
        object: ObjectId,
        /// The mode.
        mode: BlendMode,
    },
    /// Strokes an object with another dash (8.4.3.6).
    Dash {
        /// The object.
        object: ObjectId,
        /// The lengths of the dashes and the gaps in turn, in the user space it
        /// is drawn in; none for a solid line.
        dashes: Vec<f64>,
        /// How far into them it starts.
        phase: f64,
    },
    /// Puts an object in a layer (8.11.3.2): it is drawn where that is shown, and what is drawn
    /// after it is as it was wherever it is hidden. What it is in already it stays in, and is
    /// then drawn where all of that is shown; and what a form draws is in the layer the form is
    /// put in.
    ///
    /// This is one drawing of an image or a form. [`DocumentEditor::set_layer_of`] puts every one
    /// of them in a layer.
    ///
    /// [`DocumentEditor::set_layer_of`]: crate::DocumentEditor::set_layer_of
    Layer {
        /// The object.
        object: ObjectId,
        /// The layer, by its group, or what several of them decide about, by the membership
        /// dictionary that says so
        /// ([`DocumentEditor::add_layer_membership`](crate::DocumentEditor::add_layer_membership)).
        layer: ObjRef,
    },
    /// Shows other text in a run's place, in its font. What is shown after it
    /// stays where it is, however wide the new text is, and the adjustments
    /// between the old text's glyphs go with it. What stated the old text states
    /// the new one.
    Text {
        /// The run.
        object: ObjectId,
        /// The text. None at all takes the run off the page. By [`apply`] its
        /// characters are shown in the order they are given, and the font has a code
        /// and a glyph for each; by [`apply_with_faces`] it is a text as it reads, and
        /// what the font lacks for it is shown all the same.
        text: String,
    },
    /// Shows a run in another font, at another size, or both. What is shown
    /// after it stays where it is.
    Font {
        /// The run.
        object: ObjectId,
        /// The font's resource name, which the resources of the run's stream
        /// held as the page was read.
        font: Vec<u8>,
        /// The size; the run's own where `None`.
        size: Option<f64>,
    },
    /// Draws something new between two objects, over everything drawn before it
    /// and under everything after it. What is drawn around it stays as it is.
    Insert {
        /// The object it is drawn right before, or the place past the last
        /// object of its stream, to be drawn after them all.
        before: ObjectId,
        /// What is drawn.
        content: Inserted,
    },
    /// Draws an object earlier or later among the others, as it is where it
    /// stands: under its own clips and soft mask, in its own marked content. The
    /// other edits of the list that name it change it where it goes.
    Move {
        /// The object.
        object: ObjectId,
        /// The object it is to be drawn right before, as [`Edit::Insert`]'s: one
        /// drawn by the same stream, the page's or a form's.
        before: ObjectId,
    },
}

/// What [`Edit::Insert`] draws.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Inserted {
    /// An object read from a page of the same document
    /// ([`PageObjects::copy`]). It is drawn in the layers it was, and claimed by
    /// no element of the structure tree.
    Object(ObjectCopy),
    /// Operators, drawn as if they began the content they are drawn in: in the
    /// state a page begins with, in the space of the page or the form, their names
    /// its resources. They have to be whole objects by themselves, everything they
    /// open closed and at least one thing drawn.
    Operators(Vec<u8>),
}

impl Edit {
    /// The object it changes; for [`Edit::Insert`], the one drawn after what it
    /// draws.
    #[must_use]
    pub fn object(&self) -> &ObjectId {
        match self {
            Edit::Remove { object }
            | Edit::Matrix { object, .. }
            | Edit::Fill { object, .. }
            | Edit::Stroke { object, .. }
            | Edit::Blend { object, .. }
            | Edit::Dash { object, .. }
            | Edit::Layer { object, .. }
            | Edit::Text { object, .. }
            | Edit::Font { object, .. }
            | Edit::Move { object, .. } => object,
            Edit::Insert { before, .. } => before,
        }
    }
}

/// What [`apply`] wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Applied {
    /// The objects written, in the order they were: what has an element of the structure
    /// tree that says something else of the text now; each font that is new; the
    /// programs that hold more glyphs than they did, and what of the fonts that show
    /// them says so; each form that changed, or the copy of it that is drawn instead,
    /// after the forms it draws; then the page's streams that changed, and the page
    /// itself where it names another stream than it did or its resources something
    /// new. None where the edits changed nothing.
    pub written: Vec<ObjRef>,
}

/// What an edit list that has faces at hand did ([`apply_with_faces`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Edited {
    /// What was written.
    pub applied: Applied,
    /// What of the text given is shown in a font that was added for it, in the order the
    /// page draws it.
    pub warnings: Vec<FaceWarning>,
}

/// Why a list of edits was not applied, none of it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    /// The page was read from an editor of another document.
    ///
    /// Remedy: read the page from the editor that is to change it.
    OtherDocument,
    /// The editor no longer has the page.
    ///
    /// Remedy: read the pages again: this one was deleted.
    PageGone,
    /// The page's content has changed since it was read, or that of a form it or
    /// what is to be drawn on it draws: read it again.
    ///
    /// Remedy: read the page again, and make the edits on what it is now.
    Stale,
    /// The edits would write more into one stream than the 64 MiB one splice
    /// may ([`tinker_pdf_content::splice::MAX_REPLACED_BYTES`]), or as much into
    /// copies of forms, one for each thing the placements of a form come to but
    /// the first: a list for each few of them writes less at once.
    ///
    /// Remedy: apply the edits a few at a time.
    TooLarge {
        /// How many bytes they would write.
        bytes: usize,
    },
    /// The page draws no such object.
    ///
    /// Remedy: name an object that the page's listing has.
    NoSuchObject {
        /// The name that names none.
        object: ObjectId,
    },
    /// The page has no such paragraph.
    ///
    /// Remedy: name a paragraph that the page's listing has.
    NoSuchParagraph {
        /// The place among [`PageObjects::paragraphs`] there is none at.
        paragraph: usize,
    },
    /// A text is to name the one paragraph of the page that holds it
    /// ([`WhichParagraph::Holding`]), and none does or more than one.
    ///
    /// Remedy: give more of the text, so that one paragraph alone holds it, or
    /// name it by its number.
    NotOneParagraph {
        /// The text.
        holding: String,
        /// Those that hold it, by their places among [`PageObjects::paragraphs`].
        paragraphs: Vec<usize>,
    },
    /// There is no room for the text in the paragraph's own box, nor in the area given
    /// for more of it ([`ParagraphEdit::area`]).
    ///
    /// Remedy: give the text more room (`page_objects::ParagraphEdit::area`), a
    /// smaller size, or fewer words.
    Overflow {
        /// The paragraph, by its place among [`PageObjects::paragraphs`].
        paragraph: usize,
        /// What each line says that would stand outside of both, or go on out of them, from
        /// the first on.
        lines: Vec<String>,
    },
    /// An edit names an object an edit before it in the list removed, or one
    /// drawn by a form that was.
    ///
    /// Remedy: leave out the edit of what an earlier one removes.
    Removed {
        /// The object.
        object: ObjectId,
    },
    /// An object is to be moved to a place in another stream than it is drawn by,
    /// out of its form or into one: a copy drawn there and the object removed do
    /// that.
    ///
    /// Remedy: draw a copy of the object there, and remove this one.
    AnotherStream {
        /// The object.
        object: ObjectId,
        /// The place, by the object after it.
        before: ObjectId,
    },
    /// The object cannot be taken apart from what is drawn around it, its
    /// content written as 8.2 does not admit: another object's operators stand
    /// inside its path, or what follows takes from it the point its own path
    /// begins at, or a clip it left waiting. Of a form, what is drawn inside it
    /// cannot be changed there: it is drawn inside a path, or it or a form it is
    /// drawn with draws itself again (8.10.1), which a copy would not.
    ///
    /// Remedy: change the object together with those that it is drawn among, or
    /// draw it anew.
    Entangled {
        /// The object.
        object: ObjectId,
    },
    /// The run cannot be drawn so but in a text object of its own, and the one
    /// it stands in clips by all its outlines together (9.3.6), so that ending
    /// it for the run would clip what follows by less.
    ///
    /// Remedy: change all of the text object together.
    ClippingText {
        /// The run.
        object: ObjectId,
    },
    /// The run cannot be drawn so but in a text object of its own, and it stands
    /// in a marked-content sequence opened inside the one it is in, which 14.6.1
    /// has end before the text object does.
    ///
    /// Remedy: change all of the marked sequence together.
    SplitsSequence {
        /// The run.
        object: ObjectId,
    },
    /// The object is drawn under a matrix that cannot be undone, or is asked to
    /// be drawn under one that draws nothing.
    ///
    /// Remedy: give a matrix that can be undone, or leave the object where it
    /// is.
    Singular {
        /// The object.
        object: ObjectId,
    },
    /// The object shows no text, which an edit of a run's text or font asks it
    /// to.
    ///
    /// Remedy: name a run of text.
    NotText {
        /// The object.
        object: ObjectId,
    },
    /// The font has no code that stands for a character of the text.
    ///
    /// Remedy: give the run another font, or write the text with the characters
    /// that this one has.
    NoCode {
        /// The run.
        object: ObjectId,
        /// The character.
        character: char,
        /// The font, by its `/BaseFont` or, where it states none, its resource
        /// name.
        font: String,
    },
    /// The font's own program has no glyph for a character of the text: its
    /// face never had one, or a subset left it out.
    ///
    /// Remedy: give the run another font, or write the text with the characters
    /// that this one has.
    NoGlyph {
        /// The run.
        object: ObjectId,
        /// The character.
        character: char,
        /// The font, as [`EditError::NoCode`]'s.
        font: String,
    },
    /// The run shows a glyph nothing says the text of, so that what it says
    /// cannot be shown in another font.
    ///
    /// Remedy: keep the run's own font, or write its text anew.
    NoText {
        /// The run.
        object: ObjectId,
    },
    /// The run is written with more operands than the interpreter reads of one
    /// operator, so that all it shows is not known to show again.
    ///
    /// Remedy: write the run anew, in several operators.
    PartlyRead {
        /// The run.
        object: ObjectId,
    },
    /// A number asked for is not one its operator admits: one that is not
    /// finite, or a dash below zero or of nothing but zeros.
    ///
    /// Remedy: give a finite number, and dashes that are not negative and not
    /// all zero.
    BadNumber {
        /// The object.
        object: ObjectId,
    },
    /// A colour asked for gives its space another number of components than the
    /// space has.
    ///
    /// Remedy: give as many components as the colour space has.
    BadColor {
        /// The object.
        object: ObjectId,
    },
    /// An edit names a resource the object's stream does not have.
    ///
    /// Remedy: name a resource of the object's own stream, or add it with
    /// `DocumentEditor::add_resource`.
    NoSuchResource {
        /// The object.
        object: ObjectId,
        /// The name.
        name: Vec<u8>,
    },
    /// What an object is to be put in is no layer of the document: neither a group that it lists
    /// as one nor what several of them decide about (8.11.2).
    ///
    /// Remedy: name a layer that `Document::layers` lists.
    NoSuchLayer {
        /// The object.
        object: ObjectId,
        /// What was named as the layer.
        layer: ObjRef,
    },
    /// The object is drawn where as many graphics states are saved as the
    /// interpreter holds, 64, so that no `q` can be opened round it; or what is to
    /// be drawn there draws forms one inside another past the depth it goes to
    /// ([`tinker_pdf_content::MAX_FORM_DEPTH`]).
    ///
    /// Remedy: draw the object at the end of the page.
    TooDeep {
        /// The object.
        object: ObjectId,
    },
    /// The place is under a clip that what is to be drawn there is not, and no
    /// operator draws outside it (8.5.4): one that is no shape of three or four
    /// straight sides holding the page, or all that the object paints.
    ///
    /// Remedy: draw the object at another place, or outside the clip at the end
    /// of the page.
    Clipped {
        /// The place, by the object after it.
        before: ObjectId,
    },
    /// What the run shows of a paragraph is to stand where a clip the run is drawn
    /// under would cut it, and no operator draws outside of one (8.5.4).
    ///
    /// Remedy: keep the text within what the clip shows, or write it anew at
    /// the end of the page.
    CutByClip {
        /// The run.
        object: ObjectId,
    },
    /// The place is inside a hidden layer (8.11) that what is to be drawn there
    /// is not in, and would never show.
    ///
    /// Remedy: turn the layer on first, or draw the object at another place.
    Hidden {
        /// The place, by the object after it.
        before: ObjectId,
    },
    /// The object shares a marked-content sequence with others that do not go
    /// with it, and the sequence says which one it is or what it all stands for
    /// — an `/MCID` (14.7.4.2), an `/ActualText`, an `/Alt` or an `/E` — so that
    /// it can be neither written twice nor parted.
    ///
    /// Remedy: change all of the marked sequence together.
    SharedSequence {
        /// The object.
        object: ObjectId,
    },
    /// The operators to be drawn do not read as whole objects: an operator
    /// stands where 8.2 does not admit it or has other operands than Annex A
    /// gives it, something is opened and not closed, or closed and not opened,
    /// or nothing is drawn.
    ///
    /// Remedy: give operators that are whole: what begins has to end.
    NotWhole {
        /// The place they were to be drawn, by the object after it.
        before: ObjectId,
        /// Where in them the first operator that does not is written.
        at: usize,
    },
    /// The object was drawn by something the place does not have and no operator
    /// gives it there.
    ///
    /// Remedy: draw the object at a place that has what it was drawn by, or
    /// draw it anew.
    TiedToPlace {
        /// The object, or for a copy the place it was to be drawn, by the object
        /// after it.
        object: ObjectId,
        /// What it was drawn by.
        by: Tie,
    },
}

/// What ties an object to where it was read ([`EditError::TiedToPlace`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Tie {
    /// The resources there have a device colour space stand for another space
    /// than it does here (8.6.5.6).
    DefaultSpaces,
    /// It is painted with a pattern, which is placed by the space of the content
    /// the object is written in (8.7.2), and that is another here.
    PatternSpace,
    /// It names resources it does not bring: a form, a Type 3 font or the group
    /// of a soft mask with no `/Resources` of its own takes the names of whatever
    /// draws it (8.10.1), and they stand for other things here.
    Resources,
    /// It is drawn by a value a page begins with, and once something else is in
    /// force no operator chooses that again: no font at all, a smoothness never
    /// set, or a black that DeviceGray does not name in these resources.
    InitialState,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::OtherDocument => f.write_str("the page was read from another document"),
            EditError::PageGone => f.write_str("the document no longer has the page"),
            EditError::Stale => f.write_str("the page has changed since it was read"),
            EditError::TooLarge { bytes } => {
                write!(f, "the edits write {bytes} bytes, more than one list may")
            }
            EditError::NoSuchObject { object } => write!(f, "the page draws no object {object}"),
            EditError::NoSuchParagraph { paragraph } => {
                write!(f, "the page has no paragraph {paragraph}")
            }
            EditError::NotOneParagraph {
                holding,
                paragraphs,
            } => match paragraphs.len() {
                0 => write!(f, "no paragraph of the page holds {holding:?}"),
                count => write!(f, "{count} paragraphs of the page hold {holding:?}"),
            },
            EditError::Overflow { paragraph, lines } => {
                let count = lines.len();
                write!(
                    f,
                    "paragraph {paragraph} has no room for {count} lines of its text"
                )
            }
            EditError::Removed { object } => {
                write!(f, "object {object} is removed earlier in the list")
            }
            EditError::AnotherStream { object, before } => write!(
                f,
                "object {object} is drawn by another stream than the place before object {before}"
            ),
            EditError::Entangled { object } => write!(
                f,
                "object {object} cannot be taken apart from what is drawn around it"
            ),
            EditError::ClippingText { object } => {
                write!(f, "the text object of object {object} clips as one")
            }
            EditError::SplitsSequence { object } => write!(
                f,
                "object {object} stands in marked content opened inside its text object"
            ),
            EditError::Singular { object } => {
                write!(f, "a matrix object {object} is drawn under is singular")
            }
            EditError::NotText { object } => write!(f, "object {object} shows no text"),
            EditError::NoCode {
                object,
                character,
                font,
            } => write!(
                f,
                "object {object}: the font {font} has no code for {character:?}"
            ),
            EditError::NoGlyph {
                object,
                character,
                font,
            } => write!(
                f,
                "object {object}: the font {font} has no glyph for {character:?}"
            ),
            EditError::NoText { object } => {
                write!(f, "object {object} shows a glyph nothing says the text of")
            }
            EditError::PartlyRead { object } => {
                write!(f, "object {object} has more operands than are read of one")
            }
            EditError::BadNumber { object } => {
                write!(
                    f,
                    "a number asked for object {object} is not one it can take"
                )
            }
            EditError::BadColor { object } => write!(
                f,
                "the colour asked for object {object} has the wrong number of components"
            ),
            EditError::NoSuchResource { object, name } => write!(
                f,
                "object {object} has no resource /{}",
                String::from_utf8_lossy(name)
            ),
            EditError::NoSuchLayer { object, layer } => write!(
                f,
                "object {object} is to be put in {} {} R, which is no layer of the document",
                layer.num, layer.gen
            ),
            EditError::TooDeep { object } => {
                write!(f, "object {object} would be drawn too deep to be read")
            }
            EditError::Clipped { before } => {
                write!(
                    f,
                    "a clip before object {before} would cut what is drawn there"
                )
            }
            EditError::CutByClip { object } => {
                write!(f, "a clip would cut what object {object} is to show")
            }
            EditError::Hidden { before } => {
                write!(
                    f,
                    "a hidden layer stands round the place before object {before}"
                )
            }
            EditError::SharedSequence { object } => write!(
                f,
                "object {object} shares a marked-content sequence that cannot be parted"
            ),
            EditError::NotWhole { before, at } => write!(
                f,
                "the operators to draw before object {before} are not whole objects at byte {at}"
            ),
            EditError::TiedToPlace { object, by } => {
                let by = match by {
                    Tie::DefaultSpaces => "the default colour spaces",
                    Tie::PatternSpace => "the pattern space",
                    Tie::Resources => "the resources",
                    Tie::InitialState => "a state no operator sets",
                };
                write!(f, "object {object} is drawn by {by} of another place")
            }
        }
    }
}

impl std::error::Error for EditError {}

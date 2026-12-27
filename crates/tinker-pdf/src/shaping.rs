//! Shaped text into a document: milestone 7 of `docs/design/shaping.md`.
//!
//! `DocumentBuilder::glyph_run` has taken caller-positioned glyphs since gap
//! 30, and `Glyph` has paired a glyph index with the characters it stands for
//! since the same milestone, *"so `/ToUnicode` and text extraction survive
//! ligatures"*. So this is wiring rather than machinery, and what it wires is
//! the one thing neither side can do alone: turning a shaped run's **clusters**
//! back into the text each glyph stands for.
//!
//! # The cluster is the only thing that survives
//!
//! After `GSUB` has run there is nothing left of the text but the cluster.
//! Three characters may have become one glyph and one character three, and the
//! glyph indices say nothing about either. `tinker-pdf-shape` keeps a byte
//! offset on every glyph and keeps them monotonic for exactly this moment.
//!
//! Three rules turn that into `/ToUnicode`, and the last two are the ones
//! that are easy to get wrong:
//!
//! - **A glyph stands for the text from its own cluster to the next
//!   *different* one.** A ligature's cluster is the smallest of the glyphs it
//!   replaced, so `ffi` comes back whole.
//! - **Where several glyphs share a cluster, the first takes the text and the
//!   rest take nothing.** A decomposition — one character that became a base
//!   and two marks — would otherwise put the character into the extracted text
//!   three times, and a reader would find `naïve` spelled `naïïïve`. A code of
//!   a simple font always reads as something, though, by its glyph's name
//!   where nothing else says so (9.10.2), so there each of them reads as what
//!   it is and a span states the character ([`Setting::Simple`]).
//! - **A glyph the shaper inserted takes nothing**, and the first glyph of
//!   its cluster that it did not insert takes the text in its place
//!   (`tinker_pdf_shape::ShapedGlyph::inserted`). The dotted circle under a
//!   broken cluster's mark is drawn and is not typed: given the mark's text,
//!   it would map the circle's glyph to whichever mark it stood under first,
//!   and every broken cluster after that would extract as that one. It is
//!   drawn inside a span that states nothing ([`draw`]), because no entry in
//!   `/ToUnicode` reads as nothing.
//!
//! The run's first glyph also takes the run's text before its own cluster:
//! the default-ignorable characters the shaper drew no glyph for there.
//!
//! # A cluster that reads otherwise
//!
//! `/ToUnicode` is one function from a glyph to its text, so a glyph stands
//! for one text in a document, and a cluster's glyphs do not always give its
//! text back (`docs/design/shaping.md`, *A cluster that reads otherwise*):
//! a face drawing several letters from one dotless form, as Noto Sans Arabic
//! does, draws a later letter with a glyph an earlier one's text claimed; a
//! default-ignorable character the shaper draws no glyph for, U+200D among
//! them, stands on no glyph of its own; and a reader reads a base glyph's
//! marks in the order they are drawn, which in a right-to-left run is the
//! reverse of the order typed. So [`draw`] reads each typographic character
//! back as a reader will — each glyph's text as the document's runs decide
//! it (`DocumentBuilder::decide_glyph_text`), a glyph standing for the
//! default-ignorable characters of its text never — and writes one that
//! reads otherwise inside `/Span <</ActualText (…)>> BDC … EMC` carrying its
//! text as typed (14.9.4). Every other character is written as it was.
//!
//! # What is drawn is what was measured
//!
//! The positions written are the shaper's own advances, accumulated. They are
//! *not* recomputed from `/W`: `glyph_run` works out the `TJ` adjustment
//! between where its own pen is and where the caller put each glyph, so the
//! difference between the shaper's advance and the rounded one a reader will
//! use is absorbed exactly, glyph by glyph, rather than accumulating. That is
//! `docs/design/shaping.md`'s answer to its own third risk: *"creation writes
//! the shaper's own advances through `glyph_run`, so what was measured is what
//! is drawn"*.
//!
//! # One face, one set of plans
//!
//! A [`Run`] carries the shaper its caller made rather than the face, so a
//! caller writing many runs in one face makes each shaper with the face's
//! [`tinker_pdf_shape::Plans`], kept beside the face's bytes for the whole
//! document build: each stage's lookups are resolved and each lookup's
//! coverage indexed once for the face, not once a run
//! (`docs/design/shaping.md`, *Lookup plans and coverage indexes*).
//!
//! # A variable face at an instance
//!
//! A run is shaped at the instance it is drawn at (`docs/design/shaping.md`,
//! *The producers*). [`at_instance`] writes the static instance of a
//! variable face that `DocumentBuilder::add_cid_font_at` embeds — the same
//! bytes, the instancer being deterministic — and gives it with the
//! coordinates it was written at. A caller registers that program and makes
//! the run's shaper over it at those coordinates
//! (`tinker_pdf_shape::Shaper::with_coordinates`): the instancer copies
//! `GSUB`, `GPOS` and `GDEF` with their variation data unapplied, so at the
//! coordinates the run's feature variations select and its `VariationIndex`
//! deltas move where the face is drawn, and its advances are the instance's
//! `hmtx`. A caller that registers the variable program with
//! `add_cid_font_at` instead shapes the variable program at the same
//! coordinates, whose advances there are that `hmtx`.

use crate::colour_glyphs::ColourFace;
use crate::FontInstance;
use core::ops::Range;
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PlacedGlyph, StatedGlyphs};
use tinker_pdf_font::variation::DesignSpace;
use tinker_pdf_font::Sfnt;
#[doc(hidden)]
pub use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::bidi::{reorder, Paragraph};
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::unicode::{bidi_class, default_ignorable, BidiClass};
use tinker_pdf_shape::{ShapedGlyph, ShapedRun, Shaper};

/// One glyph of a shaped run, ready to be written.
///
/// The owned twin of [`tinker_pdf_cos::build::PlacedGlyph`], which borrows the
/// text it stands for. The borrow has to come from somewhere and a run's text
/// is assembled here, so this holds it and [`Placed::as_glyph`] lends it back.
///
/// Plumbing, hidden since a shaper is no type of the facade's:
/// [`crate::typeset`] is a string in fonts read from their files, and
/// [`crate::colour_glyphs::write_texts`] one in a colour face.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The glyph index in the face the run was shaped against.
    pub id: u16,
    /// The characters this glyph stands for, for `/ToUnicode`. Empty where
    /// another glyph of the same cluster has already claimed them.
    pub text: String,
    /// Its origin along the baseline, in text space, from the run's origin.
    pub x: f64,
    /// Its origin off the baseline — 9.4.3's `Ts`.
    pub rise: f64,
    /// Whether the shaper inserted this glyph rather than mapping it from a
    /// character (`tinker_pdf_shape::ShapedGlyph::inserted`): a dotted circle
    /// under a broken cluster's mark, or an extender a justified line's
    /// kashida inserted, drawn and standing for no text, which [`draw`]
    /// writes inside a span that says so.
    pub inserted: bool,
    /// The cluster the shaper gave the glyph
    /// (`tinker_pdf_shape::ShapedGlyph::cluster`): the byte offset, in the
    /// text the run was shaped from, of the first character it stands for —
    /// what [`draw`] gathers a typographic character's glyphs by.
    pub cluster: u32,
}

impl Placed {
    /// The borrowed form `DocumentBuilder::glyph_run` takes.
    #[must_use]
    pub fn as_glyph(&self) -> PlacedGlyph<'_> {
        PlacedGlyph {
            glyph: Glyph {
                id: self.id,
                text: &self.text,
            },
            x: self.x,
            rise: self.rise,
        }
    }
}

/// The text each glyph of one shaped run stands for, in the run's own
/// **logical** order, one entry per glyph.
///
/// The three rules in this module's header, in one place. It is one place on
/// purpose: `epub/paint.rs` draws shaped runs too, and a second copy of a rule
/// this delicate is a copy that eventually learns something the first one did
/// not — the "one extractor, not two" discipline that
/// [`crate::epub::paint::face_runs`] applies to measurement, applied to the
/// writer side.
///
/// The slices borrow `text`, which is the paragraph the run was shaped from,
/// because a cluster is a byte offset into *that* and not into the run's own
/// slice.
///
/// Plumbing, hidden since a shaper is no type of the facade's:
/// [`crate::typeset`] is a string in fonts read from their files, and
/// [`crate::colour_glyphs::write_texts`] one in a colour face.
#[doc(hidden)]
#[must_use]
pub fn cluster_texts<'a>(text: &'a str, run: &ShapedRun) -> Vec<&'a str> {
    cluster_texts_from(text, run, 0)
}

/// [`cluster_texts`], the run's first cluster taking the run's text before it
/// from `floor` on only: a run shaped with its neighbours' text either side
/// of its own, which starts at `floor`, keeps the neighbour's text to the
/// neighbour.
pub(crate) fn cluster_texts_from<'a>(text: &'a str, run: &ShapedRun, floor: usize) -> Vec<&'a str> {
    let glyphs = run.glyphs();
    let mut out = vec![""; glyphs.len()];
    let mut start = 0usize;
    while let Some(glyph) = glyphs.get(start) {
        // One cluster is the stretch of glyphs sharing its offset. It stands
        // for the text from that offset to the next *different* one — a
        // ligature's cluster is the smallest of the glyphs it replaced, so
        // `ffi` comes back whole — and one glyph of it takes that text, which
        // is what stops a decomposed `ï` from extracting as three characters.
        let end = glyphs
            .get(start..)
            .and_then(|rest| rest.iter().position(|next| next.cluster != glyph.cluster))
            .map_or(glyphs.len(), |length| start.saturating_add(length));
        // The first cluster takes what the run holds before it too: the
        // default-ignorable characters the shaper drew no glyph for there.
        let from = usize::try_from(glyph.cluster).unwrap_or(0);
        let from = if start == 0 {
            from.min(run.text().start.max(floor))
        } else {
            from
        };
        let to = glyphs.get(end).map_or(run.text().end, |next| {
            usize::try_from(next.cluster).unwrap_or(from)
        });
        // The first glyph the shaper did not insert takes it: a dotted
        // circle in front of its mark is drawn, and typed by no one. A
        // cluster of nothing but inserted glyphs gives it to its first, so
        // no text a run stands for is lost.
        let taker = (start..end)
            .find(|at| glyphs.get(*at).is_some_and(|glyph| !glyph.inserted))
            .unwrap_or(start);
        if let Some(slot) = out.get_mut(taker) {
            *slot = text.get(from..to.max(from)).unwrap_or("");
        }
        start = end.max(start.saturating_add(1));
    }
    out
}

/// The text each glyph of one shaped run stands for, and where it goes.
///
/// `text` is the paragraph the run was shaped from, because a cluster is an
/// offset into *that* and not into the run's own slice.
///
/// The run is walked in **logical** order, which is the order its clusters are
/// monotonic in and the order `/ToUnicode` needs. A right-to-left run is not
/// reversed here: reversing is per line and after breaking, and a caller that
/// has already broken hands the reversed run in.
///
/// Plumbing, hidden since a shaper is no type of the facade's:
/// [`crate::typeset`] is a string in fonts read from their files, and
/// [`crate::colour_glyphs::write_texts`] one in a colour face.
#[doc(hidden)]
#[must_use]
pub fn place(text: &str, run: &ShapedRun, size: f64) -> Vec<Placed> {
    let units = f64::from(run.units_per_em().max(1));
    let scale = |value: i32| f64::from(value) * size / units;
    let glyphs = run.glyphs();
    let texts = cluster_texts(text, run);
    let mut out = Vec::with_capacity(glyphs.len());
    let mut pen = 0.0f64;
    for (at, glyph) in glyphs.iter().enumerate() {
        out.push(Placed {
            id: glyph.glyph,
            text: texts.get(at).copied().unwrap_or("").to_string(),
            x: pen + scale(glyph.x_offset),
            rise: scale(glyph.y_offset),
            inserted: glyph.inserted,
            cluster: glyph.cluster,
        });
        pen += scale(glyph.x_advance);
    }
    out
}

/// [`place`], in the order a line draws the run: a backward run's glyphs from
/// its last cluster to its first, each from `pen` on, which is left where the
/// run ends, and added to `placed`.
///
/// A glyph's text is still worked out in logical order, because that is the
/// order clusters are monotonic in; only the drawing is reversed.
pub(crate) fn place_as_drawn(
    text: &str,
    run: &ShapedRun,
    size: f64,
    pen: &mut f64,
    placed: &mut Vec<Placed>,
) {
    let units = f64::from(run.units_per_em().max(1));
    let scale = |value: i32| f64::from(value) * size / units;
    let mut drawn: Vec<(Placed, &ShapedGlyph)> = place(text, run, size)
        .into_iter()
        .zip(run.glyphs())
        .collect();
    if !run.direction().is_forward() {
        drawn.reverse();
    }
    for (slot, glyph) in drawn {
        placed.push(Placed {
            x: *pen + scale(glyph.x_offset),
            ..slot
        });
        *pen += scale(glyph.x_advance);
    }
}

/// What to shape, against what, and where to put it.
///
/// A struct rather than six positional arguments, for the reason the fixture
/// face builder gives for the same choice: two of them are `f64`s in different
/// spaces and a caller that swapped them would still compile.
///
/// Plumbing, hidden since a shaper is no type of the facade's:
/// [`crate::typeset`] is a string in fonts read from their files, and
/// [`crate::colour_glyphs::write_texts`] one in a colour face.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    /// The resource name of a font already registered with
    /// [`DocumentBuilder::add_cid_font`].
    pub font: &'a [u8],
    /// A shaper over the same program that font was registered with — a
    /// different one would name glyph indices the embedded face does not
    /// have — made by the caller, with the face's
    /// [`tinker_pdf_shape::Plans`] where it keeps them, so the runs of one
    /// document build in one face share their plans and indexes, and at the
    /// coordinates a variable face is drawn at ([`at_instance`]).
    pub shaper: Shaper<'a>,
    /// The font size, in points: what the run is drawn at, and shaped at
    /// ([`at_size`]).
    pub size: f64,
    /// 9.4.2's text matrix, which puts the run on the page.
    pub matrix: [f64; 6],
    /// The text to shape.
    pub text: &'a str,
    /// The paragraph direction UAX #9 should resolve from.
    pub direction: BaseDirection,
    /// The colour face [`Run::font`] was registered as, through
    /// [`ColourFace::register`], or `None` for a composite font
    /// `DocumentBuilder::add_cid_font` registered.
    ///
    /// A run in a colour face is written as the face's Type 3 glyphs
    /// (`docs/design/colour-fonts.md`): every glyph it draws gets its
    /// procedure from the face first, and the run goes through
    /// `DocumentBuilder::colour_glyph_run`. The shaper is the same either
    /// way — a colour glyph's advances are its outline's (`hmtx`).
    pub colour: Option<&'a ColourFace<'a>>,
}

/// A variable face's static instance, as a document embeds it, and where it
/// was written ([`at_instance`]).
///
/// The bold of a face that has every weight in one file, for a document that is to carry no more
/// of it than that:
///
/// ```
/// use tinker_pdf::shaping::{at_instance, Instanced};
/// use tinker_pdf::{FontCoordinate, FontInstance};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let bold = FontInstance::User(vec![FontCoordinate::new(*b"wght", 700.0)]);
/// let face: Instanced = at_instance(&program, &bold).ok_or("it cannot be read")?;
/// assert!(face.coordinates.is_empty(), "this one has one weight alone, and stays as it is");
/// assert!(at_instance(b"no font", &bold).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instanced {
    /// The static instance's program: what
    /// `DocumentBuilder::add_cid_font_at` embeds at the instance, byte for
    /// byte, and what `DocumentBuilder::add_cid_font` registers to draw it.
    pub program: Vec<u8>,
    /// Its normalised coordinates in the face's design space: 2.14, one an
    /// axis in `fvar`'s order, after `avar` — what a [`Run::shaper`] over
    /// the program is made at. Empty for a face that does not vary.
    pub coordinates: Vec<i16>,
}

/// The static instance of the face `program` at `instance`, with the
/// coordinates it was written at, so a run drawn in it is shaped where it is
/// drawn (this module's *A variable face at an instance*).
///
/// `None` for bytes that are not an sfnt, a design space the variation
/// reader refuses, a named instance the face does not have, and an instance
/// the instancer refuses — where `DocumentBuilder::add_cid_font_at` refuses
/// the face. A face that does not vary is its own instance, at no
/// coordinates.
///
/// One weight of a face as a font of a document:
///
/// ```
/// # use tinker_pdf::{DocumentBuilder, FontInstance};
/// use tinker_pdf::shaping::at_instance;
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// let mut builder = DocumentBuilder::new();
/// let light = at_instance(&program, &FontInstance::Named(0));
/// assert!(light.is_none(), "this face has no named weights");
/// let face = at_instance(&program, &FontInstance::default()).ok_or("it cannot be read")?;
/// assert!(builder.add_cid_font(b"F", b"TwoColours", &face.program));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn at_instance(program: &[u8], instance: &FontInstance) -> Option<Instanced> {
    let sfnt = Sfnt::parse(program)?;
    let location = DesignSpace::read(&sfnt).ok()?.location(instance).ok()?;
    let program = tinker_pdf_font::instantiate(program, instance).ok()?;
    Some(Instanced {
        program,
        coordinates: location.coordinates().to_vec(),
    })
}

/// `shaper` at `points`, the size a run is set at: the 16.16 integer
/// [`Shaper::with_size`] takes, so a face shaped through its AAT tables is
/// tracked by its `trak` there (`docs/design/shaping.md`, *AAT shaping*,
/// *`trak`*). A size that is not a positive finite number of points a 16.16
/// integer holds sets none, and the run is not tracked. Nothing but `trak`
/// reads the size, so a face that carries none shapes as it does without it.
///
/// Plumbing, hidden since a shaper is no type of the facade's:
/// [`crate::typeset`] is a string in fonts read from their files, and
/// [`crate::colour_glyphs::write_texts`] one in a colour face.
#[doc(hidden)]
#[must_use]
pub fn at_size(shaper: Shaper<'_>, points: f64) -> Shaper<'_> {
    let fixed = (points * 65_536.0).round();
    if fixed.is_finite() && fixed >= 1.0 && fixed <= f64::from(i32::MAX) {
        // In range and whole, so the cast is exact.
        shaper.with_size(fixed as i32)
    } else {
        shaper
    }
}

/// Shapes a run and writes it as one composite-font text object, **as one
/// line in visual order** — or, for a run in a colour face, as one text
/// object of the face's Type 3 glyphs ([`Run::colour`]).
///
/// One call for a caller that has a face, a string and a content stream. The
/// run is shaped at its size ([`at_size`]), so a face shaped through its AAT
/// tables is tracked where it is drawn.
///
/// The text is one line, so UAX #9's rule L2 is applied here: the bidi runs
/// are drawn in the order L2 gives their levels and a right-to-left run's
/// glyphs from its last cluster to its first, which is what
/// `epub/paint.rs`'s `shaped_glyphs` does for a line of a book. Extraction
/// reads a line in logical order wherever its glyphs stand (ruling 14), so
/// the text comes back only from a line that is drawn right.
///
/// Returns false, having written nothing, for the reasons
/// [`DocumentBuilder::glyph_run`] returns false — and for a colour run,
/// `DocumentBuilder::colour_glyph_run` — and for text that shaped to no
/// glyphs at all.
///
/// Plumbing, hidden since a shaper is no type of the facade's:
/// [`crate::typeset`] is a string in fonts read from their files, and
/// [`crate::colour_glyphs::write_texts`] one in a colour face.
#[doc(hidden)]
pub fn write_run(builder: &mut DocumentBuilder, out: &mut Vec<u8>, run: &Run<'_>) -> bool {
    let &Run {
        font,
        shaper,
        size,
        matrix,
        text,
        direction,
        colour,
    } = run;
    let shaper = at_size(shaper, size);
    let paragraph = Paragraph::new(text, direction);
    let items = itemize(text, &paragraph);
    let levels: Vec<_> = items.iter().map(|item| item.level).collect();
    let mut placed: Vec<Placed> = Vec::new();
    // One pen across the whole line, advancing in **draw** order: L2 over the
    // runs, and a backward run's glyphs walked from the end.
    let mut pen = 0.0f64;
    for index in reorder(&levels) {
        let Some(item) = items.get(index) else {
            continue;
        };
        place_as_drawn(text, &shaper.shape(text, item), size, &mut pen, &mut placed);
    }
    if placed.is_empty() {
        return false;
    }
    if let Some(face) = colour {
        // Every glyph's procedure first, so the run names none the builder
        // lacks; a run refused for one writes nothing.
        if !face.add_glyphs(builder, font, placed.iter().map(|glyph| glyph.id)) {
            return false;
        }
    }
    let setting = match colour {
        Some(_) => Setting::Colour,
        None => Setting::Composite,
    };
    draw(builder, out, font, size, matrix, &placed, setting)
}

/// The kind of font [`draw`] draws a line in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    /// A composite font (9.7), whose codes are glyphs, each read as one text.
    Composite,
    /// A simple font text is set in (`DocumentBuilder::simple_text_font`),
    /// whose codes are glyphs drawn for a text.
    Simple,
    /// A colour face, whose codes are its glyphs' procedures
    /// (`docs/design/colour-fonts.md`).
    Colour,
}

impl Setting {
    /// What each of `placed`'s glyphs is drawn for: its own text less the
    /// default-ignorable characters it stands for, which no glyph is mapped
    /// to, and nothing for a glyph the shaper inserted.
    ///
    /// Where a character is drawn with several glyphs the first is drawn for
    /// it and the rest for nothing, but in a simple font. A code there reads
    /// as what its glyph's name stands for where no text is given, so every
    /// glyph of the character is drawn for nothing: `ç` drawn as a c and a
    /// cedilla reads as the two they are, and the span [`draw`] states them
    /// in says which letter they make.
    pub(crate) fn claims(self, placed: &[Placed]) -> Vec<String> {
        let mut claims = claims_of(placed);
        if self != Setting::Simple {
            return claims;
        }
        let mut clusters: Vec<u32> = placed
            .iter()
            .filter(|glyph| !glyph.inserted)
            .map(|glyph| glyph.cluster)
            .collect();
        crate::sort::ascending(&mut clusters);
        for (glyph, claim) in placed.iter().zip(&mut claims) {
            let first = clusters.partition_point(|cluster| *cluster < glyph.cluster);
            if clusters.get(first + 1) == Some(&glyph.cluster) {
                claim.clear();
            }
        }
        claims
    }
}

/// Writes `placed` — one line's glyphs, in drawing order — as text in `font`,
/// the kind of font `setting` says: a composite or a simple one's through
/// [`DocumentBuilder::glyph_run`], a colour face's through
/// `DocumentBuilder::colour_glyph_run`, its glyphs' procedures already added.
///
/// # A glyph the shaper inserted is drawn inside a span that states nothing
///
/// A dotted circle stands for no text, nor does an extender a justified
/// line's kashida inserted, and `/ToUnicode` cannot say so: a code it does
/// not map is one a reader may read as a character of its own choosing
/// (ISO 32000-2 9.10.2), and a code it maps — because the document also
/// draws a typed U+25CC, or a typed tatweel, in the face — reads as that
/// character. So each stretch of glyphs the shaper inserted is written
/// inside `/Span <</ActualText ()>> BDC … EMC`, a span whose replacement text
/// is empty (14.9.4), and a reader reads nothing where the circle or the
/// extender is drawn. The glyphs around it are written as before, each
/// stretch its own text object at the same matrix, so every glyph is where
/// the line put it.
///
/// # A character that reads otherwise is drawn inside a span stating it
///
/// The line is read back first as a reader will read it (this module's *A
/// cluster that reads otherwise*). A **typographic character** is a cluster
/// and the clusters after it that begin with a nonspacing mark (`Bidi_Class`
/// `NSM`), as a reader keeps a mark with its base; its text is theirs, as
/// typed. Each glyph's text is what `/ToUnicode` will give it, decided now
/// where the document's runs have not decided it
/// ([`DocumentBuilder::decide_glyph_text`]) from what it is drawn for
/// ([`Setting::claims`]). A character reads its base
/// glyphs' texts and then its marks', each in the order drawn, as a reader
/// reads them; one that reads otherwise than typed — a glyph another
/// character's text claimed, a joiner on no glyph, two marks a right-to-left
/// run draws the other way round — is written inside
/// `/Span <</ActualText (…)>> BDC … EMC` carrying its text, its inserted
/// glyphs inside with it, and characters whose glyphs the drawing
/// interleaves together in one span. Such a line is one text object, its
/// spans inside it, a stretch of inserted glyphs outside them inside a span
/// stating nothing ([`DocumentBuilder::glyph_run_stated`]): a reader asks a
/// glyph after a text object's end to continue where the last glyph
/// stopped, and a span that opens on a mark drawn over the far side of its
/// letter would otherwise begin a line of its own. A line every character
/// of which reads as typed is written as it was: one call where nothing was
/// inserted, the stretches above where something was.
///
/// Returns false, having written nothing, for the reasons the call returns
/// false, the checks made before any glyph's text is decided or any stretch
/// is written.
pub(crate) fn draw(
    builder: &mut DocumentBuilder,
    out: &mut Vec<u8>,
    font: &[u8],
    size: f64,
    matrix: [f64; 6],
    placed: &[Placed],
    setting: Setting,
) -> bool {
    let run = |builder: &mut DocumentBuilder,
               out: &mut Vec<u8>,
               glyphs: &[Placed],
               texts: &[String],
               stated: &[StatedGlyphs<'_>]| {
        let borrowed: Vec<PlacedGlyph<'_>> = glyphs
            .iter()
            .zip(texts)
            .map(|(glyph, text)| PlacedGlyph {
                glyph: Glyph { id: glyph.id, text },
                x: glyph.x,
                rise: glyph.rise,
            })
            .collect();
        if setting == Setting::Colour {
            builder.colour_glyph_run_stated(out, font, size, matrix, &borrowed, stated)
        } else {
            builder.glyph_run_stated(out, font, size, matrix, &borrowed, stated)
        }
    };
    // What the call refuses for the whole line, refused before any glyph's
    // text is decided or any stretch is written.
    let drawable = !placed.is_empty()
        && size.is_finite()
        && size > 0.0
        && matrix.iter().all(|value| value.is_finite())
        && placed
            .iter()
            .all(|glyph| glyph.x.is_finite() && glyph.rise.is_finite());
    if !drawable {
        return false;
    }
    // What each glyph is drawn for, and what a reader reads for it: its text
    // as the document's runs decide it, this one's where none has.
    let claims = setting.claims(placed);
    let mut reads: Vec<String> = Vec::with_capacity(placed.len());
    for (glyph, claim) in placed.iter().zip(&claims) {
        if glyph.inserted {
            reads.push(String::new());
            continue;
        }
        let Some(read) = builder.decide_glyph_text(font, glyph.id, claim) else {
            return false;
        };
        reads.push(read);
    }
    let Some(spans) = spans_read(placed, &reads) else {
        if !placed.iter().any(|glyph| glyph.inserted) {
            return run(builder, out, placed, &claims, &[]);
        }
        // Each stretch of inserted glyphs its own text object at the same
        // matrix, inside a span stating nothing, and each stretch of the rest
        // one as it is.
        let mut written = Vec::new();
        let mut at = 0usize;
        for stretch in placed.chunk_by(|one, next| one.inserted == next.inserted) {
            let end = at + stretch.len();
            let silent = stretch.first().is_some_and(|glyph| glyph.inserted);
            if silent {
                written.extend_from_slice(b"/Span <</ActualText ()>> BDC\n");
            }
            let Some(texts) = claims.get(at..end) else {
                return false;
            };
            if !run(builder, &mut written, stretch, texts, &[]) {
                return false;
            }
            if silent {
                written.extend_from_slice(b"EMC\n");
            }
            at = end;
        }
        out.extend_from_slice(&written);
        return true;
    };
    let stated: Vec<StatedGlyphs<'_>> = spans
        .iter()
        .map(|(glyphs, text)| StatedGlyphs {
            glyphs: glyphs.clone(),
            text,
        })
        .collect();
    run(builder, out, placed, &claims, &stated)
}

/// Each glyph's own text less the default-ignorable characters it stands
/// for, which no glyph is mapped to, and nothing for a glyph the shaper
/// inserted: what [`draw`] draws it with in a composite font.
fn claims_of(placed: &[Placed]) -> Vec<String> {
    placed
        .iter()
        .map(|glyph| {
            if glyph.inserted {
                String::new()
            } else {
                glyph
                    .text
                    .chars()
                    .filter(|c| !default_ignorable(*c))
                    .collect()
            }
        })
        .collect()
}

/// The spans [`draw`] writes a line's glyphs in, each glyph read back as
/// `reads` says: `None` where every character reads as typed, and otherwise
/// each span's glyphs and the text it states — a character that reads
/// otherwise its text, a stretch of inserted glyphs outside one nothing.
pub(crate) fn spans_read(
    placed: &[Placed],
    reads: &[String],
) -> Option<Vec<(Range<usize>, String)>> {
    let characters = Characters::of(placed, reads);
    if (0..placed.len()).all(|at| characters.stated(at).is_none()) {
        return None;
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Plain,
        Silent,
        Stated(usize),
    }
    let kind = |at: usize| match characters.stated(at) {
        Some(group) => Kind::Stated(group),
        None if placed.get(at).is_some_and(|glyph| glyph.inserted) => Kind::Silent,
        None => Kind::Plain,
    };
    let mut spans = Vec::new();
    let mut at = 0usize;
    while at < placed.len() {
        let this = kind(at);
        let mut end = at + 1;
        while end < placed.len() && kind(end) == this {
            end += 1;
        }
        match this {
            Kind::Plain => {}
            Kind::Silent => spans.push((at..end, String::new())),
            Kind::Stated(group) => spans.push((at..end, characters.text(group).to_owned())),
        }
        at = end;
    }
    Some(spans)
}

/// A line's glyphs as a reader of the page reads them back, where each is
/// the first drawing of its glyph ([`DocumentBuilder::decide_glyph_text`]):
/// each glyph's text, and the spans [`draw`] writes it in, by the glyphs
/// each holds — a stretch of inserted glyphs in a line no character of
/// which reads otherwise among them, stating nothing.
#[cfg(feature = "html")]
pub(crate) fn read_back(placed: &[Placed]) -> (Vec<String>, Vec<(Range<usize>, String)>) {
    let claims = claims_of(placed);
    let spans = spans_stated(placed, &claims);
    (claims, spans)
}

/// [`spans_read`]'s spans, or, for a line every character of which reads as
/// typed, one that states nothing around each stretch of inserted glyphs.
pub(crate) fn spans_stated(placed: &[Placed], reads: &[String]) -> Vec<(Range<usize>, String)> {
    spans_read(placed, reads).unwrap_or_else(|| {
        let mut silent = Vec::new();
        let mut at = 0usize;
        for stretch in placed.chunk_by(|one, next| one.inserted == next.inserted) {
            let end = at + stretch.len();
            if stretch.first().is_some_and(|glyph| glyph.inserted) {
                silent.push((at..end, String::new()));
            }
            at = end;
        }
        silent
    })
}

/// One line's glyphs as a reader reads them back ([`draw`]): each glyph's
/// typographic character, and the characters that read otherwise than typed,
/// gathered where the drawing interleaves them.
struct Characters {
    /// Each glyph's group of characters that read otherwise, by its place in
    /// the line, `None` for a glyph of a character that reads as typed.
    group_of: Vec<Option<usize>>,
    /// Each group's text: its characters' texts, as typed, in logical order.
    texts: Vec<String>,
}

impl Characters {
    /// `placed`'s characters, each glyph read as `reads` says.
    fn of(placed: &[Placed], reads: &[String]) -> Characters {
        let is_mark = |text: &str| {
            text.chars()
                .next()
                .is_some_and(|c| bidi_class(c) == BidiClass::NSM)
        };
        // The glyphs in logical order: by cluster, and within a cluster as
        // drawn, one glyph of it carrying the cluster's text.
        let mut order: Vec<usize> = (0..placed.len()).collect();
        crate::sort::by_key(&mut order, |&at| {
            (placed.get(at).map_or(u32::MAX, |glyph| glyph.cluster), at)
        });
        // Each glyph's character, and each character's text as typed: a
        // cluster whose text begins with a nonspacing mark rides on the
        // character before it.
        let mut character_of = vec![0usize; placed.len()];
        let mut typed: Vec<String> = Vec::new();
        let mut at = 0usize;
        while let Some(&first) = order.get(at) {
            let cluster = placed.get(first).map_or(u32::MAX, |glyph| glyph.cluster);
            let mut end = at;
            let mut text = String::new();
            while let Some(&glyph) = order.get(end) {
                match placed.get(glyph) {
                    Some(this) if this.cluster == cluster => text.push_str(&this.text),
                    _ => break,
                }
                end += 1;
            }
            let rides = text.is_empty() || is_mark(&text);
            if !rides || typed.is_empty() {
                typed.push(String::new());
            }
            let character = typed.len() - 1;
            if let Some(slot) = typed.last_mut() {
                slot.push_str(&text);
            }
            for &glyph in order.get(at..end).unwrap_or_default() {
                if let Some(slot) = character_of.get_mut(glyph) {
                    *slot = character;
                }
            }
            at = end.max(at + 1);
        }
        // What each character reads: its base glyphs' texts, then its marks',
        // each in the order drawn.
        let mut bases = vec![String::new(); typed.len()];
        let mut marks = vec![String::new(); typed.len()];
        for (glyph, read) in reads.iter().enumerate() {
            let Some(&character) = character_of.get(glyph) else {
                continue;
            };
            let into = if is_mark(read) {
                &mut marks
            } else {
                &mut bases
            };
            if let Some(slot) = into.get_mut(character) {
                slot.push_str(read);
            }
        }
        let otherwise: Vec<bool> = typed
            .iter()
            .zip(bases.iter().zip(&marks))
            .map(|(typed, (base, mark))| {
                typed.len() != base.len() + mark.len()
                    || !typed.starts_with(base.as_str())
                    || !typed.ends_with(mark.as_str())
            })
            .collect();
        // Each character's stretch of the drawing, and the characters whose
        // stretches overlap gathered into one group, read otherwise where any
        // of them does.
        let mut extent = vec![(usize::MAX, 0usize); typed.len()];
        for (glyph, &character) in character_of.iter().enumerate() {
            if let Some((lo, hi)) = extent.get_mut(character) {
                *lo = (*lo).min(glyph);
                *hi = (*hi).max(glyph);
            }
        }
        let mut by_start: Vec<usize> = (0..typed.len()).collect();
        crate::sort::by_key(&mut by_start, |&character| {
            (extent.get(character).map_or(usize::MAX, |e| e.0), character)
        });
        let mut group_of_character = vec![0usize; typed.len()];
        let mut groups: Vec<(usize, bool, Vec<usize>)> = Vec::new();
        for character in by_start {
            let Some(&(lo, hi)) = extent.get(character) else {
                continue;
            };
            let reads_otherwise = otherwise.get(character).copied().unwrap_or(false);
            match groups.last_mut() {
                Some((end, any, members)) if lo <= *end => {
                    *end = (*end).max(hi);
                    *any |= reads_otherwise;
                    members.push(character);
                }
                _ => groups.push((hi, reads_otherwise, vec![character])),
            }
            if let Some(slot) = group_of_character.get_mut(character) {
                *slot = groups.len() - 1;
            }
        }
        let texts: Vec<String> = groups
            .iter_mut()
            .map(|(_, _, members)| {
                crate::sort::ascending(members);
                members
                    .iter()
                    .filter_map(|character| typed.get(*character))
                    .map(String::as_str)
                    .collect()
            })
            .collect();
        let group_of = character_of
            .iter()
            .map(|character| {
                let group = *group_of_character.get(*character)?;
                groups.get(group)?.1.then_some(group)
            })
            .collect();
        Characters { group_of, texts }
    }

    /// The group of characters that read otherwise the glyph at `at` belongs
    /// to, if it does.
    fn stated(&self, at: usize) -> Option<usize> {
        self.group_of.get(at).copied().flatten()
    }

    /// A group's text, as typed.
    fn text(&self, group: usize) -> &str {
        self.texts.get(group).map_or("", String::as_str)
    }
}

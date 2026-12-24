//! Characters read back from the outlines of glyphs
//! (`docs/design/glyph-matching.md`).
//!
//! A [`KnownGlyphs`] is an index of glyphs whose characters are known, found
//! by their outlines in `tinker_pdf_font::outline_match`'s normal form. A
//! [`KnownFace`] — a caller's [`crate::FontMetrics`], or a face this build
//! carries — keeps one over the characters its `cmap` or its glyph names give
//! it, built by the first look-up and shared by every one after, from any
//! thread. It holds each drawing's sketch and where its outline is read
//! again, never the outline, so a face of ideographs is a few megabytes and a
//! look-up reads the few outlines whose sketches are near. [`OwnGlyphs`] is
//! the index of the fonts of a document that map their codes, and keeps their
//! outlines, so that no look-up in it reads a font again.
//!
//! An [`OutlineMatching`] is what the glyphs of one document are looked up
//! among and what each was found to be, and a [`Lookups`] what one reading of
//! a page looks up there.

use std::cell::{Cell, OnceCell};
use std::collections::btree_map::{BTreeMap, Entry};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use tinker_pdf_content::OutlineMatch;
use tinker_pdf_cos::{AuthLevel, CosDocument, ObjRef, ReadSince};
use tinker_pdf_crypto::sha2::sha256;
use tinker_pdf_font::outline_match::{nearest, FormMatch, FormSketch, GlyphForm, TOLERANCE};
use tinker_pdf_font::{glyf, Cff, Cff2, Outline, Segment, Sfnt, Type1};
use tinker_pdf_shape::unicode::{default_ignorable, script, Script};

use crate::font_metrics::{in_standard_latin, FontMetrics};
use crate::resources::scale;

/// The steps building one index may take, one look-up, and all the look-ups
/// of one reading of a page before it starts no more, counted as their
/// readings count them (`docs/design/glyph-matching.md`, "What it costs"). A
/// face of 65 535 ideographs, the most an sfnt holds, is indexed whole within
/// it.
pub(crate) const MAX_MATCH_STEPS: u64 = 1 << 27;

/// What a glyph costs besides what its readings count: finding it, and
/// writing down what it stands for.
pub(crate) const GLYPH_STEPS: u64 = 16;

/// The most segments the outlines a document's own index keeps have between
/// them, of some fourteen bytes each.
const MAX_KEPT_SEGMENTS: usize = 1 << 21;

/// The most answers one [`Answers`] keeps.
const MAX_KEPT_ANSWERS: usize = 1 << 16;

const TAG_GLYF: u32 = u32::from_be_bytes(*b"glyf");
const TAG_CFF: u32 = u32::from_be_bytes(*b"CFF ");
const TAG_CFF2: u32 = u32::from_be_bytes(*b"CFF2");

/// A glyph's outline in ems, where it has one, and the steps reading it took.
pub(crate) type Read = (Option<Outline>, u64);

/// What a search may take, and what it has left of that.
#[derive(Debug)]
pub(crate) struct Steps {
    most: u64,
    left: Cell<u64>,
}

impl Steps {
    /// A search that may take `most`.
    pub(crate) fn most(most: u64) -> Steps {
        Steps {
            most,
            left: Cell::new(most),
        }
    }

    /// Takes `steps`, or what is left where that is fewer.
    pub(crate) fn take(&self, steps: u64) {
        self.left.set(self.left.get().saturating_sub(steps));
    }

    /// Whether none are left, the search then having stopped short.
    pub(crate) fn spent(&self) -> bool {
        self.left.get() == 0
    }

    /// How many it has taken.
    fn taken(&self) -> u64 {
        self.most - self.left.get()
    }
}

/// A font program, read for its glyphs' outlines.
pub(crate) enum FaceOutlines<'p> {
    /// An sfnt's `glyf` table.
    Glyf(Box<Sfnt<'p>>),
    /// A CFF program, bare or an sfnt's `CFF ` table.
    Cff(Box<Cff<'p>>),
    /// An sfnt's `CFF2` table, read at its default instance, and the sfnt,
    /// whose `cmap` alone says which of its glyphs is which.
    Cff2 {
        sfnt: Box<Sfnt<'p>>,
        cff2: Box<Cff2<'p>>,
    },
    /// A Type 1 program.
    Type1(&'p Type1<'static>),
}

impl<'p> FaceOutlines<'p> {
    /// The outlines of an sfnt, from the table a render draws them from, and
    /// the steps reading a `CFF ` or a `CFF2` table took; `None` where it has
    /// none of the three.
    pub(crate) fn of_sfnt(sfnt: Sfnt<'p>) -> Option<(FaceOutlines<'p>, u64)> {
        if sfnt.table(TAG_GLYF).is_some() {
            return Some((FaceOutlines::Glyf(Box::new(sfnt)), 0));
        }
        if let Some((Some(cff), steps)) = sfnt.table(TAG_CFF).map(Cff::parse_counted) {
            return Some((FaceOutlines::Cff(Box::new(cff)), steps));
        }
        let cff2 = Cff2::parse(sfnt.table(TAG_CFF2)?).ok()?;
        let steps = cff2.glyph_count() as u64;
        let face = FaceOutlines::Cff2 {
            sfnt: Box::new(sfnt),
            cff2: Box::new(cff2),
        };
        Some((face, steps))
    }

    /// `glyph`'s outline in ems, as a render draws it, and the steps reading
    /// it took; an outline of no segment for a glyph that draws nothing, and
    /// none for one the program does not hold.
    pub(crate) fn read(&self, glyph: u16) -> Read {
        let ((outline, steps), factor) = match self {
            FaceOutlines::Glyf(sfnt) => (
                glyf::outline_counted(sfnt, glyph),
                1.0 / f64::from(sfnt.units_per_em.max(1)),
            ),
            FaceOutlines::Cff(cff) => (cff.outline_counted(glyph), cff.font_matrix_for(glyph)[0]),
            FaceOutlines::Cff2 { cff2, .. } => {
                let (outline, steps) = cff2.outline_counted(glyph);
                ((outline.ok(), steps), cff2.font_matrix()[0])
            }
            FaceOutlines::Type1(type1) => (type1.outline_counted(glyph), type1.font_matrix[0]),
        };
        (outline.map(|outline| scale(&outline, factor)), steps)
    }

    /// Whether `glyph`, whose outline is `outline`, is blank: one the program
    /// holds, and which draws nothing.
    pub(crate) fn blank(&self, glyph: u16, outline: &Outline) -> bool {
        // `glyf` gives as empty an outline for a glyph past its end, or whose
        // data does not read, as for a blank one; the glyph's points tell
        // them apart, neither of the two having any to read.
        !draws(outline)
            && match self {
                FaceOutlines::Glyf(sfnt) => glyf::points(sfnt, glyph).is_some(),
                _ => true,
            }
    }
}

/// Whether filling `outline` draws anything: it has some width and some
/// height.
pub(crate) fn draws(outline: &Outline) -> bool {
    outline
        .bounds()
        .is_some_and(|(x0, y0, x1, y1)| x0 < x1 && y0 < y1)
}

/// Glyphs whose characters are known, found by their outlines. `A` is where
/// an outline is read again: a face's glyph, or its place among those kept.
pub(crate) struct KnownGlyphs<A> {
    /// Each drawing once, by its place among the boxes.
    drawings: BTreeMap<Place, Vec<Known<A>>>,
    /// Whether every glyph was read, no bound met first.
    whole: bool,
}

/// A form's box, its width, its lowest `y` and its highest, each rounded to a
/// hundredth of an em. Two forms within the tolerance of each other are at
/// most one apart in each.
type Place = [i32; 3];

/// A drawing whose text is known.
struct Known<A> {
    sketch: FormSketch,
    at: A,
    text: Arc<str>,
}

/// [`KnownGlyphs`] as they are read, within the steps an index may take. Two
/// glyphs drawn from the same points are one drawing, which stands for the
/// likelier text of the two ([`likelihood`]), so a document of many subsets
/// of one face costs its look-ups no more than one of them.
struct Gathering<A> {
    by_points: BTreeMap<[u8; 32], Known<A>>,
    steps: Steps,
    /// Whether everything asked for was read.
    whole: bool,
}

impl<A: Copy> Gathering<A> {
    /// Nothing read yet, and `most` steps to read within.
    fn within(most: u64) -> Gathering<A> {
        Gathering {
            by_points: BTreeMap::new(),
            steps: Steps::most(most),
            whole: true,
        }
    }

    /// Whether the steps are spent, before something more is read: the index
    /// is then not whole.
    fn stopped(&mut self) -> bool {
        self.whole &= !self.steps.spent();
        self.steps.spent()
    }

    /// Reads a glyph that stands for `text`, its outline as it was read, and
    /// `keep` saying where that is read again, or that there is no more room
    /// for one. A glyph that draws nothing, or has no form, is left out.
    fn glyph(
        &mut self,
        (outline, taken): Read,
        text: Arc<str>,
        keep: impl FnOnce(&Outline) -> Option<A>,
    ) {
        self.steps.take(taken.saturating_add(GLYPH_STEPS));
        let Some(outline) = outline.filter(|outline| !outline.is_empty()) else {
            return;
        };
        match self.by_points.entry(points(&outline)) {
            Entry::Occupied(mut known) => {
                let known = known.get_mut();
                if likelihood(&text) < likelihood(&known.text) {
                    known.text = text;
                }
            }
            Entry::Vacant(place) => {
                let (form, taken) = GlyphForm::of_counted(&outline, 1.0);
                self.steps.take(taken);
                if let Some(form) = form {
                    let sketch = *form.sketch();
                    match keep(&outline) {
                        Some(at) => {
                            place.insert(Known { sketch, at, text });
                        }
                        None => self.whole = false,
                    }
                }
            }
        }
    }

    /// The index of what was read.
    fn finish(self) -> KnownGlyphs<A> {
        let mut drawings: BTreeMap<Place, Vec<Known<A>>> = BTreeMap::new();
        for known in self.by_points.into_values() {
            let sketch = &known.sketch;
            let place = [sketch.width(), sketch.bottom(), sketch.top()].map(hundredths);
            drawings.entry(place).or_default().push(known);
        }
        KnownGlyphs {
            drawings,
            whole: self.whole,
        }
    }
}

impl<A: Copy> KnownGlyphs<A> {
    /// Reads `glyphs`, each where `read` reads its outline and what it stands
    /// for, within `most` steps.
    pub(crate) fn of(
        glyphs: impl IntoIterator<Item = (A, Arc<str>)>,
        read: &dyn Fn(A) -> Read,
        most: u64,
    ) -> KnownGlyphs<A> {
        let mut gathering = Gathering::within(most);
        for (at, text) in glyphs {
            if gathering.stopped() {
                break;
            }
            gathering.glyph(read(at), text, |_| Some(at));
        }
        gathering.finish()
    }

    /// Whether every glyph was read, no bound met first.
    pub(crate) fn whole(&self) -> bool {
        self.whole
    }

    /// What `form` is among the glyphs known here: what the nearest within
    /// the tolerance stands for, where every one within it stands for the
    /// same, each for the likeliest text of the drawings that are one glyph
    /// with it. `None` where `steps` ran out first, `read` reading a glyph
    /// again.
    pub(crate) fn look_up(
        &self,
        form: &GlyphForm,
        read: &dyn Fn(A) -> Read,
        steps: &Steps,
    ) -> Option<FormMatch<Arc<str>>> {
        let found = nearest(self.near(form.sketch(), steps).filter_map(|known| {
            let (known_form, apart) = known.compared(form, read, steps)?;
            Some((apart, self.stands_for(known, &known_form, read, steps)))
        }));
        (!steps.spent()).then_some(found)
    }

    /// The likeliest text of `known`, whose form is `form`, and of the
    /// drawings that are one glyph with it: one picture a face draws twice, a
    /// few of its units apart, under two characters.
    fn stands_for(
        &self,
        known: &Known<A>,
        form: &GlyphForm,
        read: &dyn Fn(A) -> Read,
        steps: &Steps,
    ) -> Arc<str> {
        let mut text = &known.text;
        for other in self.near(form.sketch(), steps) {
            let likelier = likelihood(&other.text) < likelihood(text);
            if likelier && other.compared(form, read, steps).is_some() {
                text = &other.text;
            }
        }
        Arc::clone(text)
    }

    /// The drawings whose sketches could be of one glyph with `sketch`'s
    /// form, a step taken for each looked at, and none past the last step.
    fn near<'k>(
        &'k self,
        sketch: &'k FormSketch,
        steps: &'k Steps,
    ) -> impl Iterator<Item = &'k Known<A>> + 'k {
        let [width, bottom, top] = [sketch.width(), sketch.bottom(), sketch.top()]
            .map(|side| hundredths(side - TOLERANCE)..=hundredths(side + TOLERANCE));
        width
            .flat_map(move |width| {
                let top = top.clone();
                bottom
                    .clone()
                    .flat_map(move |bottom| top.clone().map(move |top| [width, bottom, top]))
            })
            .filter_map(|place| self.drawings.get(&place))
            .flatten()
            .take_while(|_| {
                steps.take(1);
                !steps.spent()
            })
            .filter(|known| known.sketch.may_be(sketch))
    }
}

impl<A: Copy> Known<A> {
    /// This drawing's form and how far it is from `form`, where the two are
    /// one glyph.
    fn compared(
        &self,
        form: &GlyphForm,
        read: &dyn Fn(A) -> Read,
        steps: &Steps,
    ) -> Option<(GlyphForm, f64)> {
        if steps.spent() {
            return None;
        }
        let (outline, taken) = read(self.at);
        steps.take(taken.saturating_add(GLYPH_STEPS));
        let (known, taken) = GlyphForm::of_counted(&outline?, 1.0);
        steps.take(taken);
        let known = known?;
        let (apart, taken) = known.distance_counted(form);
        steps.take(taken);
        Some((known, apart?))
    }
}

/// `ems` rounded to a hundredth of an em, and counted in them.
fn hundredths(ems: f64) -> i32 {
    (ems * 100.0).round() as i32
}

/// A digest of the points `outline` is drawn from, in the order it draws
/// them, along the line from the first and up from the baseline, each rounded
/// to 2⁻²⁰ of an em, far within the tolerance: one face's glyph in two of its
/// subsets has one, and so has a glyph a face draws alike under two
/// characters.
fn points(outline: &Outline) -> [u8; 32] {
    let mut bytes = Vec::with_capacity(outline.segments.len() * 17);
    let mut first = None;
    let mut point = |bytes: &mut Vec<u8>, x: f64, y: f64| {
        let first = *first.get_or_insert(x);
        for value in [x - first, y] {
            let rounded = (value * f64::from(1u32 << 20)).round() as i64;
            bytes.extend_from_slice(&rounded.to_le_bytes());
        }
    };
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                bytes.push(b'm');
                point(&mut bytes, x, y);
            }
            Segment::LineTo { x, y } => {
                bytes.push(b'l');
                point(&mut bytes, x, y);
            }
            Segment::QuadTo { cx, cy, x, y } => {
                bytes.push(b'q');
                point(&mut bytes, cx, cy);
                point(&mut bytes, x, y);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                bytes.push(b'c');
                point(&mut bytes, c1x, c1y);
                point(&mut bytes, c2x, c2y);
                point(&mut bytes, x, y);
            }
            Segment::Close => bytes.push(b'z'),
        }
    }
    sha256(&bytes)
}

/// Whether a glyph that draws something may be read as `c`: neither white
/// space, a control nor a default-ignorable character, which draw nothing;
/// nor a private-use or unassigned one or U+FFFD, which say nothing.
fn may_stand_for(c: char) -> bool {
    !(c.is_whitespace()
        || c.is_control()
        || default_ignorable(c)
        || script(c) == Script::Unknown
        || c == char::REPLACEMENT_CHARACTER)
}

/// Where `text` comes among the texts one drawing stands for, the likeliest
/// least (`docs/design/glyph-matching.md`, "What a known glyph stands for"):
/// Annex D.2's Latin characters, then the Greek and the Cyrillic alphabets,
/// then any other, and last what is notation or a part of characters — the
/// click letters, the combining marks, the hyphenation point, the angle
/// brackets normalisation replaces, the CJK radicals and strokes. Of two
/// alike in that, the lower.
fn likelihood(text: &str) -> (u8, &str) {
    let of = |c: char| match c {
        c if in_standard_latin(c) => 0,
        '\u{386}'..='\u{3CE}' | '\u{400}'..='\u{45F}' => 1,
        '\u{1C0}'..='\u{1C3}'
        | '\u{300}'..='\u{36F}'
        | '\u{2027}'
        | '\u{2329}'..='\u{232A}'
        | '\u{2E80}'..='\u{2FDF}'
        | '\u{31C0}'..='\u{31EF}' => 3,
        _ => 2,
    };
    (text.chars().map(of).max().unwrap_or(2), text)
}

/// The most bytes of text a glyph is known by: a ligature of a phrase, and
/// more than any other glyph stands for. A longer one is no glyph's.
const MAX_GLYPH_TEXT: usize = 256;

/// What each glyph of a font stands for, the likeliest of the texts it is
/// given ([`likelihood`]) that a glyph may be read as ([`may_stand_for`]).
#[derive(Default)]
pub(crate) struct Texts(BTreeMap<u16, Arc<str>>);

impl Texts {
    /// Gives `glyph` a text.
    pub(crate) fn give(&mut self, glyph: u16, text: &str) {
        let may = !text.is_empty() && text.len() <= MAX_GLYPH_TEXT;
        if !may || !text.chars().all(may_stand_for) {
            return;
        }
        match self.0.entry(glyph) {
            Entry::Vacant(place) => {
                place.insert(Arc::from(text));
            }
            Entry::Occupied(mut known) => {
                if likelihood(text) < likelihood(known.get()) {
                    known.insert(Arc::from(text));
                }
            }
        }
    }
}

impl IntoIterator for Texts {
    type Item = (u16, Arc<str>);
    type IntoIter = std::collections::btree_map::IntoIter<u16, Arc<str>>;

    /// Each glyph that stands for something, ascending.
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// A face whose glyphs' characters are known: a caller's, or one this build
/// carries.
pub(crate) trait KnownFace: Sync {
    /// Every character the face gives a glyph, ascending, and the glyph; none
    /// for a face whose codes are its own rather than characters'.
    fn characters(&self) -> Vec<(char, u16)>;

    /// The face's program, read for its outlines, or `None` where it draws
    /// none.
    fn outlines(&self) -> Option<FaceOutlines<'_>>;

    /// Where the face's index is kept.
    fn index(&self) -> &FaceIndex;
}

/// A [`KnownFace`]'s index, read by the first look-up in it, once however
/// many ask.
pub(crate) struct FaceIndex {
    glyphs: OnceLock<KnownGlyphs<u16>>,
    /// How many times it was read.
    #[cfg(test)]
    built: AtomicUsize,
}

impl FaceIndex {
    /// An index not yet read.
    pub(crate) const fn new() -> FaceIndex {
        FaceIndex {
            glyphs: OnceLock::new(),
            #[cfg(test)]
            built: AtomicUsize::new(0),
        }
    }

    #[cfg(test)]
    pub(crate) fn built(&self) -> usize {
        self.built.load(Ordering::Relaxed)
    }
}

/// What `form` is among `face`'s glyphs ([`KnownGlyphs::look_up`]), each
/// standing for the likeliest character the face gives it to that a glyph may
/// be read as; and whether the face's every glyph was looked among, no bound
/// met as its index was read. `None` where `steps` ran out first.
pub(crate) fn look_up_in(
    face: &dyn KnownFace,
    form: &GlyphForm,
    steps: &Steps,
) -> Option<(FormMatch<Arc<str>>, bool)> {
    let program = OnceCell::new();
    let read = |glyph| match program.get_or_init(|| face.outlines()) {
        Some(outlines) => outlines.read(glyph),
        None => (None, 0),
    };
    let index = face.index();
    let known = index.glyphs.get_or_init(|| {
        #[cfg(test)]
        index.built.fetch_add(1, Ordering::Relaxed);
        let mut texts = Texts::default();
        for (c, glyph) in face.characters() {
            texts.give(glyph, c.encode_utf8(&mut [0; 4]));
        }
        KnownGlyphs::of(texts, &read, MAX_MATCH_STEPS)
    });
    Some((known.look_up(form, &read, steps)?, known.whole()))
}

/// Outlines kept close together, each by its place: its operators, a byte
/// each, and the coordinates of their points as single-precision numbers,
/// which is far within the tolerance of what a font wrote.
#[derive(Default)]
struct KeptOutlines {
    operators: Vec<u8>,
    coordinates: Vec<f32>,
    /// Where each outline's operators and coordinates start.
    starts: Vec<(usize, usize)>,
}

impl KeptOutlines {
    /// Keeps `outline`, and says where; `None` where those kept would have
    /// more than [`MAX_KEPT_SEGMENTS`] segments.
    fn keep(&mut self, outline: &Outline) -> Option<u32> {
        if self.operators.len() + outline.segments.len() > MAX_KEPT_SEGMENTS {
            return None;
        }
        let at = u32::try_from(self.starts.len()).ok()?;
        self.starts
            .push((self.operators.len(), self.coordinates.len()));
        let mut keep = |operator: u8, points: &[f64]| {
            self.operators.push(operator);
            self.coordinates
                .extend(points.iter().map(|value| *value as f32));
        };
        for segment in &outline.segments {
            match *segment {
                Segment::MoveTo { x, y } => keep(b'm', &[x, y]),
                Segment::LineTo { x, y } => keep(b'l', &[x, y]),
                Segment::QuadTo { cx, cy, x, y } => keep(b'q', &[cx, cy, x, y]),
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => keep(b'c', &[c1x, c1y, c2x, c2y, x, y]),
                Segment::Close => keep(b'z', &[]),
            }
        }
        Some(at)
    }

    /// The outline kept at `at`, and a step for each of its segments.
    fn read(&self, at: u32) -> Read {
        let place = |at: usize| self.starts.get(at).copied();
        let Some((operator, coordinate)) = place(at as usize) else {
            return (None, 0);
        };
        let end = place(at as usize + 1).map_or(self.operators.len(), |(end, _)| end);
        let mut coordinates = self
            .coordinates
            .get(coordinate..)
            .unwrap_or(&[])
            .iter()
            .map(|value| f64::from(*value));
        let mut next = || coordinates.next().unwrap_or(0.0);
        let operators = self.operators.get(operator..end).unwrap_or(&[]);
        let segments: Vec<Segment> = operators
            .iter()
            .map(|operator| match operator {
                b'm' => Segment::MoveTo {
                    x: next(),
                    y: next(),
                },
                b'l' => Segment::LineTo {
                    x: next(),
                    y: next(),
                },
                b'q' => Segment::QuadTo {
                    cx: next(),
                    cy: next(),
                    x: next(),
                    y: next(),
                },
                b'c' => Segment::CurveTo {
                    c1x: next(),
                    c1y: next(),
                    c2x: next(),
                    c2y: next(),
                    x: next(),
                    y: next(),
                },
                _ => Segment::Close,
            })
            .collect();
        let steps = segments.len() as u64;
        (Some(Outline { segments }), steps)
    }
}

/// The glyphs of a document's own fonts, each standing for the text the
/// document states for the codes that draw it.
pub(crate) struct OwnGlyphs {
    glyphs: KnownGlyphs<u32>,
    outlines: KeptOutlines,
}

impl OwnGlyphs {
    /// What `form` is among them, and whether every one was looked among, as
    /// [`look_up_in`] answers for a face.
    fn look_up(&self, form: &GlyphForm, steps: &Steps) -> Option<(FormMatch<Arc<str>>, bool)> {
        let found = self
            .glyphs
            .look_up(form, &|at| self.outlines.read(at), steps)?;
        Some((found, self.glyphs.whole()))
    }
}

/// [`OwnGlyphs`] as a document's fonts are read for them, within
/// [`MAX_MATCH_STEPS`].
pub(crate) struct OwnGathering {
    glyphs: Gathering<u32>,
    outlines: KeptOutlines,
}

impl OwnGathering {
    /// No font read yet; `whole` is whether every font of the document will
    /// be offered.
    pub(crate) fn new(whole: bool) -> OwnGathering {
        let mut glyphs = Gathering::within(MAX_MATCH_STEPS);
        glyphs.whole = whole;
        OwnGathering {
            glyphs,
            outlines: KeptOutlines::default(),
        }
    }

    /// Takes `steps` of what the reading may take.
    pub(crate) fn take(&self, steps: u64) {
        self.glyphs.steps.take(steps);
    }

    /// The steps the reading has taken.
    #[cfg(test)]
    pub(crate) fn taken(&self) -> u64 {
        self.glyphs.steps.taken()
    }

    /// Whether to read no more: [`Gathering::stopped`].
    pub(crate) fn stopped(&mut self) -> bool {
        self.glyphs.stopped()
    }

    /// Reads a glyph that stands for `text`, its outline as it was read.
    pub(crate) fn glyph(&mut self, read: Read, text: Arc<str>) {
        let outlines = &mut self.outlines;
        self.glyphs
            .glyph(read, text, |outline| outlines.keep(outline));
    }

    /// The index of what was read.
    pub(crate) fn finish(self) -> OwnGlyphs {
        OwnGlyphs {
            glyphs: self.glyphs.finish(),
            outlines: self.outlines,
        }
    }
}

/// What a glyph's outline was found to be, and the text it stands for where
/// it was matched; `None` where no known glyph is it.
pub(crate) type Answer = Option<(OutlineMatch, Arc<str>)>;

/// The answer of a search that met a bound.
fn capped() -> Answer {
    Some((OutlineMatch::Capped, Arc::from("")))
}

/// Answers kept by what was asked, the first [`MAX_KEPT_ANSWERS`] of them:
/// past those, what was asked is looked up again by each that asks.
pub(crate) struct Answers<K, V = Answer>(Mutex<BTreeMap<K, V>>);

impl<K, V> Default for Answers<K, V> {
    fn default() -> Self {
        Answers(Mutex::new(BTreeMap::new()))
    }
}

impl<K: Ord, V: Clone> Answers<K, V> {
    fn get(&self, asked: &K) -> Option<V> {
        self.locked().get(asked).cloned()
    }

    fn keep(&self, asked: K, answer: V) {
        let mut kept = self.locked();
        if kept.len() < MAX_KEPT_ANSWERS {
            kept.insert(asked, answer);
        }
    }

    /// Nothing panics holding the lock, and no look-up runs under it.
    fn locked(&self) -> MutexGuard<'_, BTreeMap<K, V>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A font object of a document and a code of the font's.
type Coded = (ObjRef, u32);

/// What the glyphs of one document are looked up among, and what each was
/// found to be: shared by every clone of the document and every page of it.
#[derive(Default)]
pub(crate) struct OutlineMatching {
    /// The caller's faces, in the order given.
    faces: Vec<FontMetrics>,
    /// The document's own fonts, once a look-up has read them, all of their
    /// bytes here.
    own: Arc<Mutex<Option<Arc<OwnGlyphs>>>>,
    /// What each glyph of a font object was found to be, and the steps that
    /// took.
    answers: Answers<Coded, (Answer, u64)>,
}

impl OutlineMatching {
    /// The same document's, its glyphs looked up among `faces` and not the
    /// faces they were.
    pub(crate) fn among(&self, faces: Vec<FontMetrics>) -> OutlineMatching {
        OutlineMatching {
            faces,
            own: Arc::clone(&self.own),
            answers: Answers::default(),
        }
    }

    /// Another document's, among the same faces of the caller's.
    pub(crate) fn of_another(&self) -> OutlineMatching {
        OutlineMatching {
            faces: self.faces.clone(),
            ..OutlineMatching::default()
        }
    }

    /// The glyphs of the document's own fonts: what another reading of it read
    /// them as, or what `own` reads, which any that comes meanwhile waits for.
    /// `read` is what this one has read of the document, and what it lacked some
    /// of is kept for no other.
    fn own(&self, read: &ReadSince, own: impl FnOnce() -> OwnGlyphs) -> Arc<OwnGlyphs> {
        let mut kept = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(own) = &*kept {
            return Arc::clone(own);
        }
        let own = Arc::new(own());
        if read.is_whole() {
            *kept = Some(Arc::clone(&own));
        }
        own
    }

    /// What `form` is among the known glyphs, the first of these that draws
    /// it saying: the document's `own`; the caller's faces; and those this build
    /// carries for a font of `collection` ([`carried`]). `None` where none
    /// does, and [`capped`] where `steps` ran out, or where one of them was not
    /// read whole and so may have held it.
    fn look_up(
        &self,
        own: &OwnGlyphs,
        form: &GlyphForm,
        collection: Option<(&str, &str)>,
        steps: &Steps,
    ) -> Answer {
        let own = own.look_up(form, steps);
        let given = self.faces.iter().map(|face| look_up_in(face, form, steps));
        let carried = carried(collection).map(|face| look_up_in(face, form, steps));
        let mut whole = true;
        for found in std::iter::once(own).chain(given).chain(carried) {
            let Some((found, read_whole)) = found else {
                return capped();
            };
            match found {
                FormMatch::Matched(text) => return Some((OutlineMatch::Matched, text)),
                FormMatch::Ambiguous => return Some((OutlineMatch::Ambiguous, Arc::from(""))),
                FormMatch::Unmatched => whole &= read_whole,
            }
        }
        if whole {
            None
        } else {
            capped()
        }
    }
}

/// Whether `doc` is locked, so that what is read of its fonts says nothing
/// that holds once a password is given.
pub(crate) fn locked(doc: &CosDocument) -> bool {
    doc.is_encrypted() && doc.auth_level() == AuthLevel::None
}

/// What one reading of a page looks up: glyphs until its look-ups have taken
/// [`MAX_MATCH_STEPS`] between them, and none after. A glyph's steps are
/// charged to it whether it looked the glyph up or another reading of the
/// document had, so a page reads alike whatever was read before it.
pub(crate) struct Lookups {
    among: Arc<OutlineMatching>,
    /// The glyphs of the document's own fonts, as this reading was told them.
    own: OnceLock<Arc<OwnGlyphs>>,
    /// What it has read of the document, which what it was told of a glyph is
    /// kept for another by.
    read: ReadSince,
    /// What its look-ups have taken.
    steps: AtomicU64,
    /// What it was told of each glyph of a font object.
    answers: Answers<Coded>,
}

impl Lookups {
    /// A reading of a page of `doc`, whose glyphs are looked up `among`. One
    /// of a document that is locked keeps nothing for another: its fonts read
    /// once a password opens it.
    pub(crate) fn of(among: &Arc<OutlineMatching>, doc: &CosDocument) -> Lookups {
        let among = if locked(doc) {
            Arc::new(among.of_another())
        } else {
            Arc::clone(among)
        };
        Lookups {
            among,
            own: OnceLock::new(),
            read: doc.misses().from_now(),
            steps: AtomicU64::new(0),
            answers: Answers::default(),
        }
    }

    /// What `form` is among the known glyphs ([`OutlineMatching::look_up`]),
    /// those of the document's own fonts read by `own` where none has read them.
    pub(crate) fn look_up(
        &self,
        form: &GlyphForm,
        collection: Option<(&str, &str)>,
        own: impl FnOnce() -> OwnGlyphs,
        steps: &Steps,
    ) -> Answer {
        let own = self.own.get_or_init(|| self.among.own(&self.read, own));
        self.among.look_up(own, form, collection, steps)
    }

    /// What the glyph `code` of the font `object` is, by `look_up` where
    /// neither this reading nor another of the document has asked.
    pub(crate) fn of_object(
        &self,
        object: ObjRef,
        code: u32,
        look_up: impl FnOnce(&Lookups, &Steps) -> Answer,
    ) -> Answer {
        let shared = Some(&self.among.answers);
        self.ask((object, code), &self.answers, shared, look_up)
    }

    /// What the glyph `code` of a font with no object is, by `look_up` where
    /// the answer is not among those `kept` with the font, which no other
    /// reading can ask for.
    pub(crate) fn of_direct(
        &self,
        kept: &Answers<u32>,
        code: u32,
        look_up: impl FnOnce(&Lookups, &Steps) -> Answer,
    ) -> Answer {
        self.ask(code, kept, None, look_up)
    }

    /// What `glyph` is: as this reading was told before, out of `kept`; or,
    /// where it may still look a glyph up, as another was, out of `shared`,
    /// or by `look_up`, within [`MAX_MATCH_STEPS`] of its own.
    fn ask<K: Ord + Copy>(
        &self,
        glyph: K,
        kept: &Answers<K>,
        shared: Option<&Answers<K, (Answer, u64)>>,
        look_up: impl FnOnce(&Lookups, &Steps) -> Answer,
    ) -> Answer {
        if let Some(answer) = kept.get(&glyph) {
            return answer;
        }
        if self.steps.load(Ordering::Relaxed) >= MAX_MATCH_STEPS {
            return capped();
        }
        let known = shared.and_then(|shared| shared.get(&glyph));
        let (answer, steps) = known.unwrap_or_else(|| {
            let steps = Steps::most(MAX_MATCH_STEPS);
            let answer = look_up(self, &steps);
            let answer = if steps.spent() { capped() } else { answer };
            let found = (answer, steps.taken());
            if let Some(shared) = shared.filter(|_| self.read.is_whole()) {
                shared.keep(glyph, found.clone());
            }
            found
        });
        self.steps.fetch_add(steps, Ordering::Relaxed);
        kept.keep(glyph, answer.clone());
        answer
    }
}

/// The faces this build carries that a glyph may be looked up in, in the
/// order they are read: with `bundled-fonts` the twelve Liberation faces,
/// sans serif, serif and monospaced, and of each the regular, the bold, the
/// italic and the bold italic; and, for a composite font whose character
/// collection, `(registry, ordering)`, names a CJK region, with `cjk-fonts`,
/// the region's face.
pub(crate) fn carried(
    collection: Option<(&str, &str)>,
) -> impl Iterator<Item = &'static dyn KnownFace> {
    #[cfg(feature = "bundled-fonts")]
    let latin = latin::FACES.iter().map(|face| face as &dyn KnownFace);
    #[cfg(not(feature = "bundled-fonts"))]
    let latin = std::iter::empty();
    #[cfg(feature = "cjk-fonts")]
    let region = collection.and_then(|(registry, ordering)| region::face(registry, ordering));
    #[cfg(not(feature = "cjk-fonts"))]
    let region = {
        let _ = collection;
        None
    };
    latin.chain(region)
}

/// The Liberation faces as known ones.
#[cfg(feature = "bundled-fonts")]
mod latin {
    use tinker_pdf_font::bundled::{self, Family};

    use super::{FaceIndex, FaceOutlines, KnownFace, Sfnt};

    /// One of the twelve.
    pub(super) struct Face {
        family: Family,
        bold: bool,
        italic: bool,
        index: FaceIndex,
    }

    const fn face(family: Family, bold: bool, italic: bool) -> Face {
        Face {
            family,
            bold,
            italic,
            index: FaceIndex::new(),
        }
    }

    pub(super) static FACES: [Face; 12] = [
        face(Family::Sans, false, false),
        face(Family::Sans, true, false),
        face(Family::Sans, false, true),
        face(Family::Sans, true, true),
        face(Family::Serif, false, false),
        face(Family::Serif, true, false),
        face(Family::Serif, false, true),
        face(Family::Serif, true, true),
        face(Family::Mono, false, false),
        face(Family::Mono, true, false),
        face(Family::Mono, false, true),
        face(Family::Mono, true, true),
    ];

    impl Face {
        fn sfnt(&self) -> Option<Sfnt<'static>> {
            Sfnt::parse(bundled::face(self.family, self.bold, self.italic))
        }
    }

    impl KnownFace for Face {
        fn characters(&self) -> Vec<(char, u16)> {
            self.sfnt().map(|sfnt| sfnt.char_map()).unwrap_or_default()
        }

        fn outlines(&self) -> Option<FaceOutlines<'_>> {
            FaceOutlines::of_sfnt(self.sfnt()?).map(|(face, _)| face)
        }

        fn index(&self) -> &FaceIndex {
            &self.index
        }
    }
}

/// The CJK region faces as known ones.
#[cfg(feature = "cjk-fonts")]
mod region {
    use std::sync::{Arc, OnceLock};

    use tinker_pdf_font::bundled::{cjk_face, Region};

    use super::{FaceIndex, FaceOutlines, KnownFace, Sfnt};

    /// One of the four.
    struct Face {
        region: Region,
        program: OnceLock<Option<Arc<Vec<u8>>>>,
        index: FaceIndex,
    }

    const fn face_of(region: Region) -> Face {
        Face {
            region,
            program: OnceLock::new(),
            index: FaceIndex::new(),
        }
    }

    static FACES: [Face; 4] = [
        face_of(Region::Japan),
        face_of(Region::SimplifiedChinese),
        face_of(Region::TraditionalChinese),
        face_of(Region::Korea),
    ];

    /// The face of the region the collection names, if it names one.
    pub(super) fn face(registry: &str, ordering: &str) -> Option<&'static dyn KnownFace> {
        let region = Region::of(registry, ordering)?;
        FACES
            .iter()
            .find(|face| face.region == region)
            .map(|face| face as &dyn KnownFace)
    }

    impl Face {
        fn sfnt(&self) -> Option<Sfnt<'_>> {
            let program = self.program.get_or_init(|| cjk_face(self.region));
            Sfnt::parse(program.as_deref()?)
        }
    }

    impl KnownFace for Face {
        fn characters(&self) -> Vec<(char, u16)> {
            self.sfnt().map(|sfnt| sfnt.char_map()).unwrap_or_default()
        }

        fn outlines(&self) -> Option<FaceOutlines<'_>> {
            FaceOutlines::of_sfnt(self.sfnt()?).map(|(face, _)| face)
        }

        fn index(&self) -> &FaceIndex {
            &self.index
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The committed Liberation Sans.
    const SANS: &[u8] =
        include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

    /// The characters it draws as one picture from other points, a row a
    /// picture, which `outline_match`'s own test finds and names.
    const ONE_PICTURE: [&str; 16] = [
        "\u{2DB}\u{328}",
        "\u{2CE}\u{316}",
        "\u{138}\u{3BA}\u{1D0B}",
        "\u{3CD}\u{1F7B}",
        "\u{102}\u{4D0}\u{1FB8}",
        "\u{115}\u{4D7}",
        "\u{C4}\u{4D2}",
        "\u{E4}\u{4D3}",
        "\u{F6}\u{4E7}",
        "\u{233}\u{4EF}",
        "\u{178}\u{3AB}",
        "\u{12A}\u{1FD9}",
        "\u{190}\u{510}",
        "\u{245}\u{39B}",
        ":\u{5C3}",
        "\u{59A}\u{5A4}",
    ];

    /// `outline`'s points in font units, along the line from its left edge,
    /// contour by contour in one order.
    fn drawing(outline: &Outline) -> Vec<Vec<[i64; 2]>> {
        let mut contours: Vec<Vec<[i64; 2]>> = Vec::new();
        for segment in &outline.segments {
            let points = match *segment {
                Segment::MoveTo { x, y } => {
                    contours.push(Vec::new());
                    vec![[x, y]]
                }
                Segment::LineTo { x, y } => vec![[x, y]],
                Segment::QuadTo { cx, cy, x, y } => vec![[cx, cy], [x, y]],
                Segment::CurveTo { .. } => panic!("a TrueType face draws no cubic"),
                Segment::Close => Vec::new(),
            };
            // A point between two of a curve's lies on a half unit, or in a
            // composite glyph on a quarter.
            let quarters = |[x, y]: [f64; 2]| [(x * 4.0) as i64, (y * 4.0) as i64];
            contours
                .last_mut()
                .expect("a contour is open")
                .extend(points.into_iter().map(quarters));
        }
        let left = contours.iter().flatten().map(|[x, _]| *x).min();
        for [x, _] in contours.iter_mut().flatten() {
            *x -= left.expect("a point");
        }
        contours.sort();
        contours
    }

    /// The committed face's glyphs that draw something, each with its outline
    /// in font units and the characters its `cmap` gives every glyph of that
    /// drawing and, where [`ONE_PICTURE`] names one of them, of that picture.
    fn drawn() -> Vec<(u16, Outline, BTreeSet<char>)> {
        let sfnt = Sfnt::parse(SANS).expect("the committed face parses");
        let mut by_drawing: BTreeMap<Vec<Vec<[i64; 2]>>, BTreeSet<char>> = BTreeMap::new();
        let mut glyphs: BTreeMap<u16, Outline> = BTreeMap::new();
        for (c, glyph) in sfnt.char_map() {
            let outline = glyf::outline(&sfnt, glyph).expect("the face holds the glyph");
            if !outline.is_empty() {
                by_drawing.entry(drawing(&outline)).or_default().insert(c);
                glyphs.insert(glyph, outline);
            }
        }
        for picture in ONE_PICTURE {
            let of_picture = |chars: &BTreeSet<char>| picture.chars().any(|c| chars.contains(&c));
            let all: BTreeSet<char> = by_drawing
                .values()
                .filter(|chars| of_picture(chars))
                .flatten()
                .copied()
                .collect();
            for chars in by_drawing.values_mut().filter(|chars| of_picture(chars)) {
                chars.clone_from(&all);
            }
        }
        glyphs
            .into_iter()
            .map(|(glyph, outline)| {
                let chars = by_drawing[&drawing(&outline)].clone();
                (glyph, outline, chars)
            })
            .collect()
    }

    /// The characters its drawings are read as that are not the lowest of
    /// theirs: letters of the Greek and the Cyrillic alphabets that are drawn
    /// as a phonetic letter is, the en dash and the double line, and letters
    /// drawn as a combining mark is.
    const NOT_THE_LOWEST: &str = "\u{37A}ΛΣκвћᵃᵈᵉᵐᵒᵗᵘᵛᶜ\u{2013}\u{2016}";

    /// The characters it draws a picture of that draw nothing in text: the
    /// grapheme joiner, the joiners, the marks, embeddings and overrides of
    /// direction, and the deprecated format characters.
    const HIDDEN: &str = "\u{34F}\u{200C}\u{200D}\u{200E}\u{200F}\u{202A}\u{202B}\
        \u{202C}\u{202D}\u{202E}\u{206A}\u{206B}\u{206C}\u{206D}\u{206E}\u{206F}";

    /// What a drawing of `chars` is read as.
    fn read_as(chars: &BTreeSet<char>) -> FormMatch<Arc<str>> {
        let named = chars.iter().find(|c| NOT_THE_LOWEST.contains(**c));
        match named.or(chars.first()) {
            Some(c) if HIDDEN.contains(*c) => FormMatch::Unmatched,
            Some(c) => FormMatch::Matched(Arc::from(c.to_string())),
            None => panic!("a glyph with no character"),
        }
    }

    /// `form` looked up in `face`, with every step there is.
    fn found(face: &dyn KnownFace, form: &GlyphForm) -> FormMatch<Arc<str>> {
        let (found, whole) = look_up_in(face, form, &Steps::most(MAX_MATCH_STEPS))
            .expect("a look-up takes far fewer steps");
        assert!(whole, "every glyph of the face is in its index");
        found
    }

    fn matched(text: &str) -> FormMatch<Arc<str>> {
        FormMatch::Matched(Arc::from(text))
    }

    /// **Each glyph of a committed face reads as the character its `cmap`
    /// gives it** (FT-35.3), handed in as a caller's face and, where the build
    /// carries it, among the faces it carries: every one, looked up by its
    /// outline from four threads, is the lowest of its characters or the one
    /// [`NOT_THE_LOWEST`] names, the pictures of characters that draw nothing
    /// are read as none, and each face's index was read once, a clone of a
    /// caller's sharing it.
    #[test]
    fn every_glyph_of_a_committed_face_is_read_by_its_outline() {
        let caller = FontMetrics::from_bytes(SANS.to_vec()).expect("it is measured");
        let mut faces: Vec<&dyn KnownFace> = vec![&caller];
        for face in carried(None).take(1) {
            faces.push(face);
        }
        assert_eq!(
            faces.len(),
            1 + usize::from(cfg!(feature = "bundled-fonts"))
        );
        let glyphs: Vec<_> = drawn()
            .into_iter()
            .map(|(glyph, outline, chars)| {
                let form = GlyphForm::of(&outline, 2048.0).expect("it draws");
                (glyph, form, read_as(&chars))
            })
            .collect();
        assert!(glyphs.len() > 2200, "{} glyphs", glyphs.len());
        std::thread::scope(|scope| {
            for first in 0..4 {
                let (faces, glyphs) = (&faces, &glyphs);
                scope.spawn(move || {
                    for (glyph, form, expected) in glyphs.iter().skip(first).step_by(4) {
                        for face in faces {
                            assert_eq!(found(*face, form), *expected, "glyph {glyph}");
                        }
                    }
                });
            }
        });
        let (_, form, expected) = &glyphs[0];
        assert_eq!(found(&caller.clone(), form), *expected);
        for face in faces {
            assert_eq!(face.index().built(), 1, "an index is read once");
        }
    }

    /// **A converted face reads as the known one** (FT-35.3): the committed
    /// face's glyphs at 1 000 units an em, each moved along the line and every
    /// point rounded, are each read as before, but for the few that rounding
    /// left within the tolerance of two drawings, which are read as neither.
    #[test]
    fn a_converted_face_is_read_by_the_known_one() {
        let face = FontMetrics::from_bytes(SANS.to_vec()).expect("it is measured");
        let mut ambiguous = String::new();
        for (glyph, outline, chars) in drawn() {
            let at = |x: f64| (x * 1000.0 / 2048.0 + 31.4).round();
            let up = |y: f64| (y * 1000.0 / 2048.0).round();
            let segments = outline.segments.iter().map(|segment| match *segment {
                Segment::MoveTo { x, y } => Segment::MoveTo { x: at(x), y: up(y) },
                Segment::LineTo { x, y } => Segment::LineTo { x: at(x), y: up(y) },
                Segment::QuadTo { cx, cy, x, y } => Segment::QuadTo {
                    cx: at(cx),
                    cy: up(cy),
                    x: at(x),
                    y: up(y),
                },
                other => other,
            });
            let converted = Outline {
                segments: segments.collect(),
            };
            let form = GlyphForm::of(&converted, 1000.0).expect("it draws");
            match found(&face, &form) {
                FormMatch::Ambiguous => ambiguous.extend(chars.first()),
                read => assert_eq!(read, read_as(&chars), "glyph {glyph}"),
            }
        }
        assert_eq!(ambiguous, "\u{232}\u{4A2}");
    }

    /// **A face of each program is read by its outlines** (FT-35.3): `CFF2`,
    /// an sfnt's `CFF ` table and a bare CFF, each glyph read by the font
    /// crate at the face's units looked up in the face; and a Type 1
    /// program's glyph, which no character names, is read as it is drawn.
    #[test]
    fn a_face_of_each_program_is_read_by_its_outlines() {
        let cff2: &[u8] = include_bytes!("../../tinker-pdf-font/tests/variable/variable-cff2.otf");
        let otto: &[u8] =
            include_bytes!("../../tinker-pdf-shape/data/text-rendering-tests/fonts/TestCMAP14.otf");
        let bare: &[u8] = include_bytes!("../../../fuzz/corpus/cff/charset_runs.cff");
        let in_cff2 = |glyph| {
            let sfnt = Sfnt::parse(cff2)?;
            Cff2::parse(sfnt.table(TAG_CFF2)?).ok()?.outline(glyph).ok()
        };
        let in_otto = |glyph| Cff::parse(Sfnt::parse(otto)?.table(TAG_CFF)?)?.outline(glyph);
        let in_bare = |glyph| Cff::parse(bare)?.outline(glyph);
        type InUnits<'a> = &'a dyn Fn(u16) -> Option<Outline>;
        let programs: [(&[u8], InUnits<'_>, &str); 3] = [
            (cff2, &in_cff2, ".:HIO"),
            (otto, &in_otto, "≩芦"),
            (bare, &in_bare, "ABC"),
        ];
        for (program, outline, drawn) in programs {
            let face = FontMetrics::from_bytes(program.to_vec()).expect("it is measured");
            for c in drawn.chars() {
                let glyph = face.glyph_for_char(c).expect("it draws the character");
                let outline = outline(glyph).expect("the program holds the glyph");
                let form = GlyphForm::of(&outline, face.units_per_em()).expect("it draws");
                assert_eq!(found(&face, &form), matched(&c.to_string()), "{c}");
            }
        }

        let type1 = include_bytes!("../../../fuzz/corpus/type1/square.pfb");
        let face = FontMetrics::from_bytes(type1.to_vec()).expect("it is measured");
        let outlines = face.outlines().expect("a Type 1 program draws");
        let (outline, steps) = outlines.read(0);
        let form = GlyphForm::of(&outline.expect("a glyph"), 1.0).expect("it draws");
        let program = Type1::parse(type1).expect("it reads");
        let units = program.outline(0).expect("a glyph");
        assert!(form.is_one_glyph(&GlyphForm::of(&units, 1000.0).expect("it draws")));
        assert!(steps > 0, "its operators are counted");
        assert_eq!(outlines.read(9).0.map(|outline| outline.segments), None);
        assert_eq!(found(&face, &form), FormMatch::Unmatched);
    }

    /// **A symbolic face names no character** (FT-35.3, 9.6.6.4): the
    /// committed face with its subtables made symbol ones gives codes of its
    /// own, so none of its glyphs is read by it.
    #[test]
    fn a_symbolic_face_names_no_character() {
        let mut bytes = SANS.to_vec();
        let at = {
            let sfnt = Sfnt::parse(SANS).expect("the committed face parses");
            let cmap = sfnt.table(u32::from_be_bytes(*b"cmap")).expect("a cmap");
            let at = cmap.as_ptr() as usize - SANS.as_ptr() as usize;
            for record in 0..usize::from(cmap[3]) {
                bytes[at + 4 + record * 8..][..4].copy_from_slice(&[0, 3, 0, 0]);
            }
            at
        };
        assert_eq!(&bytes[at + 4..at + 8], [0, 3, 0, 0]);
        let face = FontMetrics::from_bytes(bytes).expect("it is measured");
        assert!(
            !face.code_points().is_empty(),
            "its codes are read as asked"
        );
        assert!(face.characters().is_empty());
        let (_, outline, _) = drawn().swap_remove(40);
        let form = GlyphForm::of(&outline, 2048.0).expect("it draws");
        assert_eq!(found(&face, &form), FormMatch::Unmatched);
    }

    /// A rectangle from `x`, `width` wide and `height` high, in ems.
    fn stem(x: f64, width: f64, height: f64) -> Outline {
        let corners = [(x, 0.0), (x + width, 0.0), (x + width, height), (x, height)];
        let mut segments: Vec<Segment> = corners
            .iter()
            .map(|&(x, y)| Segment::LineTo { x, y })
            .collect();
        segments[0] = Segment::MoveTo { x, y: 0.0 };
        segments.push(Segment::Close);
        Outline { segments }
    }

    /// An index over `glyphs`, each its outline and its text, within `most`
    /// steps, and what each outline of `asked` is found to be in it.
    fn among(glyphs: &[(Outline, &str)], most: u64, asked: &[Outline]) -> Looked {
        let read = |n: usize| (glyphs.get(n).map(|(outline, _)| outline.clone()), 1);
        let texts = glyphs
            .iter()
            .enumerate()
            .map(|(n, (_, text))| (n, Arc::from(*text)));
        let known = KnownGlyphs::of(texts, &read, most);
        let found = asked.iter().map(|outline| {
            let form = GlyphForm::of(outline, 1.0).expect("it draws");
            known.look_up(&form, &read, &Steps::most(MAX_MATCH_STEPS))
        });
        Looked {
            found: found.collect(),
            drawings: known.drawings.values().map(Vec::len).sum(),
            whole: known.whole(),
        }
    }

    struct Looked {
        found: Vec<Option<FormMatch<Arc<str>>>>,
        drawings: usize,
        whole: bool,
    }

    /// **A drawing many glyphs share is one, and stands for the likeliest**
    /// (FT-35.3): glyphs drawn from the same points at any side bearing are
    /// held once; two drawings within the tolerance of each other are one
    /// picture, read as the likelier whichever is looked up; and a form
    /// between two that are not one picture is read as neither.
    #[test]
    fn drawings_alike_are_one_and_stand_for_the_likeliest() {
        let glyphs = [
            (stem(0.1, 0.3, 0.7), "\u{2010}"),
            (stem(0.0, 0.3, 0.7), "-"),
            (stem(0.2, 0.3, 0.7), "\u{2212}"),
            // One picture: 0.0025 em apart.
            (stem(0.0, 0.09, 0.73), "\u{1C0}"),
            (stem(0.0, 0.09, 0.7325), "|"),
            // Not one with the last, 0.005 em lower than it.
            (stem(0.0, 0.09, 0.7375), "l"),
            // What draws nothing is no drawing.
            (Outline::default(), "x"),
        ];
        let asked = [
            stem(0.5, 0.3, 0.7),
            stem(0.0, 0.09, 0.73),
            stem(0.0, 0.09, 0.7325),
            stem(0.0, 0.09, 0.735),
            stem(0.0, 0.09, 0.74),
            stem(0.0, 0.2, 0.7),
        ];
        let answers = among(&glyphs, MAX_MATCH_STEPS, &asked);
        assert_eq!(answers.drawings, 4);
        assert!(answers.whole);
        let expected = [
            matched("-"),
            matched("|"),
            matched("|"),
            FormMatch::Ambiguous,
            matched("l"),
            FormMatch::Unmatched,
        ];
        assert_eq!(answers.found, expected.map(Some));
    }

    /// **The likeliest text of a drawing** (FT-35.3): Annex D.2's Latin
    /// characters before the Greek and the Cyrillic alphabets, those before
    /// any other, notation and parts of characters after, and the lower of
    /// two alike in that.
    #[test]
    fn the_likeliest_text_is_read() {
        for (likely, less) in [
            ("-", "\u{2010}"),
            ("\u{2013}", "\u{2012}"),
            ("\u{2019}", "\u{2BC}"),
            ("A", "\u{410}"),
            ("\u{3A3}", "\u{1A9}"),
            ("\u{432}", "\u{299}"),
            ("\u{186}", "\u{3FD}"),
            ("\u{254}", "\u{1D10}"),
            ("\u{2016}", "\u{1C1}"),
            ("\u{30FB}", "\u{2027}"),
            ("\u{3008}", "\u{2329}"),
            ("\u{9577}", "\u{2ED1}"),
            ("\u{4E00}", "\u{31D0}"),
            ("fi", "\u{FB01}"),
        ] {
            assert!(likelihood(likely) < likelihood(less), "{likely} {less}");
        }
        for c in ['a', '\u{301}', '\u{2F00}', '\u{4E00}', '\u{1F600}'] {
            assert!(may_stand_for(c), "{c}");
        }
        for c in [' ', '\u{A0}', '\n', '\0', '\u{AD}', '\u{200D}', '\u{E000}'] {
            assert!(!may_stand_for(c), "{c:?}");
        }
        for c in ['\u{FFFD}', '\u{FFFF}', '\u{FDD0}', '\u{10FFFD}', '\u{378}'] {
            assert!(!may_stand_for(c), "{c:?}");
        }
        let mut texts = Texts::default();
        texts.give(1, &"a".repeat(MAX_GLYPH_TEXT));
        texts.give(2, &"a".repeat(MAX_GLYPH_TEXT + 1));
        let given: Vec<u16> = texts.into_iter().map(|(glyph, _)| glyph).collect();
        assert_eq!(given, [1], "a longer text is no glyph's");
    }

    /// **A search stops at its bound and says so** (FT-35.3): an index that
    /// spends its steps knows the glyphs it read and says it is not whole, and
    /// a look-up that spends its own answers nothing rather than what the
    /// drawings read so far would have it.
    #[test]
    fn a_search_stops_at_its_bound_and_says_so() {
        let glyphs: Vec<(Outline, &str)> = ["a", "b", "c", "d"]
            .iter()
            .enumerate()
            .map(|(n, text)| (stem(0.0, 0.1, 0.5 + n as f64 / 10.0), *text))
            .collect();
        let asked: Vec<Outline> = glyphs.iter().map(|(outline, _)| outline.clone()).collect();
        let (_, one) = GlyphForm::of_counted(&asked[0], 1.0);
        // Within the second glyph's steps.
        let answers = among(&glyphs, one + GLYPH_STEPS + 2, &asked);
        assert!(!answers.whole);
        let expected = [
            matched("a"),
            matched("b"),
            FormMatch::Unmatched,
            FormMatch::Unmatched,
        ];
        assert_eq!(answers.found, expected.map(Some));

        let read = |n: usize| (glyphs.get(n).map(|(outline, _)| outline.clone()), 1);
        let texts = (0..4).map(|n| (n, Arc::from(glyphs[n].1)));
        let known = KnownGlyphs::of(texts, &read, MAX_MATCH_STEPS);
        assert!(known.whole());
        let form = GlyphForm::of(&asked[2], 1.0).expect("it draws");
        let steps = Steps::most(MAX_MATCH_STEPS);
        assert_eq!(known.look_up(&form, &read, &steps), Some(matched("c")));
        let taken = steps.taken();
        assert!(taken > one, "{taken} steps");
        let enough = Steps::most(taken + 1);
        assert_eq!(known.look_up(&form, &read, &enough), Some(matched("c")));
        for most in [1, taken / 2, taken] {
            assert_eq!(known.look_up(&form, &read, &Steps::most(most)), None);
        }
    }

    /// A drawing no face has: a saw of three teeth, `width` wide.
    fn saw(width: f64) -> Outline {
        let teeth = [(0.0, 0.0), (0.1, 0.8), (0.4, 0.1), (0.5, 0.9), (0.8, 0.2)];
        let last = [(0.9, 1.0), (1.0, 0.0)];
        let mut segments: Vec<Segment> = teeth
            .iter()
            .chain(&last)
            .map(|&(x, y)| Segment::LineTo { x: x * width, y })
            .collect();
        segments[0] = Segment::MoveTo { x: 0.0, y: 0.0 };
        segments.push(Segment::Close);
        Outline { segments }
    }

    /// The answer of a glyph read as `text`.
    fn is(text: &str) -> Answer {
        Some((OutlineMatch::Matched, Arc::from(text)))
    }

    /// **An outline kept is the one read again** (FT-35.4): each kind of
    /// segment, an outline of none, and one after them; none past the last;
    /// and none is kept past the most segments there may be.
    #[test]
    fn an_outline_kept_is_the_one_read_again() {
        let every = vec![
            Segment::MoveTo { x: 0.5, y: -0.25 },
            Segment::LineTo { x: 0.125, y: 1.0 },
            Segment::QuadTo {
                cx: 0.25,
                cy: 0.375,
                x: 0.75,
                y: 0.0625,
            },
            Segment::CurveTo {
                c1x: 0.1875,
                c1y: 0.3125,
                c2x: 0.4375,
                c2y: 0.5625,
                x: 0.6875,
                y: 0.8125,
            },
            Segment::Close,
        ];
        let every = Outline { segments: every };
        let mut kept = KeptOutlines::default();
        let written = [every.clone(), Outline::default(), stem(0.25, 0.5, 0.75)];
        for (at, outline) in written.iter().enumerate() {
            assert_eq!(kept.keep(outline), Some(at as u32));
        }
        for (at, outline) in written.iter().enumerate() {
            let (read, steps) = kept.read(at as u32);
            assert_eq!(read.expect("it is kept").segments, outline.segments);
            assert_eq!(steps, outline.segments.len() as u64);
        }
        assert!(kept.read(3).0.is_none(), "none past the last");

        kept.operators.resize(MAX_KEPT_SEGMENTS - 5, b'z');
        assert_eq!(kept.keep(&every), Some(3), "up to the most there may be");
        assert_eq!(kept.keep(&stem(0.0, 0.5, 0.75)), None);
        assert_eq!(kept.keep(&Outline::default()), Some(4));
        assert_eq!(kept.read(3).0.expect("it is kept").segments, every.segments);
    }

    /// **A document's own index answers what it was read to** (FT-35.4): two
    /// fonts' glyphs of one drawing are one, read as the likelier of the two
    /// texts; and a glyph it does not know is no known one where every font
    /// was read, and one the search was cut short for where some were not.
    #[test]
    fn an_own_index_not_read_whole_caps_what_it_does_not_know() {
        let own = |whole: bool| {
            let mut own = OwnGathering::new(whole);
            own.glyph((Some(stem(0.0, 0.3, 0.7)), 1), Arc::from("\u{410}"));
            own.glyph((Some(stem(0.2, 0.3, 0.7)), 1), Arc::from("A"));
            own.glyph((Some(Outline::default()), 1), Arc::from("x"));
            assert!(!own.stopped());
            own.finish()
        };
        for whole in [true, false] {
            let matching = Lookups::of(&Arc::default(), &a_document());
            let look_up = |outline: &Outline| {
                let form = GlyphForm::of(outline, 1.0).expect("it draws");
                matching.look_up(&form, None, || own(whole), &Steps::most(MAX_MATCH_STEPS))
            };
            assert_eq!(look_up(&stem(0.5, 0.3, 0.7)), is("A"));
            let unknown = if whole { None } else { capped() };
            assert_eq!(look_up(&saw(0.7)), unknown);
        }

        // One that spends its steps reads no more, and says so.
        let mut own = OwnGathering::new(true);
        own.take(MAX_MATCH_STEPS);
        assert!(own.stopped());
        assert!(!own.finish().glyphs.whole());
    }

    /// **A look-up that may take no more steps says it was cut short**
    /// (FT-35.4), whatever it would have found.
    #[test]
    fn a_look_up_out_of_steps_is_capped() {
        let own = || {
            let mut own = OwnGathering::new(true);
            own.glyph((Some(saw(0.7)), 1), Arc::from("x"));
            own.finish()
        };
        let form = GlyphForm::of(&saw(0.7), 1.0).expect("it draws");
        let matching = Lookups::of(&Arc::default(), &a_document());
        let steps = Steps::most(MAX_MATCH_STEPS);
        assert_eq!(matching.look_up(&form, None, own, &steps), is("x"));
        let few = Steps::most(steps.taken() / 2);
        assert_eq!(matching.look_up(&form, None, own, &few), capped());
        assert!(few.spent());
    }

    /// A document with no page.
    fn a_document() -> CosDocument {
        let bytes = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
            trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
        CosDocument::open(bytes.to_vec()).expect("it opens")
    }

    /// **A reading of a page looks glyphs up until its steps are spent**
    /// (FT-35.4): two look-ups of half the steps each are made and no third,
    /// what was found before is told again all the same, and a reading that
    /// is told by another's look-ups is charged for them as if it had made
    /// them, so that it reads alike. A look-up that spends its own steps has
    /// no answer, whatever it says; and a font with no object keeps its
    /// answers itself.
    #[test]
    fn a_reading_looks_up_until_its_steps_are_spent() {
        type LookUp<'a> = &'a dyn Fn(&Lookups, &Steps) -> Answer;
        let taking = |taken: u64, text: &'static str| {
            move |_: &Lookups, steps: &Steps| {
                steps.take(taken);
                is(text)
            }
        };
        let (a, b) = (
            taking(MAX_MATCH_STEPS / 2, "a"),
            taking(MAX_MATCH_STEPS / 2, "b"),
        );
        let none: LookUp<'_> = &|_, _| panic!("nothing is looked up");
        let (among, document) = (Arc::new(OutlineMatching::default()), a_document());
        let font = ObjRef::new(7, 0);

        let first = Lookups::of(&among, &document);
        assert_eq!(first.of_object(font, 1, a), is("a"));
        assert_eq!(first.of_object(font, 2, b), is("b"));
        assert_eq!(first.of_object(font, 3, none), capped());
        assert_eq!(first.of_object(font, 1, none), is("a"));

        let second = Lookups::of(&among, &document);
        assert_eq!(second.of_object(font, 2, none), is("b"));
        assert_eq!(second.of_object(font, 1, none), is("a"));
        assert_eq!(second.of_object(font, 3, none), capped());

        let third = Lookups::of(&among, &document);
        let all = taking(MAX_MATCH_STEPS, "x");
        assert_eq!(third.of_object(font, 4, all), capped());
        assert_eq!(third.of_object(font, 1, none), capped());

        let (kept, fourth) = (Answers::default(), Lookups::of(&among, &document));
        assert_eq!(fourth.of_direct(&kept, 1, taking(9, "c")), is("c"));
        assert_eq!(fourth.of_direct(&kept, 1, none), is("c"));
        assert_eq!(
            fourth.of_object(font, 1, none),
            is("a"),
            "no object's answer"
        );
    }

    /// **What a locked document reads is kept by none** (FT-35.4): the fonts
    /// it was read from do not read until a password opens it, so nothing
    /// found of a glyph before is told after.
    #[test]
    fn a_locked_documents_look_ups_are_kept_by_none() {
        let bytes: &[u8] = include_bytes!("../../../testdata/encrypted-aes256.pdf");
        let document = CosDocument::open(bytes.to_vec()).expect("it opens");
        let among = Arc::new(OutlineMatching::default());
        let font = ObjRef::new(7, 0);
        let answer = |answer: Answer| {
            move |among: &Lookups, steps: &Steps| {
                let form = GlyphForm::of(&saw(0.7), 1.0).expect("it draws");
                let own = || OwnGathering::new(true).finish();
                among.look_up(&form, None, own, steps);
                answer
            }
        };
        let locked = Lookups::of(&among, &document);
        assert_eq!(locked.of_object(font, 1, answer(None)), None);
        let is_kept = || among.own.lock().expect("no panic here").is_some();
        assert!(!is_kept(), "no index is kept");
        document.authenticate("open-sesame").expect("its password");
        let opened = Lookups::of(&among, &document);
        assert_eq!(opened.of_object(font, 1, answer(is("a"))), is("a"));
        assert!(is_kept());
        let again = Lookups::of(&among, &document);
        assert_eq!(again.of_object(font, 1, answer(None)), is("a"));
    }

    /// **A composite font's region face is known where its collection names
    /// the region** (FT-35.3), after the Latin ones, and reads an ideograph,
    /// not the radical it is drawn as.
    #[cfg(feature = "cjk-fonts")]
    #[test]
    fn a_region_face_is_carried_for_its_collection() {
        let latin = if cfg!(feature = "bundled-fonts") {
            12
        } else {
            0
        };
        assert_eq!(carried(Some(("Adobe", "Identity"))).count(), latin);
        assert_eq!(carried(Some(("Adobe", "Japan1"))).count(), latin + 1);
        let region = carried(Some(("Adobe", "Japan1"))).last().expect("a face");
        let program = tinker_pdf_font::bundled::cjk_face(tinker_pdf_font::bundled::Region::Japan)
            .expect("the build carries it");
        let sfnt = Sfnt::parse(&program).expect("it parses");
        let cff = Cff::parse(sfnt.table(TAG_CFF).expect("its outlines")).expect("a CFF");
        for c in "長日・〈の鑑".chars() {
            let glyph = sfnt.glyph_for_char(c).expect("it draws the character");
            let form = GlyphForm::of(&cff.outline(glyph).expect("a glyph"), 1000.0);
            let form = form.expect("it draws");
            assert_eq!(found(region, &form), matched(&c.to_string()), "{c}");
        }
    }
}

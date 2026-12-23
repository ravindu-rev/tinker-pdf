//! What a trimming holds of one stream while that runs: what is to go of it yet, and what
//! goes on from there that stays.

use std::collections::BTreeSet;
use std::mem;

use tinker_pdf_content::filter::{Edits, Place};
use tinker_pdf_content::{Matrix, Operation, TextObjects, Token, MAX_SAVED_STATES};
use tinker_pdf_cos::ObjRef;

use super::runs::{Fate, Image, Kind, Run};
use super::{TrimLeft, WhyLeft};
use crate::content_filter::{
    constructs, paints_path, takes_numbers, union, Bounds, How, Moved, MAX_OPEN_SAVES,
};
use crate::outline_text::{asks, sets, shown};

/// How many pieces of a stream are held that may be taken out of it yet, and how many
/// paints of one operator are told apart.
const MAX_PLACES: usize = 1 << 16;

/// Where operators stand that may be taken out yet, those that adjoin as one.
#[derive(Default)]
struct Places {
    each: Vec<Place>,
    /// Whether there were more than are held, and none is.
    is_over: bool,
}

impl Places {
    fn add(&mut self, place: Place) {
        let last = self.each.last_mut();
        if self.is_over || last.is_some_and(|last| last.goes_on(&place)) {
            return;
        }
        self.each.push(place);
        self.is_over = self.each.len() > MAX_PLACES;
        if self.is_over {
            self.each = Vec::new();
        }
    }

    fn take_out(self, edits: &mut Edits) {
        self.each.into_iter().for_each(|p| edits.take_back(p));
    }

    /// Takes them out, and with them the operator at hand, which comes after the last.
    fn take_out_with(mut self, edits: &mut Edits) {
        match self.each.pop() {
            Some(last) => edits.remove_with(last),
            None => edits.remove(),
        }
        self.take_out(edits);
    }
}

/// The operators that make the path under construction (8.5.2), which is each stream's own.
#[derive(Default)]
struct Made {
    is_open: bool,
    places: Places,
}

/// What goes on of paths from one stream into another that it draws, and out of that.
#[derive(Clone, Copy, Default)]
pub(super) struct Path {
    /// Whether a clip waits for one to be ended (8.5.4).
    is_clip: bool,
    /// Whether the current point is one that a path left which is gone; and whether it is
    /// where nothing was drawn yet, which it no longer is once a path is written before
    /// everything else.
    moved: Moved,
    unset: Moved,
    /// Whether one went on from such a point, or would have.
    pub(super) follows: bool,
    reads_unset: bool,
}

impl Path {
    /// `operation` adds to one from the current point on.
    fn goes_on(&mut self, operation: &Operation<'_>) {
        self.follows |= self.moved.goes_on(operation.operator);
        self.reads_unset |= self.unset.goes_on(operation.operator);
    }
}

/// Whether `operator` ends a path, painted or not (8.5.3).
fn ends_path(operator: &[u8]) -> bool {
    paints_path(operator) || operator == b"n"
}

/// Where something stands, to what is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    Inside,
    Across,
    Outside,
}

/// What the operator at hand is to what is drawn.
#[derive(Default)]
pub(super) enum Now {
    /// It draws nothing.
    #[default]
    Nothing,
    /// It paints the path under construction, and ends it (8.5.3).
    Paints,
    Shows(Show),
    /// It paints a shading, and names this object for it where it is one.
    Shades(Option<ObjRef>),
    /// It draws a form, or an image which is of that kind.
    Draws(Option<ObjRef>, Kind),
    /// It is the last there is of the stream.
    Ends,
}

impl Now {
    /// What kind of image it draws, where it draws one itself.
    pub(super) fn kind(&self) -> Kind {
        match self {
            Now::Draws(_, kind) => *kind,
            _ => Kind::Unknown,
        }
    }
}

/// An operator that shows text (9.4.3).
pub(super) struct Show {
    /// The text matrix and the line matrix before it.
    text: Matrix,
    line: Matrix,
    /// What sets the word and the character spacing where it does, and moves to the next
    /// line, where it does that first.
    moves: Option<Vec<u8>>,
    /// Whether it has something to show, and is read whole.
    asks: bool,
    is_whole: bool,
    /// Whether what it shows is added to the clip (9.3.6).
    clips: bool,
}

impl Show {
    /// What `operation` is about to show; `None` where it is no operator that shows
    /// anything.
    pub(super) fn of(operation: &Operation<'_>, clips: impl FnOnce() -> bool) -> Option<Show> {
        let shown = shown(operation)?;
        let moves = matches!(operation.operator, b"'" | b"\"");
        Some(Show {
            text: operation.text_matrix,
            line: operation.line_matrix,
            moves: moves.then(|| sets(operation)),
            asks: asks(shown),
            is_whole: operation.complete,
            clips: clips(),
        })
    }
}

/// One paint of an operator.
pub(super) struct Paint {
    /// The image it is of, `None` of anything else.
    pub(super) image: Option<Image>,
    /// Whether it lets through what is under it, in a text object that is painted as one
    /// (9.3.8); `None` where it is none of its own.
    pub(super) knocks_out: Option<bool>,
}

/// What the operator at hand paints, as far as that is told.
#[derive(Default)]
pub(super) struct Painted {
    /// The box of what shows of it, and of what the clips in force let nothing through of.
    shown: Option<Bounds>,
    hidden: Option<Bounds>,
    each: Vec<Paint>,
    /// Whether there was more than is told apart.
    is_over: bool,
}

impl Painted {
    pub(super) fn add(&mut self, paint: Paint) {
        let is_one = |last: &Paint| {
            let is_none = last.image.is_none() && paint.image.is_none();
            is_none && last.knocks_out == paint.knocks_out
        };
        self.is_over |= self.each.len() >= MAX_PLACES;
        if !self.is_over && !self.each.last().is_some_and(is_one) {
            self.each.push(paint);
        }
    }

    pub(super) fn reach(&mut self, bounds: Bounds, shows: bool) {
        let own = match shows {
            true => &mut self.shown,
            false => &mut self.hidden,
        };
        *own = Some(own.map_or(bounds, |own| union(own, bounds)));
    }

    /// Where it stands, by what shows of it where anything does; `of` says where a box
    /// stands.
    pub(super) fn stands(&self, of: impl FnOnce(Bounds) -> Stands) -> Option<Stands> {
        if let Some(shown) = self.shown {
            return Some(of(shown));
        }
        // What does not show anywhere needs no clip.
        self.hidden.map(|hidden| match of(hidden) {
            Stands::Outside => Stands::Outside,
            _ => Stands::Inside,
        })
    }

    /// What is painted after it by something else that is drawn there.
    fn append(&mut self, other: Painted) {
        for (bounds, shows) in [(other.shown, true), (other.hidden, false)] {
            if let Some(bounds) = bounds {
                self.reach(bounds, shows);
            }
        }
        other.each.into_iter().for_each(|paint| self.add(paint));
        self.is_over |= other.is_over;
    }
}

/// What is known of the glyphs a text object clips by at its `ET`: whether there are any,
/// and whether some of them stay.
#[derive(Clone, Copy, Default)]
struct Clipping {
    is_asked: bool,
    stays: bool,
}

/// A text object that is painted as one (9.3.8): from the first paint on that lets through
/// what is under it.
#[derive(Clone, Copy, Default)]
struct Knockout {
    /// Whether such a paint stays, and whether one is gone.
    has_begun: bool,
    is_less: bool,
    /// Whether anything else than text is painted in it, or another begun: those have no
    /// place there (8.2), and where they are told apart from its glyphs is for each render
    /// to say.
    is_mixed: bool,
}

/// What a trimming came to, of one stream and those it draws.
#[derive(Default)]
pub(super) struct Tally {
    pub(super) removed: usize,
    pub(super) clipped: usize,
    pub(super) left: BTreeSet<TrimLeft>,
    /// The objects that an operator named which is gone.
    pub(super) gone: BTreeSet<ObjRef>,
}

impl Tally {
    pub(super) fn add(&mut self, other: Tally) {
        self.removed += other.removed;
        self.clipped += other.clipped;
        self.left.extend(other.left);
        self.gone.extend(other.gone);
    }
}

/// Whether a stream is trimmed, or stays or goes as one.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum AsOne {
    #[default]
    No,
    /// With the operator that draws it: a form without a box of its own (8.10.2), whose
    /// images are put together with those around it.
    Whole,
    /// With one that draws it, at any remove.
    Part,
}

/// What is held of one stream.
#[derive(Default)]
pub(super) struct Held {
    /// Whether it stays as it is, for no page draws it here.
    pub(super) is_apart: bool,
    as_one: AsOne,
    /// What it paints, where it is one.
    whole: Painted,
    has_begun: bool,
    /// Whether it is the group of a soft mask, which paints nothing where it is set.
    is_mask: bool,
    pub(super) now: Now,
    pub(super) painted: Painted,
    /// Whether the form goes that the operator at hand draws, where it draws one.
    went: Option<bool>,
    /// Whether it shows a glyph that a procedure draws.
    pub(super) shows_procedure: bool,
    /// Whether the clip in force where it stands lets nothing through that is not kept.
    is_hidden: bool,
    made: Made,
    /// What goes on of paths, and what does once the glyphs of the operator at hand are drawn
    /// that procedures draw, where it has any; and whether a clip waited where the stream
    /// began.
    pub(super) path: Path,
    passed: Option<Path>,
    is_within: bool,
    /// Whether the text matrix is another than it was, and whether the line matrix is.
    is_pen_moved: bool,
    is_line_moved: bool,
    /// What each text object open clips by; and whether one is open in what draws the
    /// stream, whose elements what it paints are too.
    clips: TextObjects<Clipping>,
    is_in_text: bool,
    knockout: Knockout,
    run: Run,
    /// How many saves of its own are open, how many were at most with those around it, and
    /// where each `Q` stands that restores nothing.
    saves: usize,
    deepest: usize,
    strays: Places,
    /// Whether the stream ends inside an inline image, whose samples whatever is put after
    /// it would be.
    is_unended: bool,
    /// Whether something stays that is painted, and whether some of that shows outside.
    paints: bool,
    pub(super) crosses: bool,
    /// Whether something stays that stands nobody knows where, and whether an image does
    /// for those that are put together with it.
    is_unread: bool,
    is_kept: bool,
    /// Whether a glyph stays that a procedure draws.
    pub(super) has_procedures: bool,
    /// Whether a page is to stay as it was, for something is gone that something else is
    /// painted together with.
    pub(super) is_lost: bool,
    pub(super) repeats: bool,
    tally: Tally,
}

impl Held {
    /// What is held of a stream that is run for itself: a page, or one that `is_apart`.
    pub(super) fn of_root(is_apart: bool) -> Held {
        Held {
            is_apart,
            path: Path {
                unset: Moved::BOTH,
                ..Path::default()
            },
            ..Held::default()
        }
    }

    /// What is held of one that the operator at hand draws. The current point goes on into
    /// it, and so do a clip that waits and the text matrices.
    pub(super) fn of_nested(&self, how: How) -> Held {
        let is_mask = how == How::Mask;
        let is_in_text = self.is_text() && !is_mask;
        Held {
            is_apart: self.is_apart,
            as_one: match self.as_one {
                AsOne::No => AsOne::No,
                _ => AsOne::Part,
            },
            is_mask,
            path: self.path,
            is_within: self.path.is_clip,
            is_pen_moved: self.is_pen_moved,
            is_line_moved: self.is_line_moved,
            is_in_text,
            knockout: match is_in_text {
                true => self.knockout,
                false => Knockout::default(),
            },
            ..Held::default()
        }
    }

    /// Whether what is painted now is an element of a text object.
    fn is_text(&self) -> bool {
        self.is_in_text || self.clips.is_open()
    }

    /// Its first operator is about to run: `is_boxed` says whether it is clipped to a box
    /// of its own, where it is a form.
    pub(super) fn begins(&mut self, is_boxed: bool) {
        let has_begun = mem::replace(&mut self.has_begun, true);
        if !has_begun && !is_boxed && self.as_one == AsOne::No {
            self.as_one = AsOne::Whole;
        }
    }

    /// `operation`, which is `now`, is about to run, where `saves` saves are open and
    /// nothing shows that is not kept where that `is_hidden`.
    pub(super) fn reads(
        &mut self,
        operation: &Operation<'_>,
        (now, saves, is_hidden): (Now, usize, bool),
        edits: &mut Edits,
    ) {
        (self.now, self.is_hidden) = (now, is_hidden);
        self.is_unended |= operation.operator == b"BI" && !operation.complete;
        self.deepest = self.deepest.max(saves);
        match operation.operator {
            b"q" if self.saves < MAX_SAVED_STATES => {
                self.saves += 1;
                self.clips.save();
            }
            b"Q" if self.saves > 0 => {
                self.saves -= 1;
                self.clips.restore();
            }
            b"Q" => self.strays.add(edits.place()),
            b"BT" => {
                match self.is_text() {
                    true => self.knockout.is_mixed = true,
                    false => self.knockout = Knockout::default(),
                }
                self.clips.begin();
                (self.is_pen_moved, self.is_line_moved) = (false, false);
            }
            b"ET" => self.end_text(edits),
            b"Td" | b"TD" if takes_numbers(operation, 2) => self.move_line(operation, edits),
            b"T*" => self.move_line(operation, edits),
            b"Tm" if takes_numbers(operation, 6) => {
                (self.is_pen_moved, self.is_line_moved) = (false, false);
            }
            b"W" | b"W*" => self.path.is_clip = true,
            b"n" => {
                let made = mem::take(&mut self.made);
                self.end_path(made.is_open, edits);
            }
            _ if constructs(operation) => {
                self.path.goes_on(operation);
                self.made.is_open = true;
                self.made.places.add(edits.place());
            }
            _ => {}
        }
    }

    /// A procedure that draws a glyph of the operator at hand is about to run `operation`.
    pub(super) fn passes(&mut self, operation: &Operation<'_>) {
        let path = self.passed.get_or_insert(self.path);
        match operation.operator {
            b"W" | b"W*" => path.is_clip = true,
            operator if ends_path(operator) => path.is_clip = false,
            _ if constructs(operation) => path.goes_on(operation),
            _ => {}
        }
    }

    /// The path has ended that was under construction, and a clip that waited is in force.
    /// Whether there was one: it ends the images that are put together.
    fn end_path(&mut self, is_open: bool, edits: &mut Edits) {
        if mem::take(&mut self.path.is_clip) && is_open {
            self.settle(edits);
        }
    }

    /// The operator at hand has run, and painted in `stands` where that is anywhere; where
    /// it `is_passed` it asks for a form that was not run.
    pub(super) fn has_run(&mut self, stands: Option<Stands>, is_passed: bool, edits: &mut Edits) {
        let painted = mem::take(&mut self.painted);
        // What is one is trimmed where it is drawn.
        let stands = match self.as_one {
            AsOne::No => stands,
            _ => stands.map(|_| Stands::Inside),
        };
        let is_outside = stands == Some(Stands::Outside);
        let shows_procedure = mem::take(&mut self.shows_procedure);
        let (now, passed) = (mem::take(&mut self.now), self.passed.take());
        let is_mixed = self.is_in_text || !matches!(now, Now::Shows(_));
        self.knockout.is_mixed |= is_mixed && !painted.each.is_empty();
        match now {
            Now::Nothing => {}
            Now::Paints => self.paint(stands, painted, edits),
            Now::Shows(show) => {
                let goes = self.show(show, stands, edits);
                self.has_procedures |= shows_procedure && !goes;
                match passed {
                    Some(passed) if goes => {
                        // A clip would wait still that ended there, or none that did not.
                        self.path.follows |= self.path.is_clip || passed.is_clip;
                        self.path.moved = Moved::BOTH;
                    }
                    passed => self.path = passed.unwrap_or(self.path),
                }
                self.takes(painted, goes, edits);
            }
            Now::Draws(..) if is_passed => self.stays_unread(),
            Now::Draws(object, _) => match self.went.take() {
                Some(true) => {
                    self.tally.removed += 1;
                    self.tally.gone.extend(object);
                    self.takes(painted, true, edits);
                }
                None if is_outside && self.is_unended => self.stays_unread(),
                None if is_outside => self.defers(painted, object, edits),
                _ => {
                    // What is outside and does not show anywhere needs no clip.
                    let is_seen = !is_outside || painted.shown.is_some();
                    self.stays(stands.map(|stands| if is_seen { stands } else { Stands::Inside }));
                    self.takes(painted, false, edits);
                }
            },
            Now::Shades(object) => {
                if is_outside {
                    self.tally.removed += 1;
                    self.tally.gone.extend(object);
                    edits.remove();
                } else {
                    self.stays(stands);
                }
                self.takes(painted, is_outside, edits);
            }
            Now::Ends => self.settle(edits),
        }
    }

    /// What the operator at hand paints stays, in `stands` where it paints anything.
    fn stays(&mut self, stands: Option<Stands>) {
        self.paints |= stands.is_some();
        // It is something else that has it stay where it is outside.
        self.crosses |= matches!(stands, Some(Stands::Across | Stands::Outside));
        self.tally.clipped += usize::from(stands == Some(Stands::Across));
    }

    /// The operator at hand stays that paints nobody knows where.
    fn stays_unread(&mut self) {
        (self.paints, self.is_unread) = (true, true);
        self.crosses |= !self.is_hidden;
    }

    /// The operator at hand paints the path that was under construction, and ends it.
    fn paint(&mut self, stands: Option<Stands>, painted: Painted, edits: &mut Edits) {
        let Made { is_open, places } = mem::take(&mut self.made);
        let goes = stands == Some(Stands::Outside);
        if goes {
            self.tally.removed += 1;
            // What ends there may not be where the path did.
            self.path.moved = Moved::BOTH;
            match self.path.is_clip || places.is_over {
                true => edits.write(&[], b"n"),
                false => places.take_out_with(edits),
            }
        }
        self.stays(stands.filter(|_| !goes));
        self.takes(painted, goes, edits);
        self.end_path(is_open, edits);
    }

    /// `show` has shown what it does. What it leaves of the text matrices is written where
    /// something goes on from there. Whether it goes.
    fn show(&mut self, show: Show, stands: Option<Stands>, edits: &mut Edits) -> bool {
        let is_known = show.is_whole && (stands.is_some() || !show.asks);
        let is_moot = stands.is_none() && self.is_pen_moved && show.moves.is_none();
        let goes = is_known && (stands == Some(Stands::Outside) || is_moot);
        if show.clips && stands.is_some() {
            let clipping = self.clips.gathered();
            clipping.is_asked = true;
            clipping.stays |= !goes;
        }
        if goes {
            self.tally.removed += usize::from(stands.is_some());
            edits.remove();
            if let Some(moves) = show.moves {
                self.set_line(&show.line, edits);
                edits.write_bytes(&moves);
                edits.write(&[], b"T*");
            }
            self.is_pen_moved = true;
            return true;
        }
        match is_known {
            true => self.stays(stands),
            false => self.stays_unread(),
        }
        if show.moves.is_some() {
            if self.set_line(&show.line, edits) {
                edits.keep();
            }
        } else if self.is_pen_moved {
            edits.write(&operands(&show.text), b"Tm");
            edits.keep();
            self.is_line_moved = show.line != show.text;
        }
        self.is_pen_moved = false;
        false
    }

    /// Has the line matrix be `line` as it was, where it is another: whether something is
    /// written for that, before the operator at hand.
    fn set_line(&mut self, line: &Matrix, edits: &mut Edits) -> bool {
        let is_moved = mem::take(&mut self.is_line_moved);
        if is_moved {
            edits.write(&operands(line), b"Tm");
        }
        is_moved
    }

    /// `operation` is about to move to another line, from where the one at hand was.
    fn move_line(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        if self.set_line(&operation.line_matrix, edits) {
            edits.keep();
        }
        self.is_pen_moved = false;
    }

    /// The text object ends at the `ET` at hand (9.4.1): where every glyph is gone that it
    /// was to clip by, nothing shows any more until the clip is restored.
    fn end_text(&mut self, edits: &mut Edits) {
        if self.clips.is_open() {
            self.settle(edits);
        }
        let Clipping { is_asked, stays } = self.clips.end();
        if !self.is_text() {
            self.knockout = Knockout::default();
        }
        if is_asked && !stays {
            self.path.follows |= self.made.is_open || self.path.is_clip;
            self.path.moved = Moved::BOTH;
            edits.keep();
            edits.write_bytes(b"0 0 m\nW\nn\n");
        }
    }

    /// The image at hand is to go, which `painted` is, and `object` where it is one.
    fn defers(&mut self, painted: Painted, object: Option<ObjRef>, edits: &mut Edits) {
        for Paint { image, knocks_out } in painted.each {
            self.knocks(knocks_out, true);
            if let Some(image) = image {
                let fate = Fate::Goes(edits.place(), object, !self.is_hidden);
                self.puts(image, fate, edits);
            }
        }
    }

    /// What the operator at hand paints is told, and whether it `goes` with that.
    fn takes(&mut self, painted: Painted, goes: bool, edits: &mut Edits) {
        if self.as_one != AsOne::No {
            self.whole.append(painted);
            return;
        }
        self.is_lost |= painted.is_over;
        for Paint { image, knocks_out } in painted.each {
            self.knocks(knocks_out, goes);
            match (image, goes) {
                (Some(image), true) => self.puts(image, Fate::Gone, edits),
                (Some(image), false) => self.puts(image, Fate::Stays, edits),
                (None, true) => self.ends(edits),
                (None, false) => self.settle(edits),
            }
        }
    }

    /// Something is painted that `knocks_out` as [`Paint::knocks_out`] says. Where the first
    /// in a text object is gone that lets through what is under it, what comes before the
    /// next such one is not painted as one with that any more.
    fn knocks(&mut self, knocks_out: Option<bool>, goes: bool) {
        let Some(knocks_out) = knocks_out.filter(|_| self.is_text()) else {
            return;
        };
        let text = &mut self.knockout;
        match (knocks_out, goes) {
            (true, true) => text.is_less = true,
            (true, false) => text.has_begun = true,
            (false, false) => self.is_lost |= text.is_less && !text.has_begun,
            (false, true) => {}
        }
        self.is_lost |= text.is_less && text.is_mixed;
    }

    /// An image is put together with those before it.
    fn puts(&mut self, image: Image, fate: Fate, edits: &mut Edits) {
        if self.run.is_full() && !self.run.is_left() {
            self.settle(edits);
        }
        self.run.add(image, fate);
    }

    /// Something else than an image goes with the operator at hand, after which a render
    /// began anew: so it does after a text object with nothing in it.
    fn ends(&mut self, edits: &mut Edits) {
        if !self.run.is_left() || self.run.is_ended() {
            return;
        }
        let place = (!self.is_text()).then(|| {
            let before = edits.place();
            edits.write(&[], b"BT");
            edits.write(&[], b"ET");
            // Which sets both (9.4.1).
            (self.is_pen_moved, self.is_line_moved) = (true, true);
            edits.place().since(&before)
        });
        self.run.end(place);
    }

    /// Something else was painted, or is about to be, and stays: what comes of the images
    /// before it is known.
    fn settle(&mut self, edits: &mut Edits) {
        let settled = self.run.settle();
        self.is_lost |= settled.is_lost;
        if settled.is_kept {
            (self.paints, self.is_kept) = (true, true);
            self.crosses |= settled.shows;
        }
        self.tally.removed += settled.gone.len();
        for (place, object) in settled.gone {
            self.tally.gone.extend(object);
            edits.take_back(place);
        }
        for place in settled.idle {
            edits.take_back(place);
        }
    }

    /// The page ends at the operator at hand, where `saves` saves are open: `clip` is
    /// written before everything else, in a `q` that has its `Q` after it.
    pub(super) fn enclose(
        &mut self,
        clip: &[(Vec<Token>, &[u8])],
        saves: usize,
        edits: &mut Edits,
    ) {
        let strays = mem::take(&mut self.strays);
        // Where no save may be written, or nothing after what there is, the clip is what
        // the page leaves.
        let is_saved = self.deepest <= MAX_OPEN_SAVES && !strays.is_over && !self.is_unended;
        if is_saved {
            edits.write_first(&[], b"q");
        }
        for (operands, operator) in clip {
            edits.write_first(operands, operator);
        }
        self.path.follows |= self.path.reads_unset;
        if !is_saved {
            return;
        }
        // Each would restore what is saved here.
        strays.take_out(edits);
        if self.made.is_open {
            edits.write(&[], b"n");
        }
        if self.clips.is_open() {
            edits.write(&[], b"ET");
        }
        for _ in 0..=saves {
            edits.write(&[], b"Q");
        }
    }

    /// Whether the form it is of is to go with what draws it: nothing stays in it, and
    /// nothing goes on from it. `of` says where a box stands.
    pub(super) fn goes(&self, of: impl FnOnce(Bounds) -> Stands) -> bool {
        if self.is_apart || self.is_within || self.path.is_clip {
            return false;
        }
        match self.as_one {
            AsOne::No => self.tally.removed > 0 && !self.paints,
            AsOne::Whole => !self.is_unread && self.whole.stands(of) == Some(Stands::Outside),
            AsOne::Part => false,
        }
    }

    /// What the operator at hand draws has ended, of which `held` was held: it `goes` with
    /// that, or is `within` now.
    pub(super) fn ended(&mut self, held: Held, goes: bool, within: ObjRef) {
        self.path = match goes {
            true => Path {
                moved: Moved::BOTH,
                ..self.path
            },
            false => held.path,
        };
        self.deepest = self.deepest.max(held.deepest);
        if !goes {
            self.is_lost |= held.is_lost;
            self.has_procedures |= held.has_procedures;
        }
        let is_mask = held.is_mask;
        if !is_mask {
            self.paints |= held.paints && !goes;
            self.crosses |= held.crosses && !goes;
            self.went = Some(goes);
            if held.is_in_text {
                self.knockout = held.knockout;
            }
        }
        let mut held = held;
        match held.as_one {
            _ if is_mask => {}
            // Its box is a clip.
            AsOne::No => self.painted.add(Paint {
                image: None,
                knocks_out: None,
            }),
            _ => {
                self.painted.append(mem::take(&mut held.whole));
                self.is_unread |= held.is_unread && self.as_one != AsOne::No;
            }
        }
        let mut tally = held.tally(within);
        if is_mask {
            // What is outside of it shows nowhere.
            tally.clipped = 0;
        }
        self.tally.add(tally);
    }

    /// What it came to, by itself and with what it draws, where it is `within`.
    pub(super) fn tally(self, within: ObjRef) -> Tally {
        let mut tally = self.tally;
        let left = [
            (self.is_unread, WhyLeft::Unread),
            (self.is_kept, WhyLeft::Together),
        ];
        let left = left.into_iter().filter(|(is_left, _)| *is_left);
        tally
            .left
            .extend(left.map(|(_, why)| TrimLeft { within, why }));
        tally
    }
}

/// The operands of the `Tm` that sets `m`.
fn operands(m: &Matrix) -> [Token; 6] {
    [m.a, m.b, m.c, m.d, m.e, m.f].map(Token::Number)
}

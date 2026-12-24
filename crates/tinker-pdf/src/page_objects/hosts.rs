//! Which run shows what of a paragraph that is set anew.
//!
//! Each word is shown where its run is in the stream. There it may be drawn before a box it
//! is moved onto, which then hides it, or under a clip that leaves nothing of the line it is
//! moved to; and a reader has a page's text in the order it is drawn in, so that a line whose
//! words are drawn here and there it may have in pieces. Where any of that would be, the runs
//! of the paragraph share out what stands on its lines anew, for each line to be drawn after
//! the one before it and the words of each one after another (`docs/design/text-editing.md`,
//! "Writing it back" and "What a reader has of the lines").

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::objects::{ObjectKind, StreamObjects, TextRun};
use tinker_pdf_shape::bidi::BaseDirection;

use super::carry::{Drawn, Known, Stream};
use super::claims::{Claimed, Sequence};
use super::clipped::{alike, Clips};
use super::cuts::{Item, Puts};
use super::elements::Elements;
use super::outlines::Point;
use super::paragraph::Found;
use super::plan::drawn_by;
use super::read::Area;
use super::read_back::{Claim, ReadBack};
use super::reflow::{Laid, Line, Moved, Put};
use super::setting::Set;
use super::stretch::{written, Stating, Stood};
use super::{PageObject, PageObjects, ShownGlyph};
use crate::structure::Declarations;
use crate::{DocumentEditor, Quad};

/// How many of the other things drawn between two runs of a paragraph are looked at by
/// themselves, for what they cover of it. All past them are taken to cover everything.
const OTHERS: usize = 64;

/// How often a way is tried anew with the lines stated that were read wrong by it.
const ROUNDS: usize = 3;

/// How much of a paragraph's lines may be left out of its turn, for all the rest to be drawn
/// one after another.
const LEFT: usize = 16;

/// The box of nothing, and that of everything.
const NOWHERE: Area = (
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
);
const EVERYWHERE: Area = (
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
    f64::INFINITY,
    f64::INFINITY,
);

/// The least box that holds two.
fn both(a: Area, b: Area) -> Area {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

/// What each run of a paragraph shows, by its place in the stream that draws it: one thing
/// after another, each with the number of the line it stands on.
pub(super) type Hosted = BTreeMap<usize, Vec<(usize, Item)>>;

/// A way of having a paragraph's runs show its lines.
#[derive(Clone, Debug, Default)]
pub(super) struct Way {
    pub(super) hosted: Hosted,
    /// The sequences that state no text any more, those of their letters that need it stated
    /// by themselves; and the last run in each.
    pub(super) dissolved: BTreeMap<usize, usize>,
    /// Which way the element the paragraph is of is to say that goes.
    pub(super) goes: Option<BaseDirection>,
    /// Whether a run may show what stood in other marked content than its own, that the same
    /// element claims.
    pub(super) is_alike: bool,
    /// The lines with something on them that is drawn under what else is painted there and
    /// not over it, or over that and not under it, whichever the text there was; or under a
    /// clip that cuts it.
    pub(super) covered: BTreeSet<usize>,
}

/// `glyph` `by` as far on as it stood, stated with the white space beside it that `laid` has
/// no glyph show, unless it `is_stated` with that already: one of the text of `others`.
fn kept(
    others: &Others<'_, '_>,
    laid: &Laid,
    glyph: &Stood,
    by: (f64, f64),
    is_stated: bool,
) -> Item {
    let own = Item::kept(glyph.run, glyph.glyph..glyph.glyph + 1, by);
    let beside = laid.beside.get(&(glyph.run, glyph.glyph));
    let Some([before, after]) = beside.filter(|_| !is_stated) else {
        return own;
    };
    let text = shown(others.objects, glyph).map_or("", |glyph| &*glyph.text);
    Item {
        states: Some([before, text, after].concat()),
        ends: true,
        ..own
    }
}

/// What is set anew of `laid`, and where.
fn puts(laid: &Laid) -> impl Iterator<Item = (Moved, Item)> + '_ {
    laid.puts.iter().map(|put| {
        let item = Item {
            run: put.beside.run,
            beside: put.beside.glyph,
            by: put.to.by,
            puts: Puts::Set(Rc::clone(&put.set)),
            states: None,
            ends: false,
        };
        (put.to, item)
    })
}

/// The glyphs of `found`, and where `laid` has each stand.
fn glyphs<'l>(
    found: &'l Found,
    laid: &'l Laid,
) -> impl Iterator<Item = (usize, &'l Stood, Option<Moved>)> + 'l {
    let lines = found.lines.iter().zip(&laid.glyphs).enumerate();
    lines.flat_map(|(line, ((stretch, _), to))| {
        let glyphs = stretch.glyphs.iter().zip(to);
        glyphs.map(move |(glyph, to)| (line, glyph, *to))
    })
}

/// What each run of `found`, the text of `others`, shows of that as it is `laid` out, where
/// each shows what it did and what is set as that: a line after another, and each along it
/// the way the run draws.
pub(super) fn at_home(found: &Found, laid: &Laid, others: &Others<'_, '_>) -> Way {
    // The runs that a sequence states.
    let mut stated: BTreeSet<usize> = BTreeSet::new();
    if !laid.beside.is_empty() {
        for (stretch, reading) in &found.lines {
            for unit in reading.units.iter().filter(|unit| unit.stated.is_some()) {
                let glyphs = stretch.glyphs.get(unit.glyphs.clone());
                stated.extend(glyphs.unwrap_or_default().iter().map(|glyph| glyph.run));
            }
        }
    }
    let mut places: BTreeMap<(usize, usize), (Moved, &Stood)> = BTreeMap::new();
    // Where each run begins, and whether it draws from the end of a line to where that does.
    let mut begins: BTreeMap<usize, (usize, f64, bool)> = BTreeMap::new();
    for (line, glyph, to) in glyphs(found, laid) {
        if let Some(to) = to {
            places.insert((glyph.run, glyph.glyph), (to, glyph));
        }
        let (on, from, turns) = begins.entry(glyph.run).or_insert((line, glyph.from, false));
        if *on == line && glyph.from != *from {
            *turns = glyph.from < *from;
        }
    }
    let none = begins.keys().map(|run| (*run, Vec::new()));
    let mut shown: BTreeMap<usize, Vec<(Moved, Item)>> = crate::sort::map(none);
    for ((run, _), (to, glyph)) in places {
        let shown = shown.entry(run).or_default();
        let own = kept(others, laid, glyph, to.by, stated.contains(&run));
        let last = shown.last_mut();
        match last.filter(|(last, item)| last.line == to.line && item.goes_on(&own)) {
            Some((_, last)) => last.extend(&own),
            None => shown.push((to, own)),
        }
    }
    for (to, item) in puts(laid) {
        shown.entry(item.run).or_default().push((to, item));
    }
    let hosted = shown.into_iter().map(|(run, mut items)| {
        let turns = begins.get(&run).is_some_and(|(_, _, turns)| *turns);
        crate::sort::by(&mut items, |(a, _), (b, _)| {
            let along = match turns {
                true => b.at.total_cmp(&a.at),
                false => a.at.total_cmp(&b.at),
            };
            a.line.cmp(&b.line).then(along)
        });
        let items = items.into_iter().map(|(to, item)| (to.line, item));
        (run, items.collect())
    });
    Way {
        hosted: crate::sort::map(hosted),
        ..Way::default()
    }
}

/// What the text of a page stands in, for all the paragraphs that are edited there.
pub(super) struct Standing<'p> {
    page: &'p PageObjects,
    editor: &'p DocumentEditor,
    tree: OnceCell<Tree<'p>>,
    /// By the forms a stream is drawn in: which things it draws that are not text, which of
    /// its clips are the same, and its kinds of runs.
    others: RefCell<BTreeMap<Vec<usize>, Rc<[usize]>>>,
    clips: RefCell<BTreeMap<Vec<usize>, Rc<[usize]>>>,
    kinds: RefCell<BTreeMap<Vec<usize>, Rc<Kinds<'p>>>>,
}

/// The structure tree over a page.
struct Tree<'p> {
    elements: Elements<'p>,
    /// Which of them have a writing mode of their own, of those asked.
    modes: RefCell<BTreeMap<usize, bool>>,
    /// How many paragraphs of what holds each go from the left, and how many from the
    /// right.
    go: BTreeMap<usize, [usize; 2]>,
}

impl<'p> Standing<'p> {
    /// Of `page`, as `editor` has the structure tree over it.
    pub(super) fn on(page: &'p PageObjects, editor: &'p DocumentEditor) -> Standing<'p> {
        Standing {
            page,
            editor,
            tree: OnceCell::new(),
            others: RefCell::default(),
            clips: RefCell::default(),
            kinds: RefCell::default(),
        }
    }

    fn tree(&self) -> &Tree<'p> {
        self.tree.get_or_init(|| {
            let elements = Elements::on(self.page, self.editor);
            let mut go: BTreeMap<usize, [usize; 2]> = BTreeMap::new();
            for own in &self.page.found().1 {
                let holders = own.sequences.iter().flatten();
                let holders = holders.filter_map(|of| elements.claimed.get(of));
                for holder in crate::sort::set(holders.map(|claimed| claimed.holder)) {
                    go.entry(holder).or_default()[usize::from(own.frame.rtl)] += 1;
                }
            }
            Tree {
                elements,
                modes: RefCell::default(),
                go,
            }
        })
    }

    fn kinds(&self, path: &[usize], stream: &Stream<'p>) -> Rc<Kinds<'p>> {
        if let Some(known) = self.kinds.borrow().get(path) {
            return Rc::clone(known);
        }
        let own = Rc::new(Kinds::of(stream, &self.tree().elements.claimed));
        let mut known = self.kinds.borrow_mut();
        Rc::clone(known.entry(path.to_vec()).or_insert(own))
    }

    /// What else is painted between the runs of `found`, which the last of `streams` draws,
    /// and the clips they are drawn under.
    pub(super) fn others<'h>(&self, found: &Found, streams: &'h [Stream<'p>]) -> Others<'h, 'p> {
        let objects = drawn_by(self.page, &found.path).unwrap_or_default();
        let all = self.others.borrow().get(&found.path).map(Rc::clone);
        let all = all.unwrap_or_else(|| {
            let is_other = |object: &PageObject| !matches!(object.kind, super::ObjectKind::Text(_));
            let all = objects.iter().enumerate();
            let all = all.filter(|(_, object)| is_other(object));
            let all: Rc<[usize]> = all.map(|(at, _)| at).collect();
            let mut known = self.others.borrow_mut();
            Rc::clone(known.entry(found.path.clone()).or_insert(all))
        });
        let runs = || found.glyphs().map(|glyph| glyph.run);
        let place = |run: usize| all.partition_point(|at| *at < run);
        let between = runs().min().map(place).zip(runs().max().map(place));
        let between = between.and_then(|(from, to)| all.get(from..to));
        let between = between.unwrap_or_default();
        let text: Vec<&Stood> = match between.is_empty() {
            true => Vec::new(),
            false => found.glyphs().collect(),
        };
        let mut others = Others::of(objects, between, &text);
        let same = || {
            let known = self.clips.borrow().get(&found.path).map(Rc::clone);
            known.unwrap_or_else(|| {
                let same = streams.last().map(|stream| alike(stream.read));
                let same = same.unwrap_or_default();
                let mut known = self.clips.borrow_mut();
                Rc::clone(known.entry(found.path.clone()).or_insert(same))
            })
        };
        let stands = |glyph: &Stood| corners(objects, glyph, (0.0, 0.0));
        others.clips = Clips::of(found, streams, same, stands);
        others
    }

    /// The element all of `found` is of, by its place in the structure tree, where that is
    /// one paragraph, has no writing mode of its own, and has no other part that goes
    /// another way than `rtl` says.
    pub(super) fn element(&self, found: &Found, rtl: bool) -> Option<usize> {
        let tree = self.tree();
        let holder = |of: &Option<Sequence>| Some(tree.elements.claimed.get(&(*of)?)?.holder);
        let mut holders = found.sequences.iter().map(holder);
        let first = holders.next()??;
        if holders.any(|other| other != Some(first)) {
            return None;
        }
        let mut go = *tree.go.get(&first)?;
        let own = &mut go[usize::from(found.frame.rtl)];
        *own = own.saturating_sub(1);
        if go[usize::from(!rtl)] > 0 {
            return None;
        }
        let claims = self.page.source.shared.claims();
        let holder = claims.holder(first).filter(|holder| holder.is_paragraph)?;
        let place = holder.place?;
        // What another page shows of it goes the way it did.
        let is_all = claims.element(place)?.is_on_one_page || found.frame.rtl == rtl;
        let mut modes = tree.modes.borrow_mut();
        let has_mode = modes.entry(place);
        let has_mode = *has_mode.or_insert_with(|| tree.elements.has_writing_mode(place));
        (is_all && !has_mode).then_some(place)
    }
}

/// What tells of the runs of a stream whether one may show what another does.
pub(super) struct Kinds<'s> {
    read: &'s StreamObjects,
    pub(super) stating: Stating<'s>,
    /// The first sequence that says of what stands in it what each does.
    alike: Vec<usize>,
    /// How many objects stand in each sequence, and how many of those in none inside it.
    holds: Vec<(usize, usize)>,
}

/// What has to be the same of two runs for one to show what the other does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Kind {
    scope: Option<usize>,
    /// The operator whose group masks it.
    mask: Option<(usize, usize)>,
    /// Whether it is filled and stroked with a black no operator chooses.
    black: [bool; 2],
    /// How its text space is turned and stretched on the page, and whether it goes down a
    /// column.
    turned: [u64; 4],
    is_vertical: bool,
    /// Itself, where no other shows what it does.
    alone: Option<usize>,
}

/// What a sequence says of what stands in it, itself and those around it.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Scope<'a> {
    /// One with no number, by how it is written.
    Written(Option<usize>, &'a [u8]),
    /// One that has a number: its tag, its language and the element that claims it.
    Claimed(
        Option<usize>,
        &'a [u8],
        Option<&'a str>,
        Option<Option<usize>>,
    ),
}

impl<'s> Kinds<'s> {
    /// Those of what `stream` draws, whose marked content is `claimed`.
    fn of(stream: &Stream<'s>, claimed: &BTreeMap<Sequence, Claimed>) -> Kinds<'s> {
        let read = stream.read;
        // A sequence is begun inside the one around it, which is before it.
        let mut alike: Vec<usize> = Vec::with_capacity(read.scopes.len());
        let mut known = BTreeMap::new();
        for (at, scope) in read.scopes.iter().enumerate() {
            let around = scope.around.and_then(|around| alike.get(around).copied());
            let props = scope.props.as_ref();
            let says = props.is_some_and(|props| {
                let texts = [&props.actual_text, &props.alt, &props.expansion];
                texts.iter().any(|text| text.is_some()) || props.associated_files.is_some()
            });
            let number = props.and_then(|props| Some((props.stream, props.mcid?)));
            let own = match number {
                Some(number) => {
                    let lang = props.and_then(|props| props.lang.as_deref());
                    let element = claimed.get(&number).map(|claimed| claimed.element);
                    Scope::Claimed(around, &scope.tag, lang, element)
                }
                None => Scope::Written(around, stream.written(&scope.begin)),
            };
            alike.push(if says {
                at
            } else {
                *known.entry(own).or_insert(at)
            });
        }
        let mut holds = vec![(0, 0); read.scopes.len()];
        for object in &read.objects {
            if let Some(own) = object.scope.and_then(|scope| holds.get_mut(scope)) {
                *own = (own.0 + 1, own.1 + 1);
            }
        }
        for (at, scope) in read.scopes.iter().enumerate().rev() {
            let (all, _) = holds.get(at).copied().unwrap_or_default();
            let around = scope.around.filter(|around| *around < at);
            if let Some(around) = around.and_then(|around| holds.get_mut(around)) {
                around.0 += all;
            }
        }
        Kinds {
            read,
            stating: Stating::of(read),
            alike,
            holds,
        }
    }

    fn run(&self, run: usize) -> Option<&'s TextRun> {
        match &self.read.objects.get(run)?.kind {
            ObjectKind::Text(run) => Some(run),
            _ => None,
        }
    }

    /// Whether the sequence `scope` states a text and does nothing else, and nothing stands
    /// in it but `runs` runs that show `glyphs` glyphs.
    fn is_plain(&self, scope: usize, runs: usize, glyphs: usize) -> bool {
        let own = self.read.scopes.get(scope);
        let own = own.filter(|own| own.end.is_some());
        let says = own.and_then(|own| own.props.as_ref()).is_some_and(|props| {
            let others = [&props.alt, &props.lang, &props.expansion];
            let has_others = others.iter().any(|text| text.is_some());
            let is_other = props.mcid.is_some() || props.associated_files.is_some();
            props.actual_text.is_some() && !has_others && !is_other
        });
        let shown = self.stating.holds(scope).map(|(_, glyphs, _)| glyphs);
        says && shown == Some(glyphs) && self.holds.get(scope) == Some(&(runs, runs))
    }
}

/// What `object` paints that text may be under or over, as long as there are any `left` to
/// be looked at.
fn painted(object: &PageObject, left: &mut usize) -> Area {
    if *left == 0 {
        return EVERYWHERE;
    }
    *left -= 1;
    match &object.kind {
        super::ObjectKind::Text(_)
        | super::ObjectKind::Path {
            fill: None,
            stroke: false,
            ..
        } => NOWHERE,
        super::ObjectKind::Form {
            children,
            passed_over: false,
            ..
        } => {
            let mut area = NOWHERE;
            for child in children {
                area = both(area, painted(child, left));
                if *left == 0 {
                    break;
                }
            }
            area
        }
        super::ObjectKind::Form { .. } | super::ObjectKind::Shading { .. } => {
            object.visible.unwrap_or(EVERYWHERE)
        }
        _ => object.visible.unwrap_or(NOWHERE),
    }
}

/// Something else that is drawn between the runs of a paragraph.
struct Other {
    /// Its place in the stream, and what it paints.
    at: usize,
    area: Area,
    /// Whether the paragraph's text is over it, as that is which stood there, or under it:
    /// `None` where some was the one and some the other.
    is_under: Option<bool>,
}

impl Other {
    /// Whether text in `area`, whose em is `em`, stands on it: with more than a quarter of
    /// that, or of itself where it is less, each way. What a line under a word or through it
    /// covers of that is as good as nothing.
    fn holds(&self, area: &Area, em: f64) -> bool {
        let wide = self.area.2.min(area.2) - self.area.0.max(area.0);
        let tall = self.area.3.min(area.3) - self.area.1.max(area.1);
        let least = |own: f64| own.min(em) / 4.0;
        wide > least(area.2 - area.0) && tall > least(area.3 - area.1)
    }
}

/// All of those, among the objects of the stream that draws it, and the clips it is under.
pub(super) struct Others<'h, 'p> {
    objects: &'p [PageObject],
    painted: Vec<Other>,
    /// The first that was not looked at.
    rest: usize,
    /// The least em of the text.
    em: f64,
    clips: Option<Clips<'h, 'p>>,
}

impl<'p> Others<'_, 'p> {
    /// Those at `places` of `objects`, between the runs that show the glyphs of `text`, which
    /// is under no clip.
    fn of(objects: &'p [PageObject], places: &[usize], text: &[&Stood]) -> Self {
        let mut left = OTHERS;
        let ems = text.iter().map(|glyph| glyph.on.tall);
        let mut out = Others {
            objects,
            painted: Vec::new(),
            rest: usize::MAX,
            em: ems.fold(f64::INFINITY, f64::min),
            clips: None,
        };
        let stands = |glyph: &&Stood| {
            let stands = corners(objects, glyph, (0.0, 0.0));
            (glyph.run, stands.map_or(NOWHERE, bounds))
        };
        let text: Vec<(usize, Area)> = text.iter().map(stands).collect();
        for at in places {
            if left == 0 {
                out.rest = *at;
                break;
            }
            let object = objects.get(*at);
            let mut other = Other {
                at: *at,
                area: object.map_or(NOWHERE, |object| painted(object, &mut left)),
                is_under: Some(true),
            };
            let on = text.iter().filter(|(_, area)| other.holds(area, out.em));
            let mut on = on.map(|(run, _)| run > at);
            if let Some(first) = on.next() {
                other.is_under = on.all(|is_after| is_after == first).then_some(first);
            }
            out.painted.push(other);
        }
        out
    }

    /// Whether whatever shows something is over and under all of them as what stood there was,
    /// and under the same clip.
    fn is_none(&self) -> bool {
        self.painted.is_empty() && self.clips.as_ref().is_none_or(Clips::is_one)
    }

    /// From where to where in the stream what stands between `corners` on the line `line` now,
    /// and the run at `home` showed, may be drawn for it to be over and under them as what
    /// stood there was, and under no clip that cuts it.
    fn free(&self, home: usize, line: usize, corners: [Point; 4]) -> Range<usize> {
        let as_it_is = home..home + 1;
        if home >= self.rest {
            return as_it_is;
        }
        let clips = self.clips.as_ref();
        let free = clips.map_or(0..usize::MAX, |clips| clips.free(home, line, corners));
        let mut free = within(free, 0..self.rest);
        let area = bounds(corners);
        let on = |other: &&Other| other.holds(&area, self.em);
        for other in self.painted.iter().filter(on) {
            match other.is_under.unwrap_or(home > other.at) {
                true => free.start = free.start.max(other.at + 1),
                false => free.end = free.end.min(other.at),
            }
        }
        if free.is_empty() {
            as_it_is
        } else {
            free
        }
    }

    /// The same of what `put` shows, each glyph of which stands between corners of its own.
    fn free_put(&self, put: &Put) -> Range<usize> {
        if self.is_none() {
            return 0..self.rest;
        }
        let stands = put.spans.iter();
        let stands = stands.filter_map(|span| corners_of(self.objects, put, *span));
        let free = stands.map(|corners| self.free(put.beside.run, put.to.line, corners));
        free.fold(0..usize::MAX, within)
    }

    /// The lines `found` has as it is `laid` out with something on them that is not over and
    /// under these as what stood there was, or is under a clip that cuts it, where each run
    /// shows what it did.
    pub(super) fn covered(&self, found: &Found, laid: &Laid) -> BTreeSet<usize> {
        if self.is_none() {
            return BTreeSet::new();
        }
        let kept = glyphs(found, laid).filter_map(|(_, glyph, to)| {
            let to = to?;
            let stands = corners(self.objects, glyph, to.by)?;
            let free = self.free(glyph.run, to.line, stands);
            Some((to.line, glyph.run, free))
        });
        let puts = laid.puts.iter();
        let puts = puts.map(|put| (put.to.line, put.beside.run, self.free_put(put)));
        let covered = kept
            .chain(puts)
            .filter(|(_, run, free)| !free.contains(run));
        crate::sort::set(covered.map(|(line, _, _)| line))
    }

    /// The first of the runs that by `way` are to show the paragraph as it is `laid` out that
    /// is under a clip which cuts something there is to see of what it shows.
    pub(super) fn cut(&self, laid: &Laid, way: &Way) -> Option<usize> {
        let clips = self.clips.as_ref()?;
        let of = |set: &Rc<Set>, (x, y): (f64, f64)| (Rc::as_ptr(set), x.to_bits(), y.to_bits());
        let puts = laid.puts.iter();
        let puts = puts.map(|put| (of(&put.set, put.to.by), put));
        let puts: BTreeMap<_, &Put> = crate::sort::map(puts);
        let is_seen = |text: &str| text.is_empty() || !text.trim().is_empty();
        let stands = |item: &Item| -> Vec<[Point; 4]> {
            match &item.puts {
                Puts::Kept(places) => {
                    let run = shown_by(self.objects, item.run);
                    let glyphs = run.and_then(|glyphs| glyphs.get(places.clone()));
                    let glyphs = glyphs.unwrap_or_default().iter();
                    let seen = glyphs.filter(|glyph| is_seen(&glyph.text));
                    seen.map(|glyph| moved(glyph.quad, item.by)).collect()
                }
                Puts::Set(set) => {
                    let put = puts.get(&of(set, item.by));
                    let glyphs = put.into_iter().flat_map(|put| {
                        let glyphs = put.spans.iter().zip(set.shown());
                        let seen = glyphs.filter(|(_, glyph)| is_seen(&glyph.text));
                        seen.filter_map(|(span, _)| corners_of(self.objects, put, *span))
                    });
                    glyphs.collect()
                }
            }
        };
        let is_cut = |items: &Vec<(usize, Item)>, run: usize| {
            let items = items.iter();
            let stands = items
                .flat_map(|(line, item)| stands(item).into_iter().map(|corners| (*line, corners)));
            clips.cuts(run, stands)
        };
        let mut hosted = way.hosted.iter();
        hosted.find_map(|(run, items)| is_cut(items, *run).then_some(*run))
    }
}

/// The glyphs of the run at `run` among `objects`.
fn shown_by(objects: &[PageObject], run: usize) -> Option<&[ShownGlyph]> {
    match &objects.get(run)?.kind {
        super::ObjectKind::Text(run) => Some(&run.glyphs),
        _ => None,
    }
}

/// `glyph` as the page has it, a glyph of a run of `objects`.
fn shown<'p>(objects: &'p [PageObject], glyph: &Stood) -> Option<&'p ShownGlyph> {
    shown_by(objects, glyph.run)?.get(glyph.glyph)
}

/// The corners of `quad`, in order round it, `by` as far on.
fn moved(quad: Quad, (x, y): (f64, f64)) -> [Point; 4] {
    [quad.ll, quad.lr, quad.ur, quad.ul].map(|corner| (corner.0 + x, corner.1 + y))
}

/// Those `glyph` has on the page, a glyph of a run of `objects`, `by` as far on.
fn corners(objects: &[PageObject], glyph: &Stood, by: (f64, f64)) -> Option<[Point; 4]> {
    Some(moved(shown(objects, glyph)?.quad, by))
}

/// Those of what `put` has stand from `from` to `to` along its line, from where it begins.
fn corners_of(objects: &[PageObject], put: &Put, (from, to): (f64, f64)) -> Option<[Point; 4]> {
    let (own, on) = (shown(objects, &put.beside)?.quad, &put.beside.on);
    // As tall as the glyph is that it is placed by.
    let (first, second) = match on.vertical {
        true => (own.ul, own.ur),
        false => (own.ll, own.ul),
    };
    let corners = [(first, from), (first, to), (second, to), (second, from)];
    Some(corners.map(|(begins, along)| {
        let (x, y) = on.point((along, 0.0));
        (begins.0 + x + put.to.by.0, begins.1 + y + put.to.by.1)
    }))
}

/// The least box that holds `corners`.
fn bounds(corners: [Point; 4]) -> Area {
    let corners = corners.into_iter();
    corners.fold(NOWHERE, |area, (x, y)| both(area, (x, y, x, y)))
}

/// What is both in `a` and in `b`.
fn within(a: Range<usize>, b: Range<usize>) -> Range<usize> {
    a.start.max(b.start)..a.end.min(b.end)
}

/// Things drawn one after another, and from where to where in the stream they may be, for
/// what else is painted where they stand.
#[derive(Clone)]
struct Group {
    items: Vec<Item>,
    free: Range<usize>,
}

/// Something that stands on a line of a paragraph: which line and from where to where along
/// it.
struct Thing {
    line: usize,
    from: f64,
    to: f64,
    group: Group,
}

/// A paragraph set anew, and what may show what of it.
pub(super) struct Hosts<'h, 'p> {
    standing: &'h Standing<'p>,
    known: &'h Known,
    streams: &'h [Stream<'p>],
    /// The last of them, which draws it.
    stream: &'h Stream<'p>,
    kinds: Rc<Kinds<'p>>,
    found: &'h Found,
    laid: &'h Laid,
    /// Its runs, in the order they are drawn: with which of its glyphs word spacing goes,
    /// and `None` for one no glyph of is known to be written where.
    runs: BTreeMap<usize, Option<Vec<bool>>>,
    others: &'h Others<'h, 'p>,
    /// Its lines, by their numbers.
    lines: BTreeMap<usize, Line>,
    /// Those that are one it had, all of that and nothing else moved as one, and are to be
    /// left so: from the first of the runs that show each to the last.
    whole: BTreeMap<usize, (usize, usize)>,
    /// The sequences each letter of may say by itself what it stands for.
    plain: BTreeMap<usize, usize>,
}

/// Which runs of a paragraph may show what others do.
struct Sharing {
    /// Those of each kind, in the order they are drawn, and which kind each is of.
    of: Vec<Vec<usize>>,
    kinds: BTreeMap<usize, usize>,
    /// Those no other shows anything of, nor they of another.
    alone: BTreeSet<usize>,
}

/// Something to be shown by one run, and of what line it is.
struct Part {
    line: usize,
    group: Group,
    /// The run that shows it as it is, the last of them where those are several.
    home: usize,
    /// Which runs may, by their kind.
    kind: usize,
    /// From where to where in the stream it is drawn in its turn, nowhere where it cannot
    /// be; the run that shows it where it is left out of that; and whether what else is
    /// painted there covers it in either.
    turn: Range<usize>,
    out: usize,
    is_covered: bool,
}

/// Has a sequence around `items` state `text` for them, and none inside it.
fn state(items: &mut [Item], text: &str) {
    for item in items.iter_mut() {
        (item.states, item.ends) = (None, false);
    }
    if let Some(first) = items.first_mut() {
        first.states = Some(text.to_owned());
    }
    if let Some(last) = items.last_mut() {
        last.ends = true;
    }
}

/// Puts `group`, which stands next on a line from the left on, to what stands `on` it
/// already: to the last of that where they are glyphs of one run that follow one another
/// there and may be drawn from and to the same places. Says whether those go back from the
/// right to the left, where they go any way, as `turns` does of the last.
fn join(on: &mut Vec<Group>, group: Group, turns: Option<bool>) -> Option<bool> {
    let own = on.last_mut().filter(|own| own.free == group.free);
    if let (Some(own), Some((next, rest))) = (own, group.items.split_first()) {
        let is_one = own.items.len() == 1;
        if let Some(last) = own.items.last_mut() {
            if turns != Some(true) && last.goes_on(next) {
                last.extend(next);
                own.items.extend(rest.iter().cloned());
                return rest.is_empty().then_some(false);
            }
            if turns != Some(false) && is_one && rest.is_empty() && next.goes_on(last) {
                let mut both = next.clone();
                both.extend(last);
                *last = both;
                return Some(true);
            }
        }
    }
    on.push(group);
    None
}

/// Puts `group` to the last of what stands `on` a line, over which some of it stands: each
/// is drawn over what it was drawn over. Says whether it has.
fn lay_over(on: &mut [Group], group: &Group) -> bool {
    let Some(own) = on.last_mut() else {
        return false;
    };
    let mut items = own.items.iter().chain(&group.items);
    if items.any(|item| item.states.is_some() || matches!(item.puts, Puts::Set(_))) {
        return false;
    }
    let mut items = std::mem::take(&mut own.items);
    items.extend(group.items.iter().cloned());
    crate::sort::by_key(&mut items, |item| (item.run, item.beside));
    for item in items {
        match own.items.last_mut().filter(|last| last.goes_on(&item)) {
            Some(last) => last.extend(&item),
            None => own.items.push(item),
        }
    }
    own.free = within(own.free.clone(), group.free.clone());
    true
}

/// Which of `parts` are left out of their turn, for each of the rest to be shown in that by
/// a run `of` its kind, one after another: the fewest there may be, and `None` where those
/// are more than `LEFT`.
fn out_of_turn(parts: &[Part], of: &[Vec<usize>]) -> Option<Vec<bool>> {
    // By how many of them have been so far, the run that shows the last of the others: the
    // earliest there is.
    let mut ends: [Option<usize>; LEFT + 1] = [None; LEFT + 1];
    if let Some(none) = ends.first_mut() {
        *none = Some(0);
    }
    let mut left: Vec<[bool; LEFT + 1]> = Vec::with_capacity(parts.len());
    for part in parts {
        let runs = of.get(part.kind)?;
        let shown = |after: usize| {
            let from = after.max(part.turn.start);
            let run = runs.get(runs.partition_point(|run| *run < from))?;
            Some(*run).filter(|run| part.turn.contains(run))
        };
        let mut is_left = [false; LEFT + 1];
        // The end with one fewer of them, before this.
        let mut fewer: Option<usize> = None;
        for (end, is_left) in ends.iter_mut().zip(&mut is_left) {
            let with = end.and_then(shown);
            *is_left = match (with, fewer) {
                (Some(with), Some(without)) => without < with,
                (with, _) => with.is_none(),
            };
            let next = if *is_left { fewer } else { with };
            fewer = std::mem::replace(end, next);
        }
        left.push(is_left);
    }
    let mut count = ends.iter().position(Option::is_some)?;
    let mut out = vec![false; parts.len()];
    for (out, is_left) in out.iter_mut().zip(&left).rev() {
        *out = is_left.get(count) == Some(&true);
        count = count.saturating_sub(usize::from(*out));
    }
    Some(out)
}

/// Which of `parts` stay with the runs that show them already: as many as may, one after
/// another.
fn in_turn(parts: &[Part]) -> Vec<bool> {
    let home = |at: usize| parts.get(at).map_or(0, |part| part.home);
    // For each number of them that follow one another the last, the earliest there is.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(parts.len());
    for (at, part) in parts.iter().enumerate() {
        if !part.turn.contains(&part.home) {
            before.push(None);
            continue;
        }
        let place = ends.partition_point(|end| home(*end) <= part.home);
        let last = place.checked_sub(1).and_then(|last| ends.get(last));
        before.push(last.copied());
        match ends.get_mut(place) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut stays = vec![false; parts.len()];
    let mut next = ends.last().copied();
    while let Some(at) = next {
        if let Some(own) = stays.get_mut(at) {
            *own = true;
        }
        next = before.get(at).copied().flatten();
    }
    stays
}

/// A way that was tried, and the lines a reader has wrong by it.
struct Tried {
    wrong: BTreeSet<usize>,
    way: Way,
}

impl Tried {
    /// Whether nothing is wrong with it.
    fn is_right(&self) -> bool {
        self.wrong.is_empty() && self.way.covered.is_empty()
    }

    /// Takes `way` for it where that has fewer lines covered, or as many and a reader fewer
    /// of them wrong, which are handed back.
    fn or(&mut self, way: Way, back: &ReadBack<'_, '_>) -> BTreeSet<usize> {
        let wrong = back.wrong(&way);
        let count = |way: &Way, wrong: &BTreeSet<usize>| (way.covered.len(), wrong.len());
        if count(&way, &wrong) < count(&self.way, &self.wrong) {
            let wrong = wrong.clone();
            *self = Tried { wrong, way };
        }
        wrong
    }
}

impl<'h, 'p> Hosts<'h, 'p> {
    /// For `found` as it is `laid` out, which the last of `streams` draws, and `others`
    /// between its runs.
    pub(super) fn of(
        (standing, others): (&'h Standing<'p>, &'h Others<'h, 'p>),
        known: &'h Known,
        streams: &'h [Stream<'p>],
        found: &'h Found,
        laid: &'h Laid,
    ) -> Option<Hosts<'h, 'p>> {
        let stream = streams.last()?;
        let kinds = standing.kinds(&found.path, stream);
        let runs = crate::sort::set(found.glyphs().map(|glyph| glyph.run));
        let runs = runs.into_iter().map(|run| {
            let own = kinds.read.objects.get(run);
            let own = own.zip(kinds.run(run)).and_then(|(object, own)| {
                let text = &object.state.graphics.text;
                let (font, _) = stream.names.named_font(text.font.as_deref()?)?;
                let glyphs = written(own, text, &font, &stream.names)?.into_iter();
                Some(glyphs.map(|glyph| glyph.moves.spaced).collect())
            });
            (run, own)
        });
        let mut hosts = Hosts {
            standing,
            known,
            streams,
            stream,
            found,
            laid,
            runs: crate::sort::map(runs),
            others,
            kinds,
            lines: BTreeMap::new(),
            whole: BTreeMap::new(),
            plain: BTreeMap::new(),
        };
        hosts.lines = hosts.lines();
        hosts.whole = hosts.whole();
        hosts.plain = hosts.plain();
        Some(hosts)
    }

    /// Every line it has now: those that are set anew, and those it had already.
    fn lines(&self) -> BTreeMap<usize, Line> {
        let anew = self.laid.lines.iter().cloned();
        let mut lines: BTreeMap<usize, Line> =
            crate::sort::map(anew.map(|line| (line.number, line)));
        for ((_, reading), to) in self.found.lines.iter().zip(&self.laid.glyphs) {
            let Some(to) = to.iter().flatten().next() else {
                continue;
            };
            let units = || reading.units.iter();
            let shown = units().filter(|unit| !unit.glyphs.is_empty());
            lines.entry(to.line).or_insert_with(|| Line {
                number: to.line,
                shows: shown.map(|unit| &*unit.text).collect(),
                says: units().map(|unit| &*unit.text).collect(),
            });
        }
        lines
    }

    /// The lines that are one the paragraph had, all of it and nothing else.
    fn whole(&self) -> BTreeMap<usize, (usize, usize)> {
        // What stands on each: the glyphs of so many lines, or texts set.
        let mut on: BTreeMap<usize, usize> = BTreeMap::new();
        let mut whole: Vec<(usize, (usize, usize))> = Vec::new();
        for ((stretch, _), to) in self.found.lines.iter().zip(&self.laid.glyphs) {
            let lines = crate::sort::set(to.iter().flatten().map(|to| to.line));
            for line in &lines {
                *on.entry(*line).or_default() += 1;
            }
            let first = to.first().copied().flatten();
            let as_one = |own: &Option<Moved>| {
                let own = own.zip(first);
                own.is_some_and(|(own, first)| (own.line, own.by) == (first.line, first.by))
            };
            let runs = || stretch.glyphs.iter().map(|glyph| glyph.run);
            if let (Some(to), true) = (first, to.iter().all(as_one)) {
                whole.extend(runs().min().zip(runs().max()).map(|runs| (to.line, runs)));
            }
        }
        for put in &self.laid.puts {
            *on.entry(put.to.line).or_default() += 1;
        }
        whole.retain(|(line, _)| on.get(line) == Some(&1));
        crate::sort::map(whole)
    }

    /// The sequences around what is set anew that each letter of may do without, each with
    /// the last run in it: nothing else stands in them, and one run may show all that does.
    fn plain(&self) -> BTreeMap<usize, usize> {
        #[derive(Default)]
        struct Own {
            glyphs: usize,
            runs: BTreeSet<usize>,
            is_whole: bool,
        }
        let mut all: BTreeMap<usize, Own> = BTreeMap::new();
        for (_, glyph, to) in glyphs(self.found, self.laid) {
            if let Some(scope) = self.kinds.stating.around(glyph.run) {
                let own = all.entry(scope).or_default();
                own.glyphs += 1;
                own.runs.insert(glyph.run);
                own.is_whole |= to.is_some_and(|to| self.whole.contains_key(&to.line));
            }
        }
        let plain = all.into_iter().filter_map(|(scope, own)| {
            let runs = own.runs.iter();
            let kinds = crate::sort::set(runs.map(|run| self.kind(*run, Some(scope), false)));
            let kind = kinds.first().copied().flatten();
            let is_one = kinds.len() == 1 && kind.is_some_and(|kind| kind.alone.is_none());
            let is_plain = self.kinds.is_plain(scope, own.runs.len(), own.glyphs);
            let last = own.runs.last().copied()?;
            (is_plain && !own.is_whole && is_one).then_some((scope, last))
        });
        crate::sort::map(plain)
    }

    /// The glyphs `places` of the line `line` of the paragraph, which are drawn as one, where
    /// they stand now; `None` where they do nowhere. `is_stated` says whether a sequence
    /// states them still.
    fn thing(&self, line: usize, places: Range<usize>, is_stated: bool) -> Option<Thing> {
        let (stretch, _) = self.found.lines.get(line)?;
        let glyphs = stretch.glyphs.get(places.clone())?.iter();
        let to = self.laid.glyphs.get(line)?.get(places)?;
        let first = to.first().copied().flatten()?;
        let mut thing = Thing {
            line: first.line,
            from: first.at,
            to: first.at,
            group: Group {
                items: Vec::new(),
                free: 0..self.others.rest,
            },
        };
        for (glyph, to) in glyphs.zip(to) {
            let Some(to) = to else {
                continue;
            };
            thing.to = thing.to.max(to.at + glyph.to - glyph.from);
            let Group { items, free } = &mut thing.group;
            if let Some(corners) = corners(self.others.objects, glyph, to.by) {
                let own = self.others.free(glyph.run, to.line, corners);
                *free = within(free.clone(), own);
            }
            let own = kept(self.others, self.laid, glyph, to.by, is_stated);
            match items.last_mut().filter(|last| last.goes_on(&own)) {
                Some(last) => last.extend(&own),
                None => items.push(own),
            }
        }
        Some(thing)
    }

    /// What stands on each line that is not left as it is, from the left on, with what is
    /// drawn as one of several things together.
    fn anew(&self) -> BTreeMap<usize, Vec<Group>> {
        let mut things: Vec<Thing> = Vec::new();
        for (line, (stretch, reading)) in self.found.lines.iter().enumerate() {
            let mut rest: Vec<bool> = vec![true; stretch.glyphs.len()];
            for unit in &reading.units {
                rest.get_mut(unit.glyphs.clone())
                    .unwrap_or_default()
                    .fill(false);
                let is_plain = |scope: &usize| self.plain.contains_key(scope);
                let is_stated = unit.stated.is_some_and(|scope| !is_plain(&scope));
                let Some(mut thing) = self.thing(line, unit.glyphs.clone(), is_stated) else {
                    continue;
                };
                if unit.stated.as_ref().is_some_and(is_plain) {
                    let glyphs = stretch.glyphs.get(unit.glyphs.clone());
                    let glyphs = glyphs.unwrap_or_default().iter();
                    let own = glyphs.clone().filter_map(|glyph| {
                        let own = self.kinds.run(glyph.run)?.glyphs.get(glyph.glyph)?;
                        Some(&*own.text)
                    });
                    if own.collect::<String>() != unit.text {
                        let beside =
                            |glyph: &Stood| self.laid.beside.get(&(glyph.run, glyph.glyph));
                        let beside: Vec<&[String; 2]> = glyphs.filter_map(beside).collect();
                        let before = beside.iter().map(|[before, _]| &**before);
                        let after = beside.iter().map(|[_, after]| &**after);
                        let text = before.chain([&*unit.text]).chain(after);
                        state(&mut thing.group.items, &text.collect::<String>());
                    }
                }
                things.push(thing);
            }
            // What is read as nothing is drawn all the same.
            let rest = rest.into_iter().enumerate().filter(|(_, rest)| *rest);
            things.extend(rest.filter_map(|(at, _)| self.thing(line, at..at + 1, true)));
        }
        for (put, (to, item)) in self.laid.puts.iter().zip(puts(self.laid)) {
            things.push(Thing {
                line: to.line,
                from: to.at,
                to: to.at + put.wide,
                group: Group {
                    free: self.others.free_put(put),
                    items: vec![item],
                },
            });
        }
        crate::sort::by(&mut things, |a, b| {
            a.line.cmp(&b.line).then(a.from.total_cmp(&b.from))
        });
        let mut out: BTreeMap<usize, Vec<Group>> = BTreeMap::new();
        // The line of the last of them, from where to where along it that stands, and
        // whether the glyphs of its run go back along it.
        let mut last: Option<(usize, (f64, f64), Option<bool>)> = None;
        for Thing {
            line,
            from,
            to,
            group,
        } in things
        {
            if self.whole.contains_key(&line) {
                continue;
            }
            let on = out.entry(line).or_default();
            let before = last.filter(|(before, _, _)| *before == line);
            let is_over = before.is_some_and(|(_, (begin, end), _)| {
                let least = (to - from).min(end - begin);
                end.min(to) - from > least / 2.0
            });
            let turns = match is_over && lay_over(on, &group) {
                true => None,
                false => join(on, group, before.and_then(|(_, _, turns)| turns)),
            };
            last = Some((line, (from, to), turns));
        }
        out
    }

    /// What kind of run the one at `run` is, where the sequence `without` is none any more;
    /// `is_alike` has two sequences be one where they say the same.
    fn kind(&self, run: usize, without: Option<usize>, is_alike: bool) -> Option<Kind> {
        let object = self.kinds.read.objects.get(run)?;
        let own = self.kinds.run(run)?;
        let mut scope = object.scope;
        if scope.is_some() && scope == without {
            scope = self.kinds.read.scopes.get(scope?)?.around;
        }
        if is_alike {
            scope = scope.and_then(|scope| self.kinds.alike.get(scope).copied());
        }
        let drawn = Drawn {
            streams: self.streams,
            state: &object.state,
        };
        let text = own.inside;
        let text = text.and_then(|text| self.kinds.read.texts.get(text));
        let stands = text.is_some_and(|text| !text.clips && !text.cut);
        let is_known = self.runs.get(&run).is_some_and(Option::is_some);
        let is_alone = object.read_later || !own.complete || !stands || !is_known;
        let matrix = &object.state.matrix;
        let turned = [matrix.a, matrix.b, matrix.c, matrix.d];
        Some(Kind {
            scope,
            mask: drawn.mask(self.known),
            black: drawn.begins_black(),
            // Of two noughts either is one.
            turned: turned.map(|own| (own + 0.0).to_bits()),
            is_vertical: own.vertical,
            alone: is_alone.then_some(run),
        })
    }

    /// Whether the runs of its lines follow one another from the right to the left: more of
    /// them than not, or the glyphs of each where a line has one.
    fn turns(&self) -> bool {
        let mut runs = [0usize; 2];
        let mut own = [0usize; 2];
        for (stretch, _) in &self.found.lines {
            let glyphs = stretch.glyphs.iter();
            let places: BTreeMap<(usize, usize), f64> =
                crate::sort::map(glyphs.map(|glyph| ((glyph.run, glyph.glyph), glyph.from)));
            let mut before: Option<(usize, f64, f64)> = None;
            for ((run, _), from) in places {
                let first = match before {
                    Some((last, first, at)) if last == run => {
                        if from != at {
                            own[usize::from(from < at)] += 1;
                        }
                        first
                    }
                    Some((_, first, _)) => {
                        if from != first {
                            runs[usize::from(from < first)] += 1;
                        }
                        from
                    }
                    None => from,
                };
                before = Some((run, first, from));
            }
        }
        let [on, back] = if runs == [0, 0] { own } else { runs };
        back > on
    }

    /// The way of showing the paragraph that has the fewest of its lines covered, that a
    /// reader has the most of them right by, and of those the first: `home`, where each run
    /// shows what it did; then those where each sequence shows what it did, one run after
    /// another along a line or back along it; then those where each element does.
    ///
    /// Where what a reader has of it is to be mended too, `mends`, come after them the same
    /// with the element the paragraph is of saying that it goes as `goes` has it, where that
    /// may be said; and then those where the lines that are read otherwise than they go are
    /// stated.
    ///
    /// A line that is what it was, and nothing is wrong with, is left so in all of these.
    /// One before it may have to wait for something that is painted after it: the last ways
    /// there are, are the same with no line left so.
    pub(super) fn best(mut self, home: Way, mends: bool, goes: Option<BaseDirection>) -> Way {
        let mut best = Tried {
            wrong: self.read_back().wrong(&home),
            way: home.clone(),
        };
        let is_right = |line: &usize| {
            let is_wrong = mends && best.wrong.contains(line);
            !is_wrong && !home.covered.contains(line)
        };
        self.whole.retain(|line, _| is_right(line));
        while !best.is_right() {
            self.plain = self.plain();
            self.better(&mut best, &home, mends, goes);
            if self.whole.is_empty() {
                break;
            }
            self.whole.clear();
        }
        best.way
    }

    /// Goes on from `best` to those, as far as there is better than that, each line that is
    /// `whole` left as it is.
    fn better(&self, best: &mut Tried, home: &Way, mends: bool, goes: Option<BaseDirection>) {
        let (back, anew, own) = (self.read_back(), self.anew(), self.turns());
        let orders = [(false, own), (false, !own), (true, own), (true, !own)];
        let way = |(is_alike, turns): (bool, bool), stated: &BTreeSet<usize>| {
            self.way(&home.hosted, &anew, (is_alike, turns), stated)
        };
        let ways = orders.map(|order| way(order, &BTreeSet::new()));
        let ways: Vec<Way> = ways.into_iter().flatten().collect();
        let said = goes
            .filter(|_| back.declared.directions.is_empty())
            .map(|goes| {
                let all = std::iter::once(home).chain(&ways);
                all.map(move |way| (way, Some(goes)))
            });
        let unsaid = ways.iter().map(|way| (way, None));
        for (way, goes) in unsaid.chain(said.into_iter().flatten()) {
            let way = Way {
                goes,
                ..way.clone()
            };
            best.or(way, &back);
            if best.is_right() {
                return;
            }
        }
        if !mends {
            return;
        }
        let goes = best.way.goes;
        for order in orders {
            let mut stated = BTreeSet::new();
            // A line that is stated may have those beside it read otherwise.
            for _ in 0..ROUNDS {
                let Some(way) = way(order, &stated) else {
                    break;
                };
                let wrong = best.or(Way { goes, ..way }, &back);
                if best.is_right() {
                    return;
                }
                let known = stated.len();
                stated.extend(wrong);
                if stated.len() == known {
                    break;
                }
            }
        }
    }

    fn read_back(&self) -> ReadBack<'_, 'p> {
        let page = self.standing.page;
        let claims = self.runs.keys().map(|run| {
            let object = self.others.objects.get(*run);
            let tree = &self.standing.tree().elements;
            let sequence = object.and_then(|object| tree.shown.around(object));
            let claimed = sequence.and_then(|own| tree.claimed.get(&own));
            let place = claimed.map(|claimed| claimed.place);
            (*run, Claim { sequence, place })
        });
        let claims: BTreeMap<usize, Claim> = crate::sort::map(claims);
        let sequences = claims.values().filter_map(|claim| claim.sequence);
        let source = &page.source;
        let directions = source
            .shared
            .directions(source.page.reference, &crate::sort::set(sequences));
        ReadBack {
            stream: self.stream,
            kinds: &self.kinds,
            claims,
            declared: Declarations {
                directions,
                ..Declarations::default()
            },
            lines: &self.lines,
            whole: &self.whole,
            plain: &self.plain,
            spaced: &self.runs,
        }
    }

    /// Which runs may show what others do: those that are `is_alike` or, but for that, of
    /// one sequence.
    fn sharing(&self, is_alike: bool) -> Option<Sharing> {
        let mut known: BTreeMap<Kind, usize> = BTreeMap::new();
        let mut out = Sharing {
            of: Vec::new(),
            kinds: BTreeMap::new(),
            alone: BTreeSet::new(),
        };
        for run in self.runs.keys() {
            let scope = self.kinds.read.objects.get(*run)?.scope;
            let without = scope.filter(|scope| self.plain.contains_key(scope));
            let kind = self.kind(*run, without, is_alike)?;
            out.alone.extend(kind.alone);
            let next = out.of.len();
            let kind = *known.entry(kind).or_insert(next);
            if kind == next {
                out.of.push(Vec::new());
            }
            out.of.get_mut(kind)?.push(*run);
            out.kinds.insert(*run, kind);
        }
        Some(out)
    }

    /// `group` of the line `line`, the turn of which is `turn`.
    fn part(
        &self,
        line: usize,
        group: Group,
        turn: &Range<usize>,
        sharing: &Sharing,
    ) -> Option<Part> {
        let homes = || group.items.iter().map(|item| item.run);
        let home = homes().max()?;
        let own = crate::sort::set(homes().map(|run| sharing.kinds.get(&run).copied()));
        let kind = own.first().copied().flatten().filter(|_| own.len() == 1);
        let runs = kind.and_then(|kind| sharing.of.get(kind));
        let runs = runs.map(Vec::as_slice).unwrap_or_default();
        let mut free = group.free.clone();
        let from = |at: usize| runs.partition_point(|run| *run < at);
        let there = runs.get(from(free.start)..from(free.end));
        let there = there.unwrap_or_default().iter();
        let nearest = there.min_by_key(|run| run.abs_diff(home));
        // Where no run that may show it is drawn there, it stays with its own.
        if nearest.is_none() {
            free = home..home + 1;
        }
        let turn = within(free, turn.clone());
        Some(Part {
            line,
            group,
            home,
            kind: kind.unwrap_or_default(),
            turn: if kind.is_some() { turn } else { 0..0 },
            out: nearest.copied().unwrap_or(home),
            is_covered: nearest.is_none(),
        })
    }

    /// Has each line that is not left as it is, and has on it what `anew` says, drawn after
    /// the one before it: all of that one after another from the left on, or where it
    /// `turns` from the right, and those of `stated` in a sequence that states them.
    ///
    /// A run may show what another does where they are `is_alike` or, but for that, of one
    /// sequence. What is shown as it was stays with its run where that has it in its turn.
    /// What no run may show in that stays with its own as well, or goes no further from it
    /// than what else is painted has it. As little as may be is left out for all the rest to
    /// be drawn in turn, and all of it where that is too much.
    fn way(
        &self,
        home: &Hosted,
        anew: &BTreeMap<usize, Vec<Group>>,
        (is_alike, turns): (bool, bool),
        stated: &BTreeSet<usize>,
    ) -> Option<Way> {
        let sharing = self.sharing(is_alike)?;
        // The first run of what is left as it is after each line.
        let mut after: BTreeMap<usize, usize> = BTreeMap::new();
        let mut next = usize::MAX;
        for line in self.lines.keys().rev() {
            after.insert(*line, next);
            if let Some((first, _)) = self.whole.get(line) {
                next = next.min(*first);
            }
        }
        let mut parts: Vec<Part> = Vec::new();
        let mut first = 0;
        for (line, says) in &self.lines {
            if let Some((_, last)) = self.whole.get(line) {
                first = first.max(*last);
                continue;
            }
            let turn = first..after.get(line)?.saturating_add(1);
            let on = anew.get(line).map(Vec::as_slice).unwrap_or_default();
            let mut on: Vec<&Group> = on.iter().collect();
            if turns {
                on.reverse();
            }
            if stated.contains(line) {
                let items = on.iter().flat_map(|group| group.items.iter().cloned());
                let free = on.iter().map(|group| group.free.clone());
                let mut all = Group {
                    items: items.collect(),
                    free: free.fold(0..usize::MAX, within),
                };
                state(&mut all.items, &says.says);
                let is_shared = |item: &Item| !sharing.alone.contains(&item.run);
                let is_shared = all.items.iter().all(is_shared);
                let part = self.part(*line, all, &turn, &sharing);
                let part = part.filter(|part| is_shared && !part.turn.is_empty());
                if let Some(part) = part {
                    parts.push(part);
                    continue;
                }
            }
            for group in on {
                if group.items.iter().any(|item| item.states.is_some()) {
                    parts.push(self.part(*line, group.clone(), &turn, &sharing)?);
                    continue;
                }
                for item in &group.items {
                    let one = Group {
                        items: vec![item.clone()],
                        free: group.free.clone(),
                    };
                    parts.push(self.part(*line, one, &turn, &sharing)?);
                }
            }
        }

        let mut hosted = home.clone();
        for items in hosted.values_mut() {
            items.retain(|(line, _)| self.whole.contains_key(line));
        }
        let covered = parts.iter().filter(|part| part.is_covered);
        let covered = crate::sort::set(covered.map(|part| part.line));
        let left = out_of_turn(&parts, &sharing.of);
        let left = left.unwrap_or_else(|| vec![true; parts.len()]);
        let (left, mut parts): (Vec<_>, Vec<_>) = parts
            .into_iter()
            .zip(left)
            .partition(|(_, is_left)| *is_left);
        for (part, _) in left {
            let items = part.group.items.into_iter().map(|item| (part.line, item));
            hosted.entry(part.out).or_default().extend(items);
        }
        // The last that may show each for what comes after it to have one that does.
        let mut next = usize::MAX;
        for (part, _) in parts.iter_mut().rev() {
            let runs = sharing.of.get(part.kind)?;
            let end = part.turn.end.min(next);
            let last = runs.partition_point(|run| *run < end).checked_sub(1)?;
            next = runs.get(last)?.saturating_add(1);
            part.turn.end = next;
        }
        let parts: Vec<Part> = parts.into_iter().map(|(part, _)| part).collect();
        let stays = in_turn(&parts);
        let mut from = 0;
        for (part, stays) in parts.into_iter().zip(stays) {
            let first = from.max(part.turn.start);
            let run = match stays && part.home >= first {
                true => part.home,
                false => {
                    let runs = sharing.of.get(part.kind)?;
                    *runs.get(runs.partition_point(|run| *run < first))?
                }
            };
            from = run;
            let items = part.group.items.into_iter().map(|item| (part.line, item));
            hosted.entry(run).or_default().extend(items);
        }
        for items in hosted.values_mut() {
            crate::sort::by_key(items, |(line, _)| *line);
        }
        Some(Way {
            hosted,
            dissolved: self.plain.clone(),
            goes: None,
            is_alike,
            covered,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What one of the runs of `kind` in `turn` may show, as the one at `home` does.
    fn part(kind: usize, home: usize, turn: Range<usize>) -> Part {
        let group = Group {
            items: Vec::new(),
            free: 0..usize::MAX,
        };
        Part {
            line: 0,
            group,
            home,
            kind,
            turn,
            out: home,
            is_covered: false,
        }
    }

    /// Whether the runs `of` each kind may show those of `parts` that are not `left` out, one
    /// after another.
    fn is_turned(parts: &[Part], left: &[bool], of: &[Vec<usize>]) -> bool {
        let mut from = 0;
        let rest = parts.iter().zip(left).filter(|(_, left)| !**left);
        rest.into_iter().all(|(part, _)| {
            let mut runs = of[part.kind].iter();
            let next = runs.find(|run| **run >= from && part.turn.contains(run));
            from = next.copied().unwrap_or(from);
            next.is_some()
        })
    }

    /// **As little as may be is left out for all the rest to be shown in turn**, whichever
    /// runs may show what.
    #[test]
    fn the_least_is_left_out_of_its_turn() {
        let any = || 0..usize::MAX;
        let of = [vec![1, 3, 5], vec![0], vec![4]];
        // The one run of its kind is drawn before all else, and it is not the first to be.
        let parts = [0, 0, 1, 2, 0].map(|kind| part(kind, 0, any()));
        let left = out_of_turn(&parts, &of).expect("a way");
        assert_eq!(left, [false, false, true, false, false]);

        let mut next = 1u64;
        let mut below = |end: usize| {
            next = next.wrapping_mul(6_364_136_223_846_793_005);
            next = next.wrapping_add(1_442_695_040_888_963_407);
            (next >> 33) as usize % end
        };
        for case in 0..500 {
            let mut of = [(); 3].map(|()| Vec::new());
            for run in 0..7 {
                of[below(3)].push(run);
            }
            let turn = |from: usize, long: usize| from..from + long;
            let parts: Vec<Part> = (0..6)
                .map(|_| part(below(3), 0, turn(below(4), below(9))))
                .collect();
            let ways = (0..1u32 << parts.len()).filter_map(|way| {
                let left = (0..parts.len()).map(|at| way & (1 << at) != 0);
                let left: Vec<bool> = left.collect();
                is_turned(&parts, &left, &of).then_some(way.count_ones())
            });
            let left = out_of_turn(&parts, &of).expect("a way");
            let count = left.iter().filter(|left| **left).count();
            assert!(is_turned(&parts, &left, &of), "{case}");
            assert_eq!(Some(count as u32), ways.min(), "{case}");
        }
    }

    /// More than a few that no run may show in their turn have all stay as it is.
    #[test]
    fn no_more_than_a_few_are_left_out() {
        let parts = |count: usize| -> Vec<Part> { (0..count).map(|_| part(0, 0, 0..0)).collect() };
        let of = [vec![0]];
        assert_eq!(out_of_turn(&parts(LEFT), &of), Some(vec![true; LEFT]));
        assert_eq!(out_of_turn(&parts(LEFT + 1), &of), None);
    }

    /// As many as may stay with the runs that show them, and none whose run is not one of
    /// those that may.
    #[test]
    fn as_many_stay_as_follow_one_another() {
        let parts = [5, 1, 2, 7, 3].map(|home| part(0, home, 0..8));
        assert_eq!(in_turn(&parts), [false, true, true, false, true]);
        let parts = [(1, 0..8), (2, 3..8), (4, 0..8)].map(|(home, turn)| part(0, home, turn));
        assert_eq!(in_turn(&parts), [true, false, true]);
    }

    /// Glyphs of one run that follow one another are drawn as one, back along a line too, as
    /// far as nothing painted under some of them has those drawn after it.
    #[test]
    fn glyphs_are_drawn_together_that_may_be() {
        let glyph = |at: usize, free: Range<usize>| Group {
            items: vec![Item::kept(4, at..at + 1, (1.0, 0.0))],
            free,
        };
        let drawn = |glyphs: [Group; 4]| -> Vec<Range<usize>> {
            let (mut on, mut turns) = (Vec::new(), None);
            for glyph in glyphs {
                turns = join(&mut on, glyph, turns);
            }
            let items = on.iter().flat_map(|group: &Group| &group.items);
            let places = items.map(|item| match &item.puts {
                Puts::Kept(places) => places.clone(),
                Puts::Set(_) => 0..0,
            });
            places.collect()
        };
        assert_eq!(drawn([2, 3, 4, 6].map(|at| glyph(at, 0..9))), [2..5, 6..7]);
        assert_eq!(drawn([5, 4, 3, 1].map(|at| glyph(at, 0..9))), [3..6, 1..2]);
        let on = |at: usize| glyph(at, if at == 3 || at == 4 { 6..9 } else { 0..9 });
        assert_eq!(drawn([2, 3, 4, 5].map(on)), [2..3, 3..5, 5..6]);
        assert_eq!(drawn([5, 4, 3, 2].map(on)), [5..6, 3..5, 2..3]);
    }

    /// **What moves onto something painted is drawn after that where the text on it was, and
    /// before it where that was**; and where its own run is where it cannot be both.
    #[test]
    fn text_is_drawn_over_what_it_was_over() {
        let other = |at, x: f64, is_under| Other {
            at,
            area: (x, 0.0, x + 10.0, 12.0),
            is_under,
        };
        let others = Others {
            objects: &[],
            em: 10.0,
            painted: vec![
                other(2, 0.0, Some(true)),
                other(5, 20.0, Some(false)),
                other(8, 40.0, None),
            ],
            rest: 12,
            clips: None,
        };
        let round = |(x0, y0, x1, y1): Area| [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let on = |x: f64| round((x + 1.0, 1.0, x + 5.0, 9.0));
        let free = |others: &Others<'_, '_>, run, stands| others.free(run, 0, stands);
        assert_eq!(free(&others, 1, on(0.0)), 3..12);
        assert_eq!(free(&others, 9, on(20.0)), 0..5);
        // Some of what stood there was over it and some was not.
        assert_eq!(free(&others, 9, on(40.0)), 9..12);
        assert_eq!(free(&others, 1, on(40.0)), 0..8);
        // Of nothing, everywhere; and of what nothing is known of, where it is.
        assert_eq!(free(&others, 1, on(60.0)), 0..12);
        assert_eq!(free(&others, 14, on(0.0)), 14..15);
        // A line under it is not what it stands on, however narrow it is; a box as narrow
        // as that is.
        let one = |area| Others {
            objects: &[],
            em: 10.0,
            painted: vec![Other {
                at: 2,
                area,
                is_under: Some(true),
            }],
            rest: 12,
            clips: None,
        };
        let line = one((0.0, 0.0, 100.0, 0.6));
        let narrow = (1.0, 0.0, 3.2, 10.0);
        assert_eq!(free(&line, 1, on(0.0)), 0..12);
        assert_eq!(free(&line, 1, round(narrow)), 0..12);
        assert_eq!(free(&one(narrow), 1, round(narrow)), 3..12);
    }
}

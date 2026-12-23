//! What a document says of a text beside what its glyphs read as: what stands for them,
//! what they are short for and what they are in other words (14.9.3 to 14.9.5), by the
//! marked-content sequences they stand in and by the elements that claim those; and what of
//! it is to be said once the text is another (`docs/design/text-editing.md`, "What states
//! the text").

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_content::MarkedProps;
use tinker_pdf_shape::bidi::drawn_reading;

use super::paragraph::{ideographic, joined};
use super::placeholders::one_line;
use super::plan::{drawn_by, is_removed, Plans, Wanted};
use super::sequence::Stated;
use super::setting::SOFT_HYPHEN;
use super::stretch::Stood;
use super::{ObjectKind, PageObject, PageObjects};

/// What may be said of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    /// What stands for it (14.9.4).
    ActualText,
    /// What it is short for (14.9.5).
    Expansion,
    /// What it is, in other words (14.9.3).
    Description,
}

impl Key {
    pub(super) const ALL: [Key; 3] = [Key::ActualText, Key::Expansion, Key::Description];

    /// The entry of a property list, or of an element, that says it.
    pub(super) fn name(self) -> &'static [u8] {
        match self {
            Key::ActualText => b"ActualText",
            Key::Expansion => b"E",
            Key::Description => b"Alt",
        }
    }
}

/// What something is to say of the text it stands around instead of what it does; `None`
/// for nothing.
pub(super) type Says = Vec<(Key, Option<String>)>;

/// Something that stands around text and may say something of it: a marked-content
/// sequence, or an element of the structure tree.
#[derive(Clone, Debug, Default)]
pub(super) struct Around {
    /// The one it stands in, whose place is before its own.
    pub(super) around: Option<usize>,
    /// What it says by each of [`Key::ALL`].
    pub(super) says: [Option<String>; 3],
    /// Whether all it stands around is on the page.
    pub(super) is_whole: bool,
}

impl Around {
    /// Whether it says anything.
    pub(super) fn is_said(&self) -> bool {
        self.says.iter().any(Option::is_some)
    }
}

/// Those that stand around text, by their places.
pub(super) type Arounds = BTreeMap<usize, Around>;

/// Adds to `all` the one at `at` and those around it, which `read` reads.
pub(super) fn gather(all: &mut Arounds, at: usize, mut read: impl FnMut(usize) -> Option<Around>) {
    let mut next = Some(at);
    while let Some(at) = next.filter(|at| !all.contains_key(at)) {
        let Some(own) = read(at) else {
            return;
        };
        next = own.around.filter(|around| *around < at);
        all.insert(at, own);
    }
}

/// What a list of a sequence says by each of [`Key::ALL`].
fn said_by(props: &MarkedProps) -> [&Option<String>; 3] {
    [&props.actual_text, &props.expansion, &props.alt]
}

/// A text that runs of one stream show, as it reads: each part of it with the run that
/// does, or with none for white space that only stands between two. A hyphen that is only
/// there because a line ends in it has a soft one after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Parts(Vec<(Option<usize>, String)>);

impl Parts {
    pub(super) fn add(&mut self, run: Option<usize>, text: &str) {
        match self.0.last_mut().filter(|(last, _)| *last == run) {
            Some((_, says)) => says.push_str(text),
            None => self.0.push((run, text.to_owned())),
        }
    }

    pub(super) fn append(&mut self, more: Parts) {
        for (run, text) in more.0 {
            self.add(run, &text);
        }
    }

    /// What the runs show that are of one thing, by what `of` has each be of.
    fn by(&self, of: &dyn Fn(usize) -> Option<usize>) -> BTreeMap<usize, String> {
        let mut out: BTreeMap<usize, String> = BTreeMap::new();
        // What the part before is of, and what stands between that and the next.
        let (mut last, mut between) = (None, "");
        for (run, text) in &self.0 {
            let Some(run) = run else {
                between = text;
                continue;
            };
            let own = of(*run);
            if let Some(own) = own {
                let says = out.entry(own).or_default();
                if last == Some(own) {
                    says.push_str(between);
                } else if !says.is_empty() {
                    says.push(' ');
                }
                says.push_str(text);
            }
            (last, between) = (own, "");
        }
        out
    }
}

/// A text of a page that takes the place of another.
#[derive(Clone, Debug)]
pub(super) struct Changed {
    /// The forms both are drawn inside, outermost first.
    pub(super) path: Vec<usize>,
    pub(super) was: Parts,
    pub(super) is: Parts,
    /// The runs that show something else.
    pub(super) touched: BTreeSet<usize>,
    /// Whether it is on one line, and every other text of the page like it changes with it.
    pub(super) is_every: bool,
}

impl Changed {
    /// Every run that shows any of it.
    pub(super) fn runs(&self) -> impl Iterator<Item = usize> + '_ {
        let parts = self.was.0.iter().chain(&self.is.0);
        let runs = parts.filter_map(|(run, _)| *run);
        runs.chain(self.touched.iter().copied())
    }

    /// What of it is of one thing, by what `of` has each run be of, before and after:
    /// where that is not the same to the last of its white space.
    fn by(&self, of: &dyn Fn(usize) -> Option<usize>) -> Vec<(usize, Held)> {
        let mut both: BTreeMap<usize, Held> = BTreeMap::new();
        for (at, text) in self.was.by(of) {
            both.entry(at).or_default().was = plain(&text);
        }
        for (at, text) in self.is.by(of) {
            both.entry(at).or_default().is = plain(&text);
        }
        let both = both.into_iter();
        both.filter(|(_, held)| held.was != held.is).collect()
    }
}

/// What a statement holds of a text that changes, before and after.
#[derive(Clone, Debug, Default)]
struct Held {
    was: String,
    is: String,
}

/// What those of `all` that say something of the texts `changed` are to say instead: `of`
/// has the innermost a run of one of them stands in.
///
/// Of several around a text that say what stands for it the outermost is read. That says
/// the new text in the place of the old, or where it did not say the old one nothing; and
/// one inside it, which nothing reads, says nothing any more. What a text is short for goes
/// with it, and a description stays unless it is the text itself.
pub(super) fn restated(
    changed: &[&Changed],
    all: &Arounds,
    of: &dyn Fn(&Changed, usize) -> Option<usize>,
) -> BTreeMap<usize, Says> {
    let is_every = changed.iter().all(|text| text.is_every);
    let mut out: BTreeMap<usize, Says> = BTreeMap::new();
    for (which, key) in Key::ALL.into_iter().enumerate() {
        let says = |at: usize| all.get(&at)?.says[which].as_deref();
        // Around each, itself among them, the outermost that says it and the innermost.
        let mut outer: BTreeMap<usize, usize> = BTreeMap::new();
        let mut inner: BTreeMap<usize, usize> = BTreeMap::new();
        for (at, own) in all {
            let is_said = own.says[which].is_some().then_some(*at);
            let around = |known: &BTreeMap<usize, usize>| known.get(&own.around?).copied();
            let (outermost, innermost) = (around(&outer).or(is_said), is_said.or(around(&inner)));
            outer.extend(outermost.map(|outermost| (*at, outermost)));
            inner.extend(innermost.map(|innermost| (*at, innermost)));
        }
        if outer.is_empty() {
            continue;
        }
        let held = |known: &BTreeMap<usize, usize>| {
            let mut held: BTreeMap<usize, Vec<Held>> = BTreeMap::new();
            for changed in changed {
                for (at, own) in changed.by(&|run| known.get(&of(changed, run)?).copied()) {
                    held.entry(at).or_default().push(own);
                }
            }
            held
        };
        if key == Key::Description {
            let mut whole = held(&inner);
            whole.extend(held(&outer));
            for (at, held) in whole {
                let [Held { was, is }] = &held[..] else {
                    continue;
                };
                let is_it = |text: &str| !text.trim().is_empty() && alike(was, text);
                if says(at).is_some_and(is_it) {
                    let is = Some(is.trim()).filter(|is| !is.is_empty());
                    out.entry(at)
                        .or_default()
                        .push((key, is.map(str::to_owned)));
                }
            }
            continue;
        }
        for (at, held) in held(&outer) {
            let text = says(at).unwrap_or_default();
            let is_sure = is_every && all.get(&at).is_some_and(|own| own.is_whole);
            let anew = match key {
                Key::ActualText => replaced(text, &held, is_every, is_sure),
                _ => None,
            };
            // What says something else of the same letters says it still.
            if anew.is_none() && held.iter().all(|held| alike(&held.was, &held.is)) {
                continue;
            }
            if anew.as_deref() != Some(text) {
                out.entry(at).or_default().push((key, anew));
            }
        }
        let mut inside: BTreeSet<usize> = BTreeSet::new();
        for changed in changed {
            for run in &changed.touched {
                let mut next = of(changed, *run);
                while let Some(at) = next.filter(|at| outer.get(at).is_some_and(|of| of != at)) {
                    if !inside.insert(at) {
                        break;
                    }
                    if says(at).is_some() {
                        out.entry(at).or_default().push((key, None));
                    }
                    next = all.get(&at).and_then(|own| own.around);
                }
            }
        }
    }
    out
}

/// `text` as a statement has it: on one line, and with no hyphen inside it that is only
/// there because a line ends in it.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut parts_a_word = false;
    for c in one_line(text).chars() {
        if c == SOFT_HYPHEN {
            parts_a_word = out.ends_with(['-', '\u{2010}']);
            continue;
        }
        if std::mem::take(&mut parts_a_word) {
            out.pop();
        }
        out.push(c);
    }
    out
}

/// A character of a text, and where it begins.
type Letter = (usize, char);

/// The characters of `text` that say what it does however it is broken into lines: all but
/// white space, and unless it is `on_one` line but the hyphens a word may be parted by.
fn letters(text: &str, on_one: bool) -> Vec<Letter> {
    let mut out: Vec<Letter> = Vec::new();
    let mut hyphen: Option<Letter> = None;
    for (at, c) in text.char_indices() {
        if c.is_whitespace() || c == SOFT_HYPHEN {
            continue;
        }
        // One that parts no word is a mark like others.
        out.extend(hyphen.take().filter(|_| !c.is_alphabetic()));
        let follows = out.last().is_some_and(|(_, last)| last.is_alphabetic());
        match !on_one && matches!(c, '-' | '\u{2010}') && follows {
            true => hyphen = Some((at, c)),
            false => out.push((at, c)),
        }
    }
    out
}

/// The texts of a page's paragraphs, to be told by what they hold.
pub(super) struct Told(Vec<Vec<Letter>>);

impl Told {
    pub(super) fn of<'t>(texts: impl IntoIterator<Item = &'t str>) -> Told {
        Told(texts.into_iter().map(|text| letters(text, false)).collect())
    }

    /// Those that hold `text`, by their places, however it and they are broken into lines.
    pub(super) fn holding(&self, text: &str) -> Vec<usize> {
        let wanted = letters(text, false);
        let holds = |own: &[Letter]| wanted.is_empty() || places(own, &wanted, 0).next().is_some();
        let texts = self.0.iter().enumerate();
        let held = texts.filter(|(_, own)| holds(own));
        held.map(|(at, _)| at).collect()
    }
}

/// Whether two texts are the same but for how they are broken into lines.
fn alike(a: &str, b: &str) -> bool {
    let (a, b) = (letters(a, false), letters(b, false));
    a.iter().map(|(_, c)| c).eq(b.iter().map(|(_, c)| c))
}

/// The places in `all`, from the one at `from` on, the letters `wanted` begin at.
fn places<'l>(
    all: &'l [Letter],
    wanted: &'l [Letter],
    from: usize,
) -> impl Iterator<Item = usize> + 'l {
    // How many of the first of them the ones up to each end in as well (Knuth, Morris and
    // Pratt), so that no letter of `all` is looked at twice.
    let mut again: Vec<usize> = Vec::with_capacity(wanted.len());
    let goes_on = |mut held: usize, c: char, again: &[usize]| loop {
        if wanted.get(held).is_some_and(|(_, next)| *next == c) {
            return held + 1;
        }
        match held.checked_sub(1) {
            Some(last) => held = again[last],
            None => return 0,
        }
    };
    for (at, (_, c)) in wanted.iter().enumerate() {
        let held = match at.checked_sub(1) {
            Some(last) => goes_on(again[last], *c, &again),
            None => 0,
        };
        again.push(held);
    }
    let (mut next, mut held) = (from, 0);
    std::iter::from_fn(move || {
        while let Some((_, c)) = all.get(next) {
            next += 1;
            held = goes_on(held, *c, &again);
            if held > 0 && held == wanted.len() {
                return Some(next - held);
            }
        }
        None
    })
}

/// Where in `all` each of `wanted` begins, each after the one before it in the first place
/// that `is_one`, for that and as many letters as it has.
fn in_order(
    all: &[Letter],
    wanted: &[Vec<Letter>],
    is_one: impl Fn(usize, usize) -> bool,
) -> Option<Vec<usize>> {
    let mut from = 0;
    let places = wanted.iter().map(|own| {
        let at = places(all, own, from).find(|at| is_one(*at, own.len()))?;
        from = at + own.len();
        Some(at)
    });
    places.collect()
}

/// Whether `count` letters of a text, the first of them the one at `at` of `all`, are not
/// part of a longer word.
fn is_apart(all: &[Letter], at: usize, count: usize) -> bool {
    let in_word = |c: &char| c.is_alphanumeric() && !ideographic(*c);
    let joins = |after: usize| {
        let before = after.checked_sub(1).and_then(|before| all.get(before));
        before
            .zip(all.get(after))
            .is_some_and(|((from, a), (to, b))| {
                from + a.len_utf8() == *to && in_word(a) && in_word(b)
            })
    };
    !joins(at) && !joins(at + count)
}

/// `text` with what stands for each of `held` in its place, one after another; `None` where
/// one of them is not there, or unless that `is_sure` where they could be others as well.
/// `on_one` says that they are each on one line.
fn replaced(text: &str, held: &[Held], on_one: bool, is_sure: bool) -> Option<String> {
    let all = letters(text, on_one);
    let wanted: Vec<Vec<Letter>> = held.iter().map(|own| letters(&own.was, on_one)).collect();
    if wanted.iter().any(Vec::is_empty) {
        // Nothing tells where in more than white space it would be.
        let [own] = held else {
            return None;
        };
        return all.is_empty().then(|| own.is.trim().to_owned());
    }
    let is_one = |at: usize, count: usize| on_one || is_apart(&all, at, count);
    let first = in_order(&all, &wanted, is_one)?;
    if !is_sure {
        // They are the only ones where looking from the end finds the same.
        let turned = |letters: &[Letter]| letters.iter().rev().copied().collect::<Vec<_>>();
        let back = |at: usize, count: usize| all.len() - at - count;
        let wanted: Vec<Vec<Letter>> = wanted.iter().rev().map(|own| turned(own)).collect();
        let last = in_order(&turned(&all), &wanted, |at, count| {
            is_one(back(at, count), count)
        })?;
        let last = last.iter().zip(&wanted);
        let last = last.rev().map(|(at, own)| back(*at, own.len()));
        if !first.iter().copied().eq(last) {
            return None;
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for ((at, own), held) in first.into_iter().zip(&wanted).zip(held) {
        let (span, with) = differs(text, &all[at..at + own.len()], (&held.was, own), &held.is);
        out.push_str(text.get(done..span.start)?);
        out.push_str(with);
        done = span.end;
    }
    out.push_str(text.get(done..)?);
    Some(out)
}

/// What of `text`, whose letters `shown` are the letters `own` of `was`, says otherwise
/// than `is` does, and what of `is` that does. What the two have in common at either end
/// stays as `text` has it.
fn differs<'t>(
    text: &str,
    shown: &[Letter],
    (was, own): (&str, &[Letter]),
    is: &'t str,
) -> (Range<usize>, &'t str) {
    let same = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
        let same = pairs.take_while(|(a, b)| a == b);
        same.map(|(a, _)| a.len_utf8()).sum()
    };
    let head = same(&mut was.chars().zip(is.chars()));
    let (rest, new) = (&was[head..], &is[head..]);
    let tail = same(&mut rest.chars().rev().zip(new.chars().rev()));
    let until = was.len() - tail;
    let end = |(at, c): &Letter| at + c.len_utf8();

    // From the last letter before what differs to the first one after it; and where there
    // is none, over as much of what else the old text has there as `text` has too.
    let before = own.partition_point(|(at, _)| *at < head);
    let after = own.partition_point(|(at, _)| *at < until);
    let (begin, from) = match before.checked_sub(1) {
        Some(last) => (end(&shown[last]), end(&own[last])),
        None => {
            let lead = was[head..own[0].0].chars().rev();
            let there = text[..shown[0].0].chars().rev();
            (shown[0].0 - same(&mut there.zip(lead)), head)
        }
    };
    let (stop, to) = match own.get(after) {
        Some((at, _)) => (shown[after].0, is.len() - (was.len() - at)),
        None => {
            let (last, own) = (end(&shown[own.len() - 1]), end(&own[own.len() - 1]));
            let trail = was[own..until.max(own)].chars();
            (
                last + same(&mut text[last..].chars().zip(trail)),
                is.len() - tail,
            )
        }
    };
    let with = &is[from..to.max(from)];
    let mut span = begin..stop.max(begin);
    // With all of it a space beside it goes.
    if with.trim().is_empty() && before == 0 && after == own.len() {
        let white = |c: Option<char>| c.filter(|c| c.is_whitespace()).map_or(0, char::len_utf8);
        match white(text[..span.start].chars().next_back()) {
            0 => span.end += white(text[span.end..].chars().next()),
            before => span.start -= before,
        }
    }
    (span, with)
}

/// The runs of a page that an edit list has show another text, by the stream each is in and
/// its place there: with that text as it reads, where the run is given it whole.
pub(super) type Runs = BTreeMap<Vec<usize>, BTreeMap<usize, String>>;

/// Those `plans` have of `page`.
pub(super) fn runs(page: &PageObjects, plans: &Plans<'_>) -> Runs {
    let mut out = Runs::new();
    for (path, plan) in plans {
        let objects = drawn_by(page, path).unwrap_or_default();
        for (index, wanted) in &plan.objects {
            match objects.get(*index).map(|object| &object.kind) {
                Some(ObjectKind::Text(_)) => {
                    if let Some(text) = given(wanted) {
                        out.entry(path.clone()).or_default().insert(*index, text);
                    }
                }
                Some(ObjectKind::Form { children, .. }) if wanted.removed => {
                    gone(children, &[path, &[*index][..]].concat(), &mut out);
                }
                _ => {}
            }
        }
    }
    out
}

/// What `wanted` has a run say, nothing where it says it in parts; `None` where that is
/// what it does.
fn given(wanted: &Wanted) -> Option<String> {
    let words = &wanted.words;
    if wanted.removed {
        return Some(String::new());
    }
    if let Some(text) = &words.text {
        // Its characters are given as they are drawn, unless it is set.
        return Some(match words.is_set {
            true => one_line(text),
            false => {
                let places = text.char_indices();
                let drawn = places.map(|(at, c)| &text[at..at + c.len_utf8()]);
                as_read(&drawn.collect::<Vec<_>>())
            }
        });
    }
    (!words.cuts.is_empty() || words.items.is_some()).then(String::new)
}

/// Adds to `out` every run among `objects`, which the form at `path` draws, as one that says
/// nothing.
fn gone(objects: &[PageObject], path: &[usize], out: &mut Runs) {
    for (index, object) in objects.iter().enumerate() {
        match &object.kind {
            ObjectKind::Text(_) => {
                let runs = out.entry(path.to_vec()).or_default();
                runs.insert(index, String::new());
            }
            ObjectKind::Form { children, .. } => gone(children, &[path, &[index]].concat(), out),
            _ => {}
        }
    }
}

/// What the texts `drawn` one after another read as.
fn as_read(drawn: &[&str]) -> String {
    let order = drawn_reading(drawn).order.into_iter();
    order.filter_map(|at| drawn.get(at)).copied().collect()
}

/// The texts of `page` the ones `runs` say take the place of; none where neither an element
/// of the structure tree, as `is_said` has it, nor a sequence says something of any.
pub(super) fn texts(page: &PageObjects, runs: &Runs, is_said: bool) -> Vec<Changed> {
    if !is_said && !says_any(page, runs) {
        return Vec::new();
    }
    let (paragraphs, found) = page.found();
    let mut out = Vec::new();
    // The runs whose text one has: it is said once, where the first of its glyphs reads.
    let mut said: BTreeSet<(&[usize], usize)> = BTreeSet::new();
    for (paragraph, found) in paragraphs.iter().zip(found) {
        let Some((path, anew)) = runs.get_key_value(&found.path) else {
            continue;
        };
        let is_anew = |glyph: &Stood| anew.contains_key(&glyph.run);
        let touched = found.glyphs().filter(|glyph| is_anew(glyph));
        let touched = crate::sort::set(touched.map(|glyph| glyph.run));
        if touched.is_empty() {
            continue;
        }
        let objects = drawn_by(page, path).unwrap_or_default();
        let own = |glyph: &Stood| match objects.get(glyph.run).map(|object| &object.kind) {
            Some(ObjectKind::Text(run)) => run.glyphs.get(glyph.glyph).map(|glyph| &*glyph.text),
            _ => None,
        };
        // What states a text for glyphs that show another now says nothing of the others.
        let units = found.lines.iter().flat_map(|(stretch, reading)| {
            let units = reading.units.iter();
            units.map(move |unit| (stretch.reads(unit), unit))
        });
        let others = units.filter(|(glyphs, _)| glyphs.iter().any(|glyph| is_anew(glyph)));
        let others = crate::sort::set(others.filter_map(|(_, unit)| unit.stated));
        let mut lines = Vec::with_capacity(found.lines.len());
        for (stretch, reading) in &found.lines {
            let mut line: Vec<(Option<usize>, &str)> = Vec::new();
            for unit in &reading.units {
                let glyphs = stretch.reads(unit);
                let is_other = unit.stated.is_some_and(|scope| others.contains(&scope));
                if !is_other && !glyphs.iter().any(|glyph| is_anew(glyph)) {
                    line.push((glyphs.first().map(|glyph| glyph.run), &unit.text));
                    continue;
                }
                for glyph in glyphs {
                    let text = match anew.get(&glyph.run) {
                        Some(text) => said.insert((path, glyph.run)).then_some(&**text),
                        None => own(glyph),
                    };
                    line.push((Some(glyph.run), text.unwrap_or_default()));
                }
            }
            lines.push(line);
        }
        out.push(Changed {
            path: path.clone(),
            was: found.says(&paragraph.text, 0..paragraph.text.len()),
            is: together(&lines),
            touched,
            is_every: false,
        });
    }
    for (path, anew) in runs {
        let objects = drawn_by(page, path).unwrap_or_default();
        for (run, text) in anew {
            let own = match objects.get(*run).map(|object| &object.kind) {
                Some(ObjectKind::Text(own)) if !said.contains(&(&**path, *run)) => own,
                _ => continue,
            };
            let own: Vec<&str> = own.glyphs.iter().map(|glyph| &*glyph.text).collect();
            let (mut was, mut is) = (Parts::default(), Parts::default());
            was.add(Some(*run), &as_read(&own));
            is.add(Some(*run), text);
            out.push(Changed {
                path: path.clone(),
                was,
                is,
                touched: BTreeSet::from([*run]),
                is_every: false,
            });
        }
    }
    out
}

/// Whether a sequence says something of what one of `runs` shows: one it stands in, or one
/// that a form which draws it does.
fn says_any(page: &PageObjects, runs: &Runs) -> bool {
    let mut said: Vec<bool> = Vec::with_capacity(page.scopes().len());
    for scope in page.scopes() {
        let own = scope.props.as_ref();
        let own = own.is_some_and(|props| said_by(props).into_iter().any(Option::is_some));
        // A scope opens after the one around it.
        let around = scope.inside.and_then(|around| said.get(around).copied());
        said.push(own || around.unwrap_or_default());
    }
    runs.iter().any(|(path, runs)| {
        let objects = drawn_by(page, path).unwrap_or_default();
        let mut scopes = runs.keys().filter_map(|run| objects.get(*run)?.scope);
        scopes.any(|scope| said.get(scope) == Some(&true))
    })
}

/// What `lines` are read as together, each by the runs that show its parts.
fn together(lines: &[Vec<(Option<usize>, &str)>]) -> Parts {
    let says = lines
        .iter()
        .map(|line| line.iter().map(|(_, text)| *text).collect());
    let (text, of) = joined(&says.collect::<Vec<String>>());
    let characters = lines.iter().map(|line| {
        let parts = line.iter();
        let characters = parts.flat_map(|(run, text)| text.chars().map(move |c| (*run, c)));
        characters.collect()
    });
    let characters: Vec<Vec<(Option<usize>, char)>> = characters.collect();
    let mut out = Parts::default();
    for (c, of) in text.chars().zip(of) {
        let own = of.and_then(|(line, place)| characters.get(line)?.get(place));
        let (run, own) = own.copied().unwrap_or((None, ' '));
        out.add(run, own.encode_utf8(&mut [0; 4]));
        if c == SOFT_HYPHEN {
            out.add(run, "\u{AD}");
        }
    }
    out
}

/// Has the sequences of `page` that say something of the texts `changed` say it of what
/// stands in their place: each in the stream it is written in, which shows the text or
/// draws a form that does.
pub(super) fn restate(page: &PageObjects, changed: &[Changed], plans: &mut Plans<'_>) {
    let mut streams: BTreeMap<&[usize], Vec<&Changed>> = BTreeMap::new();
    for text in changed {
        for at in 0..=text.path.len() {
            streams.entry(&text.path[..at]).or_default().push(text);
        }
    }
    for (path, changed) in streams {
        let read = page.source.drawn_by(path);
        let Some(read) = read.filter(|_| !is_removed(plans, path)) else {
            continue;
        };
        // What of the stream shows a run of a text: that run, or the form it is drawn in.
        let shows = |text: &Changed, run: usize| text.path.get(path.len()).copied().unwrap_or(run);
        let scope = |text: &Changed, run: usize| read.objects.get(shows(text, run))?.scope;
        let mut all = Arounds::new();
        let mut objects: BTreeMap<usize, usize> = BTreeMap::new();
        for text in &changed {
            for run in text.runs() {
                let Some(at) = scope(text, run) else {
                    continue;
                };
                gather(&mut all, at, |at| {
                    objects.insert(at, shows(text, run));
                    let own = read.scopes.get(at)?;
                    let props = own.props.as_ref();
                    Some(Around {
                        around: own.around,
                        says: props.map_or_else(Default::default, |props| {
                            said_by(props).map(Option::clone)
                        }),
                        is_whole: true,
                    })
                });
            }
        }
        let says = restated(&changed, &all, &scope);
        if says.is_empty() {
            continue;
        }
        let plan = plans.entry(path.to_vec()).or_default();
        for (scope, says) in says {
            let object = objects.get(&scope).copied();
            // One that is to be none any more says nothing.
            let object = object.filter(|_| !plan.dissolved.contains_key(&scope));
            if let Some(object) = object {
                plan.stated.insert(scope, Stated { object, says });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(pairs: &[(&str, &str)]) -> Vec<Held> {
        let held = pairs.iter().map(|(was, is)| Held {
            was: plain(was),
            is: plain(is),
        });
        held.collect()
    }

    /// **What a statement says stands but where the old text did**, however it breaks that
    /// into lines and whatever it says beside it.
    #[test]
    fn a_new_text_stands_where_the_old_one_did() {
        let said = |text: &str, pairs: &[(&str, &str)]| replaced(text, &held(pairs), false, false);
        let one = |text: &str, was: &str, is: &str| said(text, &[(was, is)]);

        assert_eq!(
            one("All of it", "All of it", "None of it").unwrap(),
            "None of it"
        );
        assert_eq!(
            one(
                "A  text\nin two lines",
                "A text in two lines",
                "A text in three lines"
            )
            .unwrap(),
            "A  text\nin three lines"
        );
        assert_eq!(
            one("Read all of it now", "all of it", "none").unwrap(),
            "Read none now"
        );
        // One put in, at either end and inside, and one taken out.
        assert_eq!(
            one("A text, then", "A text", "A text more").unwrap(),
            "A text more, then"
        );
        assert_eq!(
            one("See a text", "a text", "all a text").unwrap(),
            "See all a text"
        );
        assert_eq!(
            one("A  text", "A text", "A new text").unwrap(),
            "A new text"
        );
        assert_eq!(
            one("A long text.", "A long text", "A text").unwrap(),
            "A text."
        );
        // All of it, with one space beside it.
        assert_eq!(one("Say all of it", "all of it", "").unwrap(), "Say");
        assert_eq!(one("All of it said", "All of it", "").unwrap(), "said");
        assert_eq!(one("All of it", "All of it", "").unwrap(), "");
        // What stands only for white space.
        assert_eq!(one(" ", "\t", "a word").unwrap(), "a word");
        assert_eq!(one("no white space", " ", "a word"), None);

        // A word parted at the end of a line is said whole or with its hyphen.
        for text in ["A hyphenation", "A hyphen-ation", "A hyphen\u{AD}ation"] {
            let anew = one(text, "A hyphen-\u{AD}ation", "The hyphen-\u{AD}ation");
            assert_eq!(anew.unwrap(), text.replacen('A', "The", 1));
        }
        assert_eq!(
            one("A well-known one", "A well-known one", "A well-read one").unwrap(),
            "A well-read one"
        );

        // One that is not there, one inside a longer word, and one that is there twice.
        assert_eq!(one("Something else", "all of it", "none"), None);
        assert_eq!(one("Overall", "all", "none"), None);
        assert_eq!(
            one("Overall it is all", "all", "none").unwrap(),
            "Overall it is none"
        );
        assert_eq!(one("All in all", "all", "none").unwrap(), "All in none");
        assert_eq!(one("one and one", "one", "two"), None);
        // Unless each of them changes, and is told from the others by its order.
        let both = said("one and one", &[("one", "first"), ("one", "last")]);
        assert_eq!(both.unwrap(), "first and last");
        assert_eq!(said("one, two", &[("two", "one"), ("one", "two")]), None);
        // Ideographs have no words to be longer than.
        let is = one("\u{4E00}\u{4E8C}\u{4E09}", "\u{4E8C}", "\u{4E94}\u{516D}");
        assert_eq!(is.unwrap(), "\u{4E00}\u{4E94}\u{516D}\u{4E09}");
    }

    /// Every text of a page like it changes with one on one line: which of them it is does
    /// not matter, and a hyphen in it is a mark like others.
    #[test]
    fn a_text_on_one_line_changes_wherever_it_is() {
        let said = |text: &str, was: &str, is: &str, is_sure| {
            replaced(text, &held(&[(was, is)]), true, is_sure)
        };
        assert_eq!(said("a-b and a-b", "a-b", "c", true).unwrap(), "c and a-b");
        assert_eq!(said("a-b and a-b", "a-b", "c", false), None);
        assert_eq!(said("xa-by", "a-b", "c", false).unwrap(), "xcy");
        assert_eq!(said("ab", "a-b", "c", true), None);
    }

    /// One text in the place of another, by the runs that show the parts of each; those of
    /// which either has other words are touched.
    fn changed(was: &[(usize, &str)], is: &[(usize, &str)]) -> Changed {
        let parts = |of: &[(usize, &str)]| {
            let mut parts = Parts::default();
            for (at, (run, text)) in of.iter().enumerate() {
                if at > 0 {
                    parts.add(None, " ");
                }
                parts.add(Some(*run), text);
            }
            parts
        };
        let runs = was.iter().chain(is).map(|(run, _)| *run);
        let of = |run: usize, of: &[(usize, &str)]| -> Vec<String> {
            let own = of.iter().filter(|(own, _)| *own == run);
            own.map(|(_, text)| text.to_string()).collect()
        };
        let touched = runs.filter(|run| of(*run, was) != of(*run, is));
        Changed {
            path: Vec::new(),
            was: parts(was),
            is: parts(is),
            touched: touched.collect(),
            is_every: false,
        }
    }

    /// What stands around text, each with the one it is in and what it says by each key.
    fn arounds(all: &[(Option<usize>, [Option<&str>; 3])]) -> Arounds {
        let all = all.iter().enumerate().map(|(at, (around, says))| {
            let own = Around {
                around: *around,
                says: says.map(|says| says.map(str::to_owned)),
                is_whole: true,
            };
            (at, own)
        });
        all.collect()
    }

    /// **Of several statements around a text the outermost is read**, so that one says the
    /// new text and those inside it, around what is new, say nothing any more.
    #[test]
    fn the_outermost_statement_says_the_new_text() {
        let text = changed(
            &[(0, "to the"), (1, "one"), (2, "there")],
            &[(0, "to the"), (1, "two"), (2, "there")],
        );
        let all = [
            (None, [None; 3]),
            (Some(0), [Some("to the one there"), None, None]),
            (Some(1), [Some("one"), None, None]),
            (Some(1), [Some("there"), None, None]),
        ];
        let of = |_: &Changed, run: usize| [Some(1), Some(2), Some(3)][run];
        let says = restated(&[&text], &arounds(&all), &of);
        let new = |text: Option<&str>| vec![(Key::ActualText, text.map(str::to_owned))];
        let expected = [(1, new(Some("to the two there"))), (2, new(None))];
        assert_eq!(says, BTreeMap::from(expected));

        // One that says something else than the text says nothing now, and one around text
        // that stays what it did.
        let all = [
            (None, [Some("quite another"), None, None]),
            (None, [Some("there"), None, None]),
        ];
        let of = |_: &Changed, run: usize| [Some(0), Some(0), Some(1)][run];
        let says = restated(&[&text], &arounds(&all), &of);
        assert_eq!(says, BTreeMap::from([(0, new(None))]));
        // And where nothing is said there is nothing to say.
        let none = restated(&[&text], &arounds(&[(None, [None; 3])]), &|_, _| Some(0));
        assert_eq!(none, BTreeMap::new());
    }

    /// What a text is short for goes with it, and stays where only its lines are others; a
    /// description is of the thing and stays, but where it is the text itself.
    #[test]
    fn an_expansion_goes_and_a_description_stays() {
        let says = |was: &str, is: &str, says: [Option<&str>; 3]| {
            let all = arounds(&[(None, says)]);
            let says = restated(&[&changed(&[(0, was)], &[(0, is)])], &all, &|_, _| Some(0));
            says.get(&0).cloned().unwrap_or_default()
        };
        let new = |key, text: Option<&str>| (key, text.map(str::to_owned));

        let short = [None, Some("what it is short for"), None];
        assert_eq!(says("WHO", "UN", short), [new(Key::Expansion, None)]);
        assert_eq!(says("W H O", "WHO", short), []);

        let described = [None, None, Some("A picture of words")];
        assert_eq!(says("words", "others", described), []);
        let itself = [None, None, Some("Some  words")];
        assert_eq!(
            says("Some words", "Others", itself),
            [new(Key::Description, Some("Others"))]
        );
        assert_eq!(
            says("Some words", "", itself),
            [new(Key::Description, None)]
        );
        assert_eq!(says("Some words", "Others", [None, None, Some("")]), []);

        // All three of one.
        let all = [Some("Dr"), Some("Doctor"), Some("Dr")];
        let expected = [
            new(Key::ActualText, Some("Prof")),
            new(Key::Expansion, None),
            new(Key::Description, Some("Prof")),
        ];
        assert_eq!(says("Dr", "Prof", all), expected);
    }
}

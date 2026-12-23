//! What a reader has of a paragraph as it is to be drawn: its runs are read the way
//! extraction reads a page, each glyph where it is to stand and all of them in the order they
//! are to be drawn in, for which of its lines would read otherwise than they say
//! (`docs/design/text-editing.md`, "What a reader has of the lines").

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::objects::{ObjectKind, TextRun};
use tinker_pdf_content::{Device, Glyph, GraphicsState, MarkedProps, Matrix, TextDevice};
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::unicode::default_ignorable;

use super::carry::Stream;
use super::claims::Sequence;
use super::cuts::{Item, Puts};
use super::hosts::{Kinds, Way};
use super::reflow::Line;
use super::setting::Set;
use crate::text_order::{into_logical_order_knowing, Declared, Readings};

/// How many of the objects drawn between two runs of a paragraph are looked through for
/// another text, which has a reader break a line off.
const BETWEEN: usize = 64;

/// What claims a run: the marked content it stands in, and which of the claims on the page
/// that is.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Claim {
    pub(super) sequence: Option<Sequence>,
    pub(super) place: Option<usize>,
}

/// A paragraph to be read as one way or another has it drawn.
pub(super) struct ReadBack<'r, 's> {
    pub(super) stream: &'r Stream<'s>,
    pub(super) kinds: &'r Kinds<'s>,
    /// Its runs, in the order they are drawn, and what claims each.
    pub(super) claims: BTreeMap<usize, Claim>,
    /// Which way the elements over its marked content say that goes.
    pub(super) declared: BTreeMap<Sequence, BaseDirection>,
    /// Its lines, by their numbers.
    pub(super) lines: &'r BTreeMap<usize, Line>,
    /// Those that are left as they were.
    pub(super) whole: &'r BTreeMap<usize, (usize, usize)>,
    /// The size each run shows other fonts than its own at.
    pub(super) sizes: &'r BTreeMap<usize, f64>,
    /// The sequences that do nothing but state a text, which each letter may do by itself.
    pub(super) plain: &'r BTreeMap<usize, usize>,
    /// Which glyphs of each run word spacing goes with (9.3.3), where that is known.
    pub(super) spaced: &'r BTreeMap<usize, Option<Vec<bool>>>,
}

/// What a glyph is of: the line, and the place of what claims the run that shows it; none
/// for one of another text.
type Of = Option<(usize, Option<usize>)>;

/// The sequence around what is shown that states a text for it, and the one that has a
/// number.
type Around = (Option<usize>, Option<Sequence>);

/// What the text device is shown.
struct Fed {
    device: TextDevice,
    /// Of each glyph it was shown, and of each text that was stated for some.
    glyphs: Vec<Of>,
    stated: Vec<Of>,
    /// What is open: the sequences, whether one in them states a text, and the text object.
    around: Around,
    is_stating: bool,
    inside: Option<usize>,
}

/// What is shown in the runs of a sequence that states a text.
#[derive(Default)]
struct Holds {
    glyphs: usize,
    lines: BTreeSet<usize>,
    /// Whether anything is that was not.
    has_others: bool,
}

impl Fed {
    fn show(&mut self, of: Of, glyph: &Glyph, state: &GraphicsState) {
        self.glyphs.push(of);
        self.device.show_glyph(glyph, state);
    }

    fn open(&mut self, props: &MarkedProps) {
        let props = Some(props);
        self.device.begin_marked_content(b"Span", true, None, props);
    }

    fn state(&mut self, of: Of, text: &str) {
        self.stated.push(of);
        self.open(&MarkedProps {
            actual_text: Some(text.to_owned()),
            ..MarkedProps::default()
        });
    }

    fn close(&mut self) {
        self.device.end_marked_content();
    }

    /// Goes on in the text object `inside` and in the sequences `around`, the first of which
    /// states `text` for what is of `of`.
    fn go_on(&mut self, inside: Option<usize>, around: Around, (of, text): (Of, &str)) {
        let (states, numbered) = around;
        let is_other = states != self.around.0;
        if is_other || numbered != self.around.1 {
            if self.around.1.is_some() {
                self.close();
            }
            if is_other && self.around.0.is_some() {
                self.close();
            }
            if is_other && states.is_some() {
                self.state(of, text);
            }
            if let Some((stream, mcid)) = numbered {
                self.open(&MarkedProps {
                    mcid: Some(mcid),
                    stream,
                    ..MarkedProps::default()
                });
            }
            self.around = around;
        }
        if inside != self.inside {
            self.device.end_text();
            self.inside = inside;
        }
    }
}

/// A glyph that says nothing and stands nowhere.
fn nothing() -> Glyph {
    Glyph {
        code: 0,
        text: String::new(),
        transform: Matrix::IDENTITY,
        baseline: None,
        advance: 0.0,
        word_spaced: false,
        size: 0.0,
        vertical: false,
        font_id: 0,
        font_name: None,
        glyph_id: None,
        outline_match: None,
        extent: None,
        show: None,
        bold: false,
    }
}

/// The glyph at `place` of `run`, shown in `state`, `by` as far on from where it stands.
fn moved(run: &TextRun, place: usize, by: (f64, f64), state: &GraphicsState) -> Option<Glyph> {
    let own = run.glyphs.get(place)?;
    let (size, rise) = (state.text.size, state.text.rise);
    let transform = Matrix {
        e: own.transform.e + by.0,
        f: own.transform.f + by.1,
        ..own.transform
    };
    Some(Glyph {
        code: own.code,
        text: own.text.clone(),
        transform,
        baseline: (rise != 0.0).then(|| transform.apply(0.0, -rise / size)),
        advance: own.advance,
        size,
        vertical: run.vertical,
        ..nothing()
    })
}

/// The hyphens a word may be parted by at the end of a line.
const HYPHENS: [char; 3] = ['-', '\u{2010}', '\u{AD}'];

/// `text` as far as a reader has to have it the same: all there is to be seen of it but the
/// white space and the hyphen a line may end in.
fn compared(text: &str) -> String {
    let text = text.trim().trim_end_matches(HYPHENS);
    let seen = text.chars().filter(|c| !default_ignorable(*c));
    seen.map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect()
}

/// Whether all of `a` is in `b`, one character after another.
fn is_within(a: &str, b: &str) -> bool {
    let mut rest = b.chars();
    a.chars().all(|c| rest.any(|own| own == c))
}

/// Whether `text`, which a reader has for `line`, is what it says: white space no glyph
/// shows may be there or not, and the hyphen a word is parted by has to end it, for the word
/// to be put together again.
fn is_read(line: &Line, text: &str) -> bool {
    let is_parted = |text: &str| text.trim_end().ends_with(HYPHENS);
    let ends = !is_parted(&line.shows) || is_parted(text);
    let [shows, text, says] = [&line.shows, text, &line.says].map(compared);
    ends && is_within(&shows, &text) && is_within(&text, &says)
}

impl ReadBack<'_, '_> {
    /// The lines that a reader has otherwise than they are, where the paragraph is drawn as
    /// `way` has it.
    pub(super) fn wrong(&self, way: &Way) -> BTreeSet<usize> {
        // One that no longer has all it had, or has it on several lines, says another text
        // than it did.
        let stating = &self.kinds.stating;
        let (told, untold): (Vec<_>, Vec<_>) =
            self.holds(way).into_iter().partition(|(scope, own)| {
                let all = stating.holds(*scope).map(|(_, glyphs, _)| glyphs);
                !own.has_others && all == Some(own.glyphs) && own.lines.len() == 1
            });
        let told = crate::sort::set(told.into_iter().map(|(scope, _)| scope));
        let mut wrong = self.read(self.fed(way, &told), way);
        for (scope, own) in &untold {
            // What another says its lines are is not for them to tell.
            if !self.plain.contains_key(scope) {
                wrong.retain(|line| !own.lines.contains(line));
            }
        }
        for (scope, own) in untold {
            if self.plain.contains_key(&scope) {
                let lines = own.lines.into_iter();
                wrong.extend(lines.filter(|line| self.lines.contains_key(line)));
            }
        }
        wrong
    }

    /// The sequence around the run at `run` that states a text for it, where `way` leaves
    /// it.
    fn stating(&self, run: usize, way: &Way) -> Option<usize> {
        let scope = self.kinds.stating.around(run);
        scope.filter(|scope| !way.dissolved.contains_key(scope))
    }

    /// What `way` has shown in each of those.
    fn holds(&self, way: &Way) -> BTreeMap<usize, Holds> {
        let mut out: BTreeMap<usize, Holds> = BTreeMap::new();
        for (run, items) in &way.hosted {
            let Some(scope) = self.stating(*run, way) else {
                continue;
            };
            let own = out.entry(scope).or_default();
            for (line, item) in items {
                own.lines.insert(*line);
                match &item.puts {
                    Puts::Kept(places) if self.stating(item.run, way) == Some(scope) => {
                        own.glyphs += places.len();
                    }
                    _ => own.has_others = true,
                }
            }
        }
        out
    }

    fn run(&self, run: usize) -> Option<(&GraphicsState, &TextRun)> {
        let object = self.stream.read.objects.get(run)?;
        match &object.kind {
            ObjectKind::Text(run) => Some((&object.state.graphics, run)),
            _ => None,
        }
    }

    /// What the text device has been shown after all that `way` has the runs show, `told`
    /// the sequences that state the text they did.
    fn fed(&self, way: &Way, told: &BTreeSet<usize>) -> Fed {
        let mut fed = Fed {
            device: TextDevice::new(),
            glyphs: Vec::new(),
            stated: Vec::new(),
            around: (None, None),
            is_stating: false,
            inside: None,
        };
        let mut last: Option<usize> = None;
        for (run, claim) in &self.claims {
            if let Some(last) = last {
                self.between(last, *run, &mut fed);
            }
            last = Some(*run);
            let items = way.hosted.get(run).map(Vec::as_slice).unwrap_or_default();
            let (Some((_, own)), Some((first, _))) = (self.run(*run), items.first()) else {
                continue;
            };
            let states = self.stating(*run, way).filter(|scope| told.contains(scope));
            let text = states.and_then(|scope| self.kinds.stating.text(scope));
            let text = (Some((*first, None)), text.unwrap_or_default());
            fed.go_on(own.inside, (states, claim.sequence), text);
            for (line, item) in items {
                self.show(Some((*line, claim.place)), item, &mut fed);
            }
        }
        fed
    }

    /// Shows the first glyph of what other text there is between the runs at `last` and
    /// `next`.
    fn between(&self, last: usize, next: usize, fed: &mut Fed) {
        let between = self.stream.read.objects.get(last + 1..next);
        let between = between.unwrap_or_default().iter().take(BETWEEN);
        let mut other = between.filter_map(|object| match &object.kind {
            ObjectKind::Text(run) => {
                let state = &object.state.graphics;
                Some((state, run, moved(run, 0, (0.0, 0.0), state)?))
            }
            _ => None,
        });
        if let Some((state, run, glyph)) = other.next() {
            fed.go_on(run.inside, (None, None), (None, ""));
            fed.show(None, &glyph, state);
        }
    }

    fn show(&self, of: Of, item: &Item, fed: &mut Fed) {
        let Some((state, run)) = self.run(item.run) else {
            return;
        };
        if let Some(text) = &item.states {
            fed.state(of, text);
            fed.is_stating = true;
        }
        match &item.puts {
            Puts::Kept(places) => {
                let spaced = self.spaced.get(&item.run);
                let spaced = spaced.and_then(Option::as_deref).unwrap_or_default();
                for place in places.clone() {
                    let Some(glyph) = moved(run, place, item.by, state) else {
                        continue;
                    };
                    let glyph = Glyph {
                        word_spaced: spaced.get(place).copied().unwrap_or_default(),
                        ..glyph
                    };
                    fed.show(of, &glyph, state);
                }
            }
            Puts::Set(set) => self.set(of, item, set, fed),
        }
        if item.ends {
            fed.close();
            fed.is_stating = false;
        }
    }

    /// Shows `set`, which `item` has a run show as its own.
    fn set(&self, of: Of, item: &Item, set: &Set, fed: &mut Fed) {
        let own = self
            .run(item.run)
            .and_then(|(state, run)| Some((state, run.glyphs.get(item.beside)?, run.vertical)));
        let Some((state, beside, vertical)) = own else {
            return;
        };
        let text = &state.text;
        // 9.4.4: what the size, the scale and the rise make of the text matrix and the CTM.
        let (from, wide, tall) = (
            &beside.transform,
            text.size * text.horizontal_scale,
            text.size,
        );
        let (c, d) = (from.c / tall, from.d / tall);
        let pen = Matrix {
            a: from.a / wide,
            b: from.b / wide,
            c,
            d,
            e: from.e - text.rise * c + item.by.0,
            f: from.f - text.rise * d + item.by.1,
        };
        let other = self.sizes.get(&item.run).copied().unwrap_or(text.size);
        let (glyphs, stated) = set.reads();
        let stated = if fed.is_stating { Vec::new() } else { stated };
        let mut stated = stated.into_iter().peekable();
        // In a column each stands off it as the one beside it does (9.7.4.3).
        let places = set.placed(text, pen, vertical);
        for (at, (glyph, place)) in glyphs.iter().zip(places).enumerate() {
            if let Some((_, text)) = stated.peek().filter(|(places, _)| places.start == at) {
                fed.state(of, text);
            }
            let size = if glyph.font.is_some() {
                other
            } else {
                text.size
            };
            let rise = text.rise + glyph.rise * size;
            let em = Matrix {
                a: size * text.horizontal_scale,
                b: 0.0,
                c: 0.0,
                d: size,
                e: 0.0,
                f: rise,
            };
            let shown = Glyph {
                code: glyph.code.code,
                text: glyph.code.reads.clone(),
                transform: em.then(&place),
                baseline: (rise != 0.0).then_some((place.e, place.f)),
                advance: glyph.moves.advance,
                word_spaced: glyph.moves.spaced,
                size,
                vertical,
                ..nothing()
            };
            fed.show(of, &shown, state);
            if stated.next_if(|(places, _)| places.end == at + 1).is_some() {
                fed.close();
            }
        }
    }

    /// The lines that a reader does not have by themselves, one after another and as they
    /// are, of what it was `fed`.
    fn read(&self, fed: Fed, way: &Way) -> BTreeSet<usize> {
        let Fed {
            device,
            glyphs,
            stated,
            ..
        } = fed;
        let mut page = device.finish();
        let declared = match way.goes {
            Some(goes) => Declared::Every(goes),
            None => Declared::BySequence(&self.declared),
        };
        into_logical_order_knowing(&mut page, &mut Readings::default(), Some(declared));
        let mut wrong = BTreeSet::new();
        // Where each line is read, and as what where nothing else is read with it.
        let mut read: BTreeMap<usize, Vec<(usize, Option<&str>)>> = BTreeMap::new();
        let mut claimed = 0;
        let lines = page.blocks().iter().flat_map(|block| &block.lines);
        for (at, line) in lines.enumerate() {
            let mut on: BTreeSet<Option<usize>> = BTreeSet::new();
            for c in &line.chars {
                let of = match (c.glyph, c.stated) {
                    (Some(glyph), _) => glyphs.get(glyph as usize),
                    (None, Some(text)) => stated.get(text as usize),
                    (None, None) => continue,
                };
                let of = of.copied().flatten();
                on.insert(of.map(|(line, _)| line));
                // An element has its text in the order it claims it in, whatever that is
                // drawn in; along a line that is left as it was it had that so already.
                if let Some((line, Some(place))) = of.filter(|_| way.is_alike) {
                    if place < claimed && !self.whole.contains_key(&line) {
                        wrong.insert(line);
                    }
                    claimed = claimed.max(place);
                }
            }
            let alone = (on.len() == 1).then_some(&*line.text);
            for line in on.into_iter().flatten() {
                read.entry(line).or_default().push((at, alone));
            }
        }
        let mut before = None;
        for (line, read) in &read {
            let is_right = |own: &Line| match read[..] {
                [(at, Some(text))] => Some(at) > before && is_read(own, text),
                _ => false,
            };
            if self.lines.get(line).is_some_and(|own| !is_right(own)) {
                wrong.insert(*line);
            }
            before = read.first().map(|(at, _)| *at);
        }
        for line in self.lines.keys() {
            if !read.contains_key(line) {
                wrong.insert(*line);
            }
        }
        // Of one with nothing to be seen a reader has nothing.
        wrong.retain(|line| {
            let own = self.lines.get(line);
            own.is_some_and(|own| !compared(&own.shows).is_empty())
        });
        wrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A line is read right where all that is seen of it is, in its order**: white space
    /// that no glyph shows may be there or not, and a hyphen it ends in has to be at the end.
    #[test]
    fn a_line_is_read_as_it_is_seen() {
        let line = |shows: &str, says: &str| Line {
            number: 0,
            shows: shows.to_owned(),
            says: says.to_owned(),
        };
        let words = line("one two,", "one two, ");
        for (text, is_right) in [
            ("one two,", true),
            ("one two, ", true),
            ("one\u{A0}two,", true),
            ("onetwo,", false),
            (",one two", false),
            ("one two", false),
            ("two, one", false),
            ("one two, three", false),
        ] {
            assert_eq!(is_read(&words, text), is_right, "{text}");
        }
        // Words that stand apart by a gap alone.
        let apart = line("onetwo", "one two");
        assert!(is_read(&apart, "one two") && is_read(&apart, "onetwo"));
        assert!(!is_read(&apart, "one tw o"));
        // A word parted at the end of the line.
        let parted = line("one hy-", "one hy-\u{AD}");
        for (text, is_right) in [
            ("one hy-", true),
            ("one hy\u{AD}", true),
            ("one hy", false),
            ("-one hy", false),
        ] {
            assert_eq!(is_read(&parted, text), is_right, "{text}");
        }
    }
}

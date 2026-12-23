//! The images of a stream that a render puts together: those drawn with nothing else
//! painted between them ([`tinker_pdf_render::ends_image_run`]).
//!
//! Where two stand edge to edge each covers a part of the pixels there, and a render adds
//! those parts up. It begins anew where something else is painted, and where an image is
//! laid over what it has added up. So what shows on the edge between two that stay may
//! turn on what was painted between them, wherever that is, and on an image under one of
//! them. Something that goes stands for what else was painted, and an image goes only
//! where it can be told that it did not matter: otherwise it stays.

use std::mem;

use tinker_pdf_content::filter::Place;
use tinker_pdf_content::{BlendMode, GraphicsState};
use tinker_pdf_cos::ObjRef;

use crate::content_filter::{bounds_of, corners, Bounds};

/// How many images are told apart that are put together, and how many pairs of those are
/// compared, and held.
const MAX_IMAGES: usize = 1 << 16;
const MAX_COMPARED: usize = 1 << 24;
const MAX_PAIRS: usize = 1 << 20;

/// A pixel at 72 dots to the inch, in points: two images this far apart have none in
/// common.
const PIXEL: f64 = 1.0;

/// How far two images may reach into each other, in points, and be beside each other at any
/// of 72 to 300 dots to the inch; and from where on the one is over the other at each.
///
/// It is over it where the two cover a pixel by 24 levels of 255 more than all of it. Four
/// may stand around one, and what each two of them have in common adds up there; and a
/// pixel is sampled at sixteen heights, so that the least of a height counts for sixteen
/// levels. What two have in common may fall on two pixels, half on each.
const BESIDE: f64 = 0.006;
const OVER: f64 = 0.23;

/// What is known of an image beside where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// It covers all of its square.
    Whole,
    /// It may leave some of that out.
    Masked,
    /// It is a stencil (8.9.6.2), and leaves out what that does.
    Stencil,
    /// Any of those.
    Unknown,
}

/// An image where it is drawn.
#[derive(Clone, Debug)]
pub(super) struct Image {
    kind: Kind,
    /// The box of its square (8.9.5.2), and whether that is the square.
    bounds: Bounds,
    is_upright: bool,
    alpha: f64,
    blend: BlendMode,
    ink: Option<[u8; 4]>,
    is_overprinted: bool,
}

/// How two images meet in a render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meets {
    /// Each has its part of the pixels on the edge between them.
    Beside,
    /// The one may be over the other, or not.
    Perhaps,
    Over,
}

impl Image {
    /// The image that is drawn in `state`; `None` of one that is nowhere.
    pub(super) fn of(state: &GraphicsState, kind: Kind) -> Option<Image> {
        let m = &state.ctm;
        let square = corners([0.0, 0.0, 1.0, 1.0]).map(|(x, y)| m.apply(x, y));
        Some(Image {
            kind,
            bounds: bounds_of(square).filter(|_| m.is_finite())?,
            is_upright: (m.b == 0.0 && m.c == 0.0) || (m.a == 0.0 && m.d == 0.0),
            alpha: state.fill_alpha,
            blend: state.blend,
            ink: state.fill_ink,
            is_overprinted: state.stored_parameters().fill_overprint,
        })
    }

    /// How `later` meets it, which is drawn after it; `None` where they have no pixel in
    /// common.
    fn meets(&self, later: &Image) -> Option<Meets> {
        let [x0, y0, x1, y1] = self.bounds;
        let [left, bottom, right, top] = later.bounds;
        let across = x1.min(right) - x0.max(left);
        let up = y1.min(top) - y0.max(bottom);
        let (least, most) = (across.min(up), across.max(up));
        let sides = [x1 - x0, y1 - y0, right - left, top - bottom, most];
        let is_large = sides.iter().all(|side| *side >= 2.0 * PIXEL);
        let is_whole = self.kind == Kind::Whole && later.kind == Kind::Whole;
        let is_known = is_whole && self.is_upright && later.is_upright && is_large;
        if least <= -PIXEL {
            None
        } else if least <= BESIDE {
            Some(Meets::Beside)
        } else if is_known && least >= OVER {
            Some(Meets::Over)
        } else {
            Some(Meets::Perhaps)
        }
    }

    /// Whether the one is painted as the other in some render, which may put them together.
    fn is_put_with(&self, other: &Image) -> bool {
        self.alpha.to_bits() == other.alpha.to_bits() && self.blend == other.blend
    }

    /// Whether it is in every render, one that tells inks apart (8.6.7) among them.
    fn is_alike(&self, other: &Image) -> bool {
        let is_stencil = |image: &Image| image.kind == Kind::Stencil;
        let is_unknown = [self, other]
            .iter()
            .any(|image| image.kind == Kind::Unknown || image.is_overprinted);
        let is_one_ink = match (is_stencil(self), is_stencil(other)) {
            (true, true) => self.ink == other.ink,
            (own, other) => own == other,
        };
        self.is_put_with(other) && is_one_ink && !is_unknown
    }
}

/// What is to become of an image.
#[derive(Clone, Debug)]
pub(super) enum Fate {
    Stays,
    /// It goes, with the operator that stands there and names this object; and whether some
    /// of it shows where it stays.
    Goes(Place, Option<ObjRef>, bool),
    /// It is gone, with what draws it.
    Gone,
}

struct Drawn {
    image: Image,
    fate: Fate,
    /// How many times a render began anew before it.
    after: usize,
}

impl Drawn {
    fn stays(&self) -> bool {
        matches!(self.fate, Fate::Stays)
    }
}

/// The images that are put together, and where a render begins anew among them.
#[derive(Default)]
pub(super) struct Run {
    each: Vec<Drawn>,
    /// What stands for each thing that was painted among them and is gone, where something
    /// may.
    ends: Vec<Option<Place>>,
    is_left: bool,
    /// Whether there were more than are told apart: none of those goes. Whether some of one
    /// shows that was to go, and whether one is gone all the same.
    is_over: bool,
    shows: bool,
    is_lost: bool,
}

/// What becomes of the images that are put together.
#[derive(Default)]
pub(super) struct Settled {
    /// Where those stand that go, and what each names.
    pub(super) gone: Vec<(Place, Option<ObjRef>)>,
    /// What stands for something that is gone, and need not.
    pub(super) idle: Vec<Place>,
    /// Whether some stay that were to go, and whether some of one of those shows.
    pub(super) is_kept: bool,
    pub(super) shows: bool,
    /// Whether what two leave on the edge between them turns on something that is gone.
    pub(super) is_lost: bool,
}

impl Run {
    /// Whether one of them stays.
    pub(super) fn is_left(&self) -> bool {
        self.is_left
    }

    /// Whether another is not told apart.
    pub(super) fn is_full(&self) -> bool {
        self.each.len() >= MAX_IMAGES || self.ends.len() >= MAX_IMAGES
    }

    pub(super) fn add(&mut self, image: Image, fate: Fate) {
        self.is_left |= matches!(fate, Fate::Stays);
        self.is_over |= self.is_full();
        if self.is_over {
            self.shows |= matches!(fate, Fate::Goes(_, _, true));
            self.is_lost |= matches!(fate, Fate::Gone);
            return;
        }
        self.each.push(Drawn {
            image,
            fate,
            after: self.ends.len(),
        });
    }

    /// Whether something stands already for what was painted since the last image.
    pub(super) fn is_ended(&self) -> bool {
        let last = self.each.last().map_or(0, |drawn| drawn.after);
        self.ends.len() > last && matches!(self.ends.last(), Some(Some(_)))
    }

    /// Something else than an image was painted, and is gone: `place` is where something
    /// stands for it.
    pub(super) fn end(&mut self, place: Option<Place>) {
        self.is_over |= self.is_full();
        if self.is_over {
            self.is_lost |= place.is_none();
            return;
        }
        self.ends.push(place);
    }

    /// Something else was painted, and stays: what comes of those before it.
    pub(super) fn settle(&mut self) -> Settled {
        let run = mem::take(self);
        let told = match run.is_left {
            true => Told::of(&run),
            false => Told::nothing(&run),
        };
        let mut settled = Settled {
            is_lost: run.is_lost,
            // Those that are not held stand where they are.
            is_kept: run.is_over,
            shows: run.shows,
            ..Settled::default()
        };
        for (Drawn { fate, .. }, keeps) in run.each.into_iter().zip(told.keeps) {
            match fate {
                Fate::Goes(_, _, shows) if keeps => {
                    settled.is_kept = true;
                    settled.shows |= shows;
                }
                Fate::Goes(place, object, _) => settled.gone.push((place, object)),
                Fate::Gone => settled.is_lost |= keeps,
                Fate::Stays => {}
            }
        }
        for (place, is_needed) in run.ends.into_iter().zip(told.is_needed) {
            match place {
                Some(place) if !is_needed => settled.idle.push(place),
                Some(_) => {}
                None => settled.is_lost |= is_needed,
            }
        }
        settled
    }
}

/// Which images stay that were to go, and what is to stand for something that is gone.
struct Told {
    keeps: Vec<bool>,
    is_needed: Vec<bool>,
}

/// Two images of a run that have a pixel in common, by their places in it: the later first.
type Pair = (usize, usize, Meets);

impl Told {
    /// None, where nothing stays that would show it.
    fn nothing(run: &Run) -> Told {
        Told {
            keeps: vec![false; run.each.len()],
            is_needed: vec![false; run.ends.len()],
        }
    }

    fn of(run: &Run) -> Told {
        match pairs(&run.each).filter(|_| !run.is_over) {
            Some(pairs) => Told::by(run, &pairs),
            None => Told {
                keeps: vec![true; run.each.len()],
                is_needed: vec![true; run.ends.len()],
            },
        }
    }

    /// What has to stay for the rest to be drawn as it was: `pairs` is what the images have
    /// in common.
    ///
    /// Whether an image is laid over what is added up turns on what of that it meets.
    /// Where one that goes is among this, or is the image itself, it is not sure what comes
    /// of it without; and that shows in no pixel but one of two that stay, the one drawn
    /// before it, and the other after it or it itself.
    fn by(run: &Run, pairs: &[Pair]) -> Told {
        let mut told = Told::nothing(run);
        let stays = |at: usize| matches!(run.each.get(at), Some(one) if one.stays());
        let after = |at: usize| run.each.get(at).map_or(0, |one| one.after);
        let mut is_shown = vec![false; run.ends.len() + 1];
        // The last image of which it is not sure.
        let mut unsure = 0;
        let mut rest = pairs;
        let mut last: Option<&Drawn> = None;
        for (at, one) in run.each.iter().enumerate() {
            let count = rest.iter().take_while(|(later, ..)| *later == at).count();
            let (met, others) = rest.split_at(count);
            rest = others;
            let is_with = |(_, earlier, _): &&Pair| after(*earlier) == one.after;
            let met = met.iter().filter(is_with);
            let goes = !one.stays();
            let is_by_gone = met.clone().any(|(_, earlier, _)| !stays(*earlier));
            let is_unsure = |(_, earlier, meets): &Pair| match meets {
                Meets::Beside => false,
                Meets::Perhaps if is_by_gone => true,
                Meets::Perhaps | Meets::Over => goes || !stays(*earlier) || *earlier < unsure,
            };
            // One that is painted otherwise is put with none before it, wherever it is.
            let is_after = |last: &&Drawn| last.after == one.after;
            let last = last.replace(one).filter(is_after);
            let is_other = goes && last.is_some_and(|last| !last.image.is_alike(&one.image));
            if is_other || met.clone().any(is_unsure) {
                unsure = at;
                let earlier = met.clone().map(|(_, earlier, _)| *earlier);
                for at in earlier.chain([at]) {
                    if let Some(keeps) = told.keeps.get_mut(at) {
                        *keeps = true;
                    }
                }
            }
            let is_put_with = |at: usize| {
                let other = run.each.get(at).filter(|other| other.stays());
                other.is_some_and(|other| other.image.is_put_with(&one.image))
            };
            let is_edge = |(_, earlier, meets): &&Pair| {
                *meets != Meets::Over && *earlier < unsure && is_put_with(*earlier)
            };
            if let Some(is_shown) = is_shown.get_mut(one.after) {
                *is_shown |= !goes && met.clone().any(|pair| is_edge(&pair));
            }
        }
        for (one, keeps) in run.each.iter().zip(&mut told.keeps) {
            *keeps &= is_shown.get(one.after) == Some(&true);
        }
        let is_left = |at: usize| stays(at) || told.keeps.get(at) == Some(&true);
        for (later, earlier, _) in pairs {
            // Where a render began anew between them it is to do so still.
            let is_apart = after(*earlier) < after(*later);
            if is_apart && is_left(*later) && is_left(*earlier) {
                let end = after(*later).checked_sub(1);
                if let Some(is_needed) = end.and_then(|end| told.is_needed.get_mut(end)) {
                    *is_needed = true;
                }
            }
        }
        told
    }
}

/// Each two of `each` that have a pixel in common; `None` where those are too many.
fn pairs(each: &[Drawn]) -> Option<Vec<Pair>> {
    // Along the axis on which fewer of them are side by side.
    let crowd = |axis: usize| {
        let sides = |one: &Drawn| (one.image.bounds[axis], one.image.bounds[axis + 2]);
        let least = each.iter().map(|one| sides(one).0).fold(f64::MAX, f64::min);
        let most = each.iter().map(|one| sides(one).1).fold(f64::MIN, f64::max);
        let length: f64 = each.iter().map(|one| sides(one).1 - sides(one).0).sum();
        length / (most - least).max(PIXEL)
    };
    let axis = usize::from(crowd(1) < crowd(0));
    let mut order: Vec<(usize, &Image)> = Vec::with_capacity(each.len());
    order.extend(each.iter().map(|one| &one.image).enumerate());
    crate::sort::by(&mut order, |(_, a), (_, b)| {
        a.bounds[axis].total_cmp(&b.bounds[axis])
    });
    let mut pairs = Vec::new();
    let mut compared = 0;
    for (from, (at, image)) in order.iter().enumerate() {
        let end = image.bounds[axis + 2] + PIXEL;
        let after = order.iter().skip(from + 1);
        for (other_at, other) in after.take_while(|(_, other)| other.bounds[axis] < end) {
            compared += 1;
            if compared > MAX_COMPARED || pairs.len() >= MAX_PAIRS {
                return None;
            }
            let meets = match at < other_at {
                true => image.meets(other),
                false => other.meets(image),
            };
            let (later, earlier) = (*at.max(other_at), *at.min(other_at));
            pairs.extend(meets.map(|meets| (later, earlier, meets)));
        }
    }
    crate::sort::by_key(&mut pairs, |(later, earlier, _)| (*later, *earlier));
    Some(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::filter::{Edits, Operations};

    /// As many places as are asked, each another.
    fn places(count: usize) -> Vec<Place> {
        let content = "q ".repeat(count);
        let mut operations = Operations::new(content.as_bytes());
        let mut edits = Edits::new();
        let mut each = Vec::new();
        while let Some(operation) = operations.next_operation() {
            edits.at(&operation);
            each.push(edits.place());
        }
        each.truncate(count);
        each
    }

    /// An image of twenty points a side.
    fn image(x: f64, y: f64) -> Image {
        Image {
            kind: Kind::Whole,
            bounds: [x, y, x + 20.0, y + 20.0],
            is_upright: true,
            alpha: 1.0,
            blend: BlendMode::Normal,
            ink: None,
            is_overprinted: false,
        }
    }

    /// Something that is painted: an image that stays, one that goes, one that is gone with
    /// what draws it, and something else, which goes and may have something stand for it.
    enum Step {
        Stays(Image),
        Goes(Image),
        Gone(Image),
        Ends,
        EndsUnmarked,
    }
    use Step::{Ends, EndsUnmarked, Goes, Gone, Stays};

    /// What comes of `steps`, a letter for each: `S` stays, `-` goes, `K` was to go and
    /// stays, `|` has something stand for it and `.` has not, `!` is not known; and `lost`
    /// where something that is gone is missed.
    fn settled(steps: Vec<Step>) -> String {
        let places = places(steps.len());
        let mut run = Run::default();
        let mut each = Vec::new();
        for (step, place) in steps.into_iter().zip(&places) {
            let place = place.clone();
            each.push(match &step {
                Stays(_) => 'S',
                Goes(_) => 'K',
                Ends => '|',
                Gone(_) | EndsUnmarked => '!',
            });
            match step {
                Stays(image) => run.add(image, Fate::Stays),
                Goes(image) => run.add(image, Fate::Goes(place, None, true)),
                Gone(image) => run.add(image, Fate::Gone),
                Ends => run.end(Some(place)),
                EndsUnmarked => run.end(None),
            }
        }
        let settled = run.settle();
        assert!(run.each.is_empty() && !run.is_left(), "it is another run");
        let found = |place: &Place| places.iter().position(|own| own == place).expect("one");
        for (place, _) in &settled.gone {
            each[found(place)] = '-';
        }
        for place in &settled.idle {
            each[found(place)] = '.';
        }
        assert_eq!(settled.is_kept, each.contains(&'K'));
        assert_eq!(settled.shows, settled.is_kept);
        let lost = if settled.is_lost { " lost" } else { "" };
        each.into_iter().collect::<String>() + lost
    }

    /// Two images have the pixels on an edge in common, or are apart, or the later is over
    /// the earlier: that at any resolution only where both cover all of their squares.
    #[test]
    fn two_images_are_beside_each_other_or_over() {
        let first = image(0.0, 0.0);
        for (x, y, meets) in [
            (20.0, 0.0, Some(Meets::Beside)),
            (20.9, 0.0, Some(Meets::Beside)),
            (21.0, 0.0, None),
            (0.0, -21.0, None),
            (19.995, 0.0, Some(Meets::Beside)),
            (20.0, 20.0, Some(Meets::Beside)),
            (19.9, 0.0, Some(Meets::Perhaps)),
            (19.7, 0.0, Some(Meets::Over)),
            (0.0, 0.0, Some(Meets::Over)),
            // On few pixels it may be over none by enough.
            (19.7, 19.0, Some(Meets::Perhaps)),
        ] {
            let later = image(x, y);
            assert_eq!(first.meets(&later), meets, "{x} {y}");
            let or_not = meets.map(|meets| match meets {
                Meets::Over => Meets::Perhaps,
                other => other,
            });
            for kind in [Kind::Masked, Kind::Stencil, Kind::Unknown] {
                let later = Image {
                    kind,
                    ..later.clone()
                };
                assert_eq!(first.meets(&later), or_not, "{x} {y} {kind:?}");
                assert_eq!(later.meets(&first), or_not, "{x} {y} {kind:?}");
            }
            let turned = Image {
                is_upright: false,
                ..later
            };
            assert_eq!(first.meets(&turned), or_not, "{x} {y} turned");
        }
    }

    /// An image goes where the edges between those that stay do not turn on it, and what
    /// else was painted among them stands where they do.
    #[test]
    fn what_stays_meets_as_it_did() {
        let at = |x: f64| image(x, 0.0);
        let far = || image(100.0, 100.0);
        let stencil = |x: f64| Image {
            kind: Kind::Stencil,
            ink: Some([1, 2, 3, 4]),
            ..image(x, 100.0)
        };
        for (what, steps, wanted) in [
            ("two", vec![Stays(at(0.0)), Stays(at(20.0))], "SS"),
            (
                "something between",
                vec![Stays(at(0.0)), Ends, Stays(at(20.0))],
                "S|S",
            ),
            (
                "and they are apart",
                vec![Stays(at(0.0)), Ends, Stays(at(60.0))],
                "S.S",
            ),
            (
                "twice",
                vec![Stays(at(0.0)), Ends, Goes(far()), Ends, Stays(at(20.0))],
                "S.-|S",
            ),
            (
                "before and after",
                vec![Ends, Stays(at(0.0)), Stays(at(20.0)), Ends],
                ".SS.",
            ),
            (
                "one elsewhere",
                vec![Stays(at(0.0)), Goes(far()), Stays(at(20.0))],
                "S-S",
            ),
            (
                "one over the first",
                vec![Stays(at(0.0)), Goes(at(10.0)), Stays(at(20.0))],
                "SKS",
            ),
            (
                "one over the first of two apart",
                vec![Stays(at(0.0)), Goes(at(10.0)), Stays(at(60.0))],
                "S-S",
            ),
            (
                "one under both",
                vec![Goes(at(10.0)), Stays(at(0.0)), Stays(at(20.0))],
                "KSS",
            ),
            (
                "one over both",
                vec![Stays(at(0.0)), Stays(at(20.0)), Goes(at(10.0))],
                "SS-",
            ),
            (
                "one beside the first",
                vec![Stays(at(0.0)), Goes(at(-20.0)), Stays(at(20.0))],
                "S-S",
            ),
            (
                "one over what something parts from the rest",
                vec![Stays(at(0.0)), Goes(at(10.0)), Ends, Stays(at(20.0))],
                "S-|S",
            ),
            (
                "one that is painted otherwise",
                vec![Stays(at(0.0)), Goes(stencil(0.0)), Stays(at(20.0))],
                "SKS",
            ),
            (
                "among those that are apart",
                vec![Stays(at(0.0)), Goes(stencil(0.0)), Stays(at(60.0))],
                "S-S",
            ),
            (
                "one that is gone",
                vec![Stays(at(0.0)), Gone(at(10.0)), Stays(at(20.0))],
                "S!S lost",
            ),
            (
                "one elsewhere that is gone",
                vec![Stays(at(0.0)), Gone(far()), Stays(at(20.0))],
                "S!S",
            ),
            (
                "something that nothing can stand for",
                vec![Stays(at(0.0)), EndsUnmarked, Stays(at(20.0))],
                "S!S lost",
            ),
            (
                "and they are apart",
                vec![Stays(at(0.0)), EndsUnmarked, Stays(at(60.0))],
                "S!S",
            ),
            (
                "none stays",
                vec![Goes(at(0.0)), Ends, Goes(at(10.0)), EndsUnmarked],
                "-.-!",
            ),
        ] {
            assert_eq!(settled(steps), wanted, "{what}");
        }
    }

    /// More images than are told apart, or than are compared, all stay.
    #[test]
    fn past_what_is_told_apart_all_stay() {
        let place = places(1).remove(0);
        let stays = |count: usize, step: f64| {
            let mut run = Run::default();
            run.add(image(0.0, 0.0), Fate::Stays);
            for at in 0..count {
                let goes = Fate::Goes(place.clone(), None, false);
                run.add(image(at as f64 * step, 100.0), goes);
            }
            let settled = run.settle();
            assert!(!settled.shows && !settled.is_lost);
            (settled.gone.len(), settled.is_kept)
        };
        // One beside the other.
        assert_eq!(stays(MAX_IMAGES - 1, 30.0), (MAX_IMAGES - 1, false));
        assert_eq!(stays(MAX_IMAGES, 30.0), (0, true));
        // One over the other, each of which has a pixel in common with all.
        let most = (1..).find(|n| n * (n - 1) / 2 > MAX_PAIRS).expect("one");
        assert_eq!(stays(most - 1, 0.0), (most - 1, false));
        assert_eq!(stays(most, 0.0), (0, true));
    }
}

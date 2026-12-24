//! The text that says what a place is for (`docs/design/form-detection.md`, "Labels").

use super::boxes::OVER_BOX;
use super::ink::middle;
use super::lines::{ON_LINE, OVER_LINE};
use super::sweep::{nearest, Rect, Way};
use super::{Kind, Sheet, Spot};

/// How far after a square to tick its label may be, in ems.
const AFTER_SQUARE: f64 = 3.0;

/// What stands next to a place, with nothing between the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// A phrase that can name it.
    Phrase(usize),
    /// Another place.
    Spot(usize),
}

impl Sheet {
    /// Whether a text names each of `spots`, for those that are nothing without one: it
    /// stands by the place, or by the one that this one follows.
    pub(super) fn named(&self, spots: &[Spot]) -> Vec<bool> {
        let rects: Vec<Rect> = spots.iter().map(|spot| spot.rect).collect();
        let phrases = self.text.phrases.iter().map(|p| p.rect);
        let count = self.text.phrases.len();
        let lines = self.ink.flat.iter().map(|l| (l.from, l.lo, l.to, l.hi));
        let cells = self.cells.iter().map(|cell| cell.rect);
        let mut things: Vec<Rect> = cells.chain(lines).collect();
        let first = things.len();
        things.extend(phrases);
        things.extend(&rects);
        // What is next to each that way, no further off than `most` ems.
        let next = |way: Way, most: f64| -> Vec<Option<(Next, Rect)>> {
            let found = nearest(way, &things, &rects, 0.2 * self.em).into_iter();
            let found = found.zip(&rects).map(|(at, rect)| {
                let at = at?;
                let thing = things.get(at).copied()?;
                let next = match at.checked_sub(first)? {
                    at if at < count => {
                        self.text.phrases.get(at).filter(|p| p.names())?;
                        Next::Phrase(at)
                    }
                    at => Next::Spot(at - count),
                };
                (way.gap(*rect, thing) <= most * self.em).then_some((next, thing))
            });
            found.collect()
        };
        let before = next(Way::Before, ON_LINE);
        let after = next(Way::After, AFTER_SQUARE);
        let over = next(Way::Over, OVER_LINE);
        let mut out = vec![false; spots.len()];
        let mut follow: Vec<Vec<usize>> = vec![Vec::new(); spots.len()];
        let mut named: Vec<usize> = Vec::new();
        for (at, spot) in spots.iter().enumerate() {
            let of = |next: &[Option<(Next, Rect)>]| next.get(at).copied().flatten();
            let r = spot.rect;
            let heads = |text: Rect| {
                Way::Over.gap(r, text) <= OVER_BOX * self.em
                    && ((text.0 - r.0).abs() <= self.em
                        || (r.0 <= text.0 && text.2 <= r.2)
                        || (middle(text).0 - middle(r).0).abs() <= self.em / 2.0)
            };
            let beside = matches!(of(&before), Some((Next::Phrase(_), _)))
                || matches!(of(&over), Some((Next::Phrase(_), text)) if heads(text))
                || (spot.kind == Kind::Square && matches!(of(&after), Some((Next::Phrase(_), _))));
            if beside || !spot.named.is_empty() {
                named.push(at);
            }
            for next in [of(&before), of(&over)] {
                if let Some((Next::Spot(other), _)) = next {
                    if let Some(follow) = follow.get_mut(other) {
                        follow.push(at);
                    }
                }
            }
        }
        while let Some(at) = named.pop() {
            match out.get_mut(at) {
                Some(slot) if !*slot => *slot = true,
                _ => continue,
            }
            named.extend(follow.get(at).into_iter().flatten());
        }
        out
    }
}

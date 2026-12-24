//! Which of the comments of the new version a comment of the old one is.
//!
//! One with a name (`/NM`) is the one with that name of the same kind that the same user
//! made then; and one without is the one that says the same and stands in the same place.
//! None is two of the old version's.

use std::collections::{HashMap, VecDeque};

use super::super::{Comment, Review, State, StateChange};
use crate::annotations::{Annotation, Point};

/// How far apart two comments are that stand in one place, in points: more than what a file's
/// numbers are rounded to.
const ALIKE: f64 = 0.05;

/// What tells a comment from another: its name, its kind, who made it and when; and, where
/// it has no name or does not say when, when it was changed last and what it says.
type Told<'r> = [Option<&'r str>; 6];

/// Where one is, as near as [`ALIKE`]: its page, and which of the squares it is laid out in.
type Cell = (u32, i64, i64);

/// The comments that some say the same of, in the order of the review.
type Alike = VecDeque<usize>;

/// The comments of the new version, and those of them that begin a thread and are none of the
/// old one's yet.
pub(super) struct Known<'r> {
    review: &'r Review,
    begin: HashMap<(Told<'r>, Option<Cell>), Alike>,
}

impl<'r> Known<'r> {
    pub(super) fn of(review: &'r Review) -> Known<'r> {
        let mut begin: HashMap<(Told<'r>, Option<Cell>), Alike> = HashMap::new();
        for (at, comment) in review.comments.iter().enumerate() {
            if comment.depth > 0 {
                continue;
            }
            let told = told(&comment.annotation);
            let place = || cell(comment.page, comment.annotation.first_point());
            let place = told[0].is_none().then(place);
            begin.entry((told, place)).or_default().push_back(at);
        }
        Known { review, begin }
    }

    pub(super) fn get(&self, at: usize) -> Option<&'r Comment> {
        self.review.comments.get(at)
    }

    /// The comment that `annotation`, which has a name, is.
    pub(super) fn named(&mut self, annotation: &'r Annotation) -> Option<usize> {
        let told = told(annotation);
        told[0]?;
        self.begin.get_mut(&(told, None))?.pop_front()
    }

    /// The comment that `annotation`, which has no name, is where it is at `point` of page
    /// `page`.
    pub(super) fn at(
        &mut self,
        annotation: &'r Annotation,
        page: u32,
        point: Point,
    ) -> Option<usize> {
        let told = told(annotation);
        if told[0].is_some() {
            return None;
        }
        let comments = &self.review.comments;
        let is_there = |at: &usize| {
            let there = comments
                .get(*at)
                .map(|there| there.annotation.first_point());
            there.is_some_and(|(x, y)| (x - point.0).abs() <= ALIKE && (y - point.1).abs() <= ALIKE)
        };
        let near = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)];
        near.into_iter().find_map(|(across, up)| {
            let near = (point.0 + across * ALIKE, point.1 + up * ALIKE);
            let alike = self.begin.get_mut(&(told, Some(cell(page, near))))?;
            alike.remove(alike.iter().position(is_there)?)
        })
    }

    /// The replies of the thread that the comment `at` begins.
    pub(super) fn replies(&self, at: usize) -> Same<Told<'r>> {
        let after = self.review.comments.iter().enumerate().skip(at + 1);
        let replies = after.take_while(|(_, comment)| comment.depth > 0);
        Same::of(replies.map(|(at, reply)| (told(&reply.annotation), at)))
    }
}

/// Things that say the same, each found once.
pub(super) struct Same<K>(HashMap<K, Alike>);

impl<K: Eq + std::hash::Hash> Same<K> {
    pub(super) fn of(things: impl Iterator<Item = (K, usize)>) -> Same<K> {
        let mut same: HashMap<K, Alike> = HashMap::new();
        for (key, at) in things {
            same.entry(key).or_default().push_back(at);
        }
        Same(same)
    }

    pub(super) fn take(&mut self, key: &K) -> Option<usize> {
        self.0.get_mut(key)?.pop_front()
    }
}

/// What tells `annotation` from other comments.
pub(super) fn told(annotation: &Annotation) -> Told<'_> {
    let name = annotation.unique_name.as_deref();
    let name = name.filter(|name| !name.is_empty());
    let created = annotation.created.as_deref();
    let is_told = name.is_some() && created.is_some();
    [
        name,
        Some(annotation.kind.as_name()),
        annotation.title.as_deref(),
        created,
        annotation.modified.as_deref().filter(|_| !is_told),
        annotation.contents.as_deref().filter(|_| !is_told),
    ]
}

/// What tells a state that a user set from the others of the comment.
pub(super) fn said(change: &StateChange) -> (Option<&str>, State, Option<i64>) {
    let date = change.date.map(|date| date.unix_seconds());
    (change.user.as_deref(), change.state, date)
}

fn cell(page: u32, (x, y): Point) -> Cell {
    let cell = |at: f64| (at / (2.0 * ALIKE)).floor() as i64;
    (page, cell(x), cell(y))
}

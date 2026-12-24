//! Some of a review's comments, in an order that is asked for.

use std::cmp::Ordering;

use tinker_pdf_cos::Date;

use super::{Comment, Review, State, StateModel};
use crate::annotations::AnnotationKind;

/// Which comments are asked for: those that everything here admits. A list that is empty and
/// an entry that is `None` admit every comment, and so [`Filter::default`] does.
///
/// ```
/// use tinker_pdf::review::{Filter, SortBy, SortKey, State};
/// # let document = tinker_pdf::Document::open(tinker_pdf::DocumentBuilder::new().finish()).unwrap();
/// # let review = tinker_pdf::review::of(&document);
/// let open = Filter {
///     authors: vec!["Ada".into(), "Ben".into()],
///     states: vec![State::None],
///     ..Filter::default()
/// };
/// for place in review.select(&open, &[SortBy::descending(SortKey::Date)]) {
///     let comment = &review.comments[place];
///     println!("page {}: {:?}", comment.page + 1, comment.annotation.contents);
/// }
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    /// Who made it ([`Comment::author`]): any of these names, letter for letter. An empty one
    /// stands for a comment that names nobody.
    pub authors: Vec<String>,
    /// Its date ([`Comment::date`]) is this moment or a later one, which that of a comment
    /// without a date is not.
    pub from: Option<Date>,
    /// Its date is this moment or an earlier one, which that of a comment without a date is
    /// not.
    pub until: Option<Date>,
    /// What it is: any of these. A group is what any of its annotations is.
    pub kinds: Vec<AnnotationKind>,
    /// What state it is in: any of these. That is the state [`Filter::user`] has it in, or,
    /// where that is `None`, one that some user has it in ([`Comment::is_in`]).
    pub states: Vec<State>,
    /// Whose [`Filter::states`] are asked for.
    pub user: Option<String>,
    /// The pages it may be on, counted from zero.
    pub pages: Vec<u32>,
    /// Whether it is a reply, `Some(true)`, or begins a thread, `Some(false)`.
    pub replies: Option<bool>,
}

/// What comments can be put in order by. A comment without what is asked for, a name or a
/// date, comes after all that have it, whichever way they are in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortKey {
    /// The page it is on.
    Page,
    /// The name of who made it, by its characters: a capital letter is before a small one.
    Author,
    /// When it was last changed, or made where it does not say: the moment, whatever zone it
    /// is told in.
    Date,
    /// What it is, by the name of its `/Subtype`. A group is what its primary is.
    Subtype,
    /// The state of this model that it was put in last, by whichever user ([`Comment::state`]),
    /// in the order of [`State`].
    State(StateModel),
}

/// One order to put comments in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SortBy {
    /// What by.
    pub key: SortKey,
    /// Whether the last is first.
    pub descending: bool,
}

impl SortBy {
    /// By `key`, the first page, name, date or state first.
    #[must_use]
    pub fn ascending(key: SortKey) -> SortBy {
        let descending = false;
        SortBy { key, descending }
    }

    /// By `key`, the last page, name, date or state first.
    #[must_use]
    pub fn descending(key: SortKey) -> SortBy {
        let descending = true;
        SortBy { key, descending }
    }
}

impl Filter {
    /// Whether `comment` is one that is asked for.
    #[must_use]
    pub fn admits(&self, comment: &Comment) -> bool {
        let author = comment.author().unwrap_or_default();
        let is_by = self.authors.is_empty() || self.authors.iter().any(|name| name == author);
        let date = comment.date().map(|date| date.unix_seconds());
        let bound = |bound: Option<Date>, holds: fn(i64, i64) -> bool| {
            bound.is_none_or(|bound| date.is_some_and(|date| holds(date, bound.unix_seconds())))
        };
        let mut annotations = std::iter::once(&comment.annotation)
            .chain(comment.group.iter().map(|one| &one.annotation));
        let is_one = self.kinds.is_empty() || annotations.any(|one| self.kinds.contains(&one.kind));
        let is_in = |state: &State| match &self.user {
            Some(user) => comment.state_of(user, state.model()) == *state,
            None => comment.is_in(*state),
        };
        is_by
            && bound(self.from, |date, from| date >= from)
            && bound(self.until, |date, until| date <= until)
            && is_one
            && (self.states.is_empty() || self.states.iter().any(is_in))
            && (self.pages.is_empty() || self.pages.contains(&comment.page))
            && self
                .replies
                .is_none_or(|replies| replies == comment.answers.is_some())
    }
}

/// What a comment is put in order by, where it has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Value<'a> {
    Number(i64),
    Name(&'a str),
    State(State),
}

impl Comment {
    fn value(&self, key: SortKey) -> Option<Value<'_>> {
        match key {
            SortKey::Page => Some(Value::Number(self.page.into())),
            SortKey::Author => self.author().map(Value::Name),
            SortKey::Date => Some(Value::Number(self.date()?.unix_seconds())),
            SortKey::Subtype => Some(Value::Name(self.annotation.kind.as_name())),
            SortKey::State(model) => Some(Value::State(self.state(model))),
        }
    }
}

impl Review {
    /// The comments that `filter` admits, each by its place in [`Review::comments`], in the
    /// order of the first of `order`, those alike in that by the second and so on. What is
    /// alike in all of them stays in the order of the review, thread by thread, and all does
    /// where `order` is empty.
    #[must_use]
    pub fn select(&self, filter: &Filter, order: &[SortBy]) -> Vec<usize> {
        let admitted = self.comments.iter().enumerate();
        let admitted = admitted.filter(|(_, comment)| filter.admits(comment));
        let mut out: Vec<(usize, Vec<Option<Value<'_>>>)> = admitted
            .map(|(place, comment)| {
                let values = order.iter().map(|by| comment.value(by.key));
                (place, values.collect())
            })
            .collect();
        out.sort_by(|(_, one), (_, other)| {
            let by = order.iter().zip(one.iter().zip(other));
            by.map(|(by, (one, other))| match (one, other) {
                (Some(one), Some(other)) if by.descending => other.cmp(one),
                (Some(one), Some(other)) => one.cmp(other),
                (one, other) => one.is_none().cmp(&other.is_none()),
            })
            .find(|ordering| ordering.is_ne())
            .unwrap_or(Ordering::Equal)
        });
        out.into_iter().map(|(place, _)| place).collect()
    }
}

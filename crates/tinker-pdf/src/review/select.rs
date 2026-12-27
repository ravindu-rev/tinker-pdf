//! Some of a review's comments, in an order that is asked for.

use std::cmp::Ordering;

use tinker_pdf_cos::Date;

use super::{Comment, Review, State, StateModel};
use crate::annotations::AnnotationKind;

/// Which comments are asked for: those that everything here admits. A list that is empty and
/// an entry that is `None` admit every comment, and so [`Filter::default`] does.
///
/// What Ben has said since the fourth of March and nobody has said anything of, the last first:
///
/// ```
/// # use tinker_pdf::review::{self, Filter, SortBy, SortKey, State};
/// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
/// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
/// #     note.title = Some(who.to_string());
/// #     note.set_modified(day(on));
/// #     annotate::add(&mut editor, page, &note)
/// # };
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
/// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
/// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
/// # review::set_state(&mut editor, figure, "Ada", State::Completed, day(5))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let review = review::of(&document);
/// let filter = Filter {
///     authors: vec!["Ben".to_string()],
///     from: Some(Date { year: 2026, month: 3, day: 4, ..Date::default() }),
///     states: vec![State::None],
///     ..Filter::default()
/// };
/// let found = review.select(&filter, &[SortBy::descending(SortKey::Date)]);
/// let said = found.iter().map(|place| review.comments[*place].annotation.contents.as_deref());
/// assert_eq!(said.collect::<Vec<_>>(), [Some("Which year?")]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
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
///
/// ```
/// # use tinker_pdf::review::{self, Filter, SortBy, SortKey, State, StateModel};
/// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
/// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
/// #     note.title = Some(who.to_string());
/// #     note.set_modified(day(on));
/// #     annotate::add(&mut editor, page, &note)
/// # };
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
/// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
/// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
/// # review::set_state(&mut editor, figure, "Ada", State::Completed, day(5))?;
/// # review::set_state(&mut editor, year, "Ada", State::Accepted, day(5))?;
/// # review::set_state(&mut editor, year, "Ben", State::Rejected, day(6))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // What is still to be done comes first, and what is completed last.
/// let review = review::of(&document);
/// let by_state = [SortBy::ascending(SortKey::State(StateModel::Review))];
/// let threads = Filter { replies: Some(false), ..Filter::default() };
/// let places = review.select(&threads, &by_state);
/// let states = places.iter().map(|place| review.comments[*place].state(StateModel::Review));
/// assert_eq!(states.collect::<Vec<_>>(), [State::Rejected, State::Completed]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
///
/// By who made them, and those of one person from the last to the first:
///
/// ```
/// # use tinker_pdf::review::{self, Filter, SortBy, SortKey};
/// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
/// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
/// #     note.title = Some(who.to_string());
/// #     note.set_modified(day(on));
/// #     annotate::add(&mut editor, page, &note)
/// # };
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
/// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
/// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let review = review::of(&document);
/// let order = [SortBy::ascending(SortKey::Author), SortBy::descending(SortKey::Date)];
/// let places = review.select(&Filter::default(), &order);
/// let days = places.iter().filter_map(|place| review.comments[*place].date());
/// assert_eq!(days.map(|date| date.day).collect::<Vec<_>>(), [2, 4, 3]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
    ///
    /// ```
    /// # use tinker_pdf::review::{self, Filter};
    /// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 400.0, |_| {});
    /// # builder.add_page(300.0, 400.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
    /// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
    /// #     note.title = Some(who.to_string());
    /// #     note.set_modified(day(on));
    /// #     annotate::add(&mut editor, page, &note)
    /// # };
    /// # let place = (72.0, 300.0, 92.0, 320.0);
    /// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
    /// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
    /// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// // How many of the comments are answers.
    /// let answers = Filter { replies: Some(true), ..Filter::default() };
    /// let review = review::of(&document);
    /// assert_eq!(review.comments.iter().filter(|comment| answers.admits(comment)).count(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    ///
    /// ```
    /// # use tinker_pdf::review::{self, Filter, SortBy, SortKey};
    /// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 400.0, |_| {});
    /// # builder.add_page(300.0, 400.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
    /// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
    /// #     note.title = Some(who.to_string());
    /// #     note.set_modified(day(on));
    /// #     annotate::add(&mut editor, page, &note)
    /// # };
    /// # let place = (72.0, 300.0, 92.0, 320.0);
    /// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
    /// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
    /// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// let review = review::of(&document);
    /// let second_page = Filter { pages: vec![1], ..Filter::default() };
    /// assert_eq!(review.select(&second_page, &[]), [2]);
    /// // Those that are alike in what they are put in order by stay in the document's order.
    /// let by_kind = [SortBy::ascending(SortKey::Subtype)];
    /// assert_eq!(review.select(&Filter::default(), &by_kind), [0, 1, 2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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

//! The comments of a document: the threads they stand in, the groups that are one comment,
//! and the state each reviewer has given one (ISO 32000-1 12.5.6.2 and 12.5.6.3).
//!
//! Feature documentation: `docs/features/editing.md`, "Threads and states".
//!
//! A comment is a markup annotation. [`of`] reads those of a document and [`of_page`] those
//! of a page; [`over`] and [`over_page`] read them in a document that is being edited, with
//! what was changed there. A thread is a comment that answers no other, with the replies to
//! it, the replies to those and so on. A subordinate of a group is a part of the comment
//! that the group's primary is, and a note that says that a user accepted a comment, or
//! marked it, is a [`StateChange`] of that comment: neither is one of its own.
//!
//! [`Review::select`] picks some of the comments, in an order, [`Summary`] sets them on
//! pages of the document, and [`migrate`] brings them into a newer version of it.
//!
//! A reply is an annotation as others are: [`Annotation::reply`] makes one and
//! [`annotate::add`] writes it. [`set_state`] has a user set the state of a comment.
//!
//! ```
//! use tinker_pdf::review::{self, State, StateModel};
//! use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder, WriteOptions};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(612.0, 792.0, |_| {});
//! let mut editor = Document::open(builder.finish())?.editor();
//!
//! let note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this figure.");
//! let note = annotate::add(&mut editor, 0, &note)?;
//! annotate::add(&mut editor, 0, &Annotation::reply(note, "It is 42."))?;
//! let today = Date { year: 2026, month: 9, day: 14, ..Date::default() };
//! review::set_state(&mut editor, note, "Reviewer", State::Completed, today)?;
//!
//! let document = Document::open(editor.save(&WriteOptions::default()))?;
//! let review = review::of(&document);
//! let [note, reply] = &review.comments[..] else {
//!     panic!("a comment and the reply to it");
//! };
//! assert_eq!(reply.answers, Some(0));
//! assert_eq!(reply.annotation.contents.as_deref(), Some("It is 42."));
//! assert_eq!(note.state_of("Reviewer", StateModel::Review), State::Completed);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{HashMap, HashSet};

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{answers, parse_date, Date, DocumentEditor, ObjRef, Object, Resolve};

use crate::annotate::{self, AnnotateError, Fault};
use crate::annotations::{
    kind_of, read_one, Annotation, AnnotationKind, AnnotationPayload, Annots, Read,
};
use crate::{Document, Page, MAX_ANNOTATION_BYTES};

mod migrate;
mod select;
mod summary;

pub use migrate::{migrate, MigrateError, Migrated, MigratedComment, Migration};
pub use select::{Filter, SortBy, SortKey};
pub use summary::{InsertedSummary, Summary, SummaryError};

/// The comments of a document, or of a page of one.
///
/// What was said of a document, a thread at a time, each reply further in than what it answers:
///
/// ```
/// # use tinker_pdf::review::{self, Review};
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
/// let review: Review = review::of(&document);
/// let mut lines = Vec::new();
/// for thread in review.threads() {
///     for comment in thread {
///         let (who, further_in) = (comment.author().unwrap_or("?"), "  ".repeat(comment.depth));
///         let said = comment.annotation.contents.as_deref().unwrap_or_default();
///         lines.push(format!("{further_in}{who}: {said}"));
///     }
/// }
/// assert_eq!(lines, ["Ada: Check this figure.", "  Ben: It is 42.", "Ben: Which year?"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Review {
    /// The comments: page after page, and on each page thread after thread, in the order the
    /// page lists what begins each. In a thread a comment is followed by the replies to it,
    /// each with those to it before the next, in the order the page lists them.
    pub comments: Vec<Comment>,
    /// The first page that is not read, where the comments of a document are more than one
    /// review has room for: neither its comments nor those of any page after it are here.
    /// [`of_page`] reads them page by page.
    ///
    /// What the annotations of one review take is at most [`MAX_ANNOTATION_BYTES`]: the text
    /// they have, a kilobyte for each that is read and 32 bytes for each that a page lists.
    /// One page may have more than that, and is then not read by itself either.
    pub unread: Option<u32>,
}

/// A comment: a markup annotation, with what else on its page is a part of it.
///
/// Who is to look at a comment again, as two people have said otherwise of it:
///
/// ```
/// # use tinker_pdf::review::{self, Comment, State, StateModel};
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
/// let review = review::of(&document);
/// let comment: &Comment = review.comments.last().ok_or("no comment")?;
/// assert_eq!((comment.author(), comment.date().map(|date| date.day)), (Some("Ben"), Some(4)));
/// assert!(comment.is_in(State::Accepted) && comment.is_in(State::Rejected));
/// let said = comment.states().map(|change| (change.user.as_deref(), change.state));
/// let said: Vec<_> = said.collect();
/// assert_eq!(said, [(Some("Ada"), State::Accepted), (Some("Ben"), State::Rejected)]);
/// // The last word on it.
/// assert_eq!(comment.state(StateModel::Review), State::Rejected);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Comment {
    /// The page it is on, counted from zero.
    pub page: u32,
    /// Which of the page's annotations it is, counted as [`crate::Page::annotations`] and
    /// [`annotate::on_page`] have them.
    pub index: usize,
    /// What it says and where. Of a group it is the primary annotation, whose text, author,
    /// dates, subject and window are the whole group's (12.5.6.2).
    pub annotation: Annotation,
    /// The comment it is a reply to: its place in [`Review::comments`], which is before this
    /// one's. `None` for one that begins a thread.
    pub answers: Option<usize>,
    /// How many comments are above it in its thread, none for the one that begins it.
    pub depth: usize,
    /// The subordinates of the group it is the primary of, in the order the page lists them.
    pub group: Vec<Subordinate>,
    /// Every state a user has set it to, in the order the page lists the notes that say so.
    /// [`Comment::states`] has those that hold.
    pub changes: Vec<StateChange>,
}

/// An annotation of a group that is not its primary (12.5.6.2).
///
/// A circle and the note that belongs to it are one comment:
///
/// ```
/// # use tinker_pdf::review;
/// # use tinker_pdf::{annotate, Annotation, AnnotationKind, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// let note = annotate::add(&mut editor, 0, &Annotation::text(place, "This one"))?;
/// let mut circle = Annotation::circle((60.0, 200.0, 160.0, 280.0));
/// circle.in_reply_to = Some(note);
/// circle.reply_type = Some("Group".to_string());
/// annotate::add(&mut editor, 0, &circle)?;
///
/// let review = review::over(&editor);
/// assert_eq!(review.comments.len(), 1);
/// let kinds = review.comments[0].group.iter().map(|part| part.annotation.kind.clone());
/// assert_eq!(kinds.collect::<Vec<_>>(), [AnnotationKind::Circle]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Subordinate {
    /// Which of the page's annotations it is, counted as [`Comment::index`] is.
    pub index: usize,
    /// Where it is and how it looks. What it says for itself of what a group has from its
    /// primary ([`Comment::annotation`]) is of no account.
    pub annotation: Annotation,
}

impl Subordinate {
    /// The annotation at `index` of its page, which is `annotation`.
    ///
    /// ```
    /// # use tinker_pdf::review::{Comment, Filter, Subordinate};
    /// # use tinker_pdf::{Annotation, AnnotationKind};
    /// // A group is what any of its annotations is, for a filter too.
    /// let mut comment = Comment::new(0, 0, Annotation::text((72.0, 700.0, 92.0, 720.0), "Here"));
    /// let circles = Filter { kinds: vec![AnnotationKind::Circle], ..Filter::default() };
    /// assert!(!circles.admits(&comment));
    /// let circle = Annotation::circle((60.0, 600.0, 160.0, 680.0));
    /// comment.group.push(Subordinate::new(1, circle));
    /// assert!(circles.admits(&comment));
    /// ```
    #[must_use]
    pub fn new(index: usize, annotation: Annotation) -> Subordinate {
        Subordinate { index, annotation }
    }
}

/// A state that a user has set a comment to, which a text annotation of the page says
/// (12.5.6.3).
///
/// What became of a comment, change after change:
///
/// ```
/// # use tinker_pdf::review::{self, State, StateChange};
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
/// # review::set_state(&mut editor, year, "Ada", State::Rejected, day(5))?;
/// # review::set_state(&mut editor, year, "Ada", State::Accepted, day(9))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let review = review::of(&document);
/// let changes: &[StateChange] = &review.comments[2].changes;
/// let told = changes.iter().map(|change| (change.state, change.date.map(|date| date.day)));
/// let told: Vec<_> = told.collect();
/// assert_eq!(told, [(State::Rejected, Some(5)), (State::Accepted, Some(9))]);
/// let holds = changes.iter().filter(|change| change.is_latest);
/// assert_eq!(holds.map(|change| change.state).collect::<Vec<_>>(), [State::Accepted]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StateChange {
    /// Who set it (`/T`): `None` where the note names nobody, who is then one user among
    /// the others.
    pub user: Option<String>,
    /// What to, of the model it is of ([`State::model`]).
    pub state: State,
    /// When: the note's `/M`, or its `/CreationDate` where that is no date.
    pub date: Option<Date>,
    /// Whether it is the state that this user has the comment in, by this model: the latest.
    ///
    /// The latest is found by going through the notes of a user and a model in the order
    /// their page lists them. Each takes the place of the one before, unless it has a date
    /// and that is earlier than one already come by. So the latest date decides, and the
    /// order in the file between dates that are the same and wherever one is missing.
    pub is_latest: bool,
    /// Which of the page's annotations the note is, counted as [`Comment::index`] is.
    pub index: usize,
    /// The note itself, or `None` where its page holds it in place.
    pub note: Option<ObjRef>,
}

impl StateChange {
    /// A change to `state` that the annotation at `index` of the page makes, the latest of
    /// its user's, who and when it does not say.
    ///
    /// ```
    /// # use tinker_pdf::review::{Comment, State, StateChange, StateModel};
    /// # use tinker_pdf::Annotation;
    /// // How a comment would stand if somebody accepted it.
    /// let mut comment = Comment::new(0, 0, Annotation::text((72.0, 700.0, 92.0, 720.0), "Here"));
    /// let mut change = StateChange::new(State::Accepted, 1);
    /// change.user = Some("Ada".to_string());
    /// comment.changes.push(change);
    /// assert_eq!(comment.state_of("Ada", StateModel::Review), State::Accepted);
    /// assert_eq!(comment.state_of("Ben", StateModel::Review), State::None);
    /// ```
    #[must_use]
    pub fn new(state: State, index: usize) -> StateChange {
        StateChange {
            user: None,
            state,
            date: None,
            is_latest: true,
            index,
            note: None,
        }
    }
}

/// A state of a comment, of one of the two models there are (12.5.6.3, Table 171).
///
/// The choices of a menu, of which one is where every comment begins:
///
/// ```
/// # use tinker_pdf::review::{State, StateModel};
/// let of_review = State::ALL.into_iter().filter(|state| state.model() == StateModel::Review);
/// let names: Vec<&str> = of_review.map(State::name).collect();
/// assert_eq!(names, ["None", "Accepted", "Rejected", "Cancelled", "Completed"]);
/// assert_eq!(StateModel::Review.default_state(), State::None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum State {
    /// The user has not marked the comment, as every comment is to begin with.
    Unmarked,
    /// The user has marked the comment.
    Marked,
    /// The user has said nothing of the change, as is so of every comment to begin with.
    None,
    /// The user agrees with the change.
    Accepted,
    /// The user disagrees with the change.
    Rejected,
    /// The change has been cancelled.
    Cancelled,
    /// The change has been completed.
    Completed,
}

/// A model of the states a comment can be in (12.5.6.3): a comment is in one state of each,
/// for each user.
///
/// ```
/// # use tinker_pdf::review::{State, StateModel};
/// // The entries that a note has which marks a comment, and that one that unmarks it has.
/// let entries = |state: State| (state.name(), state.model().name());
/// assert_eq!(entries(State::Marked), ("Marked", "Marked"));
/// assert_eq!(entries(StateModel::Marked.default_state()), ("Unmarked", "Marked"));
/// assert_eq!(StateModel::Review.name(), "Review");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StateModel {
    /// Whether a user has marked the comment: [`State::Marked`] or [`State::Unmarked`].
    Marked,
    /// What a user says of the change the comment asks for: every other state.
    Review,
}

impl StateModel {
    /// The state every comment is in to begin with.
    #[must_use]
    pub fn default_state(self) -> State {
        match self {
            StateModel::Marked => State::Unmarked,
            StateModel::Review => State::None,
        }
    }

    /// The name of the model, as `/StateModel` has it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            StateModel::Marked => "Marked",
            StateModel::Review => "Review",
        }
    }
}

impl State {
    /// Every state there is.
    pub const ALL: [State; 7] = [
        State::Unmarked,
        State::Marked,
        State::None,
        State::Accepted,
        State::Rejected,
        State::Cancelled,
        State::Completed,
    ];

    /// The model it is of.
    #[must_use]
    pub fn model(self) -> StateModel {
        match self {
            State::Unmarked | State::Marked => StateModel::Marked,
            _ => StateModel::Review,
        }
    }

    /// The name of the state, as `/State` has it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            State::Unmarked => "Unmarked",
            State::Marked => "Marked",
            State::None => "None",
            State::Accepted => "Accepted",
            State::Rejected => "Rejected",
            State::Cancelled => "Cancelled",
            State::Completed => "Completed",
        }
    }

    /// The state that a text annotation with these entries sets (Table 172): the model's
    /// first where it names no state, and the state of whichever model has it where it names
    /// no model. `None` where there is neither, and for what the two models do not have.
    ///
    /// ```
    /// # use tinker_pdf::review::State;
    /// // What a note of another program sets, which writes the one entry and not the other.
    /// assert_eq!(State::from_entries(Some("Rejected"), None), Some(State::Rejected));
    /// assert_eq!(State::from_entries(None, Some("Marked")), Some(State::Unmarked));
    /// assert_eq!(State::from_entries(Some("Postponed"), Some("Review")), None);
    /// ```
    #[must_use]
    pub fn from_entries(state: Option<&str>, model: Option<&str>) -> Option<State> {
        let of = |name: &str| State::ALL.into_iter().find(|state| state.name() == name);
        let model = match model {
            Some(name) => Some(
                [StateModel::Marked, StateModel::Review]
                    .into_iter()
                    .find(|model| model.name() == name)?,
            ),
            None => None,
        };
        match state {
            Some(name) => of(name).filter(|state| model.is_none_or(|model| state.model() == model)),
            None => model.map(StateModel::default_state),
        }
    }
}

impl Comment {
    /// A comment that begins a thread, with no other part and no state: the
    /// annotation at `index` of page `page`. What a review holds is read
    /// ([`Review`]); this is for asking a [`Filter`] of one that is not.
    ///
    /// ```
    /// # use tinker_pdf::review::{Comment, Filter};
    /// # use tinker_pdf::{Annotation, AnnotationKind};
    /// // Whether a comment that is about to be made would be among those that are listed.
    /// let listed = Filter { kinds: vec![AnnotationKind::Stamp], ..Filter::default() };
    /// let stamp = Annotation::stamp((72.0, 700.0, 192.0, 740.0), "Approved");
    /// assert!(listed.admits(&Comment::new(0, 0, stamp)));
    /// let note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this.");
    /// assert!(!listed.admits(&Comment::new(0, 1, note)));
    /// ```
    #[must_use]
    pub fn new(page: u32, index: usize, annotation: Annotation) -> Comment {
        Comment {
            page,
            index,
            annotation,
            answers: None,
            depth: 0,
            group: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// Who made it (`/T`), where it says.
    #[must_use]
    pub fn author(&self) -> Option<&str> {
        self.annotation.title.as_deref()
    }

    /// When it was last changed (`/M`), or made (`/CreationDate`) where that is no date.
    #[must_use]
    pub fn date(&self) -> Option<Date> {
        self.annotation
            .modified_date
            .or(self.annotation.created_date)
    }

    /// The state each user has it in who has set one: for every user and model the latest of
    /// [`Comment::changes`], which may be the one it was in to begin with.
    pub fn states(&self) -> impl Iterator<Item = &StateChange> {
        self.changes.iter().filter(|change| change.is_latest)
    }

    /// The state `user` has it in, by `model`: the one every comment begins in where this
    /// user has set none (12.5.6.3).
    #[must_use]
    pub fn state_of(&self, user: &str, model: StateModel) -> State {
        self.states()
            .find(|change| change.user.as_deref() == Some(user) && change.state.model() == model)
            .map_or(model.default_state(), |change| change.state)
    }

    /// The state it was put in last, by whichever user, of those `model` has: the latest of
    /// all of them, as [`StateChange::is_latest`] finds that of one, and the one it began in
    /// where nobody has set any.
    #[must_use]
    pub fn state(&self, model: StateModel) -> State {
        let mut latest = Latest::default();
        let changes = self.changes.iter().enumerate();
        for (place, change) in changes.filter(|(_, change)| change.state.model() == model) {
            latest.pass(place, change);
        }
        let latest = latest.at.and_then(|place| self.changes.get(place));
        latest.map_or(model.default_state(), |change| change.state)
    }

    /// Whether it is in `state`: whether some user has it in that, or, for a state that every
    /// comment begins in ([`StateModel::default_state`]), no user has it in another one of
    /// that model.
    #[must_use]
    pub fn is_in(&self, state: State) -> bool {
        let model = state.model();
        let mut states = self
            .states()
            .map(|change| change.state)
            .filter(|state| state.model() == model);
        if state == model.default_state() {
            states.all(|has| has == state)
        } else {
            states.any(|has| has == state)
        }
    }
}

impl Review {
    /// The threads, each the comment that begins it and then the replies in it. The places
    /// that [`Comment::answers`] has are those of [`Review::comments`].
    pub fn threads(&self) -> impl Iterator<Item = &[Comment]> {
        let mut rest = &self.comments[..];
        std::iter::from_fn(move || {
            let (_, replies) = rest.split_first()?;
            let begins = replies.iter().position(|comment| comment.depth == 0);
            let (thread, after) = rest.split_at_checked(begins.map_or(rest.len(), |at| at + 1))?;
            rest = after;
            Some(thread)
        })
    }

    /// The replies to the comment at `place` of [`Review::comments`], without those to them.
    ///
    /// ```
    /// # use tinker_pdf::review;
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
    /// // The comments that nobody has answered.
    /// let review = review::of(&document);
    /// let is_open = |place: &usize| {
    ///     review.comments[*place].answers.is_none() && review.replies(*place).next().is_none()
    /// };
    /// let open = (0..review.comments.len()).filter(is_open);
    /// let pages: Vec<u32> = open.map(|place| review.comments[place].page).collect();
    /// assert_eq!(pages, [1]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn replies(&self, place: usize) -> impl Iterator<Item = &Comment> {
        let depth = self.comments.get(place).map_or(0, |comment| comment.depth);
        let after = self.comments.get(place.saturating_add(1)..);
        let below = after.unwrap_or_default().iter();
        below
            .take_while(move |comment| comment.depth > depth)
            .filter(move |comment| comment.answers == Some(place))
    }

    /// Where in [`Review::comments`] the comment is that `annotation` is, or that it is a part
    /// of: a subordinate of its group, or a note that says a state of it.
    ///
    /// ```
    /// # use tinker_pdf::review;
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
    /// // Somebody points at an annotation of the page: which comment is that?
    /// let review = review::over(&editor);
    /// let place = review.find(year).ok_or("no comment")?;
    /// assert_eq!(review.comments[place].annotation.contents.as_deref(), Some("Which year?"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn find(&self, annotation: ObjRef) -> Option<usize> {
        let named = Some(annotation);
        self.comments.iter().position(|comment| {
            comment.annotation.reference == named
                || (comment.group.iter()).any(|one| one.annotation.reference == named)
                || comment.changes.iter().any(|change| change.note == named)
        })
    }
}

/// The comments of `document`.
///
/// Every markup annotation of a page is a comment, the hidden ones too, but for what is a
/// part of one:
///
/// - A subordinate of a group (`/RT /Group`) is a part of the comment its primary is, and
///   what is said in reply to it is a reply to that.
/// - A text annotation that answers a comment and has a state of the two models (`/State`,
///   `/StateModel`) says the state that a user set that comment to. One that answers another
///   note of the kind says it of what that one is about, since that is how the next change
///   of a user is written (12.5.6.3); so does a reply to one. A note with a state that
///   neither model has is a reply.
///
/// What an annotation answers is another markup annotation of its page: one whose `/IRT`
/// names nothing there begins a thread of its own, and so, of those that answer each other
/// in a ring, does the first the page lists. A page draws the comments that begin a thread
/// and the subordinates of groups, and no reply (Table 170, [`crate::NotDrawn::Reply`]).
#[must_use]
pub fn of(document: &Document) -> Review {
    let cos = document.cos();
    read_from(cos, 0, tinker_pdf_cos::pages::references(cos))
}

/// The comments of one page, as [`of`] has them.
///
/// ```
/// # use tinker_pdf::review;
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
/// // How many comments each page has, for the thumbnails that they are told on.
/// let count = |page: &tinker_pdf::Page| review::of_page(page).comments.len();
/// let counts: Vec<usize> = document.pages().iter().map(count).collect();
/// assert_eq!(counts, [2, 1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn of_page(page: &Page) -> Review {
    read_from(&*page.doc, page.index(), [page.inner.reference])
}

/// The comments of the document that `editor` has, as it has them now.
///
/// ```
/// # use tinker_pdf::review;
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let note = Annotation::text((72.0, 300.0, 92.0, 320.0), "Check this.");
/// annotate::add(&mut editor, 0, &note)?;
/// // What is written since is in what the editor has, and not in the file that was opened.
/// assert_eq!(review::over(&editor).comments.len(), 1);
/// assert!(review::of(&document).comments.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn over(editor: &DocumentEditor) -> Review {
    read_from(editor, 0, editor.page_refs())
}

/// The comments of page `page` as `editor` has it, or `None` where there is no such page.
///
/// ```
/// # use tinker_pdf::review;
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
/// let second = review::over_page(&editor, 1).ok_or("no page")?;
/// assert_eq!(second.comments[0].annotation.reference, Some(year));
/// assert!(review::over_page(&editor, 2).is_none(), "of two pages");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn over_page(editor: &DocumentEditor, page: u32) -> Option<Review> {
    let reference = editor.page_ref(page)?;
    Some(read_from(editor, page, [reference]))
}

/// Has `user` set the comment `comment` to `state` on `date`, by a text annotation that says
/// so (12.5.6.3), and returns that note.
///
/// The note answers the one this user last changed the comment's state with, by the same
/// model, or else the comment itself; for a subordinate of a group that is its primary. It
/// has no look and no place of its own, and is a part of the comment ([`Comment::changes`]).
/// The state it says is the user's latest from then on.
///
/// # Errors
///
/// [`AnnotateError::NoAnnotation`] where no page has the annotation; and by its entry a
/// `comment` that is none, but a link, a widget, a window or itself a note that says a state
/// (`/IRT`, [`Fault::NotAllowed`]), a `user` without a name (`/T`, [`Fault::Missing`]), a
/// `date` that 7.9.4 cannot spell (`/M`, [`Fault::NotAllowed`]) or that is earlier than one
/// this user has set the state of the comment on, which would then still be the latest
/// (`/M`, [`Fault::OutOfRange`]). Then nothing was written.
pub fn set_state(
    editor: &mut DocumentEditor,
    comment: ObjRef,
    user: &str,
    state: State,
    date: Date,
) -> Result<ObjRef, AnnotateError> {
    let _entry = editor.enter("review::set_state");
    let invalid = |key, fault| AnnotateError::Invalid { key, fault };
    let on = editor.page_of_annotation(comment);
    let on = on.ok_or(AnnotateError::NoAnnotation)?;
    let page = editor.page_refs().iter().position(|page| *page == on);
    let page = page.and_then(|page| u32::try_from(page).ok());
    let page = page.ok_or(AnnotateError::NoPage)?;
    if user.is_empty() {
        return Err(invalid("T", Fault::Missing));
    }

    let list = Annots::of(editor, on);
    let entries = list.entries();
    let threads = Threads::of(editor, entries);
    let named = editor.object_named(&Object::Ref(comment));
    let place = entries
        .iter()
        .position(|entry| editor.object_named(entry) == named);
    let home = place.and_then(|place| match threads.parts.get(place)?.kind {
        Kind::Comment | Kind::Subordinate => threads.parts.get(place)?.home,
        Kind::Change(_) | Kind::Other => None,
    });
    let home = home.ok_or(invalid("IRT", Fault::NotAllowed))?;

    let mut read = Read::new(editor, MAX_ANNOTATION_BYTES);
    let mut changes = Vec::new();
    for (index, part) in threads.parts.iter().enumerate() {
        if let (Kind::Change(state), Some(entry)) = (part.kind, entries.get(index)) {
            if part.home == Some(home) {
                changes.push(change(&mut read, index, entry, state));
            }
        }
    }
    let same = |change: &&StateChange| {
        change.user.as_deref() == Some(user) && change.state.model() == state.model()
    };
    mark_the_latest(&mut changes);
    let earlier = |change: &StateChange| {
        let known = change.date.map(|known| known.unix_seconds());
        known.is_some_and(|known| date.unix_seconds() < known)
    };
    if changes.iter().filter(same).any(earlier) {
        return Err(invalid("M", Fault::OutOfRange));
    }
    let last = changes.iter().filter(same).find(|change| change.is_latest);
    let answered = last.map_or(home, |last| last.index);

    // The page may hold what is answered in place, which `reference_of` changes: so what
    // the note says is found good before.
    let mut note = Annotation::reply(comment, state.name());
    note.title = Some(user.into());
    if !(note.set_modified(date) && note.set_created(date)) {
        return Err(invalid("M", Fault::NotAllowed));
    }
    if let AnnotationPayload::Text {
        state: name,
        state_model,
        ..
    } = &mut note.payload
    {
        *name = Some(state.name().into());
        *state_model = Some(state.model().name().into());
    }
    note.in_reply_to = annotate::reference_of(editor, page, answered);
    annotate::add(editor, page, &note)
}

/// What each annotation that is read takes of [`MAX_ANNOTATION_BYTES`] beside its text: more
/// than a [`Comment`] does.
const EACH: usize = 1 << 10;

/// What each entry of a page's list takes of it, whatever it is.
const LISTED: usize = 1 << 5;

/// The comments of `pages`, the first of which is page `first`.
fn read_from(doc: &dyn Resolve, first: u32, pages: impl IntoIterator<Item = ObjRef>) -> Review {
    read_within(doc, first, pages, MAX_ANNOTATION_BYTES)
}

fn read_within(
    doc: &dyn Resolve,
    first: u32,
    pages: impl IntoIterator<Item = ObjRef>,
    budget: usize,
) -> Review {
    let mut review = Review::default();
    let mut read = Read::new(doc, budget);
    for (page, reference) in (first..=u32::MAX).zip(pages) {
        let before = review.comments.len();
        if read_page(&mut read, page, reference, &mut review.comments).is_none() {
            review.comments.truncate(before);
            review.unread = Some(page);
            break;
        }
    }
    review
}

/// Adds the comments of the page `reference` names, which is page `page`, to `comments`.
/// `None` where what is left of the budget does not do for all of them.
fn read_page(
    read: &mut Read<'_>,
    page: u32,
    reference: ObjRef,
    comments: &mut Vec<Comment>,
) -> Option<()> {
    let list = Annots::of(read.doc, reference);
    let entries = list.entries();
    read.charge(entries.len().saturating_mul(LISTED))
        .then_some(())?;
    let threads = Threads::of(read.doc, entries);

    // Where in `comments` the comment at each place of the page's list is.
    let mut at: Vec<Option<usize>> = vec![None; entries.len()];
    for (index, depth) in threads.in_order() {
        let above = threads.parts.get(index).and_then(|part| part.answers);
        let annotation = whole(read, entries.get(index)?)?;
        *at.get_mut(index)? = Some(comments.len());
        comments.push(Comment {
            answers: above.and_then(|above| at.get(above).copied().flatten()),
            depth,
            ..Comment::new(page, index, annotation)
        });
    }
    for (index, part) in threads.parts.iter().enumerate() {
        let home = part.home.filter(|home| *home != index);
        let home = home.and_then(|home| at.get(home).copied().flatten());
        let Some(home) = home.and_then(|home| comments.get_mut(home)) else {
            continue;
        };
        let entry = entries.get(index)?;
        match part.kind {
            Kind::Subordinate => home.group.push(Subordinate {
                index,
                annotation: whole(read, entry)?,
            }),
            Kind::Change(state) => {
                read.charge(EACH).then_some(())?;
                read.cut = false;
                let change = change(read, index, entry, state);
                (!read.cut).then_some(())?;
                home.changes.push(change);
            }
            Kind::Comment | Kind::Other => {}
        }
    }
    for place in at.into_iter().flatten() {
        if let Some(comment) = comments.get_mut(place) {
            mark_the_latest(&mut comment.changes);
        }
    }
    Some(())
}

/// The annotation that `entry` of a page's list is, or `None` where what is left of the
/// budget does not do for all of it.
fn whole(read: &mut Read<'_>, entry: &Object) -> Option<Annotation> {
    read.charge(EACH).then_some(())?;
    Some(read_one(read, entry)).filter(|annotation| !annotation.incomplete)
}

/// What the note that is entry `index` of its page's list, `entry`, says of the change to
/// `state`.
fn change(read: &mut Read<'_>, index: usize, entry: &Object, state: State) -> StateChange {
    let note = Looked::at(read.doc, entry);
    let mut text = |key: &[u8]| note.as_dict().and_then(|note| read.text(note, key));
    let user = text(b"T").filter(|user| !user.is_empty());
    let mut date = |key: &[u8]| text(key).as_deref().and_then(parse_date);
    let date = date(b"M").or_else(|| date(b"CreationDate"));
    StateChange {
        user,
        state,
        date,
        is_latest: false,
        index,
        note: read.doc.object_named(entry),
    }
}

/// The latest of some changes, by the rule that [`StateChange::is_latest`] states, as far as
/// they were gone through.
#[derive(Default)]
struct Latest {
    /// Its place among them.
    at: Option<usize>,
    /// The latest date come by.
    date: Option<i64>,
}

impl Latest {
    /// Goes on past `change`, which is at `place`.
    fn pass(&mut self, place: usize, change: &StateChange) {
        let date = change.date.map(|date| date.unix_seconds());
        if date.is_none() || date >= self.date {
            self.at = Some(place);
            self.date = date.or(self.date);
        }
    }
}

/// Marks the latest of each user's `changes` by each model.
fn mark_the_latest(changes: &mut [StateChange]) {
    let mut latest: HashMap<(Option<&str>, StateModel), Latest> = HashMap::new();
    for (place, change) in changes.iter().enumerate() {
        let of = (change.user.as_deref(), change.state.model());
        latest.entry(of).or_default().pass(place, change);
    }
    let latest: HashSet<usize> = latest.into_values().filter_map(|one| one.at).collect();
    for (place, change) in changes.iter_mut().enumerate() {
        change.is_latest = latest.contains(&place);
    }
}

/// What the annotations a page lists are to the comments of the page.
struct Threads {
    /// Each, in the order of the list.
    parts: Vec<Part>,
}

/// What one annotation of a page is to its comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    kind: Kind,
    /// The comment it is or is a part of: its place in the list.
    home: Option<usize>,
    /// Of a comment that is a reply, the comment it is one to.
    answers: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Comment,
    Subordinate,
    /// A note that says a user set the comment to this state.
    Change(State),
    /// No markup annotation, or one that the list had before.
    Other,
}

impl Threads {
    fn of(doc: &dyn Resolve, entries: &[Object]) -> Threads {
        let answers = answers(doc, entries);
        let mut met = HashSet::new();
        let kinds: Vec<Kind> = entries
            .iter()
            .zip(&answers)
            .map(|(entry, answer)| {
                let again = doc.object_named(entry).is_some_and(|own| !met.insert(own));
                if again {
                    return Kind::Other;
                }
                match (state_said(doc, entry), answer) {
                    (None, _) => Kind::Other,
                    (Some(Some(state)), Some(_)) => Kind::Change(state),
                    (_, Some(answer)) if answer.in_group => Kind::Subordinate,
                    _ => Kind::Comment,
                }
            })
            .collect();

        // What is a part of a comment leads to it over what it answers, and none of those is
        // gone over again.
        let mut homes: Vec<Option<usize>> = vec![None; entries.len()];
        let mut way = Vec::new();
        for start in 0..entries.len() {
            let mut place = start;
            let home = loop {
                if let Some(home) = homes.get(place).copied().flatten() {
                    break Some(home);
                }
                match kinds.get(place) {
                    Some(Kind::Comment) => {
                        way.push(place);
                        break Some(place);
                    }
                    Some(Kind::Subordinate | Kind::Change(_)) => way.push(place),
                    Some(Kind::Other) | None => break None,
                }
                match answers.get(place).copied().flatten() {
                    Some(answer) => place = answer.to,
                    None => break None,
                }
            };
            for place in way.drain(..) {
                if let Some(slot) = homes.get_mut(place) {
                    *slot = home;
                }
            }
        }

        let above = |place: usize| {
            let answer = answers.get(place).copied().flatten()?;
            homes.get(answer.to).copied().flatten()
        };
        let parts = kinds.iter().enumerate().map(|(place, kind)| Part {
            kind: *kind,
            home: homes.get(place).copied().flatten(),
            answers: above(place).filter(|_| *kind == Kind::Comment),
        });
        Threads {
            parts: parts.collect(),
        }
    }

    /// The comments, each by its place in the list and with how many are above it, in the
    /// order of [`Review::comments`].
    fn in_order(&self) -> Vec<(usize, usize)> {
        // Of each comment the first reply to it and the reply after it, to what it answers.
        let mut first: Vec<Option<usize>> = vec![None; self.parts.len()];
        let mut next: Vec<Option<usize>> = vec![None; self.parts.len()];
        let comments = || {
            let parts = self.parts.iter().enumerate();
            parts.filter(|(_, part)| part.kind == Kind::Comment)
        };
        for (place, part) in comments().rev() {
            if let Some(first) = part.answers.and_then(|above| first.get_mut(above)) {
                if let Some(next) = next.get_mut(place) {
                    *next = *first;
                }
                *first = Some(place);
            }
        }
        let mut order = Vec::new();
        let mut below = Vec::new();
        for (begins, _) in comments().filter(|(_, part)| part.answers.is_none()) {
            below.push((begins, 0));
            while let Some((place, depth)) = below.pop() {
                order.push((place, depth));
                let after = next.get(place).copied().flatten();
                below.extend(after.map(|after| (after, depth)));
                let reply = first.get(place).copied().flatten();
                below.extend(reply.map(|reply| (reply, depth + 1)));
            }
        }
        order
    }
}

/// Of a markup annotation, `entry` of a page's list, the state that it says where it is a
/// text annotation with one of the two models. `None` for any other annotation.
fn state_said(doc: &dyn Resolve, entry: &Object) -> Option<Option<State>> {
    let object = Looked::at(doc, entry);
    let annotation = object.as_dict()?;
    let kind = kind_of(doc, annotation);
    if !kind.is_markup() {
        return None;
    }
    if kind != AnnotationKind::Text {
        return Some(None);
    }
    let text = |key: &[u8]| {
        let value = Looked::key(doc, annotation, doc.intern(key));
        let string = value.as_string()?;
        // No name of the two models is as long.
        let named = string.bytes.get(..string.bytes.len().min(64));
        named.map(tinker_pdf_cos::decode_text_string)
    };
    let (state, model) = (text(b"State"), text(b"StateModel"));
    Some(State::from_entries(state.as_deref(), model.as_deref()))
}

#[cfg(test)]
mod tests;

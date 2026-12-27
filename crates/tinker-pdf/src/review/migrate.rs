//! The comments of one version of a document brought into another, each to where the text it
//! is on is there.
//!
//! [`compare::follow`](crate::compare::follow) has where the words of the one are in the
//! other, [`anchor`] what of them a comment is on and so where it goes, and [`known`] which
//! comments the new version has already. This module goes through the threads of the old
//! version and decides what becomes of each, and [`write`] writes those that the new one is
//! to have.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{
    answers, marks_a_view, pages, Answer, Dict, DocumentEditor, ObjRef, Object, OpenError, Resolve,
};

use self::anchor::{fate, Anchored, Fate, Goes};
use self::known::{said, told, Known, Same};
use super::{Comment, Review};
use crate::annotate::AnnotateError;
use crate::annotations::{kind_of, Annotation, AnnotationKind, Annots};
use crate::compare::follow::{Followed, Motion, Sides};
use crate::compare::{both_readable, CompareError, CompareWarning};
use crate::Document;

mod anchor;
mod known;
mod write;

/// What became of the comments of a document in a newer version of it: the answer of
/// [`migrate`].
///
/// What is left to do after the comments of a draft were brought into the next one:
///
/// ```
/// # use tinker_pdf::review::{self, Migrated, Migration};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (rent, dogs) = ("The rent is due on the first of the month.", "No dogs are kept.");
/// # let old = draft(&[rent, dogs])?;
/// # let new = draft(&["This is the second draft of the lease.", rent])?;
/// # let mut editor = old.editor();
/// # for word in ["rent", "dogs"] {
/// #     let quad = old.page(0).ok_or("no page")?.text().search(word)[0];
/// #     let (ul, ur, ll, lr) = (quad.ul, quad.ur, quad.ll, quad.lr);
/// #     let quads = [[ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]];
/// #     let mut mark = Annotation::highlight(&quads);
/// #     mark.contents = Some(format!("on {word}"));
/// #     annotate::add(&mut editor, 0, &mark)?;
/// # }
/// # let old = Document::open(editor.save(&Default::default()))?;
/// let mut editor = new.editor();
/// let Migration { comments, unread, .. } = review::migrate(&old, &mut editor)?;
/// assert_eq!((comments.len(), unread), (2, None));
/// let lost = comments.iter().filter(|one| !matches!(one.became, Migrated::Placed { .. }));
/// let lost: Vec<_> = lost.map(|one| one.comment.annotation.contents.as_deref()).collect();
/// assert_eq!(lost, [Some("on dogs")]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Migration {
    /// Every comment of the old version, in the order [`super::of`] has them.
    pub comments: Vec<MigratedComment>,
    /// The first page of the old version whose comments were not read, nor those of any page
    /// after it ([`Review::unread`]).
    pub unread: Option<u32>,
    /// What the comparison of the two versions had to leave out or could not promise. None
    /// where there was nothing to compare them for.
    pub warnings: Vec<CompareWarning>,
}

/// A comment of the old version, and what became of it.
///
/// ```
/// # use tinker_pdf::review::{self, Migrated, MigratedComment};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (rent, dogs) = ("The rent is due on the first of the month.", "No dogs are kept.");
/// # let old = draft(&[rent, dogs])?;
/// # let new = draft(&["This is the second draft of the lease.", rent])?;
/// # let mut editor = old.editor();
/// # for word in ["rent", "dogs"] {
/// #     let quad = old.page(0).ok_or("no page")?.text().search(word)[0];
/// #     let (ul, ur, ll, lr) = (quad.ul, quad.ur, quad.ll, quad.lr);
/// #     let quads = [[ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]];
/// #     let mut mark = Annotation::highlight(&quads);
/// #     mark.contents = Some(format!("on {word}"));
/// #     annotate::add(&mut editor, 0, &mark)?;
/// # }
/// # let old = Document::open(editor.save(&Default::default()))?;
/// let mut editor = new.editor();
/// let mut migrated = review::migrate(&old, &mut editor)?.comments;
/// let MigratedComment { comment, became, .. } = migrated.remove(0);
/// let Migrated::Placed { annotation, .. } = became else { return Err("not there".into()) };
/// let now = annotate::read(&editor, annotation).ok_or("not there")?;
/// // The words stand a line lower in the new draft, and so does what marks them.
/// assert!((comment.annotation.rect.1 - now.rect.1 - 20.0).abs() < 0.5);
/// assert_eq!(now.contents, comment.annotation.contents);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MigratedComment {
    /// The comment as the old version has it.
    pub comment: Comment,
    /// What became of it in the new one.
    pub became: Migrated,
}

/// What became of a comment in a newer version of its document. The replies of a thread
/// share what becomes of the comment that begins it, but where the new version had that
/// already: then each of them was there too, or was placed.
///
/// ```
/// # use tinker_pdf::review::{self, Migrated};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (rent, dogs) = ("The rent is due on the first of the month.", "No dogs are kept.");
/// # let old = draft(&[rent, dogs])?;
/// # let new = draft(&["This is the second draft of the lease.", rent])?;
/// # let mut editor = old.editor();
/// # for word in ["rent", "dogs"] {
/// #     let quad = old.page(0).ok_or("no page")?.text().search(word)[0];
/// #     let (ul, ur, ll, lr) = (quad.ul, quad.ur, quad.ll, quad.lr);
/// #     let quads = [[ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]];
/// #     let mut mark = Annotation::highlight(&quads);
/// #     mark.contents = Some(format!("on {word}"));
/// #     annotate::add(&mut editor, 0, &mark)?;
/// # }
/// # let old = Document::open(editor.save(&Default::default()))?;
/// let mut editor = new.editor();
/// let mut became = || -> Result<Vec<Migrated>, review::MigrateError> {
///     Ok(review::migrate(&old, &mut editor)?.comments.into_iter().map(|one| one.became).collect())
/// };
/// assert!(matches!(became()?[..], [Migrated::Placed { whole: true, .. }, Migrated::Deleted]));
/// // A second time the new draft has the one already.
/// assert!(matches!(became()?[..], [Migrated::There { .. }, Migrated::Deleted]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Migrated {
    /// It was put in the new version, where its text is.
    #[non_exhaustive]
    Placed {
        /// The page it is on, counted from zero.
        page: u32,
        /// The annotation it is there.
        annotation: ObjRef,
        /// Whether the new version has all of the text that the comment is on. Where it has
        /// not, the comment is on what is left of that, or on what the new version has in
        /// its place.
        whole: bool,
    },
    /// The new version had it already, and it was left as it is there.
    #[non_exhaustive]
    There {
        /// The page it is on, counted from zero.
        page: u32,
        /// The annotation it is there, or `None` where its page holds it in place.
        annotation: Option<ObjRef>,
    },
    /// The new version has nothing of the text it is on, or by, nor anything in its place.
    /// It was not put anywhere.
    Deleted,
    /// It is on a page without text, and nothing says which page of the new version that is:
    /// the two do not have as many such pages between the pages whose text both have. It was
    /// not put anywhere.
    NoText,
    /// It is made for a view of a 3D annotation (13.6.6), of which a comparison of text says
    /// nothing. It was not put anywhere.
    Artwork,
    /// Too little was read to say: not its page, or not all of the new version, which has
    /// none of its text as far as it was read ([`Migration::warnings`]); or so many comments
    /// on such long pages came before it that it was not looked for. It was not put
    /// anywhere.
    Unread,
    /// It could not be written where it goes, and was not put anywhere.
    Refused(AnnotateError),
}

/// Why no comments were brought into a newer version of their document. Nothing was changed.
///
/// ```
/// # use tinker_pdf::review::{self, MigrateError};
/// # use tinker_pdf::{annotate, Annotation, CompareError, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let new = Document::open(builder.finish())?;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let old = Document::open(std::fs::read(file)?)?;
/// // The old version is locked, so that nobody can tell where its comments belong.
/// let refused = review::migrate(&old, &mut new.editor());
/// assert!(matches!(refused, Err(MigrateError::Compare(CompareError::Unreadable { .. }))));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MigrateError {
    /// The two versions cannot be compared.
    Compare(CompareError),
    /// The new version as the editor has it cannot be read, or something of either has not
    /// arrived ([`OpenError::SourceUnavailable`]).
    Unreadable(OpenError),
}

impl core::fmt::Display for MigrateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            MigrateError::Compare(error) => write!(f, "{error}"),
            MigrateError::Unreadable(error) => {
                write!(f, "a version of the document cannot be read: {error}")
            }
        }
    }
}

impl std::error::Error for MigrateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            MigrateError::Compare(error) => Some(error),
            MigrateError::Unreadable(error) => Some(error),
        }
    }
}

/// Brings the comments of `old` into a newer version of it, the document that `editor` has,
/// each to where the text that it is on is there.
///
/// The two are compared as [`Document::compare_text`] compares them, so a comment goes with
/// its text wherever that went: down the page, to another page, to another place of the
/// document.
///
/// - A text markup is put over the words it is over, as the new version sets them, and over
///   what was put in between two of them.
/// - A square, a circle and a redaction that is all of its rectangle are drawn as far round
///   the words in them as they were.
/// - Anything else is moved with the nearest of the words it is over, or, over none, with
///   the nearest word there still is of the block it is beside; a text box with a callout,
///   and a line with an ending at one of its ends, with what they point at. Where the lines
///   of the new version run another way, all but an icon is turned with them.
/// - On a page without text it keeps its place, on the page of the new version that is as
///   far among the pages without text between two whose text both versions have.
///
/// A comment on words that others were put in the place of, a misspelt one put right, is on
/// those then. One whose text is gone is [`Migrated::Deleted`]: reported, and not put
/// anywhere. A thread stays together: the replies and the states users have set go where the
/// comment does that begins it, and the annotations of a group go to one page.
///
/// What a comment says and how it looks, who made it and when, its window and its replies
/// are as the old version has them. One that the new version has already is not put there
/// again, but gets the replies and the states it has not there: a comment is the same by its
/// name (`/NM`), its kind, its author and when it was made, and one without a name by all it
/// says and its place. So bringing them a second time changes nothing.
///
/// ```
/// use tinker_pdf::review::{self, Migrated};
/// use tinker_pdf::{Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # use tinker_pdf::{annotate, Annotation, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (rent, dogs) = ("The rent is due on the first of the month.", "No dogs are kept.");
/// # let old = draft(&[rent, dogs])?;
/// # let new = draft(&["This is the second draft of the lease.", rent])?;
/// # let mut editor = old.editor();
/// # for word in ["rent", "dogs"] {
/// #     let quad = old.page(0).ok_or("no page")?.text().search(word)[0];
/// #     let (ul, ur, ll, lr) = (quad.ul, quad.ur, quad.ll, quad.lr);
/// #     let quads = [[ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]];
/// #     let mut mark = Annotation::highlight(&quads);
/// #     mark.contents = Some(format!("on {word}"));
/// #     annotate::add(&mut editor, 0, &mark)?;
/// # }
/// # let old = Document::open(editor.save(&Default::default()))?;
/// // The second draft of a lease has no word of dogs any more, on which there was a comment.
/// let mut editor = new.editor();
/// let mut gone = Vec::new();
/// for migrated in review::migrate(&old, &mut editor)?.comments {
///     if migrated.became == Migrated::Deleted {
///         gone.extend(migrated.comment.annotation.contents);
///     }
/// }
/// assert_eq!(gone, ["on dogs"]);
/// let reviewed = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(review::of(&reviewed).comments.len(), 1);
/// # Ok(())
/// # }
/// ```
///
/// # Errors
///
/// [`MigrateError`], and then nothing was changed.
pub fn migrate(old: &Document, editor: &mut DocumentEditor) -> Result<Migration, MigrateError> {
    let _entry = editor.enter("review::migrate");
    let migrated = editor.if_whole(old.cos(), |editor| migrated(old, editor));
    migrated.map_err(|miss| MigrateError::Unreadable(OpenError::SourceUnavailable(miss)))?
}

/// [`migrate`] of what is there of both.
fn migrated(old: &Document, editor: &mut DocumentEditor) -> Result<Migration, MigrateError> {
    let view = editor.view().map_err(MigrateError::Unreadable)?;
    let new = old.as_edited(view);
    both_readable(old, &new).map_err(MigrateError::Compare)?;
    let review = super::of(old);
    let mut out = Migration {
        unread: review.unread,
        ..Migration::default()
    };
    if review.comments.is_empty() {
        return Ok(out);
    }

    let has = super::over(editor);
    let mut plan = Plan::new([old, &new], &has);
    for thread in review.threads() {
        plan.thread(thread);
    }
    let followed = plan.followed.take();
    out.warnings = followed.map_or_else(Vec::new, |followed| followed.warnings);
    let became = plan.write(editor);
    let comments = review.comments.into_iter().zip(became);
    out.comments = comments
        .map(|(comment, became)| MigratedComment { comment, became })
        .collect();
    Ok(out)
}

/// An annotation of a version: its page, and its place in that page's list.
type Place = (u32, usize);

/// What a page of the new version is given, by what it is in the old one and in the order it
/// has them.
type Onto = BTreeMap<Place, Copied>;

/// What becomes of the threads of the old version, one after the other.
struct Plan<'r> {
    /// The old version and the new one.
    versions: [&'r Document; 2],
    /// The old version's pages.
    references: Vec<ObjRef>,
    known: Known<'r>,
    /// What each page of the old version lists that has comments.
    listings: BTreeMap<u32, Listing>,
    /// The two versions compared, once a comment had to be looked for.
    followed: OnceCell<Followed>,
    /// What each page of the new version is given.
    onto: BTreeMap<u32, Onto>,
    /// Which annotation of the new version some of the old one are already.
    there: HashMap<Place, Place>,
    /// The subordinates that are left behind, each with the comment it is a part of.
    left: HashMap<Place, Place>,
    /// What becomes of each comment.
    became: Vec<Became>,
}

/// What a page of the old version lists.
struct Listing {
    list: Annots,
    answers: Vec<Option<Answer>>,
    /// The windows that say whose they are, by that.
    windows: HashMap<ObjRef, ObjRef>,
}

/// An annotation that is copied.
struct Copied {
    /// Which thread it is of: the place in the review of the comment that begins that.
    thread: usize,
    goes: Goes,
    /// How its window goes.
    along: Motion,
    /// The sides of the page it is from, and of the one it goes to.
    pages: [Sides; 2],
}

/// What becomes of a comment.
enum Became {
    /// It is copied: this annotation of the old version, to this page.
    Copied {
        page: u32,
        from: Place,
        whole: bool,
    },
    Is(Migrated),
}

/// How what belongs to a thread goes with the comment that begins it.
#[derive(Clone, Copy)]
struct Course {
    thread: usize,
    along: Motion,
    pages: [Sides; 2],
    whole: bool,
}

impl<'r> Plan<'r> {
    fn new(versions: [&'r Document; 2], has: &'r Review) -> Plan<'r> {
        Plan {
            versions,
            references: pages::references(versions[0].cos()),
            known: Known::of(has),
            listings: BTreeMap::new(),
            followed: OnceCell::new(),
            onto: BTreeMap::new(),
            there: HashMap::new(),
            left: HashMap::new(),
            became: Vec::new(),
        }
    }

    /// Decides on `thread`, the next one.
    fn thread(&mut self, thread: &'r [Comment]) {
        let Some(comment) = thread.first() else {
            return;
        };
        let (page, annotation) = (comment.page, &comment.annotation);
        self.list(page);
        let named = self.known.named(annotation);
        let there = named.or_else(|| self.known.at(annotation, page, annotation.first_point()));
        if let Some(there) = there {
            self.join(thread, there);
            return;
        }
        let anchored = match self.anchored(thread, comment) {
            Ok(anchored) => anchored,
            Err(why) => {
                let each = thread.iter().map(|_| Became::Is(why.clone()));
                self.became.extend(each);
                return;
            }
        };

        // One without a name may have been brought there before.
        let pages = [self.sides(0, page), self.sides(1, anchored.page)];
        let mut stands = annotation.clone();
        if let Some(goes) = anchored.goes.first().and_then(Option::as_ref) {
            goes.apply(&mut stands, pages);
        }
        let there = self
            .known
            .at(annotation, anchored.page, stands.first_point());
        if let Some(there) = there {
            self.join(thread, there);
            return;
        }
        let course = Course {
            thread: self.became.len(),
            along: anchored.along,
            pages,
            whole: anchored.whole,
        };
        self.copy(comment, course, anchored.goes);
        for reply in thread.iter().skip(1) {
            self.copy(reply, course, Vec::new());
        }
    }

    /// Reads what page `page` of the old version lists, where that is not read yet.
    fn list(&mut self, page: u32) {
        let reference = usize::try_from(page).ok();
        let reference = reference.and_then(|page| self.references.get(page));
        if let (Some(reference), false) = (reference, self.listings.contains_key(&page)) {
            let listing = Listing::of(self.versions[0], *reference);
            self.listings.insert(page, listing);
        }
    }

    /// Where `comment`, which begins `thread`, goes, or why it goes nowhere.
    fn anchored(&self, thread: &[Comment], comment: &Comment) -> Result<Anchored, Migrated> {
        if self.is_of_artwork(thread) {
            return Err(Migrated::Artwork);
        }
        let [old, new] = self.versions;
        let followed = self.followed.get_or_init(|| Followed::of(old, new));
        if !followed.has_read(comment.page) {
            return Err(Migrated::Unread);
        }
        let group = comment.group.iter().map(|one| &one.annotation);
        let group: Vec<&Annotation> = std::iter::once(&comment.annotation).chain(group).collect();
        match fate(followed, comment.page, &group) {
            Ok(Fate::To(anchored)) => Ok(anchored),
            Ok(Fate::Gone) if followed.has_read_all() => Err(Migrated::Deleted),
            Ok(Fate::NoText) => Err(Migrated::NoText),
            Ok(Fate::Gone) | Err(_) => Err(Migrated::Unread),
        }
    }

    /// Whether an annotation of `thread` is made for a view of a 3D annotation.
    fn is_of_artwork(&self, thread: &[Comment]) -> bool {
        let old = self.versions[0].cos();
        let is_made_so = |(page, index): Place| {
            let entry = self.listings.get(&page).and_then(|of| of.entry(index));
            entry.is_some_and(|entry| {
                let annotation = old.resolve(entry);
                annotation.as_dict().is_some_and(|it| marks_a_view(old, it))
            })
        };
        let mut places = thread.iter().flat_map(|comment| {
            let notes = comment.changes.iter().map(|change| change.index);
            let notes = notes.map(|index| (comment.page, index));
            annotations_in(comment).chain(notes)
        });
        places.any(is_made_so)
    }

    /// The sides of page `page` of the old version (`version` 0) or of the new one.
    fn sides(&self, version: usize, page: u32) -> Sides {
        let page = self.versions.get(version).and_then(|of| of.page(page));
        page.map_or((0.0, 0.0, 0.0, 0.0), |page| page.crop_box())
    }

    /// Has the comment at `there` of the new version, which the one that begins `thread` is,
    /// have what of the thread it has not.
    fn join(&mut self, thread: &'r [Comment], there: usize) {
        let (Some(comment), Some(begins)) = (thread.first(), self.known.get(there)) else {
            return;
        };
        let course = Course {
            thread: self.became.len(),
            along: Motion {
                page: begins.page,
                from: comment.annotation.first_point(),
                to: begins.annotation.first_point(),
                quarters: 0,
            },
            pages: [self.sides(0, comment.page), self.sides(1, begins.page)],
            whole: true,
        };
        let mut replies = self.known.replies(there);
        for (at, comment) in thread.iter().enumerate() {
            let same = || self.known.get(replies.take(&told(&comment.annotation))?);
            let Some(is) = (at == 0).then_some(begins).or_else(same) else {
                self.copy(comment, course, Vec::new());
                continue;
            };
            let places = annotations_in(comment).map(|place| (place, (is.page, is.index)));
            self.there.extend(places);
            let notes = is.changes.iter().map(|change| (said(change), change.index));
            let mut notes = Same::of(notes);
            for change in &comment.changes {
                let from = (comment.page, change.index);
                match notes.take(&said(change)) {
                    Some(index) => {
                        self.there.insert(from, (is.page, index));
                    }
                    None => self.copy_one(from, course, Goes::With(course.along)),
                }
            }
            self.became.push(Became::Is(Migrated::There {
                page: is.page,
                annotation: is.annotation.reference,
            }));
        }
    }

    /// Has `comment`, the next one, copied with what is a part of it: its annotations as
    /// `goes` has them, itself first, and its notes, and any that `goes` has not, along
    /// `course`.
    fn copy(&mut self, comment: &Comment, course: Course, goes: Vec<Option<Goes>>) {
        let own = (comment.page, comment.index);
        let mut goes = goes.into_iter();
        for from in annotations_in(comment) {
            match goes.next().unwrap_or(Some(Goes::With(course.along))) {
                Some(goes) => self.copy_one(from, course, goes),
                None => {
                    self.left.insert(from, own);
                }
            }
        }
        for change in &comment.changes {
            let from = (comment.page, change.index);
            self.copy_one(from, course, Goes::With(course.along));
        }
        self.became.push(Became::Copied {
            page: course.along.page,
            from: own,
            whole: course.whole,
        });
    }

    fn copy_one(&mut self, from: Place, course: Course, goes: Goes) {
        let copied = Copied {
            thread: course.thread,
            goes,
            along: course.along,
            pages: course.pages,
        };
        let onto = self.onto.entry(course.along.page).or_default();
        onto.insert(from, copied);
    }
}

/// Where the annotations are that `comment` is: itself, and the subordinates of its group.
fn annotations_in(comment: &Comment) -> impl Iterator<Item = Place> + '_ {
    let group = comment.group.iter().map(|one| one.index);
    let all = std::iter::once(comment.index).chain(group);
    all.map(|index| (comment.page, index))
}

impl Listing {
    fn of(old: &Document, page: ObjRef) -> Listing {
        let old = old.cos();
        let list = Annots::of(old, page);
        let entries = list.entries();
        let windows = entries.iter().filter_map(|entry| {
            let window = Looked::at(old, entry);
            let window = window.as_dict().filter(|window| is_window(old, window))?;
            let of = old.object_named(window.get(old.intern(b"Parent"))?)?;
            Some((of, old.object_named(entry)?))
        });
        Listing {
            windows: windows.collect(),
            answers: answers(old, entries),
            list,
        }
    }

    fn entry(&self, index: usize) -> Option<&Object> {
        self.list.entries().get(index)
    }
}

/// Whether `annotation` is a pop-up window.
fn is_window(doc: &dyn Resolve, annotation: &Dict) -> bool {
    kind_of(doc, annotation) == AnnotationKind::Popup
}

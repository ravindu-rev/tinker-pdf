//! Editing a page's text a paragraph at a time: the text a paragraph is to have, laid out
//! in its box, as what each run it is drawn by shows (`docs/design/text-editing.md`,
//! "Writing it back").

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_shape::bidi::BaseDirection;

use super::carry::{Known, Stream};
use super::cuts::{Item, Puts};
use super::hosts::{at_home, Hosts, Standing};
use super::paragraph::Found;
use super::plan::{Plans, Wanted};
use super::reflow::{laid, Asked};
use super::setting::warnings;
use super::shaped::Styles;
use super::statements::{Changed, Parts, Told};
use super::stretch::turns;
use super::write::{applied, Planned};
use super::{EditError, Edited, ObjectId, ObjectKind, PageObjects, Paragraph};
use crate::{Alignment, DocumentEditor, FontMetrics, Quad, WritingMode};

/// The text a paragraph is to have ([`edit_paragraphs`]).
///
/// Two paragraphs changed at once, one by its number and one by what it says:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, ParagraphEdit, WhichParagraph};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.tagged(b"H1", |page| page.text(b"F", 14.0, 20.0, 70.0, "Tides"));
/// #     page.tagged(b"P", |page| page.text(b"F", 12.0, 20.0, 40.0, "High water at noon"));
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let heading = WhichParagraph::At(0);
/// let edits =
///     [ParagraphEdit::of(heading, "Tide"), ParagraphEdit::holding("at noon", "High water at 11")];
/// page_objects::edit_paragraphs(&mut editor, &page, &edits, &[])?;
/// let page = page_objects::read(&editor, 0)?;
/// let texts: Vec<&str> = page.paragraphs().iter().map(|one| one.text.as_str()).collect();
/// assert_eq!(texts, ["Tide", "High water at 11"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A text that is longer than there is room for, given more of it below:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, Quad};
/// use tinker_pdf::page_objects::{self, EditError, ParagraphEdit};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder
/// #     .add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 60.0, "High water at noon"));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let longer = ParagraphEdit::new(0, "High water at noon and again by midnight");
/// let refused = page_objects::edit_paragraphs(&mut editor, &page, &[longer.clone()], &[]);
/// assert!(matches!(refused, Err(EditError::Overflow { paragraph: 0, .. })));
///
/// let own = page.paragraphs()[0].area;
/// let below = Quad { ll: (own.ll.0, 20.0), lr: (own.lr.0, 20.0), ..own };
/// page_objects::edit_paragraphs(&mut editor, &page, &[longer.in_area(below)], &[])?;
/// assert!(page_objects::read(&editor, 0)?.paragraphs()[0].lines.len() > 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ParagraphEdit {
    /// Which paragraph of the page.
    pub paragraph: WhichParagraph,
    /// All that it is to say, as it reads. A line feed in it ends a line; every other line
    /// ends where the room it has does.
    pub text: String,
    /// More of the page its lines may take up than the paragraph's own box
    /// ([`Paragraph::area`]), in the page's default user space: what is inside of all four
    /// sides that go from corner to corner, turned or not. `None` for no more than that
    /// box.
    pub area: Option<Quad>,
}

impl ParagraphEdit {
    /// Has the paragraph at `index` among [`PageObjects::paragraphs`] say `text`.
    pub fn new(index: usize, text: impl Into<String>) -> ParagraphEdit {
        ParagraphEdit::of(WhichParagraph::At(index), text)
    }

    /// Has `paragraph` say `text`.
    pub fn of(paragraph: WhichParagraph, text: impl Into<String>) -> ParagraphEdit {
        ParagraphEdit {
            paragraph,
            text: text.into(),
            area: None,
        }
    }

    /// Has the one paragraph of the page that holds `held` say `text`, all of it
    /// ([`WhichParagraph::Holding`]).
    pub fn holding(held: impl Into<String>, text: impl Into<String>) -> ParagraphEdit {
        ParagraphEdit::of(WhichParagraph::Holding(held.into()), text)
    }

    /// The same with `area` for its lines as well.
    #[must_use]
    pub fn in_area(self, area: Quad) -> ParagraphEdit {
        ParagraphEdit {
            area: Some(area),
            ..self
        }
    }
}

/// Which paragraph of a page a [`ParagraphEdit`] is of.
///
/// The paragraph that somebody means, by a number or by some of its words:
///
/// ```
/// use tinker_pdf::page_objects::WhichParagraph;
///
/// let which = |typed: &str| match typed.parse::<usize>() {
///     Ok(number) if number > 0 => WhichParagraph::At(number - 1),
///     _ => WhichParagraph::Holding(typed.to_string()),
/// };
/// assert_eq!(which("3"), WhichParagraph::At(2));
/// assert_eq!(which("high water"), WhichParagraph::Holding("high water".to_string()));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WhichParagraph {
    /// The one at this place among [`PageObjects::paragraphs`].
    At(usize),
    /// The one that holds this text, which no other of the page may hold. White space, and a
    /// hyphen a word may be parted by at the end of a line, are no difference between the two.
    Holding(String),
}

/// Has paragraphs of the page `page` was read from say other texts, each set in the lines
/// of the paragraph it is of.
///
/// **What stays the same stays as it is.** A word the paragraph had keeps the glyphs it
/// was shown by, their distances and its colour and size; a word that changed is set
/// anew, each of its characters as the one it stands for was: in that one's font, size and
/// colour. The lines are broken again from the first the change reaches to the one after
/// which all stands as it did, each as wide as the room it has, and they stand on the
/// baselines the paragraph's lines have, any further one a leading below the one before.
/// They begin, end or are centred as the paragraph's do. Each word is drawn in the marked
/// content of what it stands for, so the element that claims the paragraph claims the new
/// text, and what stated the old one states that, as [`apply`](super::apply) has it.
///
/// **What there is no room for is refused.** The lines have the paragraph's own box, and
/// the area an edit gives beside it ([`ParagraphEdit::area`]); a text that takes more than
/// the two hold is refused with the lines that would stand outside, and so is one a clip of
/// the page would cut.
///
/// What a run's font lacks for its words another font of the paragraph shows that is as
/// heavy and as slanted. Else it is found as [`apply_with_faces`](super::apply_with_faces)
/// finds it, `faces` at hand, and [`Edited::warnings`] says what is shown so.
///
/// The whole list applies or none of it does, as [`apply`](super::apply)'s: `page` says
/// what the page was, and one that has changed since is refused. Of two edits of one
/// paragraph the later wins, and a paragraph that is to say nothing is taken off.
///
/// ```
/// use tinker_pdf::page_objects::{self, ParagraphEdit};
/// use tinker_pdf::{Document, DocumentBuilder, Quad, WriteOptions};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F1", b"Helvetica");
/// builder.add_page(200.0, 100.0, |page| {
///     page.text(b"F1", 12.0, 20.0, 60.0, "A paragraph drawn on two");
///     page.text(b"F1", 12.0, 20.0, 46.0, "lines of the page.");
/// });
/// let mut editor = Document::open(builder.finish())?.editor();
///
/// let page = page_objects::read(&editor, 0)?;
/// assert_eq!(page.paragraphs()[0].text, "A paragraph drawn on two lines of the page.");
/// let edit = ParagraphEdit::new(0, "A paragraph that was drawn on two lines of the page.");
/// // Its own box has no room for a third line.
/// let own = page.paragraphs()[0].area;
/// let area = Quad { ll: (own.ll.0, 20.0), lr: (own.lr.0, 20.0), ..own };
/// page_objects::edit_paragraphs(&mut editor, &page, &[edit.in_area(area)], &[])?;
///
/// let saved = Document::open(editor.save(&WriteOptions::default()))?;
/// let page = page_objects::read(&saved.editor(), 0)?;
/// let lines = page.paragraphs()[0].lines.iter();
/// let lines: Vec<&str> = lines.map(|line| line.text.trim_end()).collect();
/// assert_eq!(lines, ["A paragraph that was", "drawn on two lines of the", "page."]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`EditError`], naming what is refused: [`EditError::NoSuchParagraph`] and
/// [`EditError::NotOneParagraph`] where nothing says which paragraph is meant,
/// [`EditError::Overflow`] and [`EditError::CutByClip`] where the page has no room for the
/// text, and what [`apply_with_faces`](super::apply_with_faces) refuses.
pub fn edit_paragraphs(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    edits: &[ParagraphEdit],
    faces: &[FontMetrics],
) -> Result<Edited, EditError> {
    let _entry = editor.enter("page_objects::edit_paragraphs");
    let planned = |known: &Known, editor: &DocumentEditor| planned(page, edits, known, editor);
    let (applied, warnings, ()) = applied(editor, page, faces, planned)?;
    Ok(Edited { applied, warnings })
}

/// What `edits` ask of the objects of `page`, as `editor` has it.
fn planned<'e>(
    page: &PageObjects,
    edits: &[ParagraphEdit],
    known: &Known,
    editor: &DocumentEditor,
) -> Result<Planned<'e, ()>, EditError> {
    let (paragraphs, found) = page.found();
    let mut wanted: BTreeMap<usize, &ParagraphEdit> = BTreeMap::new();
    let told = OnceCell::new();
    for edit in edits {
        let paragraph = match &edit.paragraph {
            WhichParagraph::At(at) if *at < paragraphs.len() => *at,
            WhichParagraph::At(at) => {
                return Err(EditError::NoSuchParagraph { paragraph: *at });
            }
            WhichParagraph::Holding(text) => {
                let texts = paragraphs.iter().map(|paragraph| &*paragraph.text);
                let held = told.get_or_init(|| Told::of(texts)).holding(text);
                let [paragraph] = held[..] else {
                    return Err(EditError::NotOneParagraph {
                        holding: text.clone(),
                        paragraphs: held,
                    });
                };
                paragraph
            }
        };
        wanted.insert(paragraph, edit);
    }
    let around = Around {
        page,
        known,
        editor,
        standing: OnceCell::new(),
    };
    // By the forms each run is drawn inside, and its place in the last.
    let mut runs: BTreeMap<(&[usize], usize), Vec<OfRun>> = BTreeMap::new();
    let (mut texts, mut goes, mut plans) = (Vec::new(), BTreeMap::new(), Plans::new());
    for (at, edit) in wanted {
        let (Some(paragraph), Some(found)) = (paragraphs.get(at), found.get(at)) else {
            continue;
        };
        let Some(anew) = around.set_anew(at, paragraph, found, edit)? else {
            continue;
        };
        texts.push(Changed {
            path: found.path.clone(),
            was: found.says(&paragraph.text, 0..paragraph.text.len()),
            is: anew.says,
            touched: anew.touched,
            is_every: false,
        });
        for (run, of) in anew.runs {
            runs.entry((&found.path, run)).or_default().push(of);
        }
        goes.extend(anew.goes);
        if !anew.dissolved.is_empty() {
            let plan = plans.entry(found.path.clone()).or_default();
            plan.dissolved.extend(anew.dissolved);
        }
    }
    for ((path, run), of) in runs {
        let object = page.object(&ObjectId::within(path, run));
        let Some(ObjectKind::Text(own)) = object.map(|object| &object.kind) else {
            continue;
        };
        if of.iter().all(|of| of.stays(run)) {
            continue;
        }
        let items = shown(run, own.glyphs.len(), of);
        let wanted = Wanted {
            removed: items.is_empty(),
            ..Wanted::default()
        };
        let plan = plans.entry(path.to_vec()).or_default();
        let wanted = plan.objects.entry(run).or_insert(wanted);
        wanted.words.items = (!wanted.removed).then_some(items);
    }
    Ok(Planned {
        plans,
        texts: Some(texts),
        goes,
        by_tree: true,
        found: (),
    })
}

/// What the paragraphs of a page are edited in.
struct Around<'a> {
    page: &'a PageObjects,
    known: &'a Known,
    editor: &'a DocumentEditor,
    /// What the text of the page stands in, where any of them asks.
    standing: OnceCell<Standing<'a>>,
}

/// What a paragraph that says another text has each of its runs show.
struct SetAnew {
    runs: BTreeMap<usize, OfRun>,
    /// What it reads as, by the runs that show it.
    says: Parts,
    /// The runs that show something else of it than they did.
    touched: BTreeSet<usize>,
    /// The sequences that state a text for some of it no more, each with the last run in it.
    dissolved: BTreeMap<usize, usize>,
    /// Which way the element it is of is made to say it goes, by the place of that.
    goes: Option<(usize, BaseDirection)>,
}

/// What it has one of them show.
#[derive(Default)]
struct OfRun {
    /// The glyphs of the run that are of the paragraph.
    glyphs: BTreeSet<usize>,
    /// What it shows in their place, one after another.
    items: Vec<Item>,
}

impl Around<'_> {
    /// The text of `edit` in the place of `paragraph`, the one at `at`, which was read from
    /// `found`, by the runs that show it; `None` where it is what the paragraph says.
    fn set_anew(
        &self,
        at: usize,
        paragraph: &Paragraph,
        found: &Found,
        edit: &ParagraphEdit,
    ) -> Result<Option<SetAnew>, EditError> {
        let (page, known, text) = (self.page, self.known, &*edit.text);
        let Some(first) = found.glyphs().next() else {
            return Ok(None);
        };
        let first = ObjectId::within(&found.path, first.run);
        let names = known.names(&page.source);
        let Some((streams, _)) = Stream::drawing(&page.source, names, &first, known) else {
            return Err(EditError::NoSuchObject { object: first });
        };
        let lay = |is_tight| {
            let styles = Styles::of(page, paragraph, found, &streams, known).editing(self.editor);
            let area = edit.area.as_ref();
            let asked = Asked {
                text,
                area,
                is_tight,
            };
            laid(page, paragraph, found, styles, &asked)
        };
        let Some(mut laid) = lay(false)? else {
            return Ok(None);
        };
        // It may take a line less with the spaces of the tightest there is.
        if !laid.outside.is_empty() && paragraph.alignment == Alignment::Justify {
            laid = lay(true)?.unwrap_or(laid);
        }
        if !laid.outside.is_empty() {
            return Err(EditError::Overflow {
                paragraph: at,
                lines: laid.outside,
            });
        }
        for (run, shares) in std::mem::take(&mut laid.shares) {
            let object = ObjectId::within(&found.path, run);
            for warning in warnings(text, shares, &object) {
                known.faces.warn(warning);
            }
        }

        let standing = || Standing::on(page, self.editor);
        let standing = self.standing.get_or_init(standing);
        let others = standing.others(found, &streams);
        let (mut way, mut element) = (at_home(found, &laid, &others), None);
        way.covered = others.covered(found, &laid);
        // Text that goes from the left is drawn as it reads.
        let is_turned = |text: &str| text.chars().any(turns);
        let is_across = paragraph.wmode == WritingMode::Horizontal;
        let mends = is_across && (is_turned(text) || is_turned(&paragraph.text));
        if (mends || !way.covered.is_empty()) && !known.is_at_home {
            let hosts = Hosts::of((standing, &others), known, &streams, found, &laid);
            if let Some(hosts) = hosts {
                element = standing.element(found, laid.rtl).filter(|_| mends);
                let goes = match laid.rtl {
                    true => BaseDirection::RightToLeft,
                    false => BaseDirection::LeftToRight,
                };
                way = hosts.best(way, mends, element.map(|_| goes));
            }
        }

        if let Some(run) = others.cut(&laid, &way) {
            let object = ObjectId::within(&found.path, run);
            return Err(EditError::CutByClip { object });
        }

        let mut runs: BTreeMap<usize, OfRun> = BTreeMap::new();
        for glyph in found.glyphs() {
            let of = runs.entry(glyph.run).or_default();
            of.glyphs.insert(glyph.glyph);
        }
        for (run, items) in way.hosted {
            let of = runs.entry(run).or_default();
            of.items = items.into_iter().map(|(_, item)| item).collect();
        }
        let glyphs = found.lines.iter().zip(&laid.glyphs);
        let glyphs = glyphs.flat_map(|((stretch, _), to)| stretch.glyphs.iter().zip(to));
        let gone = glyphs.filter(|(_, to)| to.is_none());
        let gone = gone.map(|(glyph, _)| glyph.run);
        let put = laid.puts.iter().map(|put| put.beside.run);
        Ok(Some(SetAnew {
            runs,
            touched: crate::sort::set(gone.chain(put)),
            says: laid.says,
            dissolved: way.dissolved,
            goes: element.zip(way.goes),
        }))
    }
}

impl OfRun {
    /// Whether the run, the one at `run`, shows what it did, where it did.
    fn stays(&self, run: usize) -> bool {
        let mut shown = Vec::with_capacity(self.glyphs.len());
        for item in &self.items {
            let is_still = item.run == run && item.by == (0.0, 0.0);
            let is_plain = item.states.is_none() && !item.ends;
            match &item.puts {
                Puts::Kept(places) if is_still && is_plain => shown.extend(places.clone()),
                _ => return false,
            }
        }
        shown.iter().eq(&self.glyphs)
    }
}

/// What the run at `run`, of `count` glyphs, shows as the paragraphs `of` have it: what each
/// of them does where its first glyph was, and the glyphs that are of none where they are.
fn shown(run: usize, count: usize, mut of: Vec<OfRun>) -> Vec<Item> {
    let owned = of.iter().enumerate();
    let owned = owned.flat_map(|(at, of)| of.glyphs.iter().map(move |glyph| (*glyph, at)));
    let owners: BTreeMap<usize, usize> = crate::sort::map(owned);
    let mut out: Vec<Item> = Vec::new();
    let mut begun: BTreeSet<usize> = BTreeSet::new();
    for glyph in 0..count {
        let Some(owner) = owners.get(&glyph).copied() else {
            let own = Item::kept(run, glyph..glyph + 1, (0.0, 0.0));
            match out.last_mut().filter(|last| last.goes_on(&own)) {
                Some(last) => last.extend(&own),
                None => out.push(own),
            }
            continue;
        };
        if begun.insert(owner) {
            let items = of.get_mut(owner).map(|of| std::mem::take(&mut of.items));
            out.extend(items.unwrap_or_default());
        }
    }
    out
}

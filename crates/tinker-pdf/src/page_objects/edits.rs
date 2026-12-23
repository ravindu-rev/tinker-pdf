//! Editing a page's text a paragraph at a time: the text a paragraph is to have, laid out
//! in its box, as what each run it is drawn by shows (`docs/design/text-editing.md`,
//! "Writing it back").

use std::collections::{BTreeMap, BTreeSet};

use super::carry::{Known, Stream};
use super::cuts::{Item, Items, Puts};
use super::faces::FaceWarning;
use super::paragraph::Found;
use super::plan::{Plans, Wanted};
use super::reflow::{laid, Laid, Moved, Put};
use super::setting::warnings;
use super::shaped::{levels, Styles};
use super::statements::{Changed, Parts};
use super::write::{applied, Planned};
use super::{EditError, Edited, ObjectId, ObjectKind, PageObjects, Paragraph};
use crate::{DocumentEditor, FontMetrics};

/// The text a paragraph is to have ([`edit_paragraphs`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParagraphEdit {
    /// Which paragraph of the page.
    pub paragraph: WhichParagraph,
    /// All that it is to say, as it reads. A line feed in it ends a line; every other line
    /// ends where the room it has does.
    pub text: String,
}

impl ParagraphEdit {
    /// Has the paragraph at `index` among [`PageObjects::paragraphs`] say `text`.
    pub fn new(index: usize, text: impl Into<String>) -> ParagraphEdit {
        ParagraphEdit {
            paragraph: WhichParagraph::At(index),
            text: text.into(),
        }
    }
}

/// Which paragraph of a page a [`ParagraphEdit`] is of.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WhichParagraph {
    /// The one at this place among [`PageObjects::paragraphs`].
    At(usize),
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
/// The characters a font lacks are found for it as
/// [`apply_with_faces`](super::apply_with_faces) finds them, `faces` at hand, and
/// [`Edited::warnings`] says what is shown in another font.
///
/// The whole list applies or none of it does, as [`apply`](super::apply)'s: `page` says
/// what the page was, and one that has changed since is refused. Of two edits of one
/// paragraph the later wins, and a paragraph that is to say nothing is taken off.
///
/// ```
/// use tinker_pdf::page_objects::{self, ParagraphEdit};
/// use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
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
/// page_objects::edit_paragraphs(&mut editor, &page, &[edit], &[])?;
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
/// [`EditError`], naming what is refused: [`EditError::NoSuchParagraph`], and what
/// [`apply_with_faces`](super::apply_with_faces) refuses.
pub fn edit_paragraphs(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    edits: &[ParagraphEdit],
    faces: &[FontMetrics],
) -> Result<Edited, EditError> {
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
    let mut wanted: BTreeMap<usize, &str> = BTreeMap::new();
    for edit in edits {
        let WhichParagraph::At(paragraph) = edit.paragraph;
        if paragraph >= paragraphs.len() {
            return Err(EditError::NoSuchParagraph { paragraph });
        }
        wanted.insert(paragraph, &edit.text);
    }
    // By the forms each run is drawn inside, and its place in the last.
    let mut runs: BTreeMap<(&[usize], usize), Anew> = BTreeMap::new();
    let mut texts = Vec::new();
    for (at, text) in wanted {
        let (Some(paragraph), Some(found)) = (paragraphs.get(at), found.get(at)) else {
            continue;
        };
        if let Some((anew, says)) = set_anew(page, paragraph, found, text, known, editor)? {
            let others = anew.iter().filter(|(_, of)| of.says_other());
            texts.push(Changed {
                path: found.path.clone(),
                was: found.says(&paragraph.text, 0..paragraph.text.len()),
                is: says,
                touched: crate::sort::set(others.map(|(run, _)| *run)),
                is_every: false,
            });
            for (run, of) in anew {
                let runs = runs.entry((&found.path, run)).or_default();
                runs.push(of);
            }
        }
    }
    let mut plans = Plans::new();
    for ((path, run), of) in runs {
        let object = page.object(&ObjectId::within(path, run));
        let Some(ObjectKind::Text(own)) = object.map(|object| &object.kind) else {
            continue;
        };
        if of.iter().all(OfRun::stays) {
            continue;
        }
        let items = shown(own.glyphs.len(), of);
        let wanted = Wanted {
            removed: items.list.is_empty(),
            ..Wanted::default()
        };
        let plan = plans.entry(path.to_vec()).or_default();
        let wanted = plan.objects.entry(run).or_insert(wanted);
        wanted.words.items = (!wanted.removed).then_some(items);
    }
    Ok(Planned {
        plans,
        texts: Some(texts),
        by_tree: true,
        found: (),
    })
}

/// What the paragraphs that change have a run show.
type Anew = Vec<OfRun>;

/// What a paragraph that does has each of its runs show, and what it reads as then.
type SetAnew = (BTreeMap<usize, OfRun>, Parts);

/// What one of them has it show.
#[derive(Default)]
struct OfRun {
    /// Each glyph of the run that is of the paragraph, and where it goes, if anywhere.
    glyphs: BTreeMap<usize, Option<Moved>>,
    puts: Vec<Put>,
    /// Whether the run draws from the end of a line to where that begins.
    turns: bool,
    /// The size it shows another font at, where it does.
    size: Option<f64>,
    warnings: Vec<FaceWarning>,
}

/// `text` in the place of `paragraph`, which was read from `found`, by the runs that show
/// it; `None` where it is what the paragraph says.
fn set_anew(
    page: &PageObjects,
    paragraph: &Paragraph,
    found: &Found,
    text: &str,
    known: &Known,
    editor: &DocumentEditor,
) -> Result<Option<SetAnew>, EditError> {
    let Some(first) = found.glyphs().next() else {
        return Ok(None);
    };
    let first = ObjectId::within(&found.path, first.run);
    let names = known.names(&page.source);
    let Some((streams, _)) = Stream::drawing(&page.source, names, &first, known) else {
        return Err(EditError::NoSuchObject { object: first });
    };
    let styles = Styles::of(page, paragraph, found, &streams, known).editing(editor);
    let goes = levels(paragraph, text);
    let Some(laid) = laid(paragraph, found, styles, text, &goes)? else {
        return Ok(None);
    };
    let Laid {
        glyphs,
        puts,
        says,
        shares,
        sizes,
    } = laid;
    let mut runs: BTreeMap<usize, OfRun> = BTreeMap::new();
    let mut begins: BTreeMap<usize, (usize, f64)> = BTreeMap::new();
    for (line, ((stretch, _), to)) in found.lines.iter().zip(glyphs).enumerate() {
        for (glyph, to) in stretch.glyphs.iter().zip(to) {
            let of = runs.entry(glyph.run).or_default();
            of.glyphs.insert(glyph.glyph, to);
            let (on, from) = *begins.entry(glyph.run).or_insert((line, glyph.from));
            if on == line && glyph.from != from {
                of.turns = glyph.from < from;
            }
        }
    }
    for put in puts {
        runs.entry(put.beside.run).or_default().puts.push(put);
    }
    for (run, shares) in shares {
        let object = ObjectId::within(&found.path, run);
        runs.entry(run).or_default().warnings = warnings(text, shares, &object);
    }
    for (run, size) in sizes {
        runs.entry(run).or_default().size = Some(size);
    }
    Ok(Some((runs, says)))
}

impl OfRun {
    /// Whether the run shows what it did, where it did.
    fn stays(&self) -> bool {
        let still = |to: &Option<Moved>| to.is_some_and(|to| to.by == (0.0, 0.0));
        self.puts.is_empty() && self.glyphs.values().all(still)
    }

    /// Whether the run shows something else of the paragraph than it did, wherever.
    fn says_other(&self) -> bool {
        !self.puts.is_empty() || self.glyphs.values().any(Option::is_none)
    }

    /// All it shows, a line after another and each along it the way the run draws.
    fn items(&mut self) -> Vec<Item> {
        let mut out: Vec<(Moved, Item)> = Vec::new();
        for (glyph, to) in &self.glyphs {
            let Some(to) = to else {
                continue;
            };
            if let Some((last, item)) = out.last_mut() {
                if let Puts::Kept(kept) = &mut item.puts {
                    let goes_with = (last.line, last.by) == (to.line, to.by);
                    if goes_with && kept.end == *glyph {
                        kept.end += 1;
                        continue;
                    }
                }
            }
            let item = Item {
                beside: *glyph,
                by: to.by,
                puts: Puts::Kept(*glyph..glyph + 1),
            };
            out.push((*to, item));
        }
        for Put { beside, to, set } in self.puts.drain(..) {
            let item = Item {
                beside: beside.glyph,
                by: to.by,
                puts: Puts::Set(set),
            };
            out.push((to, item));
        }
        let turns = self.turns;
        crate::sort::by(&mut out, |(a, _), (b, _)| {
            let along = match turns {
                true => b.at.total_cmp(&a.at),
                false => a.at.total_cmp(&b.at),
            };
            a.line.cmp(&b.line).then(along)
        });
        out.into_iter().map(|(_, item)| item).collect()
    }
}

/// What a run of `count` glyphs shows as the paragraphs `of` have it: what each of them
/// does where its first glyph was, and the glyphs that are of none where they are.
fn shown(count: usize, mut of: Anew) -> Items {
    let owned = of.iter().enumerate();
    let owned = owned.flat_map(|(at, of)| of.glyphs.keys().map(move |glyph| (*glyph, at)));
    let owners: BTreeMap<usize, usize> = crate::sort::map(owned);
    let mut list: Vec<Item> = Vec::new();
    let mut begun: BTreeSet<usize> = BTreeSet::new();
    for glyph in 0..count {
        let Some(owner) = owners.get(&glyph).copied() else {
            if let Some(Item { by, puts, .. }) = list.last_mut() {
                if let (true, Puts::Kept(kept)) = (*by == (0.0, 0.0), puts) {
                    if kept.end == glyph {
                        kept.end += 1;
                        continue;
                    }
                }
            }
            list.push(Item {
                beside: glyph,
                by: (0.0, 0.0),
                puts: Puts::Kept(glyph..glyph + 1),
            });
            continue;
        };
        if begun.insert(owner) {
            list.extend(of.get_mut(owner).map(OfRun::items).unwrap_or_default());
        }
    }
    let size = of.iter().find_map(|of| of.size);
    Items {
        list,
        size: size.unwrap_or_default(),
        warnings: of.into_iter().flat_map(|of| of.warnings).collect(),
    }
}

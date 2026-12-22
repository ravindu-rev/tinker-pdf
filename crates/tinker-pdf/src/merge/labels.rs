//! What the pages are labelled (12.4.2): each what its own document has for it,
//! wherever the page is now.

use tinker_pdf_cos::outline::{label_runs, LabelRun};
use tinker_pdf_cos::{limits, trees, CosDocument, Dict, DocumentEditor, Name, Object, Resolve};

use super::copying::Copying;
use super::names::NameKind;
use super::report::{MergeWarningKind, Report};
use super::trees::Replaced;

/// How the pages of the joined document are labelled.
#[derive(Default)]
pub(super) struct Labels {
    /// Every page is in one, and they are in the order of the pages.
    runs: Vec<LabelRun>,
    /// How many pages there are.
    pages: u32,
    /// Whether a document labels its pages: where none does, nothing says what
    /// their numbers are.
    is_said: bool,
    /// Whether the runs are other than what the document says.
    changed: bool,
    /// Whether the document's own tree was read as far as one is, and may go on,
    /// so that it stays as it is.
    is_full: bool,
}

/// The run of the pages from `first` on that a document without labels shows by
/// their numbers.
fn numbers<R: Resolve + ?Sized>(view: &R, first: u32) -> LabelRun {
    let decimal = Object::Name(view.intern(b"D"));
    LabelRun {
        first,
        label: Object::Dict(Dict::from_iter([(view.intern(b"S"), decimal)])),
        past: 0,
    }
}

/// `run` from the page that is `by` further on.
fn further(run: &LabelRun, first: u32, by: u32) -> LabelRun {
    LabelRun {
        first,
        label: run.label.clone(),
        past: run.past.saturating_add(i64::from(by)),
    }
}

/// The page label dictionary of `run`, as the tree is to have it: one that
/// begins further on in a range begins at the number that had come to there.
fn label_of(editor: &DocumentEditor, run: LabelRun) -> Object {
    let read = editor.resolve(&run.label);
    let Some(label) = read.as_dict() else {
        // One that says nothing is no label.
        return Object::Dict(Dict::new());
    };
    if run.past == 0 || !label.contains_key(editor.intern(b"S")) {
        return run.label;
    }
    let start = run.start(editor, label);
    let mut label = label.clone();
    label.insert(editor.intern(b"St"), Object::Int(start));
    Object::Dict(label)
}

impl Labels {
    /// The document's own, as `editor` has them.
    pub(super) fn of(editor: &DocumentEditor) -> Labels {
        let catalog = editor.catalog().unwrap_or_default();
        let tree = catalog.get(editor.intern(b"PageLabels"));
        let entries = tree.map_or(0, |tree| trees::number_tree_of(editor, tree).len());
        let pages = editor.page_count();
        let mut runs = label_runs(editor, u32::MAX);
        let is_said = !runs.is_empty();
        let all = runs.len();
        // One past the last page would label those that come to stand there.
        runs.retain(|run| run.first < pages);
        if !is_said && pages > 0 {
            runs.push(numbers(editor, 0));
        }
        Labels {
            is_said,
            changed: is_said && runs.len() < all,
            is_full: entries >= limits::MAX_TREE_ENTRIES,
            runs,
            pages,
        }
    }

    /// Those of the `pages` pages of `source`.
    pub(super) fn of_source(source: &CosDocument, pages: u32) -> Vec<LabelRun> {
        label_runs(source, pages)
    }

    /// Adds those of a source, whose `count` pages were put in at `index`:
    /// `theirs`, each copied. Where it has none its pages have their numbers, and
    /// after the last page there was they go on from the label that one has, as
    /// any page added there does.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        theirs: Vec<LabelRun>,
        (index, count): (u32, u32),
        report: &mut Report<'_>,
    ) {
        let is_said = !theirs.is_empty();
        let warn = |report: &mut Report<'_>, count: usize| {
            let names = NameKind::Other("PageLabels".to_string());
            report.warn(MergeWarningKind::EntriesDropped { names, count });
        };
        if self.is_full && is_said {
            warn(report, theirs.len());
        }
        if self.is_full || count == 0 {
            return;
        }
        let at = self.runs.partition_point(|run| run.first < index);
        let next = self.runs.get(at).map_or(self.pages, |next| next.first);
        let before = at.checked_sub(1).and_then(|before| self.runs.get(before));
        let after = before.filter(|_| index < next);
        let after = after.map(|run| further(run, index + count, index - run.first));

        let theirs = theirs.into_iter().map(|run| LabelRun {
            first: run.first + index,
            label: copying.value(&run.label),
            past: run.past,
        });
        let mut new: Vec<LabelRun> = theirs.collect();
        if !is_said && (index < self.pages || self.pages == 0) {
            new.push(numbers(copying.editor, index));
        }

        for run in self.runs.iter_mut().skip(at) {
            run.first += count;
        }
        self.is_said |= is_said;
        self.changed |= is_said || index < self.pages;
        self.pages += count;
        self.runs.splice(at..at, new.into_iter().chain(after));
        let dropped = self.runs.len().saturating_sub(limits::MAX_TREE_ENTRIES);
        if dropped > 0 {
            self.runs.truncate(limits::MAX_TREE_ENTRIES);
            warn(report, dropped);
        }
    }

    /// Writes them, where there are any and they are not what the document says,
    /// and says what they are in place of.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        replaced: &mut Vec<Replaced>,
    ) {
        if !self.is_said || !self.changed || self.is_full {
            return;
        }
        let runs = self.runs.into_iter();
        let entries = runs.map(|run| (i64::from(run.first), label_of(editor, run)));
        let entries = entries.collect();
        // The runs are in order and no more than are read, which is all a tree
        // is refused for.
        if let Ok(root) = editor.add_number_tree_stated(entries) {
            let key = editor.intern(b"PageLabels");
            if let Some(old) = catalog.get(key) {
                replaced.push((old.clone(), &[Name::KIDS]));
            }
            catalog.insert(key, Object::Ref(root));
        }
    }
}

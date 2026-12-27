//! A comparison's changes marked on the pages of one of the two documents
//! ([`Comparison::annotate`]).
//!
//! Words that the document has are under a highlight (12.5.6.10), one on each
//! page they are on, with all their quads there. Where only the other document
//! has words, and where words are drawn with no width that a highlight could
//! show, there is a caret (12.5.6.11): its point is between the words, at the
//! foot of their line, and it stands as the line does, which on a page that a
//! viewer turns is on its side.

use std::collections::BTreeMap;

use tinker_pdf_content::Quad;
use tinker_pdf_cos::edit::annot::{self, Color};
use tinker_pdf_cos::text_string::encode_text_string;
use tinker_pdf_cos::{appearance, Dict, DocumentEditor, ObjRef, Object};

use super::{report, ChangeClass, ChangeRegion, ComparedDocument, Comparison};

/// One mark that [`Comparison::annotate`] made.
///
/// What a checker of a contract turns to, one mark after another:
///
/// ```
/// # use tinker_pdf::{annotate, ChangeMark, ComparedDocument, Document, DocumentBuilder};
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
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// let mut editor = new.editor();
/// let comparison = old.compare_text(&new)?;
/// let marks: Vec<ChangeMark> = comparison.annotate(&mut editor, ComparedDocument::New);
/// let ChangeMark { change, page, annotation } = marks[0];
/// assert_eq!((marks.len(), page), (1, 0));
/// assert_eq!(comparison.changes[change].new.text, "950");
/// let mark = annotate::read(&editor, annotation).ok_or("no mark")?;
/// assert_eq!(mark.subject.as_deref(), Some("replaced"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeMark {
    /// Which of [`Comparison::changes`] it marks.
    pub change: usize,
    /// The page it is on, counted from 0.
    pub page: u32,
    /// The annotation.
    pub annotation: ObjRef,
}

impl Comparison {
    /// Marks the changes on the pages of one of the two documents compared, as
    /// annotations: the one that `editor` edits, `document` saying which that
    /// is.
    ///
    /// Words the document has are highlighted, with one annotation on each page
    /// they are on, over all their quads there. Where words are missing that
    /// the other document has, there is a caret between the two they would
    /// stand between. The colour says what became of them: green for words
    /// inserted, red for deleted, orange for replaced, blue for moved and
    /// violet for set another way. Each mark's `/Contents` is what
    /// [`ComparisonFormat::Text`](super::ComparisonFormat) says of the change,
    /// its long lines cut short, and its `/Subj` is the class. A mark names no
    /// author and no date, which are the caller's to add.
    ///
    /// Answers with the marks, in the order of the changes and then of the
    /// pages. A change is on none where the document draws nothing of it and
    /// has no place for it, and none is put on a page that `editor` has not:
    /// its pages are to stand as they did when the documents were compared.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{ComparedDocument, Document, WriteOptions};
    /// # use tinker_pdf::DocumentBuilder;
    /// # let draft = |lines: &[&str]| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_base_font(b"F", b"Helvetica");
    /// #     builder.add_page(400.0, 400.0, |page| {
    /// #         for (line, at) in lines.iter().zip(1..) {
    /// #             page.text(b"F", 12.0, 20.0, 380.0 - 20.0 * f64::from(at), line);
    /// #         }
    /// #     });
    /// #     Document::open(builder.finish())
    /// # };
    /// # let old = draft(&["The rent is 900 a month."])?;
    /// # let new = draft(&["The rent is 950 a month."])?;
    /// // A lease, and what it is to be from next year on.
    /// let mut editor = new.editor();
    /// old.compare_text(&new)?.annotate(&mut editor, ComparedDocument::New);
    /// let marked = Document::open(editor.save(&WriteOptions::default()))?;
    /// let marks = marked.page(0).expect("its page").annotations();
    /// assert_eq!(marks.len(), 1);
    /// # Ok(())
    /// # }
    /// ```
    pub fn annotate(
        &self,
        editor: &mut DocumentEditor,
        document: ComparedDocument,
    ) -> Vec<ChangeMark> {
        let _entry = editor.enter("compare::Comparison::annotate");
        let count = editor.page_count();
        let version = editor.text_version();
        let (contents, subject) = (editor.intern(b"Contents"), editor.intern(b"Subj"));
        // What is added to each page, each with the change it marks.
        let mut pages: BTreeMap<u32, (Vec<usize>, Vec<Dict>)> = BTreeMap::new();
        for (number, change) in self.changes.iter().enumerate() {
            let side = match document {
                ComparedDocument::Old => &change.old,
                ComparedDocument::New => &change.new,
            };
            let mut regions: BTreeMap<u32, Vec<&ChangeRegion>> = BTreeMap::new();
            for region in side.regions.iter().chain(&side.place) {
                if region.page < count && region.quad.is_finite() {
                    regions.entry(region.page).or_default().push(region);
                }
            }
            if regions.is_empty() {
                continue;
            }
            let note = encode_text_string(&report::note(change), version);
            let said = encode_text_string(report::said(change.class), version);
            for (page, regions) in regions {
                let Some(mut mark) = mark(editor, change.class, &regions) else {
                    continue;
                };
                mark.insert(contents, Object::String(note.clone()));
                mark.insert(subject, Object::String(said.clone()));
                let (numbers, marks) = pages.entry(page).or_default();
                numbers.push(number);
                marks.push(mark);
            }
        }
        let mut out = Vec::new();
        for (page, (numbers, marks)) in pages {
            let added = editor.add_annotations(page, marks).unwrap_or_default();
            let marks = numbers.into_iter().zip(added);
            out.extend(marks.map(|(change, annotation)| ChangeMark {
                change,
                page,
                annotation,
            }));
        }
        crate::sort::by_key(&mut out, |mark| (mark.change, mark.page));
        out
    }
}

/// The mark of a change over `regions`, all on one page.
fn mark(
    editor: &mut DocumentEditor,
    class: ChangeClass,
    regions: &[&ChangeRegion],
) -> Option<Dict> {
    let quads: Vec<[f64; 8]> = regions
        .iter()
        .map(|region| &region.quad)
        .filter(|quad| has_area(quad))
        .map(|q| {
            // 12.5.6.10: the two upper corners, then the two lower ones.
            [
                q.ul.0, q.ul.1, q.ur.0, q.ur.1, q.ll.0, q.ll.1, q.lr.0, q.lr.1,
            ]
        })
        .collect();
    let (over_words, between) = colors(class);
    if quads.is_empty() {
        return caret(editor, &regions.first()?.quad, between);
    }
    Some(annot::highlight(editor.document(), &quads, over_words))
}

/// The colour of a class over words, light enough to read them through, and
/// that of a caret on the bare page.
fn colors(class: ChangeClass) -> (Color, Color) {
    let (light, full) = match class {
        ChangeClass::Insert => ([0.6, 0.95, 0.6], [0.1, 0.6, 0.1]),
        ChangeClass::Delete => ([1.0, 0.65, 0.65], [0.85, 0.1, 0.1]),
        ChangeClass::Replace => ([1.0, 0.8, 0.4], [0.9, 0.5, 0.0]),
        ChangeClass::Move => ([0.6, 0.85, 1.0], [0.1, 0.4, 0.85]),
        ChangeClass::Format => ([0.85, 0.75, 1.0], [0.5, 0.2, 0.8]),
    };
    let color = |[r, g, b]: [f64; 3]| Color { r, g, b };
    (color(light), color(full))
}

/// Whether a highlight over `quad` shows.
fn has_area(quad: &Quad) -> bool {
    let along = (quad.lr.0 - quad.ll.0, quad.lr.1 - quad.ll.1);
    let up = (quad.ul.0 - quad.ll.0, quad.ul.1 - quad.ll.1);
    (along.0 * up.1 - along.1 * up.0).abs() > 1e-9
}

/// How wide and how high a caret is, as shares of the height of its line: as
/// high as leaves the line below it readable, and wide enough to be seen.
const CARET: (f64, f64) = (0.8, 0.5);

/// A caret at `place`, a quad of no width: half above the foot of the line and
/// half below it, its point up the line.
///
/// It is the caret [`appearance::synthesize`] draws, in a form whose `/Matrix`
/// turns it as the line is turned; the annotation's `/Rect` is the turned
/// form's own box, so 12.5.5 only moves it there.
fn caret(editor: &mut DocumentEditor, place: &Quad, color: Color) -> Option<Dict> {
    // A quad with no height is across a vertical line, whose carets stand to
    // the right of it.
    let (foot, head) = if place.ul == place.ll {
        (place.lr, place.ll)
    } else {
        (place.ll, place.ul)
    };
    let (dx, dy) = (head.0 - foot.0, head.1 - foot.1);
    let length = (dx * dx + dy * dy).sqrt();
    // Words with no height are no larger or smaller than any others.
    let (up, height) = if length.is_finite() && length > 1e-6 {
        ((dx / length, dy / length), length)
    } else {
        ((0.0, 1.0), 10.0)
    };
    let along = (up.1, -up.0);
    let (wide, high) = (CARET.0 * height, CARET.1 * height);

    let shape = |editor: &DocumentEditor, corners: &[(f64, f64)]| -> Dict {
        let mut rect = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for (x, y) in corners {
            rect = [
                rect[0].min(*x),
                rect[1].min(*y),
                rect[2].max(*x),
                rect[3].max(*y),
            ];
        }
        let numbers = |numbers: &[f64]| {
            Object::Array(numbers.iter().map(|number| Object::Real(*number)).collect())
        };
        let mut dict = Dict::new();
        for (key, value) in [
            (&b"Type"[..], Object::Name(editor.intern(b"Annot"))),
            (b"Subtype", Object::Name(editor.intern(b"Caret"))),
            (b"Rect", numbers(&rect)),
            (b"C", numbers(&[color.r, color.g, color.b])),
            // 12.5.3's Print, as every mark that is to be seen on paper has.
            (b"F", Object::Int(4)),
        ] {
            dict.insert(editor.intern(key), value);
        }
        dict
    };
    let upright = shape(editor, &[(0.0, 0.0), (wide, high)]);
    let mut drawn = appearance::synthesize(editor.document(), &upright)?;
    let turn = [along.0, along.1, up.0, up.1, 0.0, 0.0];
    let turn = turn.into_iter().map(|part| Object::Real(part + 0.0));
    let turn = Object::Array(turn.collect());
    drawn.form.dict.insert(editor.intern(b"Matrix"), turn);

    let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(x, y)| {
        let (x, y) = (x * wide, y * high);
        (
            foot.0 + along.0 * x + up.0 * y,
            foot.1 + along.1 * x + up.1 * y,
        )
    });
    let mut caret = shape(editor, &corners);
    let form = editor.add_drawn(drawn);
    let mut states = Dict::new();
    states.insert(editor.intern(b"N"), Object::Ref(form));
    caret.insert(editor.intern(b"AP"), Object::Dict(states));
    Some(caret)
}

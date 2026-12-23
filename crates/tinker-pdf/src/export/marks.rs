//! What the parts of a text are marked with: strong, or emphasised
//! (`docs/design/markdown-export.md`, "Emphasis").
//!
//! Where the structure tree marks any text, with `Em` and `Strong`, its marks are
//! what the document says. Where it marks none, or there is none, how the characters
//! are drawn says it: strong in a bold face or emboldened by a stroke, emphasised in
//! a face that states it is an italic ([`Faces`]) or slanted by how it is set
//! ([`is_slanted`]).
//!
//! A block's text has its marks round it as runs ([`marked`]): one round as much as
//! goes on being marked so, with no white space at its ends, and one in another
//! where that goes on for longer.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_content::Quad;
use tinker_pdf_cos::ObjRef;

use super::text::OBJECT;
use super::{ExportBlock, Inline};
use crate::{fontlist, fonts, Page};

/// What a part of a text is marked with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Marks {
    pub(super) strong: bool,
    pub(super) emphasis: bool,
}

impl Marks {
    /// What either is marked with.
    pub(super) fn with(self, other: Marks) -> Marks {
        Marks {
            strong: self.strong || other.strong,
            emphasis: self.emphasis || other.emphasis,
        }
    }

    /// What both are marked with.
    fn shared(self, other: Marks) -> Marks {
        Marks {
            strong: self.strong && other.strong,
            emphasis: self.emphasis && other.emphasis,
        }
    }

    /// What this is marked with and `other` is not.
    fn past(self, other: Marks) -> Marks {
        Marks {
            strong: self.strong && !other.strong,
            emphasis: self.emphasis && !other.emphasis,
        }
    }
}

/// The faces of a document that lean, read a page at a time.
#[derive(Default)]
pub(super) struct Faces {
    /// Whether the font each reference names states that it is an italic.
    read: BTreeMap<ObjRef, bool>,
    /// Those of the page read last, each by its `/BaseFont`.
    leaning: BTreeSet<String>,
}

impl Faces {
    /// Reads the fonts of `page`. A name that two of them share is a leaning face's
    /// only where both lean, for the characters say no more of theirs than its name.
    pub(super) fn of(&mut self, page: &Page) {
        let mut found: BTreeMap<String, bool> = BTreeMap::new();
        fontlist::each_of_page(&page.doc, &page.inner, &mut |font, dict| {
            let states = || fonts::states_italic(&page.doc, dict);
            let leans = match font.reference {
                Some(reference) => *self.read.entry(reference).or_insert_with(states),
                None => states(),
            };
            let all = found.entry(font.base_font.clone()).or_insert(true);
            *all &= leans;
        });
        let leaning = found.into_iter().filter(|(_, leans)| *leans);
        self.leaning = leaning.map(|(name, _)| name).collect();
    }

    /// Whether the face `name` of the page read last leans.
    pub(super) fn lean(&self, name: &str) -> bool {
        self.leaning.contains(name)
    }
}

/// Whether the em box `quad` of a character leans: its side is more than five
/// degrees from upright on its baseline, as it is where a text matrix slants a face
/// that is upright itself. Asked of the square of the cosine between the two, which
/// is then more than that of a right angle and five degrees. `None` for one with no
/// width or no height, as a combining mark's may be, which says nothing.
pub(super) fn is_slanted(quad: &Quad) -> Option<bool> {
    const FIVE_DEGREES: f64 = 0.007_596_123_493_895_969;
    let edge = |to: (f64, f64)| (to.0 - quad.ll.0, to.1 - quad.ll.1);
    let (along, side) = (edge(quad.lr), edge(quad.ul));
    let dot = |a: (f64, f64), b: (f64, f64)| a.0 * b.0 + a.1 * b.1;
    let whole = dot(along, along) * dot(side, side);
    let turned = dot(along, side);
    (whole > 0.0 && whole.is_finite()).then_some(turned * turned > FIVE_DEGREES * whole)
}

/// A part of a block's text that is marked alike, or what stands between two such.
#[derive(Clone, Debug)]
struct Run {
    /// Where it is in the text.
    range: Range<usize>,
    marks: Marks,
    /// Whether it is white space, an image or a formula, no more: it is marked with
    /// what the text at either side of it is, and no mark starts with it.
    between: bool,
}

/// `text` as what a block says, with the marks that the parts of it `parts` have
/// round them and each [`OBJECT`] what `objects` has for it.
pub(super) fn marked(
    text: &str,
    parts: &[(Range<usize>, Marks)],
    objects: Vec<(usize, Inline)>,
) -> Vec<Inline> {
    let mut runs: Vec<Run> = Vec::with_capacity(2 * parts.len() + 1);
    let mut last: Option<(usize, Marks)> = None;
    for (range, marks) in parts {
        // A space no line is broken at is a character of a part, and white space.
        let own = text.get(range.start..range.end.min(text.len()));
        let own = own.unwrap_or_default();
        let start = range.start + own.len() - own.trim_start().len();
        let range = start..start + own.trim().len();
        if range.is_empty() {
            continue;
        }
        let from = last.map_or(0, |(end, _)| end);
        if from < range.start {
            runs.push(Run {
                range: from..range.start,
                marks: last.map_or(Marks::default(), |(_, before)| before.shared(*marks)),
                between: true,
            });
        }
        last = Some((range.end, *marks));
        runs.push(Run {
            range,
            marks: *marks,
            between: false,
        });
    }
    let from = last.map_or(0, |(end, _)| end);
    if from < text.len() {
        runs.push(Run {
            range: from..text.len(),
            marks: Marks::default(),
            between: true,
        });
    }
    let mut writer = Writer {
        text,
        objects: objects.into_iter().peekable(),
    };
    writer.nest(&runs, Marks::default())
}

struct Writer<'t> {
    text: &'t str,
    objects: std::iter::Peekable<std::vec::IntoIter<(usize, Inline)>>,
}

impl Writer<'_> {
    /// `runs`, which stand in the marks `open`, with the others they have round
    /// them: the one that goes on for the longest first.
    fn nest(&mut self, mut runs: &[Run], open: Marks) -> Vec<Inline> {
        let mut out: Vec<Inline> = Vec::new();
        while let Some(first) = runs.first() {
            let own = first.marks.past(open);
            if first.between || own == Marks::default() {
                self.say(first.range.clone(), &mut out);
                runs = runs.get(1..).unwrap_or_default();
                continue;
            }
            let far = |marked: fn(&Marks) -> bool| {
                let on = runs.iter().take_while(|run| marked(&run.marks.past(open)));
                on.count()
            };
            let (strong, emphasis) = (far(|m| m.strong), far(|m| m.emphasis));
            let far = strong.max(emphasis);
            let here = Marks {
                strong: strong == far,
                emphasis: emphasis == far,
            };
            let content = self.nest(runs.get(..far).unwrap_or_default(), open.with(here));
            out.push(Inline::Emphasis {
                strong: here.strong,
                emphasis: here.emphasis,
                content,
            });
            runs = runs.get(far..).unwrap_or_default();
        }
        out
    }

    /// Adds what is at `range` of the text.
    fn say(&mut self, range: Range<usize>, out: &mut Vec<Inline>) {
        let mut from = range.start;
        while let Some((at, object)) = self.objects.next_if(|(at, _)| *at < range.end) {
            put(out, self.text.get(from..at).unwrap_or_default());
            out.push(object);
            from = at + OBJECT.len_utf8();
        }
        put(out, self.text.get(from..range.end).unwrap_or_default());
    }
}

/// Adds `text` to `out`, with the text that ends it as one.
fn put(out: &mut Vec<Inline>, text: &str) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(Inline::Text(last)) => last.push_str(text),
        _ => out.push(Inline::Text(text.to_string())),
    }
}

/// `content` without the strong mark where all of its text has it: a heading in bold
/// is a heading, and the bold says no more of it.
pub(super) fn not_strong(content: Vec<Inline>) -> Vec<Inline> {
    let is_strong = |part: &Inline| match part {
        Inline::Emphasis { strong, .. } => *strong,
        Inline::Text(text) => text.trim().is_empty(),
        Inline::Image(_) | Inline::Formula(_) => true,
    };
    if !content.iter().all(is_strong) {
        return content;
    }
    let mut out: Vec<Inline> = Vec::with_capacity(content.len());
    for part in content {
        match part {
            Inline::Emphasis {
                emphasis: false,
                content,
                ..
            } => {
                for part in content {
                    match part {
                        Inline::Text(text) => put(&mut out, &text),
                        part => out.push(part),
                    }
                }
            }
            Inline::Emphasis { content, .. } => out.push(Inline::Emphasis {
                strong: false,
                emphasis: true,
                content,
            }),
            Inline::Text(text) => put(&mut out, &text),
            part => out.push(part),
        }
    }
    out
}

/// `blocks`, which the head of a row or of a column of a table holds, without the
/// strong marks that all of a paragraph has ([`not_strong`]).
pub(super) fn head(blocks: &mut [ExportBlock]) {
    for block in blocks {
        if let ExportBlock::Paragraph { content, .. } = block {
            *content = not_strong(std::mem::take(content));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `content` as Markdown marks it, with an image as `!`.
    fn written(content: &[Inline]) -> String {
        let parts = content.iter().map(|part| match part {
            Inline::Text(text) => text.clone(),
            Inline::Emphasis {
                strong,
                emphasis,
                content,
            } => {
                let mark = "*".repeat(usize::from(*emphasis) + 2 * usize::from(*strong));
                format!("{mark}{}{mark}", written(content))
            }
            _ => "!".to_string(),
        });
        parts.collect()
    }

    /// `words` with a space between, each marked as the asterisks before it say, and
    /// `!` an image.
    fn read(words: &str) -> Vec<Inline> {
        let (mut text, mut parts, mut objects) = (String::new(), Vec::new(), Vec::new());
        for word in words.split(' ') {
            if !text.is_empty() {
                text.push(' ');
            }
            let start = text.len();
            if word == "!" {
                objects.push((start, Inline::Image(super::super::ExportImage::default())));
                text.push(OBJECT);
                continue;
            }
            let says = word.trim_start_matches('*');
            let marks = Marks {
                strong: word.len() - says.len() >= 2,
                emphasis: (word.len() - says.len()) % 2 == 1,
            };
            text.push_str(says);
            parts.push((start..text.len(), marks));
        }
        marked(&text, &parts, objects)
    }

    #[test]
    fn a_mark_is_round_as_much_as_has_it() {
        let as_read = |words: &str, wanted: &str| {
            assert_eq!(written(&read(words)), wanted, "{words}");
        };
        as_read("none of it", "none of it");
        as_read("one *word is", "one *word* is");
        as_read("two **words **are", "two **words are**");
        as_read("**one ***in **another", "**one *in* another**");
        as_read("***both ***are here", "***both are*** here");
        // One that goes on past the end of another is cut there.
        as_read("**strong ***and *so on", "**strong *and*** *so* on");
        as_read("*one **another", "*one* **another**");
        // An image is marked with what the text round it is.
        as_read("*one ! *two", "*one ! two*");
        as_read("*one ! two", "*one* ! two");
        as_read("! *one", "! *one*");
        as_read("**one ! *two !", "**one** ! *two* !");
        // Nor is a space at an end of it that no line is broken at.
        as_read("*\u{A0}one\u{A0} two", "\u{A0}*one*\u{A0} two");
        as_read("one *\u{A0} two", "one \u{A0} two");
        assert!(marked("", &[], Vec::new()).is_empty());
    }

    #[test]
    fn what_is_strong_from_end_to_end_is_not_marked_so_in_a_heading() {
        let plain = |words: &str| written(&not_strong(read(words)));
        assert_eq!(plain("**A **heading"), "A heading");
        assert_eq!(plain("**A ***heading"), "A *heading*");
        assert_eq!(plain("***A ***heading"), "*A heading*");
        assert_eq!(plain("! **A **heading"), "! A heading");
        assert_eq!(plain("**A heading"), "**A** heading");
        assert_eq!(plain("*A *heading"), "*A heading*");
        assert_eq!(plain("A heading"), "A heading");
    }

    #[test]
    fn a_box_leans_past_five_degrees() {
        let quad = |shear: f64, (x, y): (f64, f64)| {
            // A box ten high whose top is moved along by `shear`, turned to run `(x, y)`.
            let at = |a: f64, b: f64| (a * x - b * y, a * y + b * x);
            Quad {
                ll: at(0.0, 0.0),
                lr: at(6.0, 0.0),
                ul: at(shear, 10.0),
                ur: at(6.0 + shear, 10.0),
            }
        };
        for run in [(1.0, 0.0), (0.0, 1.0), (-0.6, 0.8), (-1.0, 0.0)] {
            assert_eq!(is_slanted(&quad(0.0, run)), Some(false));
            // The tangent of five degrees is 0.0875.
            assert_eq!(is_slanted(&quad(0.87, run)), Some(false));
            assert_eq!(is_slanted(&quad(0.88, run)), Some(true));
            assert_eq!(is_slanted(&quad(-2.1, run)), Some(true));
        }
        let narrow = Quad {
            ll: (0.0, 0.0),
            lr: (0.0, 0.0),
            ul: (2.0, 10.0),
            ur: (2.0, 10.0),
        };
        assert_eq!(is_slanted(&narrow), None);
        let nowhere = Quad {
            lr: (f64::NAN, 0.0),
            ..narrow
        };
        assert_eq!(is_slanted(&nowhere), None);
    }
}

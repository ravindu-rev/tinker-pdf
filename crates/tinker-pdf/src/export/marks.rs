//! What the parts of a text are marked with: strong, emphasised, or a link's
//! (`docs/design/markdown-export.md`, "Emphasis" and "Links").
//!
//! Where the structure tree marks any text, with `Em` and `Strong`, its marks are
//! what the document says. Where it marks none, or there is none, how the characters
//! are drawn says it: strong in a bold face or emboldened by a stroke, emphasised in
//! a face that states it is an italic ([`Faces`]) or slanted by how it is set
//! ([`is_slanted`]). Which link a text is of, [`super::links`] says.
//!
//! A block's text has its marks round it as runs ([`marked`]): one round as much as
//! goes on being marked so, with no white space at its ends, and one in another
//! where that goes on for longer. A link is round all it holds and nothing cuts it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_content::Quad;
use tinker_pdf_cos::ObjRef;

use super::{ExportBlock, Inline, LinkTarget};
use crate::{fontlist, fonts, Page};

/// What a part of a text is marked with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Marks {
    pub(super) strong: bool,
    pub(super) emphasis: bool,
    /// The link that it is of, by the number of where that goes
    /// ([`super::links::Links::goes`]).
    pub(super) link: Option<u32>,
}

impl Marks {
    /// What is marked with `other` in what is marked with this.
    pub(super) fn with(self, other: Marks) -> Marks {
        Marks {
            strong: self.strong || other.strong,
            emphasis: self.emphasis || other.emphasis,
            link: other.link.or(self.link),
        }
    }

    /// What both are marked with.
    fn shared(self, other: Marks) -> Marks {
        Marks {
            strong: self.strong && other.strong,
            emphasis: self.emphasis && other.emphasis,
            link: self.link.filter(|_| self.link == other.link),
        }
    }

    /// What this is marked with and `other` is not.
    fn past(self, other: Marks) -> Marks {
        Marks {
            strong: self.strong && !other.strong,
            emphasis: self.emphasis && !other.emphasis,
            link: self.link.filter(|_| self.link != other.link),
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
            let states = || fonts::states_italic(&*page.doc, dict);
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

/// A part of a block's text that is marked alike, or an image or a formula in it.
#[derive(Debug)]
pub(super) struct Part {
    /// Where it is in the text.
    pub(super) range: Range<usize>,
    /// What it is marked with; an image or a formula with no more than its link.
    pub(super) marks: Marks,
    pub(super) object: Option<Inline>,
}

/// What a [`Run`] of a block's text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// Characters, white space at neither end.
    Text,
    /// An image or a formula, which has no emphasis of its own: it has that of the
    /// text round it.
    Object,
    /// White space, which has the marks of what is at both sides of it.
    Space,
}

/// A part of a block's text on its way to being marked.
#[derive(Clone, Debug)]
struct Run {
    range: Range<usize>,
    what: What,
    marks: Marks,
}

/// `text` as what a block says, with the marks of its `parts` round them. Where a link
/// goes, `goes` says once for all of the text that the link is round, by its number and
/// where in the text that starts; one it says nothing of marks nothing.
pub(super) fn marked(
    text: &str,
    parts: Vec<Part>,
    mut goes: impl FnMut(u32, usize) -> Option<LinkTarget>,
) -> Vec<Inline> {
    let mut runs: Vec<Run> = Vec::with_capacity(2 * parts.len() + 1);
    let mut objects = Vec::new();
    let mut end = 0usize;
    let space = |range| Run {
        range,
        what: What::Space,
        marks: Marks::default(),
    };
    for part in parts {
        let mut range = part.range;
        let what = if part.object.is_some() {
            What::Object
        } else {
            // A space no line is broken at is a character of a part, and white space.
            let own = text.get(range.clone()).unwrap_or_default();
            range.start += own.len() - own.trim_start().len();
            range.end = range.start + own.trim().len();
            What::Text
        };
        if range.is_empty() {
            continue;
        }
        if end < range.start {
            runs.push(space(end..range.start));
        }
        end = range.end;
        objects.extend(part.object);
        runs.push(Run {
            range,
            what,
            marks: part.marks,
        });
    }
    if end < text.len() {
        runs.push(space(end..text.len()));
    }

    // What stands between two texts, by the one before it, and then by both.
    let mut side = Marks::default();
    for run in &mut runs {
        run.marks = match run.what {
            What::Text => run.marks,
            What::Object => Marks {
                link: run.marks.link,
                ..side
            },
            What::Space => side,
        };
        side = run.marks;
    }
    let mut side = Marks::default();
    for run in runs.iter_mut().rev() {
        run.marks = match run.what {
            What::Text => run.marks,
            What::Object => Marks {
                link: run.marks.link,
                ..run.marks.shared(side)
            },
            What::Space => run.marks.shared(side),
        };
        side = run.marks;
    }

    // A link is known by its place among those of the text from here on, and one that
    // marks nothing is none.
    let mut targets: Vec<Option<LinkTarget>> = Vec::new();
    let (mut before, mut place) = (None, None);
    for run in &mut runs {
        if run.marks.link != before {
            before = run.marks.link;
            let target = before.and_then(|link| goes(link, run.range.start));
            place = target.and_then(|target| {
                targets.push(Some(target));
                u32::try_from(targets.len() - 1).ok()
            });
        }
        run.marks.link = place;
    }
    let mut writer = Writer {
        text,
        targets,
        objects: objects.into_iter(),
    };
    writer.nest(&runs, Marks::default())
}

struct Writer<'t> {
    text: &'t str,
    /// Where the links go that have yet to be met, by their numbers.
    targets: Vec<Option<LinkTarget>>,
    /// The images and the formulas that have yet to be met.
    objects: std::vec::IntoIter<Inline>,
}

impl Writer<'_> {
    /// `runs`, which stand in the marks `open`, with the others they have round
    /// them: the one that goes on for the longest first, and a link before an
    /// emphasis that ends where it does or in it.
    fn nest(&mut self, mut runs: &[Run], open: Marks) -> Vec<Inline> {
        let mut out: Vec<Inline> = Vec::new();
        while let Some(first) = runs.first() {
            let own = first.marks.past(open);
            let far = |marked: &dyn Fn(Marks) -> bool| {
                let on = runs.iter().take_while(|run| marked(run.marks.past(open)));
                on.count()
            };
            let link = own.link.filter(|_| first.what != What::Space);
            let linked = link.map_or(0, |link| far(&|marks| marks.link == Some(link)));
            let is_text = first.what == What::Text;
            let strong = if own.strong && is_text {
                uncut(runs, far(&|marks| marks.strong), open)
            } else {
                0
            };
            let emphasis = if own.emphasis && is_text {
                uncut(runs, far(&|marks| marks.emphasis), open)
            } else {
                0
            };
            let around = link.filter(|_| linked >= strong.max(emphasis));
            let (part, rest) = if let Some(own) = around {
                let (within, rest) = runs.split_at(linked);
                let inside = Marks {
                    link,
                    ..Marks::default()
                };
                let content = self.nest(within, open.with(inside));
                let target = self.targets.get_mut(own as usize);
                match target.and_then(Option::take) {
                    Some(target) => out.push(Inline::Link { target, content }),
                    None => out.extend(content),
                }
                (None, rest)
            } else if strong.max(emphasis) > 0 {
                let (within, rest) = runs.split_at(strong.max(emphasis));
                let inside = Marks {
                    strong: strong == within.len(),
                    emphasis: emphasis == within.len(),
                    link: None,
                };
                let content = self.nest(within, open.with(inside));
                let part = Inline::Emphasis {
                    strong: inside.strong,
                    emphasis: inside.emphasis,
                    content,
                };
                (Some(part), rest)
            } else {
                match first.what {
                    What::Object => out.extend(self.objects.next()),
                    _ => put(
                        &mut out,
                        self.text.get(first.range.clone()).unwrap_or_default(),
                    ),
                }
                (None, runs.get(1..).unwrap_or_default())
            };
            out.extend(part);
            runs = rest;
        }
        out
    }
}

/// How many of the first `far` of `runs`, which stand in the marks `open`, a mark
/// can be round: all, but where that would end in the middle of a link, up to where
/// the link starts, and no white space before it; none, where all are of that link.
fn uncut(runs: &[Run], far: usize, open: Marks) -> usize {
    let link = |run: &Run| run.marks.past(open).link;
    let next = runs.get(far).and_then(link);
    let within = runs.get(..far).unwrap_or_default().iter().rev();
    let mut within = within
        .skip_while(|run| next.is_some() && link(run) == next)
        .peekable();
    while within.next_if(|run| run.what == What::Space).is_some() {}
    within.count()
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
    if !is_strong(&content) {
        return content;
    }
    let mut out = Vec::with_capacity(content.len());
    weaken(content, &mut out);
    out
}

/// Whether all the text of `content` is strong.
fn is_strong(content: &[Inline]) -> bool {
    content.iter().all(|part| match part {
        Inline::Emphasis {
            strong, content, ..
        } => *strong || is_strong(content),
        Inline::Link { content, .. } => is_strong(content),
        Inline::Text(text) => text.trim().is_empty(),
        Inline::Image(_) | Inline::Formula(_) => true,
    })
}

/// Adds `content` to `out` with none of it strong.
fn weaken(content: Vec<Inline>, out: &mut Vec<Inline>) {
    for part in content {
        match part {
            Inline::Emphasis {
                emphasis: false,
                content,
                ..
            } => weaken(content, out),
            Inline::Emphasis { content, .. } => {
                let mut inside = Vec::with_capacity(content.len());
                weaken(content, &mut inside);
                out.push(Inline::Emphasis {
                    strong: false,
                    emphasis: true,
                    content: inside,
                });
            }
            Inline::Link { target, content } => {
                let mut inside = Vec::with_capacity(content.len());
                weaken(content, &mut inside);
                out.push(Inline::Link {
                    target,
                    content: inside,
                });
            }
            Inline::Text(text) => put(out, &text),
            part => out.push(part),
        }
    }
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

    /// `content` as Markdown marks it, with an image as `!`, and a link going where its
    /// number says.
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
            Inline::Link {
                target: LinkTarget::Page { page, .. },
                content,
            } => format!("[{}]({page})", written(content)),
            _ => "!".to_string(),
        });
        parts.collect()
    }

    /// `words` with a space between, each marked as the asterisks before it say and of
    /// the link whose number, of one figure, and a colon are before those, and `!` an
    /// image.
    fn read(words: &str) -> Vec<Inline> {
        read_but(words, None)
    }

    /// As [`read`], where there is no room to say where the link `unsaid` goes.
    fn read_but(words: &str, unsaid: Option<u32>) -> Vec<Inline> {
        let (mut text, mut parts) = (String::new(), Vec::new());
        for word in words.split(' ') {
            if !text.is_empty() {
                text.push(' ');
            }
            let start = text.len();
            let (link, word) = match word.split_once(':') {
                Some((link, word)) => (link.parse().ok(), word),
                None => (None, word),
            };
            let says = word.trim_start_matches('*');
            let marks = Marks {
                strong: word.len() - says.len() >= 2,
                emphasis: (word.len() - says.len()) % 2 == 1,
                link,
            };
            let image = (says == "!").then(|| Inline::Image(super::super::ExportImage::default()));
            text.push_str(says);
            parts.push(Part {
                range: start..text.len(),
                marks,
                object: image,
            });
        }
        marked(&text, parts, |link, _| {
            let target = LinkTarget::Page {
                page: link,
                named: None,
            };
            (Some(link) != unsaid).then_some(target)
        })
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
        assert!(marked("", Vec::new(), |_, _| None).is_empty());
    }

    #[test]
    fn a_link_is_round_all_it_holds_and_nothing_cuts_it() {
        let as_read = |words: &str, wanted: &str| {
            assert_eq!(written(&read(words)), wanted, "{words}");
        };
        as_read("1:one 1:two three", "[one two](1) three");
        as_read("1:one 2:two", "[one](1) [two](2)");
        // Round an emphasis that is on all of it, and in one that is on more.
        as_read("1:*one 1:*two", "[*one two*](1)");
        as_read("*one 1:*two *three", "*one [two](1) three*");
        as_read("**one 1:**two 1:***three", "**one [two *three*](1)**");
        // An emphasis that ends in it, or starts in it, is cut at its end.
        as_read("*one 1:*two 1:three", "*one* [*two* three](1)");
        as_read("1:one 1:*two *three", "[one *two*](1) *three*");
        as_read("*one 1:! 1:two", "*one* [! two](1)");
        as_read(
            "***one 1:***two 1:**three four",
            "***one* [*two* three](1)** four",
        );
        // What is then round just what a link is round is inside that.
        as_read("1:*one 2:*two 2:three", "[*one*](1) [*two* three](2)");
        // An image that ends one is in the emphasis that goes on after it.
        as_read(
            "*one 1:*two 1:! 2:*three 2:!",
            "*one [two !](1)* [*three* !](2)",
        );
        as_read("1:*one 1:! 2:*two 2:three", "[*one !*](1) [*two* three](2)");
        // An image is a link's by itself, whatever is beside it.
        as_read("1:! one", "[!](1) one");
        as_read("1:one ! 1:two", "[one](1) ! [two](1)");
        as_read("1:one 1:! 1:two", "[one ! two](1)");
        as_read("*one 1:! *two", "*one [!](1) two*");
    }

    /// A link that there is no room to say is none: it is round nothing, and no emphasis
    /// is cut for it.
    #[test]
    fn a_link_that_is_not_said_marks_nothing() {
        let without = |words: &str, wanted: &str| {
            assert_eq!(written(&read_but(words, Some(2))), wanted, "{words}");
        };
        without("2:one 2:two three", "one two three");
        without("1:one 2:two 1:three", "[one](1) two [three](1)");
        without("*one 2:*two 2:three", "*one two* three");
        without("2:one 2:**two 1:**three", "one **two [three](1)**");
        without("2:! 1:one 2:! 3:two", "! [one](1) ! [two](3)");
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
        assert_eq!(plain("1:**A 1:**heading"), "[A heading](1)");
        assert_eq!(plain("**A 1:***heading"), "A [*heading*](1)");
        assert_eq!(plain("1:**A 1:heading"), "[**A** heading](1)");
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

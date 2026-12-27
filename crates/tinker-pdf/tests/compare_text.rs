//! Two documents' text compared (`docs/features/content-and-text.md`,
//! "Comparing two documents").
//!
//! The pairs are generated: a text, known edits made to it, and the two set
//! on pages by the small setter below, which breaks lines and pages where they
//! fall. So the edits are known before anything is compared, and a comparison
//! that finds one that was not made — a word that only went to the next line
//! or the next page, the number of another page — is wrong. Every quad is held
//! to the page it is on: the characters under a change's quads are the
//! change's words.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
#[path = "../../tinker-pdf-cos/tests/removed_support/mod.rs"]
mod removed_support;
mod text_support;
mod written_support;

use std::collections::{BTreeSet, VecDeque};

use epub_support::typeface::Face;
use text_support::Json;
use tinker_pdf::{
    AnnotationKind, AnnotationPayload, Bitmap, ChangeClass, ChangeFormat, ChangeMark, ChangeRegion,
    ChangeSide, CompareError, CompareWarning, ComparedDocument, Comparison, ComparisonChange,
    ComparisonFormat, Document, DocumentError, Encryption, InferenceOptions, InferredOrder,
    OpenOptions, Quad, RenderOptions, TextBlock, TextPage, WriteMode, WriteOptions,
    COMPARISON_FORMAT_VERSION, MAX_EDITS_SEARCHED,
};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PageBuilder, PlacedGlyph, Tag};
use written_support::{authored, Key, Locked};

// ---- a text, and known edits to it ----------------------------------------

/// Numbers that look random and are the same on every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((self.0 >> 33) % u64::try_from(most).unwrap()).unwrap()
    }
}

/// A word of three syllables, another for each number below 125 000.
fn word(number: usize) -> String {
    let syllables = |n: usize| {
        let (c, v) = (n % 10, n / 10 % 5);
        ["b", "d", "f", "g", "k", "l", "m", "n", "r", "s"][c].to_owned()
            + ["a", "e", "i", "o", "u"][v]
    };
    syllables(number % 50) + &syllables(number / 50 % 50) + &syllables(number / 2_500 % 50)
}

/// A word no text has before it is put in one.
fn new_word(numbers: &mut Numbers) -> String {
    word(10_000 + numbers.below(100_000)) + "x"
}

/// `paragraphs` paragraphs of `words` words, of a vocabulary small enough
/// that each word comes again and again and no word again within sixteen, in
/// sentences.
fn prose(numbers: &mut Numbers, paragraphs: usize, words: usize) -> Vec<Vec<String>> {
    let mut near: VecDeque<usize> = VecDeque::new();
    (0..paragraphs)
        .map(|_| {
            (0..words)
                .map(|at| {
                    let mut next = numbers.below(90);
                    while near.contains(&next) {
                        next = numbers.below(90);
                    }
                    near.push_back(next);
                    if near.len() > 16 {
                        near.pop_front();
                    }
                    let end = match at {
                        at if at + 1 == words || at % 17 == 16 => ".",
                        at if at % 11 == 10 => ",",
                        _ => "",
                    };
                    word(next) + end
                })
                .collect()
        })
        .collect()
}

/// A change as it was made: its class, and its words on both sides.
type Made = (ChangeClass, String, String);

fn inserted(new: &str) -> Made {
    (ChangeClass::Insert, String::new(), new.to_owned())
}

fn deleted(old: &str) -> Made {
    (ChangeClass::Delete, old.to_owned(), String::new())
}

fn replaced(old: &str, new: &str) -> Made {
    (ChangeClass::Replace, old.to_owned(), new.to_owned())
}

fn moved(old: &str, new: &str) -> Made {
    (ChangeClass::Move, old.to_owned(), new.to_owned())
}

fn reset(words: &str) -> Made {
    (ChangeClass::Format, words.to_owned(), words.to_owned())
}

/// Edits `paragraph` — words put in, taken out and put in others' place, nine
/// words or more between two edits — and says what was done, in order.
fn edit_words(numbers: &mut Numbers, paragraph: &[String]) -> (Vec<String>, Vec<Made>) {
    let plain = |words: &[String]| words.iter().all(|w| w.chars().all(char::is_alphabetic));
    let mut all: Vec<Made> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut next = 2 + numbers.below(9);
    let mut from = 0usize;
    while from < paragraph.len() {
        let end = from + 1 + numbers.below(3);
        let taken = paragraph.get(from..end).filter(|words| plain(words));
        let (Some(taken), true) = (taken, from >= next && end + 2 < paragraph.len()) else {
            words.push(paragraph[from].clone());
            from += 1;
            continue;
        };
        let put: Vec<String> = (0..=numbers.below(3)).map(|_| new_word(numbers)).collect();
        match numbers.below(3) {
            0 => {
                all.push(inserted(&put.join(" ")));
                words.extend(put);
            }
            1 => {
                all.push(deleted(&taken.join(" ")));
                from = end;
            }
            _ => {
                all.push(replaced(&taken.join(" "), &put.join(" ")));
                words.extend(put);
                from = end;
            }
        }
        next = from + 9 + numbers.below(20);
    }
    (words, all)
}

/// Edits `text` all through — the words of its paragraphs, and whole
/// paragraphs put in and taken out — and says what was done, in order.
fn edit(numbers: &mut Numbers, text: &[Vec<String>]) -> (Vec<Vec<String>>, Vec<Made>) {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut all: Vec<Made> = Vec::new();
    for (at, paragraph) in text.iter().enumerate() {
        if at % 5 == 3 {
            all.push(deleted(&paragraph.join(" ")));
            continue;
        }
        let (words, edits) = edit_words(numbers, paragraph);
        out.push(words);
        all.extend(edits);
        if at % 5 == 1 {
            let mut put: Vec<String> = (0..24).map(|_| new_word(numbers)).collect();
            put[23].push('.');
            all.push(inserted(&put.join(" ")));
            out.push(put);
        }
    }
    (out, all)
}

// ---- the setter -------------------------------------------------------------

/// How a text is set on pages.
#[derive(Clone, Copy)]
struct Setting {
    /// The most characters a line holds.
    width: usize,
    /// The lines a page holds.
    lines: usize,
    /// The running head, where there is one, and its font's resource name.
    head: &'static str,
    head_font: &'static str,
    /// The running foot, where there is one: `#` in it is the page's number
    /// and `##` how many pages there are.
    foot: &'static str,
    /// Whether each paragraph is a `/P` of a structure tree, and the running
    /// head and foot artifacts.
    tagged: bool,
    /// Whether the words are set apart by moving the pen and no space drawn.
    unspaced: bool,
}

const PLAIN: Setting = Setting {
    width: 62,
    lines: 40,
    head: "",
    head_font: "F1",
    foot: "",
    tagged: false,
    unspaced: false,
};

/// Between two lines, and what is left between two paragraphs besides.
const LEADING: f64 = 14.0;
const GAP: f64 = 10.0;
const SIZE: f64 = 11.0;

/// `words` as lines of at most `width` characters.
fn broken(words: &[String], width: usize) -> Vec<Vec<String>> {
    let mut lines: Vec<Vec<String>> = vec![Vec::new()];
    let mut length = 0usize;
    for word in words {
        let wide = word.chars().count() + 1;
        if length + wide > width && length > 0 {
            lines.push(Vec::new());
            length = 0;
        }
        length += wide;
        lines.last_mut().unwrap().push(word.clone());
    }
    lines
}

/// How a word is set: the resource name of its font, its size, and the
/// operator that says its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    font: &'static str,
    size: f64,
    color: &'static str,
}

const BOOK: Look = Look {
    font: "F1",
    size: SIZE,
    color: "0 g",
};
const BOLD: Look = Look { font: "F2", ..BOOK };
const SMALL: Look = Look { size: 9.5, ..BOOK };
const RED: Look = Look {
    color: "0.8 0 0.2 rg",
    ..BOOK
};

/// Draws `line`, each word as it looks.
fn draw_words(page: &mut PageBuilder, line: &[(String, Look)], x: f64, y: f64) {
    let mut content = format!("q BT {x} {y} Td\n");
    for (at, (word, look)) in line.iter().enumerate() {
        let space = if at + 1 < line.len() { " " } else { "" };
        let Look { font, size, color } = look;
        content += &format!("/{font} {size} Tf {color} ({word}{space}) Tj\n");
    }
    page.raw((content + "ET Q\n").as_bytes());
}

fn draw_line(page: &mut PageBuilder, line: &[String], y: f64, unspaced: bool) {
    if unspaced {
        let shown: Vec<String> = line.iter().map(|word| format!("({word})")).collect();
        let shown = shown.join(" -278 ");
        page.raw(format!("BT /F1 {SIZE} Tf 72 {y} Td [{shown}] TJ ET\n").as_bytes());
    } else {
        page.text(b"F1", SIZE, 72.0, y, &line.join(" "));
    }
}

/// Draws a line that is no part of the page's text, marked as one where
/// `marked`.
fn draw_aside(page: &mut PageBuilder, x: f64, y: f64, text: &str, marked: bool) {
    draw_aside_in(page, "F1", (x, y), text, marked);
}

fn draw_aside_in(page: &mut PageBuilder, font: &str, (x, y): (f64, f64), text: &str, marked: bool) {
    if text.is_empty() {
        return;
    }
    if marked {
        page.raw(b"/Artifact <</Type /Pagination>> BDC\n");
    }
    page.text(font.as_bytes(), 9.0, x, y, text);
    if marked {
        page.raw(b"EMC\n");
    }
}

/// `text` set as `setting` says, held to be a valid file.
fn set(text: &[Vec<String>], setting: Setting) -> Document {
    set_in(text, |_, _| BOOK, setting)
}

/// [`set`], each word as `look` says of its paragraph's number and its own.
fn set_in(text: &[Vec<String>], look: impl Fn(usize, usize) -> Look, setting: Setting) -> Document {
    // Each line with its paragraph's number and where it stands on its page.
    type Row = (usize, Vec<(String, Look)>, f64);
    let mut pages: Vec<Vec<Row>> = vec![Vec::new()];
    let (top, bottom) = (700.0, 700.0 - LEADING * setting.lines as f64);
    let mut y = top;
    for (number, paragraph) in text.iter().enumerate() {
        let mut words = 0..;
        for line in broken(paragraph, setting.width) {
            let line = line.into_iter().zip(&mut words);
            let line = line.map(|(word, at)| (word, look(number, at))).collect();
            if y < bottom {
                pages.push(Vec::new());
                y = top;
            }
            pages.last_mut().unwrap().push((number, line, y));
            y -= LEADING;
        }
        y -= GAP;
    }
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_base_font(b"F2", b"Helvetica-Bold");
    for (at, lines) in pages.iter().enumerate() {
        builder.add_page(612.0, 792.0, |page| {
            let head = setting.head_font;
            draw_aside_in(page, head, (72.0, 760.0), setting.head, setting.tagged);
            for paragraph in lines.chunk_by(|a, b| a.0 == b.0) {
                let draw = |page: &mut PageBuilder| {
                    for (_, line, y) in paragraph {
                        if line.iter().any(|(_, look)| *look != BOOK) {
                            draw_words(page, line, 72.0, *y);
                        } else {
                            let words: Vec<String> = line.iter().map(|w| w.0.clone()).collect();
                            draw_line(page, &words, *y, setting.unspaced);
                        }
                    }
                };
                let key = u64::try_from(paragraph[0].0).unwrap();
                if setting.tagged {
                    page.tagged_keyed(b"P", key + 1, key, draw);
                } else {
                    draw(page);
                }
            }
            let foot = setting.foot.replace("##", &pages.len().to_string());
            let foot = foot.replace('#', &(at + 1).to_string());
            draw_aside(page, 300.0, 40.0, &foot, setting.tagged);
        });
    }
    authored("a text set on pages", builder.finish())
}

/// A page of paragraphs, one after the other, each its lines as they are.
fn lines(paragraphs: &[&[&str]]) -> Document {
    pages(&[paragraphs])
}

/// Pages of paragraphs, each its lines as they are.
fn pages(pages: &[&[&[&str]]]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for paragraphs in pages {
        builder.add_page(612.0, 792.0, |page| {
            let mut y = 600.0;
            for paragraph in *paragraphs {
                for line in *paragraph {
                    page.text(b"F1", SIZE, 72.0, y, line);
                    y -= LEADING;
                }
                y -= 3.0 * GAP;
            }
        });
    }
    authored("lines on pages", builder.finish())
}

/// The advance of [`drawn`]'s face, at the size it draws at.
const ADVANCE: f64 = 10.0;

/// One page of lines in any script, each its glyphs from left to right by the
/// text each stands for, `step` apart: a soft hyphen is drawn as a hyphen, and
/// a glyph of more than one character as its first.
fn drawn(lines: &[(&[&str], f64)]) -> Document {
    let mut covers: Vec<char> = "-".chars().collect();
    for text in lines.iter().flat_map(|(glyphs, _)| *glyphs) {
        covers.extend(text.chars().next().filter(|c| *c != '\u{AD}'));
    }
    covers.sort_unstable();
    covers.dedup();
    let face = Face::new("Fixture Compare", &covers.iter().collect::<String>());
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F1", b"FixtureCompare", &face.build()));
    let mut content = Vec::new();
    for (row, (glyphs, step)) in lines.iter().enumerate() {
        let placed: Vec<PlacedGlyph<'_>> = glyphs
            .iter()
            .enumerate()
            .map(|(at, text)| {
                let shown = text.chars().next().unwrap();
                let shown = if shown == '\u{AD}' { '-' } else { shown };
                PlacedGlyph {
                    glyph: Glyph {
                        id: face.glyph_of(shown).unwrap(),
                        text,
                    },
                    x: at as f64 * step,
                    rise: 0.0,
                }
            })
            .collect();
        let at = [1.0, 0.0, 0.0, 1.0, 60.0, 600.0 - 26.0 * row as f64];
        assert!(builder.glyph_run(&mut content, b"F1", 20.0, at, &placed));
    }
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    authored("lines of any script", builder.finish())
}

/// Each character of `text` as a glyph.
fn glyphs(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

/// [`drawn`], a glyph for each character.
fn scripted(lines: &[&str]) -> Document {
    let glyphs: Vec<Vec<String>> = lines.iter().map(|line| glyphs(line)).collect();
    let glyphs: Vec<Vec<&str>> = glyphs
        .iter()
        .map(|line| line.iter().map(String::as_str).collect())
        .collect();
    let lines: Vec<(&[&str], f64)> = glyphs.iter().map(|line| (&line[..], ADVANCE)).collect();
    drawn(&lines)
}

fn reversed(text: &str) -> String {
    text.chars().rev().collect()
}

// ---- what a comparison is held to -------------------------------------------

/// `text` with no white space and no hyphens, which a line's end may add.
fn squeezed(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{AD}'))
        .collect()
}

/// Every page's text, read once, with what its `/Artifact` scopes draw.
fn texts(document: &Document) -> Vec<TextPage> {
    let hidden = InferenceOptions {
        hide_structure: true,
    };
    let orders = document.inferred_orders(0..document.page_count(), &hidden);
    let page = |order: InferredOrder| {
        let mut page = TextPage::default();
        let blocks = order.blocks.into_iter().map(|block| TextBlock {
            lines: block.lines,
            quad: block.quad,
            align: None,
        });
        page.blocks_mut().extend(blocks);
        page
    };
    orders.into_iter().map(page).collect()
}

/// What stands under each region.
fn under(texts: &[TextPage], regions: &[ChangeRegion]) -> Vec<String> {
    regions
        .iter()
        .map(|region| {
            let page = &texts[usize::try_from(region.page).unwrap()];
            page.rectangle_text(region.quad.bounds()).trim().to_owned()
        })
        .collect()
}

/// Holds a side to its document: its quads over its words and nothing else,
/// or, for a side with no words, a quad of no width.
#[track_caller]
fn held(texts: &[TextPage], side: &ChangeSide) {
    let words = under(texts, &side.regions).join(" ");
    assert_eq!(squeezed(&words), squeezed(&side.text), "{side:?}");
    assert_eq!(side.text.is_empty(), side.regions.is_empty(), "{side:?}");
    match &side.place {
        Some(place) => {
            assert!(side.text.is_empty(), "{side:?}");
            assert_eq!(place.quad.ll, place.quad.lr);
            assert_eq!(place.quad.ul, place.quad.ur);
            assert!(place.quad.ul.1 > place.quad.ll.1, "{place:?}");
            assert!(usize::try_from(place.page).unwrap() < texts.len());
        }
        None => assert!(!side.text.is_empty(), "{side:?}"),
    }
}

fn found(comparison: &Comparison) -> Vec<Made> {
    let changes = comparison.changes.iter();
    changes
        .map(|change| {
            (
                change.class,
                change.old.text.clone(),
                change.new.text.clone(),
            )
        })
        .collect()
}

/// Compares `old` with `new` and holds the changes to `expected`, in order,
/// and each to the pages it is on.
#[track_caller]
fn compared(old: &Document, new: &Document, expected: &[Made]) -> Vec<ComparisonChange> {
    let comparison = old.compare_text(new).unwrap();
    assert_eq!(found(&comparison), expected);
    assert_eq!(comparison.warnings, vec![]);
    let (old, new) = (texts(old), texts(new));
    for change in &comparison.changes {
        held(&old, &change.old);
        held(&new, &change.new);
    }
    comparison.changes
}

/// [`compared`], but for the changes of the class `class`, which are answered
/// with.
#[track_caller]
fn compared_but(
    old: &Document,
    new: &Document,
    class: ChangeClass,
    expected: &[Made],
) -> Vec<ComparisonChange> {
    let mut comparison = old.compare_text(new).unwrap();
    let (rest, others) = comparison
        .changes
        .into_iter()
        .partition(|change| change.class != class);
    comparison.changes = rest;
    assert_eq!(found(&comparison), expected);
    assert_eq!(comparison.warnings, vec![]);
    others
}

/// The same edits, made the other way round.
fn undone(edits: &[Made]) -> Vec<Made> {
    edits
        .iter()
        .map(|(class, old, new)| {
            let class = match class {
                ChangeClass::Insert => ChangeClass::Delete,
                ChangeClass::Delete => ChangeClass::Insert,
                class => *class,
            };
            (class, new.clone(), old.clone())
        })
        .collect()
}

/// Holds `old` and `new` to differ in `expected`, and the other way round.
#[track_caller]
fn both_ways(old: &Document, new: &Document, expected: &[Made]) {
    compared(old, new, expected);
    compared(new, old, &undone(expected));
}

// ---- the exit criterion ------------------------------------------------------

/// **Generated pairs with known inserts, deletes and replaces yield exactly
/// those edits**: words and whole paragraphs, all through texts of several
/// pages that the edits set anew from line to line and page to page, whether
/// the documents are tagged or not, with a running head and page numbers or
/// without, spaces drawn or not, and the new one set to another width and
/// length of page.
#[test]
fn known_edits_are_found() {
    let book = Setting {
        head: "A Treatise On Columns",
        foot: "#",
        ..PLAIN
    };
    let report = Setting {
        head: "Second Quarter",
        foot: "Page # of ##",
        tagged: true,
        ..PLAIN
    };
    let settings = [
        (PLAIN, PLAIN),
        (book, book),
        (
            report,
            Setting {
                width: 55,
                ..report
            },
        ),
        (
            Setting {
                unspaced: true,
                ..report
            },
            Setting {
                tagged: false,
                lines: 31,
                ..report
            },
        ),
        (
            PLAIN,
            Setting {
                width: 47,
                tagged: true,
                ..PLAIN
            },
        ),
    ];
    let mut other_lengths = 0;
    for (seed, (from, to)) in settings.into_iter().cycle().take(10).enumerate() {
        let mut numbers = Numbers(u64::try_from(seed).unwrap() * 977 + 5);
        let text = prose(&mut numbers, 14, 70);
        let (edited, edits) = edit(&mut numbers, &text);
        assert!(edits.len() > 20);
        let (old, new) = (set(&text, from), set(&edited, to));
        assert!(old.page_count() > 2 && new.page_count() > 2);
        other_lengths += usize::from(old.page_count() != new.page_count());
        both_ways(&old, &new, &edits);
        compared(&old, &old, &[]);
    }
    assert!(other_lengths > 3, "the edits moved text to other pages");
}

/// Holds `new` and `old` to differ in `expected` the other way round, in
/// whatever order: what moved stands elsewhere among the rest then.
#[track_caller]
fn the_other_way(old: &Document, new: &Document, expected: &[Made]) {
    let sorted = |mut made: Vec<Made>| {
        made.sort_by(|a, b| (&a.1, &a.2).cmp(&(&b.1, &b.2)));
        made
    };
    let comparison = new.compare_text(old).unwrap();
    let mut expected = undone(expected);
    // A change of format reads the same both ways, and is found in the order
    // of the words, whichever is first.
    expected = sorted(expected);
    assert_eq!(sorted(found(&comparison)), expected);
    assert_eq!(comparison.warnings, vec![]);
}

/// The same of documents of one page or two, where the lines of a paragraph
/// that a page's end leaves alone at its foot, or at the head of the next,
/// stand in a margin as a head and a page's number do, and no other page says
/// whether they run: they are the text's, whether the two documents are set
/// alike or not, and a head and a number are compared with the other's.
#[test]
fn known_edits_to_a_short_document_are_found() {
    let headed = Setting {
        head: "Second Quarter",
        foot: "Page # of ##",
        ..PLAIN
    };
    let mut lengths = [0usize; 3];
    for seed in 0..60u64 {
        let mut numbers = Numbers(seed * 389 + 17);
        let words = 12 + numbers.below(40);
        let text = prose(&mut numbers, 6, words);
        let (edited, edits) = edit(&mut numbers, &text);
        let all: usize = broken(&text.concat(), PLAIN.width).len();
        let mut setting = |setting: Setting| Setting {
            // One page or two: from the top of the one to near the foot of the
            // other.
            lines: (all / 2 + 6 + numbers.below(all / 2 + 4)).min(43),
            width: 52 + numbers.below(12),
            ..setting
        };
        let (from, other) = if seed % 2 == 0 {
            (setting(PLAIN), setting(PLAIN))
        } else {
            (setting(headed), setting(headed))
        };
        let to = if seed % 3 == 0 { from } else { other };
        let (old, new) = (set(&text, from), set(&edited, to));
        for document in [&old, &new] {
            lengths[usize::try_from(document.page_count()).unwrap().min(3) - 1] += 1;
        }
        both_ways(&old, &new, &edits);
    }
    assert!(lengths[0] > 10 && lengths[1] > 10, "{lengths:?}");
}

/// A text edited in every way.
struct EditedInAllWays {
    text: Vec<Vec<String>>,
    edited: Vec<Vec<String>>,
    /// How each word of `edited` looks; all of `text` is [`BOOK`].
    looks: Vec<Vec<Look>>,
    /// What was done, in the order of the new text.
    edits: Vec<Made>,
    /// How the words of each change of format among them look, in order.
    set_apart: Vec<Look>,
}

impl EditedInAllWays {
    /// The two texts set, the old as `from` says and the new as `to`.
    fn set(&self, from: Setting, to: Setting) -> (Document, Document) {
        let look = |paragraph: usize, word: usize| self.looks[paragraph][word];
        (set(&self.text, from), set_in(&self.edited, look, to))
    }
}

/// Fourteen paragraphs of which one is moved down and two are moved up as one,
/// words of some are set in another font, size or colour, and some whole, and
/// words of others are put in, taken out and replaced, of one that moved too.
fn edited_in_all_ways(seed: u64) -> EditedInAllWays {
    // The paragraphs of the new text by their numbers in the old, those that
    // moved together in one group.
    let order: [(&[usize], bool); 6] = [
        (&[0], false),
        (&[10, 11], true),
        (&[1, 3, 4, 5, 6, 7, 8], false),
        (&[2], true),
        (&[9], false),
        (&[12, 13], false),
    ];
    // Which words of which paragraph look another way.
    let look = |paragraph: usize, word: usize| match (paragraph, word) {
        (2, _) => SMALL,
        (5, _) => RED,
        (6, 20..=31) => BOLD,
        (8, 0..=4 | 40..=69) => RED,
        (11, 3..=9) => SMALL,
        (12, 60..=69) => BOLD,
        _ => BOOK,
    };
    let mut numbers = Numbers(seed * 977 + 11);
    let text = prose(&mut numbers, 14, 70);
    let mut edited: Vec<Vec<String>> = Vec::new();
    let mut edits: Vec<Made> = Vec::new();
    let mut looks: Vec<Vec<Look>> = Vec::new();
    let mut set_apart: Vec<Look> = Vec::new();
    for (group, is_moved) in order {
        let before = edits.len();
        let first = edited.len();
        for at in group {
            let paragraph = &text[*at];
            let (words, made) = if at % 3 == 1 {
                edit_words(&mut numbers, paragraph)
            } else {
                (paragraph.clone(), Vec::new())
            };
            let own: Vec<Look> = (0..words.len()).map(|word| look(*at, word)).collect();
            edits.extend(made);
            let mut start = 0usize;
            for same in own.chunk_by(|a, b| a == b) {
                let end = start + same.len();
                if same[0] != BOOK {
                    edits.push(reset(&words[start..end].join(" ")));
                    set_apart.push(same[0]);
                }
                start = end;
            }
            edited.push(words);
            looks.push(own);
        }
        if is_moved {
            let olds: Vec<String> = group.iter().map(|at| text[*at].join(" ")).collect();
            let news: Vec<String> = edited[first..].iter().map(|p| p.join(" ")).collect();
            edits.insert(before, moved(&olds.join(" "), &news.join(" ")));
        }
    }
    EditedInAllWays {
        text,
        edited,
        looks,
        edits,
        set_apart,
    }
}

/// How a text is set by [`moves_and_format_changes_are_classed`] and
/// [`reports_and_annotations`]: plain, as a book and as a tagged report, and
/// the new one narrower, or not tagged.
fn four_settings() -> [(Setting, Setting); 4] {
    let book = Setting {
        head: "A Treatise On Columns",
        foot: "#",
        ..PLAIN
    };
    let report = Setting {
        head: "Second Quarter",
        foot: "Page # of ##",
        tagged: true,
        ..PLAIN
    };
    let narrow = |setting| Setting {
        width: 51,
        ..setting
    };
    let untagged = Setting {
        tagged: false,
        ..narrow(report)
    };
    [
        (PLAIN, PLAIN),
        (book, narrow(book)),
        (report, report),
        (report, untagged),
    ]
}

/// **Generated pairs with known moves and format changes yield exactly
/// those**: a paragraph moved down, two moved up as one, words of some
/// paragraphs in another font, size or colour and whole ones too, among edits
/// to the words of others and of one that moved, through texts of several
/// pages, tagged and not, set to another width.
#[test]
fn moves_and_format_changes_are_classed() {
    for (seed, (from, to)) in (0..).zip(four_settings().into_iter().cycle().take(8)) {
        let made = edited_in_all_ways(seed);
        let (old, new) = made.set(from, to);
        let changes = compared(&old, &new, &made.edits);
        let formats = changes.iter().filter(|c| c.class == ChangeClass::Format);
        let formats: Vec<(ChangeFormat, ChangeFormat)> = formats
            .map(|c| (c.old.format.clone().unwrap(), c.new.format.clone().unwrap()))
            .collect();
        let of = |look: Look| ChangeFormat {
            font: Some(
                if look.font == "F1" {
                    "Helvetica"
                } else {
                    "Helvetica-Bold"
                }
                .to_owned(),
            ),
            size: look.size,
            color: Some(if look.color == RED.color {
                [204, 0, 51]
            } else {
                [0, 0, 0]
            }),
        };
        let looks = made.set_apart.iter();
        let expected_formats: Vec<_> = looks.map(|look| (of(BOOK), of(*look))).collect();
        assert_eq!(formats, expected_formats);
        let others = changes.iter().filter(|c| c.class != ChangeClass::Format);
        assert!(others
            .flat_map(|c| [&c.old, &c.new])
            .all(|side| side.format.is_none()));
        the_other_way(&old, &new, &made.edits);
    }
}

/// **The report re-reads to the edits, and the marks are over them**: pairs
/// edited in every way, their comparison read back from the JSON and from the
/// lines, and either document with the changes marked on its pages a strictly
/// valid file, whose annotations have each change's quads, or stand where its
/// words would, and say what it is.
#[test]
fn reports_and_annotations() {
    for (seed, (from, to)) in (40..).zip(four_settings()) {
        let made = edited_in_all_ways(seed);
        let (old, new) = made.set(from, to);
        let comparison = old.compare_text(&new).unwrap();

        let read = read_json(&comparison.serialize(ComparisonFormat::Json));
        assert_eq!(found(&read), made.edits);
        let ((read, there), (comparison_alone, here)) = (corners(&read), corners(&comparison));
        assert_eq!(read, comparison_alone);
        assert_eq!(there.len(), here.len());
        let mut off = there
            .iter()
            .zip(&here)
            .map(|(there, here)| (there - here).abs());
        assert!(off.all(|off| off < 0.000_6), "to three decimals");

        let read = read_lines(&comparison.serialize(ComparisonFormat::Text));
        let expected: Vec<Read> = comparison.changes.iter().map(Read::of).collect();
        assert_eq!(read, expected);
        let words: Vec<Made> = read.into_iter().map(|read| read.made).collect();
        assert_eq!(words, made.edits);

        marked(&old, ComparedDocument::Old, &comparison);
        marked(&new, ComparedDocument::New, &comparison);
    }
}

/// Edits to a text a converter sets, with headings and a list: found as they
/// were made, and after them the number of the item put in, which such a list
/// draws beside its text and not in it.
#[cfg(feature = "markdown")]
#[test]
fn known_edits_to_a_converted_document_are_found() {
    let convert = |text: &str| {
        let options = OpenOptions::default();
        let document = Document::open_markdown(text.as_bytes().to_vec(), &options).unwrap();
        written_support::synthesised("a Markdown document", document)
    };
    let text = "# The plan\n\nIt has *three* steps, and each step has an owner.\n\n\
                1. Write it down.\n2. Read it to somebody else.\n3. Keep it short.\n\n\
                ## What it costs\n\nTwelve for paper and 30 for ink. Nothing here is urgent.\n";
    let edited = text
        .replace("three", "four")
        .replace("somebody else", "two friends")
        .replace("3. Keep it short.\n", "3. Keep it short.\n4. Burn it.\n")
        .replace("30", "35")
        .replace("Nothing here is urgent.", "Nothing is urgent.");
    let (old, new) = (convert(text), convert(&edited));
    both_ways(
        &old,
        &new,
        &[
            replaced("three", "four"),
            replaced("somebody else", "two friends"),
            inserted("Burn it."),
            replaced("30", "35"),
            deleted("here"),
            inserted("4."),
        ],
    );
}

// ---- the lines that stand on the pages ----------------------------------------

/// **A running head changed is one change, on every page that has it, and a
/// page's number is none**: the same edit to the text as before, with the head
/// changed and the text two pages longer.
#[test]
fn a_running_head_changed_is_one_change_on_every_page() {
    let mut numbers = Numbers(41);
    let text = prose(&mut numbers, 12, 70);
    let mut longer = text.clone();
    let put: Vec<Vec<String>> = (0..5)
        .map(|_| {
            let mut words: Vec<String> = (0..60).map(|_| new_word(&mut numbers)).collect();
            words[59].push('.');
            words
        })
        .collect();
    longer.splice(6..6, put.iter().cloned());
    let put: Vec<String> = put.iter().map(|paragraph| paragraph.join(" ")).collect();
    let put = inserted(&put.join(" "));

    for tagged in [false, true] {
        let setting = |head, foot| Setting {
            head,
            foot,
            tagged,
            ..PLAIN
        };
        let old = set(&text, setting("The first draft", "Page # of ##"));
        let same = set(&longer, setting("The first draft", "Page # of ##"));
        assert!(same.page_count() > old.page_count());
        both_ways(&old, &same, std::slice::from_ref(&put));

        // The head's word, and the words round the number, on all the pages.
        let new = set(&longer, setting("The second draft", "- # -"));
        let comparison = old.compare_text(&new).unwrap();
        assert_eq!(
            found(&comparison),
            [
                put.clone(),
                replaced("first", "second"),
                replaced("Page", "-"),
                replaced("of 3", "-"),
            ]
        );
        let [_, head, before, after] = comparison.changes.as_slice() else {
            unreachable!();
        };
        let on =
            |regions: &[ChangeRegion]| -> Vec<u32> { regions.iter().map(|r| r.page).collect() };
        let all = |document: &Document| (0..document.page_count()).collect::<Vec<u32>>();
        for change in [head, before, after] {
            assert_eq!(on(&change.old.regions), all(&old));
            assert_eq!(on(&change.new.regions), all(&new));
        }
        let (olds, news) = (texts(&old), texts(&new));
        let all_read = |texts: &[TextPage], regions, word: &str| {
            assert!(under(texts, regions).iter().all(|under| under == word));
        };
        all_read(&olds, &head.old.regions, "first");
        all_read(&news, &head.new.regions, "second");
        all_read(&olds, &after.old.regions, "of 3");
    }
}

/// What one page has and the page of the same text has not is a change,
/// though another page has it: a line at the foot of one page of two, and a
/// number that does not go up with the pages.
#[test]
fn a_line_missing_from_one_page_is_a_change() {
    let build = |feet: [&str; 4], label: &str| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        let mut numbers = Numbers(3);
        for (at, foot) in feet.iter().enumerate() {
            let text = prose(&mut numbers, 1, 60);
            builder.add_page(612.0, 792.0, |page| {
                for (row, line) in broken(&text[0], 60).iter().enumerate() {
                    draw_line(page, line, 700.0 - LEADING * row as f64, false);
                }
                draw_aside(page, 72.0, 760.0, "Section 4", false);
                draw_aside(page, 72.0, 40.0, foot, false);
                draw_aside(page, 520.0, 40.0, &(at + 7).to_string(), false);
            });
        }
        authored(label, builder.finish())
    };
    let signed = "Initials: ____";
    let old = build([signed; 4], "a line at the foot of every page");
    let new = build([signed, "", signed, signed], "and of every page but one");
    let changes = compared(&old, &new, &[deleted(signed)]);
    assert_eq!(changes[0].old.regions[0].page, 1);
    // Where it stood, on the page that has its page's text.
    let place = changes[0].new.place.unwrap();
    assert_eq!(place.page, 1);
    assert_eq!(place.quad.ll, changes[0].old.regions[0].quad.ll);
    both_ways(&old, &new, &[deleted(signed)]);
}

/// The notes at the foot of the pages are compared apart from the text above
/// them: a note that goes to the next page with its mark is no change, and a
/// word changed in it is one, after those of the text.
#[test]
fn notes_are_compared_with_the_notes() {
    let build = |put: &str, first: &str, rows: usize, label: &str| {
        let mut numbers = Numbers(17);
        let text = prose(&mut numbers, 1, 420).remove(0).join(" ");
        let marked = |at: usize| text.char_indices().nth(at).unwrap().0;
        let cut = marked(900);
        let end = text[cut..].find(' ').unwrap() + cut;
        let words: Vec<String> = format!("{put}{}<1>{}", &text[..end], &text[end..])
            .split(' ')
            .map(str::to_owned)
            .collect();
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for lines in broken(&words, 62).chunks(rows) {
            builder.add_page(612.0, 792.0, |page| {
                for (row, line) in lines.iter().enumerate() {
                    let y = 700.0 - LEADING * row as f64;
                    let line = line.join(" ");
                    let Some((before, after)) = line.split_once("<1>") else {
                        page.text(b"F1", SIZE, 72.0, y, &line);
                        continue;
                    };
                    page.raw(
                        format!(
                            "BT /F1 {SIZE} Tf 72 {y} Td ({before}) Tj /F1 6 Tf 4 Ts (1) Tj \
                             0 Ts /F1 {SIZE} Tf ({after}) Tj ET\n\
                             0.5 w 72 120 m 222 120 l S\n\
                             BT /F1 5 Tf 72 105 Td 3 Ts (1) Tj 0 Ts /F1 8 Tf ( {first}) Tj ET\n\
                             BT /F1 8 Tf 72 95 Td (of the page it annotates.) Tj ET\n"
                        )
                        .as_bytes(),
                    );
                }
            });
        }
        authored(label, builder.finish())
    };
    let old = build(
        "",
        "The first note, at the foot",
        22,
        "a note on the first page",
    );
    let new = build(
        "bagox bagux bagix ",
        "The only note, at the foot",
        12,
        "the note on the second page",
    );
    assert!(old.page_count() < new.page_count());
    both_ways(
        &old,
        &new,
        &[inserted("bagox bagux bagix"), replaced("first", "only")],
    );
}

/// A block two documents read in two flows is compared with the one it is: a
/// title in the margin of a two-page document, which stands on its page as far
/// as two pages can say, is the text's in one of three.
#[test]
fn a_block_read_two_ways_is_one_block() {
    let build = |title: &str, count: usize, label: &str| {
        let mut numbers = Numbers(23);
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for at in 0..count {
            let text = prose(&mut numbers, 1, 60);
            builder.add_page(612.0, 792.0, |page| {
                if at == 0 {
                    page.text(b"F1", 20.0, 72.0, 760.0, title);
                }
                for (row, line) in broken(&text[0], 60).iter().enumerate() {
                    draw_line(page, line, 680.0 - LEADING * row as f64, false);
                }
            });
        }
        authored(label, builder.finish())
    };
    let two = build(
        "A plan for the long winter",
        2,
        "a title on the first of two",
    );
    let three = build(
        "A plan for the short winter",
        3,
        "a title on the first of three",
    );
    let changes = two.compare_text(&three).unwrap().changes;
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(changes[0].new.text, "short");
    assert_eq!(changes[0].old.text, "long");
    assert_eq!(changes[1].class, ChangeClass::Insert);
    assert!(changes[1].new.regions.iter().all(|region| region.page == 2));
}

// ---- what moved -----------------------------------------------------------------

/// Paragraphs put in another order, whatever that is, are moved and nothing
/// else: as many as are no part of the longest chain both orders have.
#[test]
fn paragraphs_in_another_order_are_moved() {
    for seed in 0..12u64 {
        let mut numbers = Numbers(seed * 101 + 3);
        let text = prose(&mut numbers, 12, 40);
        let mut order: Vec<usize> = (0..text.len()).collect();
        for _ in 0..1 + seed / 2 {
            let taken = order.remove(numbers.below(order.len()));
            order.insert(numbers.below(order.len() + 1), taken);
        }
        let mut longest = vec![0usize; order.len()];
        for at in 0..order.len() {
            let before = (0..at).filter(|before| order[*before] < order[at]);
            longest[at] = 1 + before.map(|before| longest[before]).max().unwrap_or(0);
        }
        let kept = longest.into_iter().max().unwrap();
        let put: Vec<Vec<String>> = order.iter().map(|at| text[*at].clone()).collect();
        let (old, new) = (set(&text, PLAIN), set(&put, PLAIN));
        for (old, new) in [(&old, &new), (&new, &old)] {
            let comparison = old.compare_text(new).unwrap();
            let mut words = 0;
            for (class, old, new) in found(&comparison) {
                assert_eq!((class, &old), (ChangeClass::Move, &new), "{order:?}");
                words += old.split(' ').count();
            }
            assert_eq!(words, 40 * (text.len() - kept), "{order:?}");
        }
    }
}

/// A sentence is moved by itself, past the others of its paragraph and into
/// another one, with what was changed in it a change of its own; one of three
/// words is said twice by chance, and is no more than deleted and inserted.
#[test]
fn a_sentence_moves_and_a_few_words_do_not() {
    let old = lines(&[
        &[
            "Nobody saw the ship leave the harbour. The night was",
            "cold, and the lamps on the quay had long gone out.",
            "It was late. We went home by the shore road.",
        ],
        &["In the morning the harbour was full of talk."],
    ]);
    let new = lines(&[
        &[
            "It was late. The night was cold, and the lamps on the",
            "quay had long gone out. We went home by the shore",
            "road.",
        ],
        &[
            "In the morning the harbour was full of talk. Nobody",
            "saw the last ship leave the harbour.",
        ],
    ]);
    let made = [
        inserted("It was late."),
        deleted("It was late."),
        moved(
            "Nobody saw the ship leave the harbour.",
            "Nobody saw the last ship leave the harbour.",
        ),
        inserted("last"),
    ];
    compared(&old, &new, &made);
    the_other_way(&old, &new, &made);
}

/// A whole block is moved however short it is, where it took the place of
/// nothing and left its own to nothing; one that stands where another was is
/// that one replaced.
#[test]
fn a_heading_moves_alone() {
    let (hall, road): (&[&str], &[&str]) = (
        &["The hall was cold and dark that night,", "and nobody came."],
        &["We went home by the shore road, late,", "and told no one."],
    );
    let old = lines(&[&["Summary"], hall, road]);
    let new = lines(&[hall, &["Summary"], road]);
    both_ways(&old, &new, &[moved("Summary", "Summary")]);
    let new = lines(&[&["Overview"], hall, &["Summary"], road]);
    both_ways(
        &old,
        &new,
        &[replaced("Summary", "Overview"), inserted("Summary")],
    );
}

/// What a document says again and again moves with the text it stands by,
/// edited or not, and by itself where it moves alone, the first of several to
/// where the first is.
#[test]
fn a_text_said_twice_is_moved_as_often() {
    let notice = "See the table below for details.";
    let hall: &[&str] = &["The hall was cold and dark that night,", "and nobody came."];
    let road: &[&str] = &["We went home by the shore road, late,", "and told no one."];
    let talk: &[&str] = &["In the morning the harbour was full", "of talk of it."];
    let old = lines(&[&[notice], hall, road, &[notice], talk]);
    let new = lines(&[hall, &[notice], road, talk, &[notice]]);
    both_ways(&old, &new, &[moved(notice, notice), moved(notice, notice)]);

    fn with<'t>(text: &[&'t str], last: &'t str) -> Vec<&'t str> {
        [text, &[last]].concat()
    }
    let old = lines(&[&with(hall, notice), &with(road, notice), talk]);
    for (said, edits) in [
        (notice, vec![]),
        (
            "See the table above for details.",
            vec![replaced("below", "above")],
        ),
    ] {
        let new = lines(&[&with(road, notice), talk, &with(hall, said)]);
        let whole = |last: &str| with(hall, last).join(" ");
        let made = [vec![moved(&whole(notice), &whole(said))], edits].concat();
        compared(&old, &new, &made);
        the_other_way(&old, &new, &made);
    }
}

/// Pages moved with all that stands on them are their text moved: neither
/// their own heads nor the numbers of the pages after are a change.
#[test]
fn a_page_moves_with_its_head_and_number() {
    let text = prose(&mut Numbers(31), 5, 60);
    let bound = |order: [usize; 5]| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for (at, chapter) in order.into_iter().enumerate() {
            builder.add_page(612.0, 792.0, |page| {
                let head = format!("Of the {} chapter", word(chapter));
                draw_aside(page, 72.0, 760.0, &head, true);
                for (row, line) in broken(&text[chapter], 60).iter().enumerate() {
                    draw_line(page, line, 700.0 - LEADING * row as f64, false);
                }
                draw_aside(page, 300.0, 40.0, &(at + 1).to_string(), true);
            });
        }
        authored("chapters bound in some order", builder.finish())
    };
    let words = text[1].join(" ");
    let changes = compared(
        &bound([0, 1, 2, 3, 4]),
        &bound([0, 2, 3, 1, 4]),
        &[moved(&words, &words)],
    );
    assert!(changes[0].old.regions.iter().all(|region| region.page == 1));
    assert!(changes[0].new.regions.iter().all(|region| region.page == 3));
}

/// A page of paragraphs, with a mark after the first of them and the note it
/// is of at the foot, where there is one.
fn noted(paragraphs: &[&str], note: Option<&str>) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        for (row, text) in paragraphs.iter().enumerate() {
            let y = 600.0 - 40.0 * row as f64;
            let mark = note.filter(|_| row == 0);
            let mark = mark.map_or("", |_| "/F1 6 Tf 4 Ts (1) Tj 0 Ts");
            let shown = format!("BT /F1 {SIZE} Tf 72 {y} Td ({text}) Tj {mark} ET\n");
            page.raw(shown.as_bytes());
        }
        if let Some(note) = note {
            page.raw(
                format!(
                    "0.5 w 72 120 m 222 120 l S\n\
                     BT /F1 5 Tf 72 105 Td 3 Ts (1) Tj 0 Ts /F1 8 Tf ( {note}) Tj ET\n"
                )
                .as_bytes(),
            );
        }
    });
    authored("a page with a note", builder.finish())
}

/// A paragraph made a note is moved to it, and set smaller; the last of its
/// page, which is where a note stands, is only read another way.
#[test]
fn a_paragraph_made_a_note_is_moved_from_where_it_stood() {
    let (first, last) = (
        "We went home by the shore road that evening.",
        "In the morning the harbour was full of talk.",
    );
    let hall = "The hall was cold and dark.";
    let new = noted(&[first, last], Some(hall));
    both_ways(
        &noted(&[first, hall, last], None),
        &new,
        &[
            inserted("1"),
            moved(hall, &format!("1 {hall}")),
            inserted("1"),
            reset(hall),
        ],
    );
    both_ways(
        &noted(&[first, last, hall], None),
        &new,
        &[inserted("1"), inserted("1"), reset(hall)],
    );
}

/// What stands on one page and runs through no text is moved to another page,
/// or into the text there, and is no change where its page's text is.
#[test]
fn a_line_that_stands_on_another_page_is_moved() {
    let stamp = "Received by the registry on Monday";
    let text = prose(&mut Numbers(37), 4, 60);
    let build = |stamped: usize, in_text: bool, label: &str| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for (at, paragraph) in text.iter().enumerate() {
            builder.add_page(612.0, 792.0, |page| {
                for (row, line) in broken(paragraph, 60).iter().enumerate() {
                    draw_line(page, line, 700.0 - LEADING * row as f64, false);
                }
                if at == stamped && in_text {
                    page.text(b"F1", 9.0, 72.0, 500.0, stamp);
                } else if at == stamped {
                    draw_aside(page, 72.0, 500.0, stamp, true);
                }
            });
        }
        authored(label, builder.finish())
    };
    let old = build(0, false, "a stamp on the first page");
    both_ways(
        &old,
        &build(2, false, "and on the third"),
        &[moved(stamp, stamp)],
    );
    both_ways(
        &old,
        &build(2, true, "and in the third page's text"),
        &[moved(stamp, stamp)],
    );
    both_ways(&old, &build(0, true, "and in the first page's text"), &[]);
}

// ---- what is set another way -------------------------------------------------------

/// One page drawn by `content`, in Helvetica (`/F1`) and its bold (`/F2`).
fn shown(content: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_base_font(b"F2", b"Helvetica-Bold");
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    authored("text shown by hand", builder.finish())
}

/// What writers state in other ways and nobody sees is no other format: a
/// size rounded to a printer's dots, a size the text matrix gives, one colour
/// in two colour spaces, and a colour text is only stroked in where it is
/// filled.
#[test]
fn one_look_stated_two_ways_is_no_change() {
    let old = shown("BT /F1 11 Tf 72 600 Td 0.2 0.4 0.6 rg (One word and another.) Tj ET");
    for same in [
        "q 0.24 0 0 0.24 0 0 cm BT /F1 46 Tf 300 2500 Td 0.2 0.4 0.6 rg \
         (One word and another.) Tj ET Q",
        "BT /F1 1 Tf 11 0 0 11 72 600 Tm /DeviceRGB cs 0.2 0.4 0.6 sc \
         (One word and another.) Tj ET",
        "BT /F1 11 Tf 72 600 Td 1 0 0 RG 0.2 0.4 0.6 rg (One word and another.) Tj ET",
    ] {
        both_ways(&old, &shown(same), &[]);
    }
    let stroked = shown("BT /F1 11 Tf 72 600 Td 1 0 0 RG 1 Tr (One word and another.) Tj ET");
    let changes = compared(&old, &stroked, &[reset("One word and another.")]);
    let color = |side: &ChangeSide| side.format.as_ref().unwrap().color;
    assert_eq!(color(&changes[0].old), Some([51, 102, 153]));
    assert_eq!(color(&changes[0].new), Some([255, 0, 0]));
    // Text no one sees is of no colour.
    let hidden = shown("BT /F1 11 Tf 72 600 Td 3 Tr (One word and another.) Tj ET");
    let changes = compared(&old, &hidden, &[reset("One word and another.")]);
    assert_eq!(color(&changes[0].new), None);
}

/// A word a part of which is set another way is one change, with how the first
/// letter of that part is set, and its punctuation is another word.
#[test]
fn a_part_of_a_word_set_another_way_is_the_word() {
    let old = shown("BT /F1 11 Tf 72 600 Td (An unbelievable, true tale.) Tj ET");
    let new = shown(
        "BT /F1 11 Tf 72 600 Td (An un) Tj /F2 11 Tf (believ) Tj /F1 11 Tf (able, true tale.) \
         Tj ET",
    );
    both_ways(&old, &new, &[reset("unbelievable")]);
    let change = &old.compare_text(&new).unwrap().changes[0];
    let font = |side: &ChangeSide| side.format.as_ref().and_then(|format| format.font.clone());
    assert_eq!(font(&change.old).as_deref(), Some("Helvetica"));
    assert_eq!(font(&change.new).as_deref(), Some("Helvetica-Bold"));
}

/// A text set anew in another face is one change of format, whatever was
/// edited in it, and the edits stand beside it.
#[test]
fn a_text_set_in_another_face_is_one_change() {
    let mut numbers = Numbers(43);
    let text = prose(&mut numbers, 6, 70);
    let (edited, edits) = edit(&mut numbers, &text);
    let old = set(&text, PLAIN);
    let new = set_in(&edited, |_, _| BOLD, PLAIN);
    let changes = compared_but(&old, &new, ChangeClass::Format, &edits);
    let [change] = changes.as_slice() else {
        panic!("{changes:?}");
    };
    // The words both have, which is all of the text but for the edits.
    assert_eq!(change.old.text, change.new.text);
    let count = |text: &str| text.split(' ').filter(|word| !word.is_empty()).count();
    let gone: usize = edits.iter().map(|(_, old, _)| count(old)).sum();
    let all: usize = text.iter().map(Vec::len).sum();
    assert_eq!(count(&change.old.text), all - gone);
}

/// A running head set another way is one change on every page, whether its
/// words are the same or not.
#[test]
fn a_running_head_set_another_way_is_one_change() {
    let text = prose(&mut Numbers(47), 12, 70);
    let setting = |head, head_font, tagged| Setting {
        head,
        head_font,
        foot: "#",
        tagged,
        ..PLAIN
    };
    for tagged in [false, true] {
        let old = set(&text, setting("The first draft", "F1", tagged));
        let bold = set(&text, setting("The first draft", "F2", tagged));
        assert!(old.page_count() > 2);
        let all: Vec<u32> = (0..old.page_count()).collect();
        let on =
            |regions: &[ChangeRegion]| -> Vec<u32> { regions.iter().map(|r| r.page).collect() };
        let comparison = old.compare_text(&bold).unwrap();
        assert_eq!(found(&comparison), [reset("The first draft")]);
        let change = &comparison.changes[0];
        assert_eq!(
            (on(&change.old.regions), on(&change.new.regions)),
            (all.clone(), all.clone())
        );

        let new = set(&text, setting("The second draft", "F2", tagged));
        let comparison = old.compare_text(&new).unwrap();
        assert_eq!(
            found(&comparison),
            [replaced("first", "second"), reset("The draft")]
        );
        // Two words of it, on each page.
        let change = &comparison.changes[1];
        assert_eq!(change.old.regions.len(), 2 * all.len());
        assert!(change.old.format.is_some() && change.new.format.is_some());
    }
}

// ---- the report -----------------------------------------------------------------------

/// `comparison` with no quad, and the corners of all of them in order.
fn corners(comparison: &Comparison) -> (Comparison, Vec<f64>) {
    let mut comparison = comparison.clone();
    let mut corners = Vec::new();
    for change in &mut comparison.changes {
        for side in [&mut change.old, &mut change.new] {
            for region in side.regions.iter_mut().chain(&mut side.place) {
                let Quad { ul, ur, ll, lr } = &mut region.quad;
                for corner in [ul, ur, ll, lr] {
                    corners.extend([corner.0, corner.1]);
                    *corner = (0.0, 0.0);
                }
            }
        }
    }
    (comparison, corners)
}

/// The comparison a JSON report says.
fn read_json(report: &str) -> Comparison {
    let report = text_support::parse(report).unwrap();
    let string = |json: &Json, key: &str| json.get(key).unwrap().str().unwrap().to_owned();
    assert_eq!(string(&report, "format"), "tinker-pdf/comparison");
    let version = report.get("version").and_then(Json::num);
    assert_eq!(version, Some(f64::from(COMPARISON_FORMAT_VERSION)));
    let region = |json: &Json| {
        let corners = json.get("quad").unwrap().arr().unwrap();
        let corners: Vec<f64> = corners.iter().map(|at| at.num().unwrap()).collect();
        let [ulx, uly, urx, ury, llx, lly, lrx, lry] = corners[..] else {
            panic!("{corners:?}");
        };
        ChangeRegion {
            page: json.get("page").unwrap().num().unwrap() as u32,
            quad: Quad {
                ul: (ulx, uly),
                ur: (urx, ury),
                ll: (llx, lly),
                lr: (lrx, lry),
            },
        }
    };
    let format = |json: &Json| ChangeFormat {
        font: json.get("font").unwrap().str().map(str::to_owned),
        size: json.get("size").unwrap().num().unwrap(),
        color: json.get("color").unwrap().arr().map(|parts| {
            let parts: Vec<u8> = parts.iter().map(|p| p.num().unwrap() as u8).collect();
            parts.try_into().unwrap()
        }),
    };
    let side = |json: &Json| ChangeSide {
        text: string(json, "text"),
        regions: json
            .get("regions")
            .unwrap()
            .arr()
            .unwrap()
            .iter()
            .map(region)
            .collect(),
        place: json.get("place").map(region),
        format: json.get("format").map(format),
    };
    let change = |json: &Json| ComparisonChange {
        class: match string(json, "class").as_str() {
            "insert" => ChangeClass::Insert,
            "delete" => ChangeClass::Delete,
            "replace" => ChangeClass::Replace,
            "move" => ChangeClass::Move,
            "format" => ChangeClass::Format,
            other => panic!("{other}"),
        },
        old: side(json.get("old").unwrap()),
        new: side(json.get("new").unwrap()),
    };
    assert_eq!(report.get("warnings"), Some(&Json::Array(Vec::new())));
    Comparison {
        changes: report
            .get("changes")
            .unwrap()
            .arr()
            .unwrap()
            .iter()
            .map(change)
            .collect(),
        warnings: Vec::new(),
    }
}

/// A change as the lines of a report say it.
#[derive(Debug, PartialEq)]
struct Read {
    made: Made,
    /// The pages it is on in the old document, from 1, and those in the new
    /// one.
    pages: [BTreeSet<u32>; 2],
    /// How the words are set in each, of a change of format.
    formats: Option<[ChangeFormat; 2]>,
}

impl Read {
    /// What the lines are to say of `change`.
    fn of(change: &ComparisonChange) -> Read {
        let sides = [&change.old, &change.new];
        Read {
            made: (
                change.class,
                change.old.text.clone(),
                change.new.text.clone(),
            ),
            pages: sides.map(|side| {
                let regions = side.regions.iter().chain(&side.place);
                regions.map(|region| region.page + 1).collect()
            }),
            formats: change
                .old
                .format
                .clone()
                .zip(change.new.format.clone())
                .map(Into::into),
        }
    }
}

/// The changes the lines of a report say.
fn read_lines(report: &str) -> Vec<Read> {
    let pages = |text: &str| -> BTreeSet<u32> {
        let list = text.strip_prefix("pages ").or(text.strip_prefix("page "));
        let ranges = list.unwrap().split(", ").map(|range| {
            let (first, last) = range.split_once('-').unwrap_or((range, range));
            first.parse::<u32>().unwrap()..=last.parse::<u32>().unwrap()
        });
        ranges.flatten().collect()
    };
    let format = |text: &str| {
        let [font, size, color] = text.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{text}");
        };
        let part = |at: usize| u8::from_str_radix(&color[at..at + 2], 16).unwrap();
        assert!(color.starts_with('#') && color.len() == 7, "{color}");
        ChangeFormat {
            font: Some(font.to_owned()),
            size: size.parse().unwrap(),
            color: Some([part(1), part(3), part(5)]),
        }
    };
    let mut lines = report.lines().peekable();
    let mut all = Vec::new();
    while let Some(heading) = lines.next() {
        let (on, what) = heading.rsplit_once(": ").unwrap();
        let (before, now) = on.split_once(", now ").unwrap_or((on, on));
        let class = match what {
            "inserted" => ChangeClass::Insert,
            "deleted" => ChangeClass::Delete,
            "replaced" => ChangeClass::Replace,
            "moved" => ChangeClass::Move,
            "set another way" => ChangeClass::Format,
            other => panic!("{other}"),
        };
        let mut words = [String::new(), String::new()];
        if let Some(both) = lines.next_if(|line| line.starts_with("  ")) {
            words = [both[2..].to_owned(), both[2..].to_owned()];
        } else {
            for (words, sign) in words.iter_mut().zip(["- ", "+ "]) {
                if let Some(line) = lines.next_if(|line| line.starts_with(sign)) {
                    *words = line[2..].to_owned();
                }
            }
        }
        let [old, new] = words;
        let formats = (class == ChangeClass::Format).then(|| {
            ["- in ", "+ in "].map(|s| format(lines.next().unwrap().strip_prefix(s).unwrap()))
        });
        all.push(Read {
            made: (class, old, new),
            pages: [pages(before), pages(now)],
            formats,
        });
    }
    all
}

/// **A revision is compared as any document is**: a file whose text was edited
/// and saved as an update has its first revision's changes in it, those the two
/// texts have as files of their own, and so has one that is encrypted, which
/// the revision needs no password for again.
#[test]
fn a_revision_is_compared_with_the_document_as_it_is() {
    let made = edited_in_all_ways(3);
    let (old, new) = made.set(PLAIN, PLAIN);
    let update = |first: &Document| {
        let mut editor = first.editor();
        let pages = first.page_count();
        for page in 0..new.page_count() {
            assert!(editor.import_page(new.cos(), page, pages + page).is_some());
        }
        for _ in 0..pages {
            assert!(editor.delete_page(0));
        }
        editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        })
    };
    let held = |updated: &Document| {
        removed_support::none_is_left("the first text's pages", updated.cos());
        assert_eq!(updated.revision_count(), 2);
        let first = updated.at_revision(1).unwrap();
        assert_eq!(first.compare_text(updated), old.compare_text(&new));
        assert_eq!(first.compare_text(&old), Ok(Comparison::default()));
        assert_eq!(updated.compare_text(&new), Ok(Comparison::default()));
        compared(&first, updated, &made.edits);
    };
    held(&authored("a text updated in its file", update(&old)));

    let locked = old.editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: "one".to_owned(),
            owner_password: "two".to_owned(),
            permissions: -4,
            entropy: [0x31; 48],
        }),
        ..WriteOptions::default()
    });
    let key = |bytes: Vec<u8>| Locked {
        bytes,
        key: Key::Password("one"),
    };
    let first = authored("a text encrypted", key(locked));
    let updated = update(&first);
    held(&authored(
        "an encrypted text updated in its file",
        key(updated),
    ));
}

// ---- the marks ------------------------------------------------------------------------

/// Marks `comparison`'s changes on `document`, which of its two `which` says,
/// holds the file that makes to the strict validator, and each mark to its
/// change.
#[track_caller]
fn marked(document: &Document, which: ComparedDocument, comparison: &Comparison) {
    let mut editor = document.editor();
    let marks = comparison.annotate(&mut editor, which);
    let save = |mode| WriteOptions {
        mode,
        ..WriteOptions::default()
    };
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let marked = authored(
            "a document with its changes marked",
            editor.save(&save(mode)),
        );
        assert_eq!(
            document.compare_text(&marked),
            Ok(Comparison::default()),
            "a mark is no text"
        );
        let pages: Vec<_> = (0..marked.page_count())
            .map(|page| marked.page(page).unwrap().annotations())
            .collect();
        assert_eq!(pages.iter().map(Vec::len).sum::<usize>(), marks.len());
        let mut seen: BTreeSet<(usize, u32)> = BTreeSet::new();
        let mut next = vec![0usize; pages.len()];
        for ChangeMark {
            change: number,
            page,
            ..
        } in &marks
        {
            let at = usize::try_from(*page).unwrap();
            // They stand on their page in the order they are answered in.
            let mark = &pages[at][next[at]];
            next[at] += 1;
            assert!(seen.insert((*number, *page)));
            let change = &comparison.changes[*number];
            let (side, text) = match which {
                ComparedDocument::Old => (&change.old, &change.old.text),
                ComparedDocument::New => (&change.new, &change.new.text),
            };
            let on_page = |region: &&ChangeRegion| region.page == *page;
            if text.is_empty() {
                assert_eq!(mark.kind, AnnotationKind::Caret);
                let place = side.place.unwrap().quad;
                let (x0, y0, x1, y1) = mark.rect;
                let centre = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let away = (centre.0 - place.ll.0).abs() + (centre.1 - place.ll.1).abs();
                assert!(away < 1e-3, "{mark:?} at {place:?}");
            } else {
                assert_eq!(mark.kind, AnnotationKind::Highlight);
                let AnnotationPayload::TextMarkup { quads, .. } = &mark.payload else {
                    panic!("{mark:?}");
                };
                let quads: Vec<[f64; 8]> = quads.iter().map(|q| q.map(f64::round)).collect();
                let regions = side.regions.iter().filter(on_page);
                let regions: Vec<[f64; 8]> = regions
                    .map(|region| {
                        let Quad { ul, ur, ll, lr } = region.quad;
                        [ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1].map(f64::round)
                    })
                    .collect();
                assert_eq!(quads, regions);
            }
            assert!(mark.has_appearance);
            // The note is the report's lines of the change, a paragraph each.
            let mut alone = comparison.clone();
            alone.changes = vec![change.clone()];
            let says = alone.serialize(ComparisonFormat::Text);
            let note = mark.contents.as_deref().unwrap();
            for (said, line) in note.split('\r').zip(says.lines()) {
                let cut = said.strip_suffix('…');
                assert!(cut.map_or(said == line, |said| line.starts_with(said)));
            }
            assert_eq!(note.split('\r').count(), says.lines().count());
            let what = says.lines().next().unwrap().rsplit(": ").next();
            assert_eq!(mark.subject.as_deref(), what);
        }
        // Every page of every change has its mark.
        let sides = comparison
            .changes
            .iter()
            .enumerate()
            .map(|(number, change)| {
                let side = match which {
                    ComparedDocument::Old => &change.old,
                    ComparedDocument::New => &change.new,
                };
                (number, side)
            });
        let all: BTreeSet<(usize, u32)> = sides
            .flat_map(|(number, side)| {
                let regions = side.regions.iter().chain(&side.place);
                regions.map(move |region| (number, region.page))
            })
            .collect();
        assert_eq!(seen, all);
    }
}

/// A comparison whose one change is at `quads` of the first page.
fn at(class: ChangeClass, quads: &[Quad]) -> Comparison {
    let regions = quads.iter().map(|quad| ChangeRegion {
        page: 0,
        quad: *quad,
    });
    let side = ChangeSide {
        text: "words".to_owned(),
        regions: regions.collect(),
        ..ChangeSide::default()
    };
    Comparison {
        changes: vec![ComparisonChange {
            class,
            old: side.clone(),
            new: side,
        }],
        warnings: Vec::new(),
    }
}

/// How the ink of `picture` lies: the share of it in the left, the lower, the
/// right and the upper third.
fn thirds(picture: &Bitmap) -> [f64; 4] {
    let (width, height) = (picture.width, picture.height);
    let mut ink = [0.0; 4];
    let mut all = 0.0;
    for y in 0..height {
        for x in 0..width {
            let at = y as usize * picture.stride + x as usize * picture.components();
            let dark: u32 = picture.data[at..at + 3]
                .iter()
                .map(|c| 255 - u32::from(*c))
                .sum();
            let dark = f64::from(dark);
            all += dark;
            let (across, down) = (3 * x / width, 3 * y / height);
            for (side, is) in [across == 0, down == 2, across == 2, down == 0]
                .into_iter()
                .enumerate()
            {
                ink[side] += if is { dark } else { 0.0 };
            }
        }
    }
    assert!(all > 0.0, "it draws nothing");
    ink.map(|part| part / all)
}

/// **A caret stands as its line does**: its point up the line and its foot
/// away from it, for a line that runs in any of the four directions, whose
/// place is found on the page, and for a column of vertical text, whose place
/// has no height.
#[test]
fn a_caret_stands_as_its_line_does() {
    // The side of the page the caret's foot is on: left, below, right, above.
    let foot = |document: &Document, comparison: &Comparison| {
        let mut editor = document.editor();
        let marks = comparison.annotate(&mut editor, ComparedDocument::New);
        assert_eq!(marks.len(), 1);
        let marked = authored("a caret", editor.save(&WriteOptions::default()));
        let page = marked.page(0).unwrap();
        assert_eq!(page.annotations()[0].kind, AnnotationKind::Caret);
        let picture = page
            .render_annotation(
                0,
                &RenderOptions {
                    scale: 10.0,
                    ..RenderOptions::default()
                },
            )
            .unwrap();
        let ink = thirds(&picture);
        let most = ink.iter().copied().fold(0.0, f64::max);
        ink.iter().position(|part| *part == most).unwrap()
    };
    for (side, turn) in [
        (1, "1 0 0 1 200 300"),
        (2, "0 1 -1 0 200 300"),
        (3, "-1 0 0 -1 400 300"),
        (0, "0 -1 1 0 200 500"),
    ] {
        let line = |text: &str| shown(&format!("BT /F1 24 Tf {turn} Tm ({text}) Tj ET"));
        let (old, new) = (line("one two three four"), line("one two four"));
        let comparison = old.compare_text(&new).unwrap();
        assert_eq!(found(&comparison), [deleted("three")]);
        assert_eq!(foot(&new, &comparison), side, "{turn}");
    }
    // Between two characters of a column, whose right side is the way up.
    let blank = shown("");
    let across = |y| Quad {
        ul: (300.0, y),
        ur: (320.0, y),
        ll: (300.0, y),
        lr: (320.0, y),
    };
    let missing = |place: Quad| Comparison {
        changes: vec![ComparisonChange {
            class: ChangeClass::Delete,
            old: ChangeSide {
                text: "words".to_owned(),
                ..ChangeSide::default()
            },
            new: ChangeSide {
                place: Some(ChangeRegion {
                    page: 0,
                    quad: place,
                }),
                ..ChangeSide::default()
            },
        }],
        warnings: Vec::new(),
    };
    assert_eq!(foot(&blank, &missing(across(400.0))), 2);
}

/// Words that have a place and nothing a highlight would show have a caret,
/// quads that say nothing are left out, and a change that is on no page of the
/// document marked has no mark.
#[test]
fn only_what_is_on_a_page_is_marked() {
    let blank = shown("");
    let quad = |width: f64, height: f64| Quad {
        ul: (100.0, 400.0 + height),
        ur: (100.0 + width, 400.0 + height),
        ll: (100.0, 400.0),
        lr: (100.0 + width, 400.0),
    };
    let (whole, thin, point) = (quad(30.0, 12.0), quad(0.0, 12.0), quad(0.0, 0.0));
    let nowhere = quad(f64::NAN, 12.0);
    let kinds = |comparison: &Comparison| {
        let mut editor = blank.editor();
        let marks = comparison.annotate(&mut editor, ComparedDocument::New);
        let marked = authored("quads of every kind", editor.save(&WriteOptions::default()));
        let made = marked.page(0).unwrap().annotations();
        assert_eq!(made.len(), marks.len());
        let quads = |payload: &AnnotationPayload| match payload {
            AnnotationPayload::TextMarkup { quads, .. } => quads.len(),
            _ => 0,
        };
        made.iter()
            .map(|mark| (mark.kind.clone(), quads(&mark.payload)))
            .collect::<Vec<_>>()
    };
    let (over, between) = (AnnotationKind::Highlight, AnnotationKind::Caret);
    for (quads, expected) in [
        (&[whole][..], vec![(over.clone(), 1)]),
        (&[thin, nowhere, whole, whole], vec![(over, 2)]),
        (&[thin], vec![(between.clone(), 0)]),
        (&[point], vec![(between, 0)]),
        (&[nowhere], vec![]),
        (&[], vec![]),
    ] {
        assert_eq!(
            kinds(&at(ChangeClass::Format, quads)),
            expected,
            "{quads:?}"
        );
    }
    let mut elsewhere = at(ChangeClass::Insert, &[whole]);
    elsewhere.changes[0].new.regions[0].page = 1;
    assert_eq!(kinds(&elsewhere), vec![]);
}

// ---- what a word is ------------------------------------------------------------

/// Words are the same where they are spelled the same: a ligature is its
/// letters, canonically equivalent spellings are one, and what draws nothing
/// is no part of a word. Case, accents and marks are.
#[test]
fn a_word_is_its_spelling() {
    let same: [(&[&str], &[&str]); 5] = [
        (&["\u{FB01}", "n", "e"], &["f", "i", "n", "e"]),
        (&["\u{FB03}", "x"], &["f", "f", "i", "x"]),
        (&["c", "\u{E9}"], &["c", "e\u{301}"]),
        (&["\u{1E69}"], &["s\u{307}\u{323}"]),
        (&["a", "\u{AD}", "b"], &["a", "b"]),
    ];
    for (one, other) in same {
        let (one, other) = (drawn(&[(one, ADVANCE)]), drawn(&[(other, ADVANCE)]));
        compared(&one, &other, &[]);
    }
    let old = scripted(&["He said \"caf\u{E9} noir\", 3.50 each."]);
    let new = scripted(&["he said 'cafe noir', 3.60 each!"]);
    both_ways(
        &old,
        &new,
        &[
            replaced("He", "he"),
            replaced("\"caf\u{E9}", "'cafe"),
            replaced("\"", "'"),
            replaced("3.50", "3.60"),
            replaced(".", "!"),
        ],
    );
}

/// A word a line's end cuts at a hyphen is the word: the same as where it is
/// whole, on one line and the next or on one page and the next, and drawn on
/// both lines where it is changed.
#[test]
fn a_word_cut_at_a_lines_end_is_whole() {
    let old = pages(&[
        &[&["The inter-", "national rules of navi-"]],
        &[&["gation are old."]],
    ]);
    let new = lines(&[&["The international rules", "of navigation are old."]]);
    both_ways(&old, &new, &[]);
    let new = lines(&[&["The national rules", "of navigation are new."]]);
    let changes = compared(
        &old,
        &new,
        &[
            replaced("international", "national"),
            replaced("old", "new"),
        ],
    );
    let on: Vec<String> = under(&texts(&old), &changes[0].old.regions);
    assert_eq!(on, ["inter-", "national"]);
    let soft = scripted(&["an inter\u{AD}", "national rule"]);
    both_ways(&soft, &scripted(&["an international rule"]), &[]);
}

/// But a hyphen that is the words' own is a mark between them, at a line's
/// end as in its middle: either document having it inside a line says which
/// it is, and one before a capital or a figure is no line's.
#[test]
fn a_hyphen_of_its_own_is_kept_at_a_lines_end() {
    let broken = lines(&[
        &[
            "A well-",
            "known man of a well-known family, in the pre-",
            "and post-war",
        ],
        &["years, met Jean-", "Paul in the years 1990-", "1995."],
    ]);
    let whole = lines(&[
        &[
            "A well-known man of a well-known",
            "family, in the pre- and post-war",
        ],
        &["years, met Jean-Paul in", "the years 1990-1995."],
    ]);
    both_ways(&broken, &whole, &[]);
    let changed = lines(&[
        &["A man of a well-known", "family, in the pre- and post-war"],
        &["years, met Jean in", "the years 1990."],
    ]);
    both_ways(
        &broken,
        &changed,
        &[deleted("well-known"), deleted("-Paul"), deleted("-1995")],
    );
}

// ---- other scripts, and text that is not in the glyphs' order ----------------------

/// A right-to-left text is compared as it is read, whichever way its glyphs
/// were drawn, and a word's quad and the place of one that is gone are where
/// they stand on the page.
#[test]
fn a_right_to_left_text_is_compared_as_it_is_read() {
    let (shalom, olam) = (
        "\u{5E9}\u{5DC}\u{5D5}\u{5DD}",
        "\u{5E2}\u{5D5}\u{5DC}\u{5DD}",
    );
    let (tov, rav) = ("\u{5D8}\u{5D5}\u{5D1}", "\u{5E8}\u{5D1}");
    let line = |words: &[&str]| reversed(&words.join(" "));
    let old = scripted(&[&line(&[shalom, olam, tov])]);
    let new = scripted(&[&line(&[shalom, rav, tov])]);
    both_ways(&old, &new, &[replaced(olam, rav)]);

    let without = scripted(&[&line(&[shalom, tov])]);
    let changes = compared(&old, &without, &[deleted(olam)]);
    // `shalom` ends at its left, two glyphs and a space from the line's left
    // end: `tov` and the space are what stands after it.
    let place = changes[0].new.place.unwrap();
    assert!(
        (place.quad.ll.0 - (60.0 + 4.0 * ADVANCE)).abs() < 1e-6,
        "{place:?}"
    );
    // And a word put in at the start stands before what was first, at its
    // right.
    let changes = compared(
        &scripted(&[&line(&[tov])]),
        &old,
        &[inserted(&format!("{shalom} {olam}"))],
    );
    let place = changes[0].old.place.unwrap();
    assert!(
        (place.quad.ll.0 - (60.0 + 3.0 * ADVANCE)).abs() < 1e-6,
        "{place:?}"
    );
}

/// A script that sets no spaces is compared by the character, but a Katakana
/// word is one, and is one however widely its line is set; a line's end inside
/// such a text is no space.
#[test]
fn a_text_without_spaces_is_compared_by_the_character() {
    let old = scripted(&[
        "\u{6F22}\u{5B57}\u{3092}\u{66F8}",
        "\u{304F}\u{3002}\u{30AB}\u{30CA}",
    ]);
    let new = scripted(&[
        "\u{6F22}\u{5B57}\u{3092}\u{8AAD}",
        "\u{3080}\u{3002}\u{30AB}\u{30CA}",
    ]);
    both_ways(
        &old,
        &new,
        &[replaced("\u{66F8}\u{304F}", "\u{8AAD}\u{3080}")],
    );
    // Set half an em apart: no Latin word would hold together so.
    let line = ["\u{30AB}", "\u{30BF}", "\u{30AB}", "\u{30CA}"];
    let (tight, wide) = (drawn(&[(&line, ADVANCE)]), drawn(&[(&line, 1.8 * ADVANCE)]));
    both_ways(&tight, &wide, &[]);
    let line = ["w", "o", "r", "d"];
    let (tight, wide) = (drawn(&[(&line, ADVANCE)]), drawn(&[(&line, 1.8 * ADVANCE)]));
    both_ways(&tight, &wide, &[replaced("word", "w o r d")]);
}

/// A tagged document is read in its structure tree's order, whatever order
/// its pages draw it in and wherever they put it, and compares with an
/// untagged one that says the same.
#[test]
fn a_tagged_document_is_read_in_its_trees_order() {
    let paragraphs = [
        [
            "Of all the things we",
            "ever did, this one",
            "was the best by far.",
        ],
        [
            "We went to the shore",
            "and swam until noon,",
            "then walked home.",
        ],
        [
            "Nobody saw us there,",
            "and we told no one",
            "until this letter.",
        ],
    ];
    let joined = |at: usize, new: &str| paragraphs[at].join(" ").replace("noon", new);
    let build = |order: [usize; 3], new: &str| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        // The second page draws what the tree reads first.
        for part in [&order[..1], &order[1..]] {
            builder.add_page(612.0, 792.0, |page| {
                for (row, at) in part.iter().enumerate() {
                    let key = u64::try_from(*at).unwrap();
                    page.tagged_keyed(b"P", key + 1, key, |page| {
                        for (line, text) in paragraphs[*at].iter().enumerate() {
                            let y = 600.0 - 90.0 * row as f64 - LEADING * line as f64;
                            page.text(b"F1", SIZE, 72.0, y, &text.replace("noon", new));
                        }
                    });
                }
            });
        }
        authored("paragraphs out of order", builder.finish())
    };
    let plain: Vec<Vec<String>> = (0..3)
        .map(|at| joined(at, "noon").split(' ').map(str::to_owned).collect())
        .collect();
    let plain = set(&plain, PLAIN);
    both_ways(&plain, &build([2, 0, 1], "noon"), &[]);
    both_ways(
        &plain,
        &build([1, 2, 0], "dusk"),
        &[replaced("noon", "dusk")],
    );
}

/// What `/ActualText` states is what is compared, an element's and a span's,
/// stood on the glyphs it replaces: on each line of them, once for an element
/// over two pages, and for a picture with no glyphs at all, nowhere.
#[test]
fn a_stated_text_is_compared_where_its_glyphs_are() {
    let build = |stated: &str, picture: &str| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        let quote = Tag::new(b"Quote").keyed(2, 2).actual_text(stated);
        let line =
            |page: &mut PageBuilder, y: f64, text: &str| page.text(b"F1", SIZE, 72.0, y, text);
        builder.add_page(612.0, 792.0, |page| {
            page.tagged_keyed(b"P", 1, 1, |page| {
                line(page, 600.0, "He wrote, in his own hand,")
            });
            page.tagged_with(&quote, |page| {
                line(page, 560.0, "wee");
                line(page, 546.0, "shal");
            });
        });
        builder.add_page(612.0, 792.0, |page| {
            page.tagged_with(&quote, |page| line(page, 600.0, "meete"));
            let figure = Tag::new(b"Figure").keyed(3, 3).actual_text(picture);
            page.tagged_with(&figure, |page| page.fill_rect(72.0, 400.0, 90.0, 60.0, 0.5));
            page.tagged_keyed(b"P", 4, 4, |page| line(page, 360.0, "and nothing more."));
        });
        authored("stated text", builder.finish())
    };
    let old = build("we shall meet", "A map");
    both_ways(&old, &build("we shall meet", "A map"), &[]);
    let comparison = old.compare_text(&build("we must part", "A chart")).unwrap();
    assert_eq!(
        found(&comparison),
        [
            replaced("shall meet", "must part"),
            replaced("map", "chart")
        ]
    );
    let [words, picture] = comparison.changes.as_slice() else {
        unreachable!();
    };
    let on: Vec<u32> = words.old.regions.iter().map(|region| region.page).collect();
    assert_eq!(on, [0, 1]);
    assert_eq!(under(&texts(&old), &words.old.regions), ["shal", "meet"]);
    assert!(picture.old.regions.is_empty() && picture.old.place.is_none());

    // A span over two lines is read on the first, and drawn on both.
    let span = |stated: &str| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        builder.add_page(612.0, 792.0, |page| {
            page.text(b"F1", SIZE, 72.0, 600.0, "It said");
            assert!(page.begin_stated(stated));
            page.text(b"F1", SIZE, 120.0, 600.0, "onetwo");
            page.text(b"F1", SIZE, 72.0, 586.0, "thrfou");
            assert!(page.end_stated());
        });
        authored("a span over two lines", builder.finish())
    };
    let old = span("one two three four");
    let comparison = old.compare_text(&span("one two forty four")).unwrap();
    assert_eq!(found(&comparison), [replaced("three", "forty")]);
    let regions = &comparison.changes[0].old.regions;
    assert_eq!(regions.len(), 1, "{regions:?}");
    assert!(regions[0].quad.ul.1 < 600.0, "{regions:?}");
}

// ---- the ends ---------------------------------------------------------------------

/// Nothing on the one side is everything on the other, with nowhere to stand;
/// two documents with no text have no change.
#[test]
fn a_document_with_no_text_differs_in_all_of_it() {
    let empty = lines(&[&[]]);
    let text = lines(&[&["Two lines of", "text."], &["And one more."]]);
    assert_eq!(empty.compare_text(&empty), Ok(Comparison::default()));
    let all = "Two lines of text. And one more.";
    for (comparison, made) in [
        (empty.compare_text(&text).unwrap(), inserted(all)),
        (text.compare_text(&empty).unwrap(), deleted(all)),
    ] {
        assert_eq!(found(&comparison), [made]);
        let change = &comparison.changes[0];
        assert_eq!((change.old.place, change.new.place), (None, None));
        let regions = change.old.regions.len() + change.new.regions.len();
        assert_eq!(regions, 3, "one a line");
    }
}

/// Two long documents that have nothing to do with each other are compared
/// too: the search is cut where it had come furthest, which is said, and every
/// word of both is still in some change or shared.
#[test]
fn unrelated_documents_are_compared_and_the_cuts_said() {
    let words = 2 * MAX_EDITS_SEARCHED;
    let (old, new) = (
        set(&prose(&mut Numbers(1), words / 128, 128), PLAIN),
        set(&prose(&mut Numbers(2), words / 128, 128), PLAIN),
    );
    let comparison = old.compare_text(&new).unwrap();
    let [CompareWarning::NotTheFewest { cuts }] = comparison.warnings.as_slice() else {
        panic!("{:?}", comparison.warnings);
    };
    assert!(*cuts > 0);
    let count = |text: &str| text.split(' ').filter(|word| !word.is_empty()).count();
    let changed = |of: fn(&ComparisonChange) -> &str| -> usize {
        comparison
            .changes
            .iter()
            .map(|change| count(of(change)))
            .sum()
    };
    let (gone, come) = (
        changed(|change| &change.old.text),
        changed(|change| &change.new.text),
    );
    assert!(gone + come > MAX_EDITS_SEARCHED);
    assert!(gone <= words && come <= words);
}

/// A document no password has opened is not compared, which is said: it would
/// read as one with no text, or as one all changed.
#[test]
fn a_locked_document_is_refused() {
    let open = |name: &str| {
        let path = format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"));
        Document::open(std::fs::read(path).unwrap()).unwrap()
    };
    let (locked, plain) = (open("encrypted-aes256.pdf"), open("simple-text.pdf"));
    let refused = |document: ComparedDocument| {
        Err(CompareError::Unreadable {
            document,
            error: DocumentError::PasswordRequired,
        })
    };
    assert_eq!(locked.compare_text(&plain), refused(ComparedDocument::Old));
    assert_eq!(plain.compare_text(&locked), refused(ComparedDocument::New));
    let why = plain.compare_text(&locked).unwrap_err().to_string();
    assert_eq!(
        why,
        "the new document cannot be read: a password is required"
    );
    let opened = locked;
    opened.authenticate("open-sesame").unwrap();
    assert_eq!(opened.compare_text(&opened), Ok(Comparison::default()));
}

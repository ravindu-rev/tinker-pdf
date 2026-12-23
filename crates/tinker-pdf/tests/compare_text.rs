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

mod epub_support;
mod written_support;

use std::collections::VecDeque;

use epub_support::typeface::Face;
use tinker_pdf::{
    ChangeClass, ChangeRegion, ChangeSide, CompareError, CompareWarning, ComparedDocument,
    Comparison, ComparisonChange, Document, DocumentError, InferenceOptions, InferredOrder,
    OpenOptions, TextBlock, TextPage, MAX_EDITS_SEARCHED,
};
use tinker_pdf_cos::build::{DocumentBuilder, Glyph, PageBuilder, PlacedGlyph, Tag};
use written_support::authored;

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

/// Edits `text` all through — words put in, taken out and put in others'
/// place, and whole paragraphs put in and taken out — and says what was done,
/// in order. Nine words or more stand between two edits.
fn edit(numbers: &mut Numbers, text: &[Vec<String>]) -> (Vec<Vec<String>>, Vec<Made>) {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut all: Vec<Made> = Vec::new();
    let plain = |words: &[String]| words.iter().all(|w| w.chars().all(char::is_alphabetic));
    for (at, paragraph) in text.iter().enumerate() {
        if at % 5 == 3 {
            all.push(deleted(&paragraph.join(" ")));
            continue;
        }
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
        out.push(words);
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
    /// The running head, where there is one.
    head: &'static str,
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
    if text.is_empty() {
        return;
    }
    if marked {
        page.raw(b"/Artifact <</Type /Pagination>> BDC\n");
    }
    page.text(b"F1", 9.0, x, y, text);
    if marked {
        page.raw(b"EMC\n");
    }
}

/// `text` set as `setting` says, held to be a valid file.
fn set(text: &[Vec<String>], setting: Setting) -> Document {
    // Each line with its paragraph's number and where it stands on its page.
    let mut pages: Vec<Vec<(usize, Vec<String>, f64)>> = vec![Vec::new()];
    let (top, bottom) = (700.0, 700.0 - LEADING * setting.lines as f64);
    let mut y = top;
    for (number, paragraph) in text.iter().enumerate() {
        for line in broken(paragraph, setting.width) {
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
    for (at, lines) in pages.iter().enumerate() {
        builder.add_page(612.0, 792.0, |page| {
            draw_aside(page, 72.0, 760.0, setting.head, setting.tagged);
            for paragraph in lines.chunk_by(|a, b| a.0 == b.0) {
                let draw = |page: &mut PageBuilder| {
                    for (_, line, y) in paragraph {
                        draw_line(page, line, *y, setting.unspaced);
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

/// Edits to a text a converter sets, with headings and a list: found as they
/// were made, and after them the number of the item put in, which such a list
/// draws beside its text and not in it.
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
    both_ways(&soft, &lines(&[&["an international rule"]]), &[]);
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

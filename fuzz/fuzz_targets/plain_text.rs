//! A plain text opened as a document (`Document::open_text`): which encoding it is in
//! told, its characters typed line by line, and the tree of them laid out.
//!
//! The first byte puts a mark in front of the rest — none, UTF-8's, or that of UTF-16 or
//! of UTF-32 in either order — because a mutator seldom finds the bytes of one, and each
//! begins another decoder; and by its fourth bit has the page be one that is hardly wider
//! than a letter, where every line goes on below itself.
//!
//! # What this target checks
//!
//! **That nothing panics, hangs or exhausts memory** (ruling 1), and four properties
//! beyond that:
//!
//! - **A text opens.** Nothing refuses one but its length, which these inputs do not
//!   reach, no bytes at all, and the checks of a gzip file.
//! - **A form feed ends its page**, so there are no fewer pages than there are of them.
//! - **No letter is lost**: every one of ASCII that a text has is read back off its
//!   pages, where nothing in it steers a machine that would strike over some of them.
//! - **Opening is deterministic**, ruling 4 over the reader and the layout: the same
//!   bytes are the same document.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether the encoding is the one that the text was written in, and whether each
//! character stands in its cell and is drawn as what it is. That is
//! `crates/tinker-pdf/tests/plain_text_documents.rs`, which holds texts whose writer
//! knows both to where every character of them stands and to the pixels of the boxes.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::{Document, OpenError, OpenOptions};

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knob = control.first().copied().unwrap_or(0);
    let mark: &[u8] = match knob & 7 {
        1 => &[0xEF, 0xBB, 0xBF],
        2 => &[0xFF, 0xFE],
        3 => &[0xFE, 0xFF],
        4 => &[0xFF, 0xFE, 0, 0],
        5 => &[0, 0, 0xFE, 0xFF],
        _ => &[],
    };
    let options = match knob & 8 {
        0 => OpenOptions::default(),
        _ => OpenOptions::at_page(90.0, 120.0),
    };
    let input = [mark, body].concat();
    let document = match Document::open_text(input.clone(), &options) {
        Ok(document) => document,
        Err(OpenError::Empty | OpenError::Gzip(_)) => return,
        Err(refused) => panic!("a text was refused: {refused:?}"),
    };
    let again = Document::open_text(input.clone(), &options).expect("it opened before");
    assert!(
        document.cos().bytes() == again.cos().bytes(),
        "the same bytes are two documents"
    );

    let Ok(text) = std::str::from_utf8(&input) else {
        return;
    };
    if document.gzip_layers() > 0 {
        return;
    }
    let feeds = text.matches('\u{C}').count();
    assert!(document.page_count() as usize >= feeds, "a page was lost");
    if text.contains(['\u{8}', '\u{1B}', '\u{9B}']) {
        return;
    }
    let letters = |text: &str| text.bytes().filter(u8::is_ascii_graphic).count();
    let mut read = 0;
    for index in 0..document.page_count() {
        let page = document.page(index).expect("a page").text();
        for line in page.lines() {
            read += line.chars.iter().map(|c| letters(&c.text)).sum::<usize>();
        }
    }
    assert_eq!(read, letters(text), "letters were lost or came twice");
});

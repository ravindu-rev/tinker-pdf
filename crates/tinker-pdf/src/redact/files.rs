//! What a file says that a document has in it (7.11.4), for a redaction to know whether that
//! is what went.
//!
//! Whether a file quotes the page it is attached to is told by its words alone, as it is of
//! everything a document says ([`super::elsewhere`]). They are read as far as they are
//! written down as words: out of text in any of the encodings that has, with its markup and
//! without; out of the files that an archive has in it, each in its turn, which the formats
//! of office programs are; and out of a document as this engine reads one.

use std::collections::BTreeSet;

use tinker_pdf_zip::Archive;

use super::elsewhere::Elsewhere;
use super::markup::{Markup, ANYTHING, CLOSED_UP};
use super::shares::Shares;
use super::words::numbers_in;
use super::words_of;
use crate::drawers::Drawers;
use crate::{Document, DocumentEditor, DocumentLimits, OpenOptions};

/// How many files are looked into that are each in another.
const MOST_DEEP: usize = 4;

/// How many bytes are read of all the files of a document, those in others among them, as
/// they are once they are unpacked.
const MOST_READ: usize = 1 << 28;

/// How long a run of characters is at least that is one of text, in a file that is none.
const SHORTEST_RUN: usize = 8;

/// How far into a file its header may be (7.5.2, note 1 of Annex H).
const MOST_BEFORE_THE_HEADER: usize = 1024;

/// Reads the files that a document has in it.
pub(super) struct Reading {
    /// What the document is held to that has them, and each of them after it.
    limits: DocumentLimits,
    /// How many more bytes are read.
    left: usize,
    /// How many files the one at hand is in.
    depth: usize,
}

impl Reading {
    pub(super) fn of(editor: &DocumentEditor) -> Reading {
        Reading {
            limits: *crate::limits::of(editor.document()),
            left: MOST_READ,
            depth: 0,
        }
    }

    /// Takes in what stands for each word that the file `data` says. False where there is
    /// more in it than could be read.
    pub(super) fn reads(&mut self, data: &[u8], said: &mut BTreeSet<u64>) -> bool {
        let head = data.get(..MOST_BEFORE_THE_HEADER).unwrap_or(data);
        if is_seen_or_heard(head) {
            return true;
        }
        let Some(left) = self.left.checked_sub(data.len()) else {
            return false;
        };
        self.left = left;
        let is_a_document = head.windows(5).any(|at| at == b"%PDF-");
        if is_a_document || head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
            if self.depth >= MOST_DEEP {
                return false;
            }
            self.depth += 1;
            let is_whole = match is_a_document {
                true => self.reads_document(data, said),
                false => self.reads_archive(data, said),
            };
            self.depth -= 1;
            return is_whole;
        }
        if begins_with_one_of(head, &PACKED) {
            return false;
        }
        words_in_text(data, said);
        true
    }

    fn reads_document(&mut self, data: &[u8], said: &mut BTreeSet<u64>) -> bool {
        let options = OpenOptions::default().with_limits(self.limits);
        let Ok(document) = Document::open_with(data, &options) else {
            return false;
        };
        let _ = document.authenticate("");
        if document.readable().is_err() {
            return false;
        }
        let mut editor = document.editor();
        for page in editor.page_refs() {
            said.extend(words_of(&mut editor, page));
        }
        let mut shares = Shares::of(&editor, Drawers::read);
        Elsewhere::read(&mut editor, &mut shares, self).words(said)
    }

    fn reads_archive(&mut self, data: &[u8], said: &mut BTreeSet<u64>) -> bool {
        let Ok(mut archive) = Archive::open(data, &self.limits.zip) else {
            return false;
        };
        let mut is_whole = archive.warnings().is_empty();
        for index in 0..archive.entries().len() {
            let Some(entry) = archive.entries().get(index) else {
                break;
            };
            said.extend(numbers_in(&entry.name));
            // The one that says of what kind the others are is alike in all of its formats.
            if entry.is_directory() || entry.name == "[Content_Types].xml" {
                continue;
            }
            is_whole &= match archive.read(index) {
                Ok(data) => self.reads(&data, said),
                Err(_) => false,
            };
        }
        is_whole
    }
}

fn begins_with_one_of(head: &[u8], signatures: &[&[u8]]) -> bool {
    signatures
        .iter()
        .any(|signature| head.starts_with(signature))
}

/// What a file begins with that is packed in a way that is not undone here: gzip and
/// compress, bzip2, xz, 7z, RAR, Zstandard, LZ4 and a cabinet.
const PACKED: [&[u8]; 9] = [
    b"\x1f\x8b",
    b"\x1f\x9d",
    b"BZh",
    b"\xfd7zXZ\0",
    b"7z\xbc\xaf\x27\x1c",
    b"Rar!\x1a\x07",
    b"\x28\xb5\x2f\xfd",
    b"\x04\x22\x4d\x18",
    b"MSCF",
];

/// Whether a file that begins with `head` is a picture, a sound, a film or a face.
fn is_seen_or_heard(head: &[u8]) -> bool {
    const SIGNATURES: [&[u8]; 16] = [
        b"\xff\xd8\xff",
        b"\x89PNG",
        b"GIF8",
        b"II*\0",
        b"MM\0*",
        b"RIFF",
        b"\0\0\0\x0cjP",
        b"\xff\x4f\xff\x51",
        b"ID3",
        b"OggS",
        b"fLaC",
        b"\x1aE\xdf\xa3",
        b"OTTO",
        b"\0\x01\0\0",
        b"wOFF",
        b"wOF2",
    ];
    begins_with_one_of(head, &SIGNATURES) || head.get(4..8) == Some(b"ftyp")
}

fn words_in_text(data: &[u8], said: &mut BTreeSet<u64>) {
    let wide = |data: &[u8], read: fn([u8; 2]) -> u16| {
        let units = data.chunks_exact(2).map(|unit| read([unit[0], unit[1]]));
        String::from_utf16_lossy(&units.collect::<Vec<u16>>())
    };
    let is_text = |text: &str| !text.chars().any(|c| c.is_control() && !c.is_whitespace());
    let text = match data {
        [0xef, 0xbb, 0xbf, data @ ..] => String::from_utf8_lossy(data).into_owned(),
        [0xfe, 0xff, data @ ..] => wide(data, u16::from_be_bytes),
        [0xff, 0xfe, data @ ..] => wide(data, u16::from_le_bytes),
        _ => match std::str::from_utf8(data).map(str::to_owned) {
            Ok(text) if is_text(&text) => text,
            _ => return words_in_runs(data, said),
        },
    };
    said.extend(numbers_in(&text));
    if text.contains('<') {
        for reads in [ANYTHING, CLOSED_UP] {
            said.extend(numbers_in(&Markup::read(&text, reads).text));
        }
    }
}

/// The words in each run of `data` that is long enough to be one of text: in an encoding of a
/// byte a character, and in one of two.
fn words_in_runs(data: &[u8], said: &mut BTreeSet<u64>) {
    let is_shown = |byte: u8| matches!(byte, b'\t' | 0x20..=0x7e | 0xa0..=0xff);
    let mut end_run = |run: &mut String| {
        if run.chars().nth(SHORTEST_RUN - 1).is_some() {
            said.extend(numbers_in(run));
        }
        run.clear();
    };
    let mut run = String::new();
    for byte in data {
        match is_shown(*byte) {
            true => run.push(char::from(*byte)),
            false => end_run(&mut run),
        }
    }
    end_run(&mut run);
    for (from, read) in [
        (0, u16::from_le_bytes as fn([u8; 2]) -> u16),
        (1, u16::from_le_bytes),
        (0, u16::from_be_bytes),
        (1, u16::from_be_bytes),
    ] {
        for unit in data.get(from..).unwrap_or_default().chunks_exact(2) {
            let c = char::from_u32(u32::from(read([unit[0], unit[1]])));
            // Of the scripts that are written with an alphabet: whatever two bytes there are
            // is a character of the others.
            match c.filter(|c| matches!(*c, ' '..='~' | '\u{a0}'..='\u{5ff}')) {
                Some(c) => run.push(c),
                None => end_run(&mut run),
            }
        }
        end_run(&mut run);
    }
}

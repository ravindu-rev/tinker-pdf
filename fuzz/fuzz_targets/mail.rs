//! A mail opened as a document (`Document::open_mail`): its header and its parts told
//! apart, each undone from what it was written in to be sent, its pages laid out and its
//! files attached.
//!
//! The first two bits of the first byte say what stands in front of the rest, since a
//! mutator that has to write a header first spends its time there: nothing, so that the
//! rest is a whole message; the header of one that has parts, whose boundary is `b`; the
//! header of one that is markup; or the name of a field that may be of encoded words.
//!
//! # What this target checks
//!
//! **That nothing panics, hangs or exhausts memory** (ruling 1), and five properties
//! beyond that:
//!
//! - **A message opens.** Nothing refuses one but what a text of its length would, which
//!   these inputs do not reach; bytes that begin with no field are refused as no mail.
//! - **No file's name is a path**: none has a `/`, a `\` or a character that steers a
//!   machine in it, whatever its message calls it, and none is empty or `..`.
//! - **Each file is filed by a name of its own**, and its bytes read back whole.
//! - **The files are no longer than the message**, each time over that one may be in
//!   another: what a part is in and the part may both be attached.
//! - **Opening is deterministic**, ruling 4 over the reader and the layout.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Whether a message is shown as its writer meant it: which of two parts that say the
//! same is on the page, and what the words of its subject are. Those are
//! `crates/tinker-pdf/src/mail/tests.rs`, which holds the reader to the RFCs' own
//! examples, and `crates/tinker-pdf/tests/mail.rs`, whose messages are known to it.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf::{
    ArchiveRefusal, Document, FileChecksum, OpenError, OpenOptions, MAX_MAIL_NESTING,
    MAX_MAIL_PARTS,
};

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let before: &[u8] = match control.first().map_or(0, |knob| knob & 3) {
        1 => b"Content-Type: multipart/mixed; boundary=b\n\n--b\n",
        2 => b"Content-Type: text/html\n\n",
        3 => b"Subject: ",
        _ => b"",
    };
    let input = [before, body].concat();
    let options = OpenOptions::default();
    let document = match Document::open_mail(input.clone(), &options) {
        Ok(document) => document,
        Err(OpenError::Empty | OpenError::Gzip(_)) => return,
        Err(OpenError::UnsupportedArchive(ArchiveRefusal::NotAMail)) => {
            assert!(before.is_empty(), "a field is the beginning of a mail");
            return;
        }
        Err(refused) => panic!("a mail was refused: {refused:?}"),
    };
    let again = Document::open_mail(input.clone(), &options).expect("it opened before");
    assert!(
        document.cos().bytes() == again.cos().bytes(),
        "the same bytes are two documents"
    );
    assert!(document.page_count() > 0, "a mail has a page");

    let files = document.attachments();
    assert!(files.len() <= MAX_MAIL_PARTS);
    let mut length = 0;
    for (at, file) in files.iter().enumerate() {
        for name in [&file.name, &file.filename] {
            let is_a_name = !name.trim_matches('.').trim().is_empty();
            let has_none = !name.contains(|c: char| c.is_control() || matches!(c, '/' | '\\'));
            assert!(is_a_name && has_none, "{name:?} is no name");
        }
        assert!(files[..at].iter().all(|other| other.name != file.name));
        let stream = file.stream.expect("its bytes are in the document");
        let read = document.embedded_file_data(stream).expect("it reads");
        assert_eq!(read.checksum, FileChecksum::Matches);
        length += read.data.len();
    }
    if document.gzip_layers() == 0 {
        assert!(
            length <= input.len() * (MAX_MAIL_NESTING + 1),
            "{length} bytes of files"
        );
    }
});

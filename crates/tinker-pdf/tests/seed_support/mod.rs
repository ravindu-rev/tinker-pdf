//! Two seeds of the renderer's fuzzing, and what they are the seeds of.
//!
//! Both are `soft-mask-names-its-own-page.pdf` after a fuzzing run mutated it.
//! `/Knock` (object 6) has lost its `endstream` in them, and behind its `endobj`
//! stands another object 4, the page's content, with two copies of the page's
//! operators in it: each draws `/Grp`, draws `/Knock` and sets `/GM`, whose soft
//! mask's group is the page's content.

// A suite that reads one of them does not name the other.
#![allow(dead_code)]

/// `/Knock` is a knockout group, as it was in the seed.
pub const A_GROUP: &[u8] =
    include_bytes!("../../../../fuzz/corpus/render_page/soft-mask-mutated-past-its-seed.pdf");

/// Its dictionary is broken, and `/Knock` a plain form.
pub const A_FORM: &[u8] = include_bytes!(
    "../../../../fuzz/corpus/render_page/form-reads-into-the-page-that-draws-it.pdf"
);

/// `seed` with a `/Knock` that draws itself: its length says that the object
/// behind it is its data, up to that one's `endstream`, and `entries` is what else
/// its dictionary has.
pub fn that_draws_itself(seed: &[u8], entries: &str) -> Vec<u8> {
    let found = |word: &[u8], from: usize| {
        let at = seed[from..]
            .windows(word.len())
            .position(|bytes| bytes == word);
        from + at.expect("it is there")
    };
    let form = found(b"6 0 obj", 0);
    let data = found(b"stream\n", form) + "stream\n".len();
    let length = found(b"\nendstream", data) - data;
    let stated = format!(
        "6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [58 0 116 56] {entries} \
         /Length {length} >>\nstream\n"
    );
    [&seed[..form], stated.as_bytes(), &seed[data..]].concat()
}

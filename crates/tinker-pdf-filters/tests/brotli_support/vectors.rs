//! The committed Brotli reference streams of `tests/brotli/` and the plaintexts
//! they decode to, for every suite that reads them: `brotli_vectors.rs`, which
//! says where they came from and why they are admissible, holds the decoder to
//! them, and the facade's `brotli_filter.rs` holds `/BrotliDecode` to them
//! through a PDF.

// ---- the plaintexts, reconstructed rather than committed ---------------------

/// The prose vector's paragraph, once.
pub const PROSE: &str =
    "The time of the year is the best time to work with the free text of a book, \
and the people of the world will find that the same words are used over and \
over again in the text of that book.\n";

/// The 600 pseudo-random bytes of the `incompressible` vector.
///
/// A named xorshift rather than a committed blob: the sequence is four lines
/// of arithmetic, and a test that can *say* what it expects is worth more than
/// one that can only point at a file.
pub fn xorshift(len: usize) -> Vec<u8> {
    let mut state: u32 = 0x1234_5678;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        out.push((state & 0xff) as u8);
    }
    out
}

/// The plaintext each vector name decodes to.
pub fn plaintext(name: &str) -> Vec<u8> {
    match name {
        "empty" => Vec::new(),
        "one-byte" => b"A".to_vec(),
        "short-ascii" => b"hello brotli".to_vec(),
        "repeated-byte" => vec![b'a'; 1024],
        "repeated-pair" => b"ab".repeat(512),
        "english-prose" => PROSE.repeat(2).into_bytes(),
        "utf8-text" => "Ceci n\u{2019}est pas une pipe \u{2014} \u{4e00}\u{4e8c}\u{4e09}\u{56db}\u{4e94} \u{440}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439} \u{442}\u{435}\u{43a}\u{441}\u{442}. "
            .repeat(4)
            .into_bytes(),
        "incompressible" => xorshift(600),
        // Three runs of a short period over a four-symbol alphabet, the
        // periods chosen so that none divides another. At quality 11 the
        // encoder answers that with a **distance symbol 0** — "the same
        // distance again" — and then, at the next period change, with a short
        // code counted against the second-to-last distance. RFC 7932 §4 says
        // the first of those must not enter the ring buffer, so the two are
        // only consistent in a decoder that does not push it. This is the
        // shape that found the decoder that did.
        "interleaved-periods" => interleaved_periods(&[(4, 29), (9, 46), (5, 35)]),
        "interleaved-periods-short" => {
            interleaved_periods(&[(4, 24), (3, 44), (3, 36), (4, 9), (3, 11)])
        }
        "sfnt-shaped" => (0..1500usize)
            .map(|i| {
                if i % 97 == 0 {
                    0u8
                } else {
                    (((i * 31) & 0xff) >> (i & 3)) as u8
                }
            })
            .collect(),
        other => panic!("no plaintext is written down for the vector {other:?}"),
    }
}

/// A run of `repeats` copies of a `period`-long cycle, per segment, over four
/// symbols.
///
/// The byte is `(position within the period * 7 + segment index) % 4`, so the
/// same period in two segments is a *different* cycle and a back-reference has
/// to reach past the nearer one. Four lines of arithmetic rather than a
/// committed blob, for the reason [`xorshift`] is: a test that can say what it
/// expects is worth more than one that can only point at a file.
fn interleaved_periods(segments: &[(usize, usize)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (segment, &(period, repeats)) in segments.iter().enumerate() {
        for _ in 0..repeats {
            for j in 0..period {
                out.push(((j * 7 + segment) % 4) as u8);
            }
        }
    }
    out
}

/// Every committed vector: `(file name, the plaintext key it decodes to)`.
///
/// Listed rather than globbed, because a glob over a directory turns a
/// **missing fixture into a passing test** — the failure mode gap 20 named
/// and this repository greps its CI output for.
macro_rules! vectors {
    ($($file:literal => $key:literal),* $(,)?) => {
        pub const VECTORS: &[(&str, &str, &[u8])] = &[
            $(($file, $key, include_bytes!(concat!("../brotli/", $file)))),*
        ];
    };
}

vectors! {
    "interleaved-periods-q11.br" => "interleaved-periods",
    "interleaved-periods-short-q11.br" => "interleaved-periods-short",
    "empty-q1.br" => "empty",
    "empty-q11.br" => "empty",
    "empty-w10.br" => "empty",
    "empty-w24.br" => "empty",
    "one-byte-q1.br" => "one-byte",
    "one-byte-q11.br" => "one-byte",
    "one-byte-w10.br" => "one-byte",
    "one-byte-w24.br" => "one-byte",
    "short-ascii-q1.br" => "short-ascii",
    "short-ascii-q11.br" => "short-ascii",
    "short-ascii-w10.br" => "short-ascii",
    "short-ascii-w24.br" => "short-ascii",
    "repeated-byte-q0.br" => "repeated-byte",
    "repeated-byte-q1.br" => "repeated-byte",
    "repeated-byte-q11.br" => "repeated-byte",
    "repeated-byte-w10.br" => "repeated-byte",
    "repeated-byte-w24.br" => "repeated-byte",
    "repeated-pair-q1.br" => "repeated-pair",
    "repeated-pair-q11.br" => "repeated-pair",
    "repeated-pair-w10.br" => "repeated-pair",
    "repeated-pair-w24.br" => "repeated-pair",
    "english-prose-q0.br" => "english-prose",
    "english-prose-q1.br" => "english-prose",
    "english-prose-q5.br" => "english-prose",
    "english-prose-q9.br" => "english-prose",
    "english-prose-q11.br" => "english-prose",
    "english-prose-w10.br" => "english-prose",
    "english-prose-w24.br" => "english-prose",
    "utf8-text-q1.br" => "utf8-text",
    "utf8-text-q11.br" => "utf8-text",
    "utf8-text-w10.br" => "utf8-text",
    "utf8-text-w24.br" => "utf8-text",
    "incompressible-q1.br" => "incompressible",
    "incompressible-q11.br" => "incompressible",
    "incompressible-w10.br" => "incompressible",
    "incompressible-w24.br" => "incompressible",
    "sfnt-shaped-q1.br" => "sfnt-shaped",
    "sfnt-shaped-q11.br" => "sfnt-shaped",
    "sfnt-shaped-w10.br" => "sfnt-shaped",
    "sfnt-shaped-w24.br" => "sfnt-shaped",
}

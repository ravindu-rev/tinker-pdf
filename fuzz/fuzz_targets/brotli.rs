//! Brotli (RFC 7932): the bit reader, both prefix-code representations, the
//! block-switching machinery, the context maps, and the static dictionary; and
//! the encoder, over what the decoder made of a stream.
//!
//! What makes a fuzzer the right instrument here is that a Brotli meta-block
//! is **four independent description systems layered over one bit stream**,
//! and none of them validates another. The header describes prefix codes; the
//! prefix codes describe symbols; the symbols index context maps; the context
//! maps index back into the array of prefix codes. A hand-built fixture makes
//! all four agree by construction. An input that damages one layer and leaves
//! the others intact is where a decoder indexes an array it built from a
//! different number — and a fixture author does not write those.
//!
//! Two loops in this format can be made to consume nothing at all, which is
//! the property this target exists to keep true. A prefix code with one symbol
//! reads **no bits** (§3.4, §3.5), and a static-dictionary transform can
//! produce an **empty** word (`OmitFirst9` of a four-byte word, §8). A command
//! that did both would advance neither the reader nor the output; the decoder
//! names that case rather than trusting the input to make progress, and a hang
//! here is as much a bug as a panic.
//!
//! The control byte's low bits pick the **bounds** rather than the input, in
//! the shape `zip_archive` and `png` have: a target whose limits are all
//! shipped defaults never explores a refusal. One byte is deliberately in the
//! set, because it is the only ceiling from which `ExceedsOutputLimit` fires
//! on an otherwise perfectly good stream. The bits above them pick the
//! encoder's level.
//!
//! What is asserted beyond "it did not panic":
//!
//! - **A decode that succeeds respects the ceiling it was given.** WOFF2 sizes
//!   a table directory from this length and then reads the result against it,
//!   so a decoder that returned more than it promised is read past downstream
//!   rather than noticed here.
//! - **A roomier ceiling never changes the bytes.** Decoding the same stream
//!   under two ceilings must give the same output or a named refusal — the
//!   ceiling is a budget, not a parameter of the format.
//! - **A refusal at one ceiling is never a panic at another.** The tightest
//!   ceiling there is runs on every input, because `ExceedsOutputLimit` is the
//!   one refusal that has nothing to do with the stream's contents.
//! - **The filter's door and the strict one read one format.** `/BrotliDecode`
//!   keeps what decoded before the damage where `brotli_decode` refuses the
//!   stream, so what the strict door decodes the filter decodes whole, what it
//!   stops at the ceiling the filter fills the ceiling with, and what it
//!   refuses the filter calls incomplete — but for the one form it alone
//!   reads, RFC 9841 §6's large window, which the stream's first seven bits
//!   name.
//! - **What the encoder writes decodes to what it was given**, whatever that
//!   is: the bytes a stream decoded to, which a fuzzer's streams fill with the
//!   repeats, dictionary words and block switches an encoder looks for, or,
//!   where nothing decoded, the stream itself.
//!
//! # What this target cannot find, and what has to cover it instead
//!
//! Every assertion above is about this tree's **agreement with itself**: the
//! decoder did not panic, stayed under its ceiling, gave the same answer under
//! a roomier one and named the ceiling it refused for, and it reads what the
//! encoder beside it writes. The two share their tables and one reading of the
//! format, and ruling 13 bars asking another decoder, so this target is blind,
//! by construction, to a whole class: **a stream that decodes to the wrong
//! bytes**. A decoder and an encoder that both pushed §4's distance symbol 0
//! to the ring buffer of last distances would pass every assertion in this
//! file and misread every other encoder's streams.
//!
//! `crates/tinker-pdf-filters/tests/brotli_vectors.rs` is what holds that: its
//! committed streams were written by another encoder and their plaintexts are
//! stated in arithmetic. That file is where a correctness regression in this
//! decoder gets caught; this one covers the shapes a corpus of well-formed
//! streams never contains. The two are not substitutes and the seed corpus
//! here is not evidence of correctness.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_filters::{
    apply_chain, brotli_compress, brotli_decode, BrotliError, BrotliLevel, ChainOutput, Filter,
    FilterSpec, Limits,
};

/// The most the encoder is given: its slowest level takes milliseconds over a
/// few kilobytes, and what it looks for is all there in one.
const WRITTEN: usize = 1 << 11;

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);

    // Small enough that a decompression bomb is refused in milliseconds, and
    // varied enough that both sides of the ceiling are reachable from one
    // corpus.
    let limits = Limits::new(match knobs & 3 {
        0 => 1,
        1 => 1 << 10,
        2 => 1 << 16,
        _ => 1 << 22,
    });

    let strict = brotli_decode(body, &limits);

    let plain = strict.as_deref().unwrap_or(body);
    let plain = &plain[..plain.len().min(WRITTEN)];
    let level = BrotliLevel::ALL[usize::from(knobs >> 2) % BrotliLevel::ALL.len()];
    assert_eq!(
        brotli_decode(&brotli_compress(plain, level), &Limits::new(WRITTEN)).as_deref(),
        Ok(plain),
        "{level:?} wrote another stream than it was given"
    );

    // A chain of this one filter carries no parameters to refuse.
    let chain = [FilterSpec::new(Filter::Brotli)];
    if let Ok(ChainOutput::Bytes(kept)) = apply_chain(body, &chain, &limits) {
        assert!(kept.data.len() <= limits.max_output);
        match &strict {
            Ok(out) => assert!(kept.complete && kept.data == *out),
            Err(BrotliError::ExceedsOutputLimit { .. }) => {
                assert!(!kept.complete && kept.data.len() == limits.max_output);
            }
            Err(_) => assert!(
                !kept.complete || body.first().is_some_and(|byte| byte & 0x7f == 0x11),
                "a refused stream was called whole"
            ),
        }
    }

    match strict {
        Ok(out) => {
            assert!(
                out.len() <= limits.max_output,
                "a decode returned {} bytes against a ceiling of {}",
                out.len(),
                limits.max_output
            );

            // A larger budget must not change the answer. Only the refusal may
            // differ, and only in the direction that has more room.
            let roomier = Limits::new(limits.max_output.saturating_mul(4).max(1 << 22));
            match brotli_decode(body, &roomier) {
                Ok(again) => assert_eq!(again, out, "the ceiling changed the output"),
                Err(error) => {
                    panic!("a roomier ceiling refused what a tighter one decoded: {error}")
                }
            }
        }
        Err(BrotliError::ExceedsOutputLimit { limit }) => {
            assert_eq!(
                limit, limits.max_output,
                "the refusal named another ceiling"
            );
        }
        Err(_) => {}
    }

    // The tightest ceiling there is, on every input.
    match brotli_decode(body, &Limits::new(1)) {
        Ok(out) => assert!(out.len() <= 1),
        Err(BrotliError::ExceedsOutputLimit { limit }) => assert_eq!(limit, 1),
        Err(_) => {}
    }
});

//! JPEG 2000 (ITU-T T.800): the JP2 box walk and the Annex A codestream.
//!
//! This is the eighteenth target and it lands with the *first* milestone of
//! the decoder rather than the last, per plan 02's rule that every decoder
//! gets one the day it exists. The reason is specific to this format:
//! everything built after the headers parses attacker-controlled *structure*
//! — tag trees, packet headers, precinct partitions, code-block segment
//! lengths — so the target has to exist before that structure does, not after.
//!
//! Two attacker-controlled surfaces meet here. Annex I's boxes are a length
//! field that may be 32-bit, 64-bit, or "to the end of the file", and a value
//! below eight describes a box shorter than its own header — which a walk
//! that clamped would loop on forever. Annex A's markers hand out a tile grid
//! whose `XTsiz` is a divisor and whose `XOsiz` is a subtrahend, a component
//! count the standard puts at 16 384, and 32-bit dimensions whose product is
//! bounded by nothing in the file.
//!
//! What is asserted beyond "it did not panic":
//!
//! - a decode that **failed** is `Unsupported(Jpx)` and nothing else. That is
//!   the whole degradation contract for this codec — the caller draws the
//!   neutral placeholder — and a decoder that started returning something
//!   else would change what a reader sees.
//! - a decode that **succeeded** returns exactly as many sample bytes as its
//!   own reported geometry implies, and no more than the ceiling it was
//!   given. Nothing succeeds yet; the assertion is here from the first day so
//!   that the milestone which makes it succeed cannot make it succeed wrongly.
//! - the warning set stays deduplicated, so a stream of a million bad markers
//!   cannot turn leniency into an allocation attack.
//! - **`jpx_header` agrees with the decode it stands in for.** The comic path
//!   places a `.jp2` page's bytes on the strength of the header read alone, so
//!   a decode that succeeds must have had a header read that succeeded with the
//!   same width, height, channel count, precision and opacity — and a header
//!   read that refuses must be a file the decode refuses too. A header read
//!   that said yes to a file the decode refuses by a *declared* property would
//!   put a page into a document that then draws grey.
//! - what `jpx_colours` reads of a file's colour specifications is nothing
//!   where the header says that the file states no colour.
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion above is **structural**: the samples are the size the
//! geometry implies, the ceiling held, the precision is 8 or 16, and a
//! refusal is the named capability with a warning attached. None of them asks
//! whether the numbers are the ones the input actually describes, so a decode
//! that is well-formed and *wrong* passes this target exactly as a correct
//! one does.
//!
//! Correctness lives in `crates/tinker-pdf-filters/tests/jpx_reference.rs`.
//! That matters more than usual for this codec: a wrong JPEG 2000 decode is a
//! plausible photograph, not noise, so a structural check cannot distinguish
//! it from a good one by looking.
//!
//! This is the shape `brotli` records at length: an answer checked only
//! against other answers of the same tree, which a misreading they share
//! passes.
//!
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_filters::{
    jpx_colours, jpx_decode_request, jpx_header, Capability, FilterError, JpxColour, JpxRequest,
    JpxWindow, Limits,
};

/// The twelve bytes a JP2 file opens with (T.800 I.5.1), and the empty
/// `jp2h` needed to make the wrapper a walk rather than a rejection.
const SIGNATURE: [u8; 12] = [
    0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
];

/// The window bits 5 to 7 of the knob byte ask for, on the image a decode at
/// the knob's discard returns: none, or one of seven rectangles chosen for
/// their edges — a corner pixel, small rectangles inside a small image, a
/// row and a column to the image's far edge through a size that overflows
/// `u32` when added to its corner, a rectangle wholly off the image, and an
/// empty one.
fn window_of(knobs: u8) -> Option<JpxWindow> {
    let (x, y, width, height) = match knobs >> 5 {
        0 => return None,
        1 => (0, 0, 1, 1),
        2 => (1, 1, 2, 3),
        3 => (3, 2, 5, 4),
        4 => (0, 2, u32::MAX, 1),
        5 => (2, 0, 1, u32::MAX),
        6 => (u32::MAX, u32::MAX, 4, 4),
        _ => (0, 0, 0, 5),
    };
    Some(JpxWindow {
        x,
        y,
        width,
        height,
    })
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fuzz_target!(|data: &[u8]| {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);

    // Kept small so a fuzzer's time goes into the parsers rather than into
    // decoding a megapixel. The budget inside the decoder is the other half
    // of that: a generous ceiling here would let one input spend seconds in
    // tier-1 and time the run out instead of exploring it.
    let ceiling = match knobs & 3 {
        0 => 1 << 8,
        1 => 1 << 12,
        2 => 1 << 16,
        _ => 1 << 20,
    };
    let limits = Limits::new(ceiling);
    // Bits 3 and 4 drop that many resolution levels from the top (T.800
    // B.5), so the reduced geometry is fuzzed as the full one is: a discard
    // past a codestream's levels is clamped, never a panic.
    // And bits 5 to 7 ask for a window of that image (`window_of`).
    let request = JpxRequest {
        discard: (knobs >> 3) & 3,
        window: window_of(knobs),
    };

    // Bit 2 wraps the body in JP2 boxes. PDF permits both a whole JP2 file
    // and a bare codestream (7.4.9) and they take different paths through the
    // container, so a flat corpus reaches both only if something here splits
    // them — the same trick the `jbig2` target uses for its globals stream.
    let mut inputs: Vec<Vec<u8>> = vec![body.to_vec()];
    if knobs & 4 != 0 {
        let mut jp2 = SIGNATURE.to_vec();
        jp2.extend_from_slice(&boxed(b"ftyp", b"jp2 \x00\x00\x00\x00jp2 "));
        jp2.extend_from_slice(&boxed(
            b"jp2h",
            &boxed(b"ihdr", &[0, 0, 0, 4, 0, 0, 0, 4, 0, 1, 7, 7, 0, 0]),
        ));
        jp2.extend_from_slice(&boxed(b"jp2c", body));
        inputs.push(jp2);
    }

    for input in inputs {
        let mut warnings = Vec::new();
        let header = jpx_header(&input, &limits);
        // What the file states of its colours is read apart, and is nothing
        // where its header says that it states nothing.
        let colours = jpx_colours(&input);
        if let Ok(header) = &header {
            let unstated = header.colour == JpxColour::Unstated;
            assert!(!unstated || colours.is_empty(), "{colours:?}");
        }
        match jpx_decode_request(&input, &limits, &request, &mut warnings) {
            Ok((image, _)) => {
                let header = header.expect("a file that decodes has a header that reads");
                assert_eq!(
                    (header.components, header.precision, header.opacity),
                    (image.components, image.precision, image.opacity.is_some()),
                    "the header read and the decode disagree about the image"
                );
                // The header is the full size. A decode dropping `d` levels
                // lies on the grid divided by `2^d` and rounded up at both
                // ends, so each side is within one sample of the full side
                // halved `d` times, and is the full side at `d` of 0.
                assert!(
                    image.discard <= request.discard,
                    "a decode dropped more levels than it was asked to"
                );
                for (full, got, at, size) in [
                    (
                        header.width,
                        image.width,
                        request.window.map(|w| w.x),
                        request.window.map(|w| w.width),
                    ),
                    (
                        header.height,
                        image.height,
                        request.window.map(|w| w.y),
                        request.window.map(|w| w.height),
                    ),
                ] {
                    let (full, got) = (u64::from(full), u64::from(got));
                    let d = u32::from(image.discard);
                    let (lo, hi) = (full >> d, full.div_ceil(1 << d));
                    match (at, size) {
                        (Some(at), Some(size)) => {
                            // A window's side is its own clamped to the
                            // reduced image, whose side is between `lo` and
                            // `hi`; one off the image is empty.
                            let (at, size) = (u64::from(at), u64::from(size));
                            let most = (at + size).min(hi).saturating_sub(at.min(hi));
                            let least = (at + size).min(lo).saturating_sub(at.min(lo));
                            assert!(
                                got <= most && (got >= least || got == 0),
                                "a window's side {got} outside {least}..={most}"
                            );
                        }
                        _ => assert!(
                            (lo..=hi).contains(&got),
                            "a reduced side {got} is no side of the full {full} halved {d} times"
                        ),
                    }
                }
                assert_eq!(
                    image.width == 0,
                    image.height == 0,
                    "an empty window is an empty image both ways"
                );
                let bytes = if image.precision > 8 { 2usize } else { 1 };
                let want = (image.width as usize)
                    .checked_mul(image.height as usize)
                    .and_then(|n| n.checked_mul(image.components as usize))
                    .and_then(|n| n.checked_mul(bytes));
                assert_eq!(
                    Some(image.samples.len()),
                    want,
                    "a successful decode returned samples that are not the size \
                     its own geometry implies"
                );
                assert!(
                    image.samples.len() <= ceiling,
                    "the output ceiling was exceeded"
                );
                assert!(
                    image.precision == 8 || image.precision == 16,
                    "an output precision that is neither 8 nor 16"
                );
            }
            Err(error) => {
                // Rulings 2 and 3: the only failure this codec has is the
                // named capability, and the caller draws the placeholder for
                // it. `BadParams` would mean the API was held wrong, which no
                // input can do.
                assert_eq!(
                    error,
                    FilterError::Unsupported(Capability::Jpx),
                    "a JPX stream failed with something other than the refusal"
                );
                // A refusal that says nothing is a refusal a reader cannot
                // act on (ruling 10).
                assert!(!warnings.is_empty(), "a refusal left no warning");
                // The converse is not asserted: a header that reads is
                // allowed to belong to a file whose packets do not decode.
            }
        }

        let mut seen = warnings.clone();
        seen.sort_by_key(|w| w.as_str());
        seen.dedup();
        assert_eq!(
            seen.len(),
            warnings.len(),
            "a warning was recorded more than once"
        );
    }
});

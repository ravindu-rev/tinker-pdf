//! ICC profiles, whose header is a table of offsets into themselves.
//!
//! Every tag names its own offset and size and the parser has to believe
//! neither: a profile is 128 bytes of header followed by a count that is a
//! 32-bit field, then that many twelve-byte entries each pointing anywhere.
//! The arithmetic on those — `offset + size`, `132 + i * 12`, a curve's
//! `12 + count * 2` — is where ruling 1 lives in this format.
//!
//! Compiling is fuzzed beside parsing because it is where the values become
//! tables: a curve with an absurd count, a matrix of infinities, a gamma that
//! makes `pow` return something that is not a number, a multi-process
//! element's sample count, grid encoding or half float. A version 5 header
//! is read, and its `A2B*` and `B2A*` tags may hold elements, the calculator
//! among them: a program whose every count — its operations and the steps a
//! run takes, its stack, its nesting, its temporary channels, and the steps
//! a tag's runs take in all — is checked before it runs, and which runs at
//! each node of its stage's grid when the pipeline is built (`calc-v5.icc`
//! is the seed that reaches it). A version 5 profile's spectral connection
//! space is read too: its `svcn` viewing conditions, whose step counts are
//! file fields checked before the values they count, the reduction of its
//! `D2B*` tags' spectra to XYZ, and its `c2sp` and `s2cp` where its viewing
//! conditions are not the standard ones (`spectral-v5.icc`). Applying a lookup-table
//! transform over one, three or four inputs reads it through its grid, which
//! evaluates the table's pipeline at each node the colours reach
//! (`docs/design/icc.md`, P-22), so a hostile table builds its grid here too.
//! The other direction is compiled for every intent as well: a profile's
//! transform out of the connection space reads its `B2D*` tag's elements, or
//! its `B2A*` table — `mft1`, `mft2` or v4's `mBA `, whose five stages each
//! sit at an offset of the tag's own, or a version 5 profile's elements —
//! into as many channels as its data space has, or inverts its
//! matrix and its curves when it is built, where a table declaring more than
//! fifteen outputs, a stage past the tag's end, a singular matrix or a
//! falling curve is a typed refusal (`docs/design/icc.md`, "The output
//! transform"), and the gamut tag beside it answers for the same values;
//! and the connection-space value each intent's source gives,
//! which that transform takes from another profile, is read for components
//! of every count. A device link — class `link`, its connection-space field
//! naming the device it converts to — reads its `D2B0` or `A2B0` (`mft1`,
//! `mft2` or `mAB `) when it is parsed, and its transform is applied to
//! components of every count, where a table whose counts are not the two
//! spaces' is a typed refusal (`docs/design/icc.md`, "Device links").
//! Named colours — an `ncl2` tag, whose colour count and device coordinate
//! count are file fields checked before an entry is walked — are looked up
//! and converted to sRGB, every one of them. And the bytes are compiled as a
//! soft proof, its paper shown and not: its display leg's tables built from
//! the profile's input direction, then sRGB colours taken through its
//! device leg at every intent and back, connection-space values past either
//! end handed to its device leg, and every byte value in every channel
//! handed to its display leg, through a memo and without
//! (`docs/design/icc.md`, "Soft proofing (RC-05)"). The bytes are compiled
//! as an ICC destination at every intent too, sRGB colours taken through it
//! with and without its memo, and each soft proof's display leg composed
//! with it through the connection space
//! (`docs/design/output-pixel-models.md`, "A destination").
//!
//! # What this target checks, and what it does not
//!
//! **Only that the code did not panic, hang, or exhaust memory.** What the
//! calls below return is discarded. A profile whose tag table was read at the
//! wrong offsets, or whose curve came back with the wrong points, passes as
//! long as the arithmetic did not overflow. So a run that returned the *wrong* answer
//! passes this target exactly as a correct one does, and a green `cargo fuzz`
//! here is evidence about ruling 1 and about nothing else.
//!
//! That is worth writing down rather than leaving implied. Correctness lives
//! in `crates/tinker-pdf-color`'s own tests, which check transformed colour
//! values rather than that a parse returned.
//!
//! Recorded because the same shape has already cost this repository once: the
//! `brotli` target asserts only self-consistency and could not have found the
//! ring-buffer defect that a decoded-bytes comparison found immediately.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_color::icc::{
    Destination, DestinationMemo, Intent, Link, Output, Profile, Proof, ProofDisplay, ProofMemo,
    Transform, Transforms,
};

fuzz_target!(|data: &[u8]| {
    // An ICC destination of the bytes at every intent, where they make one:
    // a refusal is a typed `DestinationError`, never a panic.
    let destinations: Vec<Destination> = Intent::ALL
        .into_iter()
        .filter_map(|intent| Destination::new(data, intent).ok())
        .collect();
    for destination in &destinations {
        destination_all(destination);
    }
    // A soft proof of the bytes, where they make one, either way of showing
    // its paper: a refusal is a typed `ProofError`, never a panic. Each is
    // shown on each destination too.
    for display in [ProofDisplay::Relative, ProofDisplay::Paper] {
        if let Ok(proof) = Proof::new(data, display) {
            proof_all(&proof);
            for destination in &destinations {
                shown_all(&proof, destination);
            }
        }
    }
    let Ok(profile) = Profile::parse(data) else {
        return;
    };
    // A device link's transform, device to device, where the profile is one.
    if let Ok(link) = Link::compile(&profile) {
        link_all(&link);
    }
    // Named colours, each converted, and looked up by a name and by none.
    if let Some(named) = &profile.named {
        for colour in named.iter() {
            let _ = colour.to_rgb();
            let _ = colour.to_rgb16();
            let _ = named.get(colour.name());
        }
        let _ = named.get("");
    }
    // Every intent's transform, each compiled on its own and through the set
    // a colour space carries: an intent reads a table relative colorimetric's
    // parse did not, so a hostile `A2B0` or `A2B2` is reached only here.
    for intent in Intent::ALL {
        if let Some(transform) = Transform::compile(&profile, intent) {
            apply_all(&transform);
        }
        // And the other direction: a `B2A*` table read, or a model inverted
        // when it is built, where a hostile table, matrix or curve is a
        // refusal and never a panic.
        if let Ok(output) = Output::compile(&profile, intent) {
            output_all(&output);
        }
        connection_all(&profile, intent);
    }
    let Some(transforms) = Transforms::compile(profile) else {
        return;
    };
    for intent in Intent::ALL {
        apply_all(transforms.get(intent));
    }
});

/// The connection-space value an intent's source gives, which a transform
/// out of another profile takes, must answer for any components: in range,
/// past either end, not numbers, and too few or too many of them.
fn connection_all(profile: &Profile, intent: Intent) {
    let sets: [&[f64]; 7] = [
        &[0.0, 0.0, 0.0],
        &[1.0, 1.0, 1.0, 1.0],
        &[0.5, 0.25, 0.75],
        &[-1.0, 2.0, f64::NAN],
        &[f64::INFINITY, f64::NEG_INFINITY, 0.0],
        &[0.5],
        &[],
    ];
    for components in sets {
        let _ = profile.connection_value(intent, components);
    }
}

/// A proof must answer for any colour: sRGB colours at the cube's corners
/// and between them through every intent's device leg and back;
/// connection-space values in range, past either end and not numbers, as
/// Lab and as XYZ; and every byte value in every channel, and slices too
/// short and too long, through its display leg with a memo and without.
fn proof_all(proof: &Proof) {
    for intent in Intent::ALL {
        for rgb in [[0, 0, 0], [255, 255, 255], [255, 0, 0], [12, 200, 97]] {
            let _ = proof.apply(rgb, intent);
        }
        for pcs in [
            [0.0, 0.0, 0.0],
            [100.0, 0.0, 0.0],
            [0.9642, 1.0, 0.8249],
            [-1.0, 300.0, -300.0],
            [f64::NAN, f64::INFINITY, f64::NEG_INFINITY],
        ] {
            for lab in [false, true] {
                let _ = proof.device_from_connection(pcs, lab, intent);
            }
        }
    }
    let mut memo = ProofMemo::default();
    for byte in 0..=u8::MAX {
        let device = [byte, !byte, byte, !byte];
        let _ = proof.display(&device);
        let _ = proof.display_with(&device, &mut memo);
    }
    for device in [&[][..], &[7][..], &[1, 2, 3, 4, 5, 6][..]] {
        let _ = proof.display(device);
        let _ = proof.display_with(device, &mut memo);
    }
}

/// A destination must answer for any sRGB colour, through its memo and
/// without, the same colour twice.
fn destination_all(destination: &Destination) {
    let mut memo = DestinationMemo::default();
    for byte in 0..=u8::MAX {
        let rgb = [byte, !byte, byte.wrapping_mul(37)];
        let _ = destination.apply(rgb);
        let _ = destination.apply_with(rgb, &mut memo);
        let _ = destination.apply_with(rgb, &mut memo);
    }
}

/// A proof shown on a destination must answer for any device components:
/// every byte value in every channel, and too few or too many of them.
fn shown_all(proof: &Proof, destination: &Destination) {
    let mut memo = DestinationMemo::default();
    for byte in 0..=u8::MAX {
        let device = [byte, !byte, byte, !byte];
        let _ = proof.shown_on(&device, destination);
        let _ = proof.shown_on_with(&device, destination, &mut memo);
    }
    for device in [&[][..], &[7][..], &[1, 2, 3, 4, 5, 6][..]] {
        let _ = proof.shown_on(device, destination);
        let _ = proof.shown_on_with(device, destination, &mut memo);
    }
}

/// A device link must answer for any components: in range, past either end,
/// not numbers, and too few or too many of them.
fn link_all(link: &Link) {
    let sets: [&[f64]; 7] = [
        &[0.0; 15],
        &[1.0; 15],
        &[0.5, 0.25, 0.75, 0.125],
        &[-1.0, 2.0, f64::NAN, 0.5],
        &[f64::INFINITY, f64::NEG_INFINITY, 0.0],
        &[0.5],
        &[],
    ];
    for components in sets {
        let _ = link.apply(components);
    }
}

/// A transform out of the connection space must answer for any value a
/// caller hands it: black, the PCS white, a Lab white, values past either end
/// of the axis, and values that are not numbers; and so must its gamut tag,
/// where the profile carries one.
fn output_all(output: &Output) {
    for pcs in [
        [0.0, 0.0, 0.0],
        [0.9642, 1.0, 0.8249],
        [100.0, 0.0, 0.0],
        [0.5, 0.25, 0.75],
        [-1.0, 2.0, 1e300],
        [f64::NAN, f64::INFINITY, f64::NEG_INFINITY],
    ] {
        let _ = output.apply(pcs);
        let _ = output.in_gamut(pcs);
    }
}

/// A compiled transform must answer for any components a content stream
/// could name, including the ones outside 0..1 that `scn` is free to write,
/// and for the wrong number of them, which a malformed `/N` produces; and for
/// a row of every byte value in every channel, which reaches every entry of
/// the row path's tables (`docs/design/icc.md`, P-22, "The row path").
fn apply_all(transform: &Transform) {
    for components in [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.5, 0.25, 0.75],
        [-1.0, 2.0, f64::NAN],
        [f64::INFINITY, f64::NEG_INFINITY, 0.0],
    ] {
        let _ = transform.apply(&components);
    }
    let _ = transform.apply(&[]);
    let _ = transform.apply(&[0.5]);

    // Each byte in every channel, then against its complement in every
    // other, then a partial pixel.
    let inputs = transform.inputs().max(1);
    let mut samples = Vec::with_capacity(512 * inputs + 1);
    for byte in 0..=u8::MAX {
        samples.extend(std::iter::repeat_n(byte, inputs));
    }
    for byte in 0..=u8::MAX {
        for channel in 0..inputs {
            samples.push(if channel % 2 == 0 { byte } else { !byte });
        }
    }
    samples.push(7);
    let mut rgb = Vec::new();
    transform.convert_row(&samples, &mut rgb);
}

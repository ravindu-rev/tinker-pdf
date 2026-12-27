//! The committed JPEG XR fuzz seeds, replayed on stable.
//!
//! `fuzz/corpus/jxr/` holds every fixture as a whole Annex A file and again as
//! the bare `CODED_IMAGE( )` inside it, and in the same two forms a file of this
//! crate's encoder for each thing no fixture has — and the target that consumes
//! them needs nightly. So the seeds were only ever exercised when somebody ran
//! `cargo fuzz`, which is not on every commit, and a seed corpus nothing reads is
//! a corpus that stops describing the decoder without anybody noticing.
//!
//! This replays each one through the same knobs and the same assertions
//! `fuzz/fuzz_targets/jxr.rs` makes, minus the mutation. It is not fuzzing and
//! does not pretend to be: it is a regression test over inputs that were once
//! interesting, which is what a seed corpus is. It prints `RAN` or `SKIPPED`
//! for the reason every check that can be absent does
//! ([verification](../../../docs/verification.md)).
//!
//! # Why the seeds are written from the fixtures rather than by hand
//!
//! `jxr_fixtures.rs`'s `write_fuzz_seeds` copies them, so the two cannot
//! disagree about what a JPEG XR looks like. The seeds were rewritten when the
//! fixtures were: the encoder finding recorded in `tests/jxr/README.md` — that
//! `Lossless` does nothing without `QualityLevel` — changed every lossless
//! file, and a corpus still holding the old ones would have been exercising a
//! quantizer the fixtures no longer use. The encoder's own,
//! [`write_the_encoders_seeds`] writes: files to begin from, which need no
//! writing again when its choices change.
//!
//! # What this test found on its first run
//!
//! **Forty-two seeds, eighty-four decode attempts, zero successes.** The
//! target reads `data[0]` as knobs and decodes `data[1..]`, and the seeds were
//! written as raw files — so every one of them had its first byte swallowed
//! and its magic broken before the decoder saw it. The corpus exercised the
//! refusal paths and nothing else, which is the half a fuzzer is least short
//! of on its own.
//!
//! `write_fuzz_seeds` now prefixes the knob byte. That is the whole value of
//! replaying a corpus on stable: the seeds looked right in the directory
//! listing, the target ran without complaint, and only counting the successes
//! showed that none of them reached a parser.

use std::path::{Path, PathBuf};

use tinker_pdf_filters::{
    jxr_decode, jxr_encode, JxrBandQuantizers, JxrChannels, JxrCoding, JxrError, JxrImage,
    JxrOptions, JxrOrder, JxrOverlap, JxrQuantizers, JxrSource, JxrTiles, Limits,
};

/// The seed directory, from this crate rather than from the working directory.
fn seeds() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/jxr");
    dir.is_dir().then_some(dir)
}

/// The target's own reading of its first byte, restated so that a seed means
/// here exactly what it means there.
fn knobs(data: &[u8]) -> (usize, Vec<Vec<u8>>) {
    /// A.5's four-byte file header, as the target spells it.
    const FILE_HEADER: [u8; 8] = [0x49, 0x49, 0xBC, 0x01, 0x08, 0x00, 0x00, 0x00];
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);
    let ceiling = match knobs & 3 {
        0 => 1 << 8,
        1 => 1 << 12,
        2 => 1 << 16,
        _ => 1 << 20,
    };
    let mut inputs: Vec<Vec<u8>> = vec![body.to_vec()];
    if knobs & 4 != 0 {
        let mut wrapped = FILE_HEADER.to_vec();
        wrapped.extend_from_slice(body);
        inputs.push(wrapped);
    }
    if knobs & 8 != 0 {
        let mut bare = b"WMPHOTO\0".to_vec();
        bare.extend_from_slice(body);
        inputs.push(bare);
    }
    (ceiling, inputs)
}

/// The target's `written_again`, restated too: a small picture that decoded is
/// written without loss and with some, as the first byte says, and comes back.
fn written_again(image: &JxrImage, knobs: u8) {
    let source = JxrSource {
        width: image.width,
        height: image.height,
        channels: image.format.channels,
        bits_per_component: image.bits_per_component(),
        stride: image.data.len() / image.height as usize,
        data: &image.data,
    };
    let overlaps = [
        JxrOverlap::None,
        JxrOverlap::Samples,
        JxrOverlap::SamplesAndMeans,
    ];
    let options = JxrOptions {
        overlap: overlaps[usize::from(knobs >> 4) % 3],
        order: if knobs & 0x40 == 0 {
            JxrOrder::Spatial
        } else {
            JxrOrder::Frequency
        },
        tiles: (knobs & 0x80 != 0).then_some(JxrTiles {
            size: (1, 2),
            hard: knobs & 0x10 != 0,
        }),
        orientation: image.orientation,
        resolution: image.resolution,
        ..JxrOptions::default()
    };
    let by = JxrQuantizers::uniform(knobs);
    for coding in [JxrCoding::Lossless, JxrCoding::Lossy(by)] {
        let options = JxrOptions { coding, ..options };
        let file = jxr_encode(&source, &options).expect("a picture there is");
        let again = jxr_decode(&file, &Limits::new(1 << 20)).expect("the encoder's own file");
        assert!(again.complete && again.warnings.is_empty());
        assert_eq!(
            (again.width, again.height, again.format.channels),
            (image.width, image.height, image.format.channels)
        );
        assert_eq!(again.orientation, image.orientation);
        assert_eq!(again.resolution, image.resolution);
        if coding == JxrCoding::Lossless {
            assert_eq!(again.data, image.data, "{options:?} wrote another picture");
        }
    }
}

/// Every seed either decodes into a raster its own geometry describes, or
/// refuses with one of [`JxrError`]'s named decisions.
///
/// The two halves are the point. "It did not panic" is ruling 1 and is the
/// least of what a decoder owes; what this adds is that a *success* is
/// self-consistent — the right number of bytes, a depth the output contract
/// admits, a non-empty picture, and no warning recorded twice, which is the
/// dedup ruling 10 asks for so that a file with a million damaged tiles cannot
/// turn leniency into an allocation attack.
#[test]
fn every_committed_seed_decodes_or_refuses_by_name() {
    let Some(dir) = seeds() else {
        println!("jxr-seeds: SKIPPED (no fuzz/corpus/jxr)");
        return;
    };
    let mut files = 0;
    let mut decoded = 0;
    let mut refused = 0;
    let entries = std::fs::read_dir(&dir).expect("the seed directory is committed");
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let data = std::fs::read(&path).expect("a committed seed");
        files += 1;
        let (ceiling, inputs) = knobs(&data);
        let limits = Limits::new(ceiling);
        for input in inputs {
            match jxr_decode(&input, &limits) {
                Ok(image) => {
                    let per = usize::from(image.bits_per_component() / 8);
                    let want = (image.width as usize)
                        .checked_mul(image.height as usize)
                        .and_then(|n| n.checked_mul(usize::from(image.channels())))
                        .and_then(|n| n.checked_mul(per));
                    assert_eq!(
                        Some(image.data.len()),
                        want,
                        "{}: a raster that is not the size its geometry implies",
                        path.display()
                    );
                    assert!(
                        image.data.len() <= ceiling,
                        "{}: the output ceiling was exceeded",
                        path.display()
                    );
                    assert!(
                        matches!(image.bits_per_component(), 8 | 16),
                        "{}: an output depth that is neither 8 nor 16",
                        path.display()
                    );
                    assert!(
                        image.width > 0 && image.height > 0,
                        "{}: a zero-sized success",
                        path.display()
                    );
                    let mut seen: Vec<&str> = image.warnings.iter().map(|w| w.as_str()).collect();
                    seen.sort_unstable();
                    seen.dedup();
                    assert_eq!(
                        seen.len(),
                        image.warnings.len(),
                        "{}: a warning was recorded more than once",
                        path.display()
                    );
                    if image.width * image.height <= 1 << 12 {
                        written_again(&image, data[0]);
                    }
                    decoded += 1;
                }
                Err(error) => {
                    // A closed enum of decisions. The match is exhaustive on
                    // purpose: adding a variant without deciding whether a
                    // fuzzer may reach it should fail to compile here as well
                    // as in the target.
                    match error {
                        JxrError::NotJxr
                        | JxrError::UnsupportedFileVersion(_)
                        | JxrError::UnsupportedCodestreamVersion(_)
                        | JxrError::Truncated
                        | JxrError::MissingRequiredTag(_)
                        | JxrError::ReservedValue(_)
                        | JxrError::BadDimensions
                        | JxrError::BadTiling
                        | JxrError::BadIndexTable
                        | JxrError::BadProfileLevel
                        | JxrError::BadAlphaPlane
                        | JxrError::BadTileStartCode(_)
                        | JxrError::TooManySamples { .. }
                        | JxrError::TooManyTiles { .. }
                        | JxrError::TooManyComponents { .. }
                        | JxrError::TooManyMacroblocks { .. }
                        | JxrError::ExceedsOutputLimit { .. }
                        | JxrError::Unsupported(_) => {}
                    }
                    refused += 1;
                }
            }
        }
    }
    // A corpus that quietly emptied would otherwise pass every assertion
    // above, which is the failure mode `docs/verification.md` keeps the RAN
    // discipline for.
    assert!(files > 0, "the committed seed corpus is empty");
    // **The count that matters.** See the module header: a corpus whose every
    // seed refuses is one the decoder never runs on, and it looks identical
    // to a healthy one from the outside.
    assert!(
        decoded > 0,
        "not one seed decoded: the corpus exercises only the refusal paths"
    );
    println!("RAN jxr-seeds: {files} seeds, {decoded} decoded, {refused} refused");
}

/// The corpus still holds both entry points.
///
/// `jxr_decode` takes a whole Annex A file *and* a bare `CODED_IMAGE( )`, and
/// the two take different paths through the front of the decoder — one walks a
/// directory of file offsets, the other goes straight to clause 8. A corpus
/// that lost one half would keep passing the replay above while covering half
/// as much, which is exactly the kind of silent narrowing a seed count does
/// not catch.
#[test]
fn the_corpus_holds_both_of_the_decoders_entry_points() {
    let Some(dir) = seeds() else {
        println!("jxr-seeds: SKIPPED (no fuzz/corpus/jxr)");
        return;
    };
    let mut files = 0;
    let mut codestreams = 0;
    for entry in std::fs::read_dir(&dir)
        .expect("the seed directory")
        .flatten()
    {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".jxr") {
            files += 1;
        } else if name.ends_with(".codestream") {
            codestreams += 1;
        }
    }
    assert!(files > 0, "no Annex A files in the corpus");
    assert!(codestreams > 0, "no bare codestreams in the corpus");
    assert_eq!(
        files, codestreams,
        "every fixture should contribute one of each"
    );
}

/// The knob byte a seed begins with, as `jxr_fixtures.rs`' `seed` writes it: the
/// largest ceiling and neither wrapping. The upper bits say how the target
/// writes the picture again, so each seed has its own.
fn seed(body: &[u8], again: usize) -> Vec<u8> {
    let mut out = vec![0x03 | (again as u8) << 4];
    out.extend_from_slice(body);
    out
}

/// Writes the seeds of `fuzz/corpus/jxr` that this crate's encoder made: a small
/// picture for each thing the platform's encoder would not write, or was not
/// asked to, each as a file and as the primary image's codestream.
#[test]
#[ignore = "writes files of fuzz/corpus/jxr, which are committed"]
fn write_the_encoders_seeds() {
    // Noise with no state: the same at each place every time.
    fn noise(x: u32, y: u32) -> u32 {
        (x * 73 + y * 179 + x * y * 31).wrapping_mul(0x9E37_79B1) >> 24
    }
    /// The sample at a column, a row and a channel.
    type Sample = fn(u32, u32, u32) -> u32;
    struct Seed {
        name: &'static str,
        size: (u32, u32),
        samples: (JxrChannels, u8),
        options: JxrOptions,
        at: Sample,
    }
    let slope: Sample = |x, y, c| (3 * x + 2 * y + 40 * c + noise(x, y) % 9) % 256;
    let tiles = |size, hard| Some(JxrTiles { size, hard });
    let base = JxrOptions::default();
    let bands = |dc, lowpass, highpass| JxrBandQuantizers {
        dc,
        lowpass,
        highpass,
    };
    let by = JxrQuantizers {
        luma: bands(9, 17, 33),
        chroma: [bands(20, 40, 60), bands(25, 45, 65)],
        alpha: Some(bands(30, 50, 70)),
    };
    let written = [
        // The overlap of both levels over the edges of soft tiles.
        Seed {
            name: "own-soft-tiles",
            size: (64, 48),
            samples: (JxrChannels::Rgb, 8),
            options: JxrOptions {
                overlap: JxrOverlap::SamplesAndMeans,
                tiles: tiles((3, 1), false),
                ..base
            },
            at: slope,
        },
        // And short of the edges of hard ones, of one macroblock and of more.
        Seed {
            name: "own-hard-tiles",
            size: (72, 40),
            samples: (JxrChannels::Gray, 8),
            options: JxrOptions {
                overlap: JxrOverlap::SamplesAndMeans,
                order: JxrOrder::Frequency,
                tiles: tiles((2, 2), true),
                ..base
            },
            at: slope,
        },
        // Quantizers of each band and each channel's own, the alpha's too.
        Seed {
            name: "own-quantizers",
            size: (40, 40),
            samples: (JxrChannels::Rgba, 8),
            options: JxrOptions {
                coding: JxrCoding::Lossy(by),
                overlap: JxrOverlap::Samples,
                ..base
            },
            at: slope,
        },
        // Sixteen bits and coarse steps.
        Seed {
            name: "own-coarse",
            size: (48, 32),
            samples: (JxrChannels::Rgb, 16),
            options: JxrOptions {
                coding: JxrCoding::Lossy(JxrQuantizers::uniform(150)),
                ..base
            },
            at: |x, y, c| (900 * x + 700 * y + 9000 * c + 64 * noise(x, y)) % 65_536,
        },
        // The least and the most in turn: the longest levels there are.
        Seed {
            name: "own-levels",
            size: (32, 32),
            samples: (JxrChannels::Rgb, 16),
            options: base,
            at: |x, y, c| 65_535 * ((x / 4 + y / 4 + c + noise(x, y) % 2) % 2),
        },
        // Sides of no whole number of macroblocks, shown turned.
        Seed {
            name: "own-margins",
            size: (33, 17),
            samples: (JxrChannels::Bgra, 8),
            options: JxrOptions {
                overlap: JxrOverlap::Samples,
                orientation: tinker_pdf_filters::ImageOrientation::RightTop,
                resolution: Some((300.0, 200.0)),
                ..base
            },
            at: slope,
        },
        Seed {
            name: "own-pixel",
            size: (1, 1),
            samples: (JxrChannels::Gray, 8),
            options: base,
            at: |_, _, _| 77,
        },
    ];
    let dir = seeds().expect("fuzz/corpus/jxr is committed");
    for (n, of) in written.into_iter().enumerate() {
        let Seed {
            name,
            size: (width, height),
            samples: (channels, bits),
            options,
            at,
        } = of;
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                for c in 0..u32::from(channels.count()) {
                    let bytes = (at(x, y, c) as u16).to_le_bytes();
                    data.extend_from_slice(&bytes[..usize::from(bits / 8)]);
                }
            }
        }
        let source = JxrSource {
            width,
            height,
            channels,
            bits_per_component: bits,
            stride: data.len() / height as usize,
            data: &data,
        };
        let file = jxr_encode(&source, &options).expect("a picture there is");
        let signature = file.windows(8).position(|at| at == b"WMPHOTO\0");
        let codestream = &file[signature.expect("a coded image")..];
        for (kind, body) in [("jxr", &file[..]), ("codestream", codestream)] {
            let path = dir.join(format!("{name}.{kind}"));
            std::fs::write(path, seed(body, n + 1)).expect("writing a seed");
        }
    }
}

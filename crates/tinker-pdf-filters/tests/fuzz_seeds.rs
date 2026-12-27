//! Eleven committed fuzz corpora, replayed on stable, measured for *reach*.
//!
//! `jbig2_seeds.rs`, `jpx_seeds.rs` and `jxr_seeds.rs` do this one corpus at a
//! time because each needs the target's own knob handling restated. These
//! eleven are simpler — most take the input whole — so they share a file.
//!
//! # The question these answer, which "it did not panic" does not
//!
//! A cargo-fuzz target that decodes arbitrary bytes is *supposed* to spend
//! most of its time being refused. That makes a corpus of seeds which are all
//! refused indistinguishable, from the outside, from a corpus of seeds which
//! all decode: both run clean, and both report the same seed count.
//!
//! The difference matters enormously. A seed that decodes puts the fuzzer's
//! mutations one bit away from a *valid* file, which is where the interesting
//! defects are; a seed that is refused on its first byte leaves the mutator
//! exploring the space of things that are not the format at all.
//!
//! `fuzz/corpus/jxr` held forty-two seeds and decoded **none** of them, and
//! `fuzz/corpus/jpx` held six more of the same shape — in both cases because
//! the target eats a control byte the seeds were not written with. Neither was
//! visible until something counted. So these tests count, and each asserts
//! that **at least one** seed reaches a successful decode.
//!
//! # What they are not
//!
//! Not fuzzing, and not a correctness check either. A decode that *succeeded*
//! is not compared against anything here — that is what
//! `crates/tinker-pdf-filters/tests/vectors.rs` and the PNG suite are for.
//! These answer one question only: does the corpus reach the code it was
//! written for?

use std::path::{Path, PathBuf};

use tinker_pdf_filters::{
    apply_chain, ascii85_decode, ascii_hex_decode, bmp_decode, brotli_compress, brotli_decode,
    ccitt_decode, flate_decode, gif_decode, jpeg_decode, jpeg_decode_strips, lzw_decode,
    png_decode, png_scan, run_length_decode, tiff_decode, tiff_scan, webp_decode,
    webp_encode_lossless, BrotliError, BrotliLevel, CcittParams, ChainOutput, Filter, FilterSpec,
    ImagePixels, JpegLayout, JpegScale, JpegSink, Limits, WebpEffort, WebpImage,
    WebpLosslessOptions, WebpSamples, WebpSource,
};

/// One corpus directory, or `None` when the fuzz tree is not in this checkout.
fn seeds(name: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/corpus/{name}"));
    if !dir.is_dir() {
        return None;
    }
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let path: PathBuf = entry.path();
        if path.is_file() {
            let label = path.file_name()?.to_string_lossy().into_owned();
            out.push((label, std::fs::read(&path).ok()?));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Some(out)
}

/// Reports the count and holds the floor: a corpus that reaches nothing is a
/// corpus that has stopped describing its decoder.
fn report(name: &str, seeds: usize, reached: usize) {
    assert!(seeds > 0, "fuzz/corpus/{name} is empty");
    assert!(
        reached > 0,
        "fuzz/corpus/{name}: not one of {seeds} seeds reaches a successful \
         decode, so the corpus exercises only the refusal path"
    );
    println!("RAN {name}-seeds: {seeds} seeds, {reached} reach the decoder");
}

/// The one-byte output-ceiling knob `png`, `tiff`, `bmp`, `gif`, `webp` and
/// `brotli` share.
fn ceiling_knob(data: &[u8]) -> (Limits, &[u8]) {
    let (control, body) = data.split_at(data.len().min(1));
    let knobs = control.first().copied().unwrap_or(0);
    let limits = Limits::new(match knobs & 3 {
        0 => 1,
        1 => 1 << 10,
        2 => 1 << 16,
        _ => 1 << 22,
    });
    (limits, body)
}

#[test]
fn the_png_seeds_reach_the_decoder() {
    let Some(files) = seeds("png") else {
        println!("png-seeds: SKIPPED (no fuzz/corpus/png)");
        return;
    };
    let mut reached = 0;
    for (label, data) in &files {
        let (limits, body) = ceiling_knob(data);
        // The scan is a public entry point of its own, so reaching *either* is
        // reaching the decoder — a seed the ceiling refuses still walked the
        // chunks to find out.
        let scanned = png_scan(body).is_ok();
        let roomy = Limits::new(1 << 22);
        if scanned && png_decode(body, &roomy).is_ok() {
            reached += 1;
        }
        // A ceiling of one byte is deliberately in the knob set, so a refusal
        // here is expected rather than a defect; what is checked is that the
        // *format* was understood.
        let _ = png_decode(body, &limits);
        assert!(
            !scanned || png_scan(body).is_ok(),
            "{label}: png_scan is not deterministic"
        );
    }
    report("png", files.len(), reached);
}

#[test]
fn the_bmp_seeds_reach_the_decoder() {
    let Some(files) = seeds("bmp") else {
        println!("bmp-seeds: SKIPPED (no fuzz/corpus/bmp)");
        return;
    };
    let mut reached = 0;
    for (_label, data) in &files {
        let (limits, body) = ceiling_knob(data);
        if bmp_decode(body, &Limits::new(1 << 22)).is_ok() {
            reached += 1;
        }
        let _ = bmp_decode(body, &limits);
    }
    report("bmp", files.len(), reached);
}

#[test]
fn the_gif_seeds_reach_the_decoder() {
    let Some(files) = seeds("gif") else {
        println!("gif-seeds: SKIPPED (no fuzz/corpus/gif)");
        return;
    };
    let mut reached = 0;
    for (_label, data) in &files {
        let (limits, body) = ceiling_knob(data);
        if gif_decode(body, &Limits::new(1 << 22)).is_ok() {
            reached += 1;
        }
        let _ = gif_decode(body, &limits);
    }
    report("gif", files.len(), reached);
}

#[test]
fn the_webp_seeds_reach_the_decoder() {
    let Some(files) = seeds("webp") else {
        println!("webp-seeds: SKIPPED (no fuzz/corpus/webp)");
        return;
    };
    let mut reached = 0;
    for (label, data) in &files {
        let (limits, body) = ceiling_knob(data);
        let roomy = Limits::new(1 << 22);
        if let Ok(image) = webp_decode(body, &roomy) {
            reached += 1;
            // The target's relation between the two directions: what the encoder
            // writes of a small picture decodes to it, at the effort the seed
            // asks for.
            if image.width * image.height <= 1 << 10 {
                let effort = WebpEffort::ALL[usize::from(data[0] >> 2) % WebpEffort::ALL.len()];
                let again = webp_decode(&lossless(&image, effort), &roomy);
                let again = again.unwrap_or_else(|error| panic!("{label}: {error}"));
                assert!(again.complete && again.warnings.is_empty(), "{label}");
                assert_eq!(
                    again.pixels, image.pixels,
                    "{label}: {effort:?} wrote another picture than it was given"
                );
            }
        }
        let _ = webp_decode(body, &limits);
    }
    report("webp", files.len(), reached);
}

/// `image` written without loss.
fn lossless(image: &WebpImage, effort: WebpEffort) -> Vec<u8> {
    let source = WebpSource {
        width: image.width,
        height: image.height,
        samples: match &image.pixels {
            ImagePixels::Rgba(_) => WebpSamples::Rgba,
            _ => WebpSamples::Rgb,
        },
        stride: image.width as usize * image.pixels.bytes_per_pixel(),
        data: image.pixels.data(),
    };
    let options = WebpLosslessOptions {
        effort,
        ..WebpLosslessOptions::default()
    };
    webp_encode_lossless(&source, &options).expect("a picture there is")
}

/// Writes the seeds of `fuzz/corpus/webp` that this crate's encoder made: a
/// picture for each way it has of sending one, at the effort that finds it.
/// They need no writing again when the encoder's choices change: a seed is a
/// file to begin from, whoever wrote it.
#[test]
#[ignore = "writes files of fuzz/corpus/webp, which are committed"]
fn write_the_lossless_webp_seeds() {
    type Colour = fn(u32, u32) -> [u8; 4];
    // Noise with no state: the same at each place every time.
    fn noise(x: u32, y: u32) -> u32 {
        (x * 73 + y * 179 + x * y * 31).wrapping_mul(0x9E37_79B1) >> 24
    }
    let pictures: [(&str, (u32, u32), WebpEffort, Colour); 6] = [
        // Two colours, eight pixels to one.
        ("own-two-colours", (61, 40), WebpEffort::Fast, |x, y| {
            [((x / 7 + y / 5) % 2 * 255) as u8, 90, 10, 255]
        }),
        // Two hundred, and predictors over their places.
        ("own-palette", (64, 40), WebpEffort::Dense, |x, y| {
            let level = (2 * x + y + noise(x, y) % 2).min(199) as u8;
            [level, level / 2, 255 - level, 255]
        }),
        // Shapes that come back, and half of the picture in other codes.
        ("own-groups", (96, 64), WebpEffort::Ratio, |x, y| {
            if x < 48 {
                let ink = noise(x % 12, y % 9) as u8 / 4;
                return if x % 12 < 8 && y % 9 < 6 {
                    [ink, ink, ink, 255]
                } else {
                    [255; 4]
                };
            }
            let light = 40 + 2 * x + noise(x, y) % 9;
            [light as u8, (light * 7 / 8) as u8, (light / 2) as u8, 255]
        }),
        // Colours met before, in no order: the colour cache.
        ("own-cache", (64, 48), WebpEffort::Ratio, |x, y| {
            let colour = noise(x, y) % 97;
            [colour * 41, colour * 113, colour * 59, 255].map(|sample| sample as u8)
        }),
        // Shares of green in red and in blue, block by block.
        ("own-shares", (72, 48), WebpEffort::Dense, |x, y| {
            let light = 50 + x + y + noise(x, y) % 7;
            let share = if x < 36 { 3 } else { 5 };
            let blue = 200 - light * share / 8 + noise(y, x) % 3;
            [light * share / 4, light, blue, 255].map(|sample| sample as u8)
        }),
        // Ramps that wrap round, alpha too: runs of what predictors leave.
        ("own-ramps", (48, 48), WebpEffort::Ratio, |x, y| {
            [29 * x + 7 * y, 3 * x + 41 * y, x * y, 5 * x + 3 * y].map(|sample| sample as u8)
        }),
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/webp");
    for (name, (width, height), effort, colour) in pictures {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let pixels = places.flat_map(|(x, y)| colour(x, y)).collect();
        let image = WebpImage {
            width,
            height,
            pixels: ImagePixels::Rgba(pixels),
            complete: true,
            warnings: Vec::new(),
        };
        // The target's control byte: the roomiest ceiling, and the effort.
        let level = WebpEffort::ALL.iter().position(|&other| other == effort);
        let mut seed = vec![3 | (level.expect("one of them") as u8) << 2];
        seed.extend(lossless(&image, effort));
        println!("{name}: {} bytes", seed.len());
        std::fs::write(dir.join(name), seed).expect("a seed is written");
    }
}

#[test]
fn the_tiff_seeds_reach_the_decoder() {
    let Some(files) = seeds("tiff") else {
        println!("tiff-seeds: SKIPPED (no fuzz/corpus/tiff)");
        return;
    };
    let mut reached = 0;
    for (_label, data) in &files {
        let (_, body) = ceiling_knob(data);
        let roomy = Limits::new(1 << 22);
        if tiff_scan(body).is_ok() && tiff_decode(body, &roomy).is_ok() {
            reached += 1;
        }
    }
    report("tiff", files.len(), reached);
}

#[test]
fn the_brotli_seeds_reach_the_decoder() {
    let Some(files) = seeds("brotli") else {
        println!("brotli-seeds: SKIPPED (no fuzz/corpus/brotli)");
        return;
    };
    let mut reached = 0;
    let chain = [FilterSpec::new(Filter::Brotli)];
    for (label, data) in &files {
        let (limits, body) = ceiling_knob(data);
        // The target's relation between the format's two doors: the filter
        // decodes whole what the strict one decodes, fills the ceiling the
        // strict one stops at, and calls incomplete what it refuses, but for
        // a large window, which the first seven bits name.
        let Ok(ChainOutput::Bytes(kept)) = apply_chain(body, &chain, &limits) else {
            panic!("{label}: a chain with no parameters was refused");
        };
        match brotli_decode(body, &limits) {
            Ok(out) => assert!(kept.complete && kept.data == out, "{label}"),
            Err(BrotliError::ExceedsOutputLimit { limit }) => {
                assert!(!kept.complete && kept.data.len() == limit, "{label}");
            }
            Err(_) => assert!(
                !kept.complete || body.first().is_some_and(|byte| byte & 0x7f == 0x11),
                "{label}"
            ),
        }
        let roomy = Limits::new(1 << 22);
        if let Ok(out) = brotli_decode(body, &roomy) {
            reached += 1;
            // The target's own invariant: a roomier ceiling may not change the
            // answer. Restated here because it is cheap and because this
            // corpus is the largest in the tree.
            let roomier = Limits::new(1 << 24);
            assert_eq!(
                brotli_decode(body, &roomier).ok().as_ref(),
                Some(&out),
                "{label}: the ceiling changed the output"
            );
            // And its other one: what the encoder writes, at the level the
            // seed asks for, decodes to what it was given.
            let level = BrotliLevel::ALL[usize::from(data[0] >> 2) % BrotliLevel::ALL.len()];
            assert_eq!(
                brotli_decode(&brotli_compress(&out, level), &roomy).ok(),
                Some(out),
                "{label}: {level:?} wrote another stream than it was given"
            );
        }
    }
    report("brotli", files.len(), reached);
}

#[test]
fn the_ccitt_seeds_reach_the_decoder() {
    let Some(files) = seeds("ccitt") else {
        println!("ccitt-seeds: SKIPPED (no fuzz/corpus/ccitt)");
        return;
    };
    let mut reached = 0;
    for (label, data) in &files {
        // The target's two control bytes, restated so a seed means here what it
        // means there. `columns` comes from the second byte, which is why this
        // corpus needs a two-byte prefix and not one.
        let (control, body) = data.split_at(data.len().min(2));
        let knobs = control.first().copied().unwrap_or(0);
        let params = CcittParams {
            k: match knobs & 3 {
                0 => 0,
                1 => -1,
                _ => 4,
            },
            columns: u32::from(control.get(1).copied().unwrap_or(8)).max(1),
            rows: match (knobs >> 6) & 3 {
                0 => 0,
                1 => 1,
                2 => 4,
                _ => 64,
            },
            black_is_1: knobs & 4 != 0,
            byte_align: knobs & 8 != 0,
            end_of_line: knobs & 16 != 0,
            end_of_block: knobs & 32 == 0,
        };
        let (packed, _) = ccitt_decode(body, &params, 1 << 20);
        // CCITT has no failure return: an undecodable stream yields the rows it
        // managed. So "reached" is "produced at least one whole row", which is
        // the weakest honest reading of the same question.
        let stride = (params.columns as usize).div_ceil(8);
        if !packed.is_empty() {
            reached += 1;
            assert_eq!(
                packed.len() % stride,
                0,
                "{label}: a partial row puts every row after it at the wrong offset"
            );
        }
    }
    report("ccitt", files.len(), reached);
}

#[test]
fn the_inflate_seeds_reach_the_decoder() {
    let Some(files) = seeds("inflate") else {
        println!("inflate-seeds: SKIPPED (no fuzz/corpus/inflate)");
        return;
    };
    let limits = Limits::new(1 << 20);
    let mut reached = 0;
    for (_label, data) in &files {
        if flate_decode(data, &limits, None).is_ok() {
            reached += 1;
        }
    }
    report("inflate", files.len(), reached);
}

#[test]
fn the_lzw_seeds_reach_the_decoder() {
    let Some(files) = seeds("lzw") else {
        println!("lzw-seeds: SKIPPED (no fuzz/corpus/lzw)");
        return;
    };
    let limits = Limits::new(1 << 20);
    let mut reached = 0;
    for (label, data) in &files {
        // Both conventions, because the early-change bit is the whole reason
        // this decoder is interesting and a seed that only works under one of
        // them is still reaching the code.
        let early = lzw_decode(data, &limits, true, None);
        let late = lzw_decode(data, &limits, false, None);
        if early.is_ok() || late.is_ok() {
            reached += 1;
        }
        if let (Ok(a), Ok(b)) = (&early, &late) {
            // Not an equality: the two conventions legitimately differ. What is
            // checked is that neither invented output past the ceiling.
            assert!(a.data.len() <= limits.max_output, "{label}");
            assert!(b.data.len() <= limits.max_output, "{label}");
        }
    }
    report("lzw", files.len(), reached);
}

/// What a strip decode hands its sink: the layout, and every strip's first
/// row, row count and bytes, in order.
#[derive(Default)]
struct Strips {
    layouts: Vec<JpegLayout>,
    rows: Vec<(u32, u32)>,
    bytes: usize,
}

impl JpegSink for Strips {
    fn begin(&mut self, layout: JpegLayout) {
        self.layouts.push(layout);
    }

    fn strip(&mut self, y: u32, rows: u32, data: &[u8]) {
        self.rows.push((y, rows));
        self.bytes += data.len();
    }
}

#[test]
fn the_jpeg_seeds_reach_the_decoder() {
    let Some(files) = seeds("jpeg") else {
        println!("jpeg-seeds: SKIPPED (no fuzz/corpus/jpeg)");
        return;
    };
    let mut reached = 0;
    let mut scales = Vec::new();
    for (label, data) in &files {
        // The target's call: the scale the input's length picks, full size
        // through the whole-image decode and a reduced one through the strips.
        let scale = JpegScale::ALL[data.len() % 4];
        let decoded = match scale {
            JpegScale::Full => jpeg_decode(data, 1 << 22).map(|image| {
                // The geometry has to describe the samples it returned, which
                // is the assertion `fuzz/fuzz_targets/jpeg.rs` does not make —
                // see that file's header.
                assert_eq!(
                    image.data.len(),
                    image.width as usize * image.height as usize * image.color.components(),
                    "{label}: the samples are not the geometry's"
                );
                (image.width, image.height)
            }),
            scale => {
                let mut strips = Strips::default();
                jpeg_decode_strips(data, 1 << 22, scale, &mut strips).map(|frame| {
                    let layout = frame.layout;
                    assert_eq!(strips.layouts, vec![layout], "{label}: one layout, first");
                    let rows: u32 = strips.rows.iter().map(|&(_, rows)| rows).sum();
                    assert_eq!(rows, layout.height, "{label}: the strips are the image");
                    assert_eq!(
                        strips.bytes,
                        layout.width as usize * rows as usize * layout.color.components(),
                        "{label}: the strips are not the geometry's"
                    );
                    // The reduced image is its scale's fraction of the frame.
                    assert_eq!(
                        (layout.width, layout.height),
                        (
                            scale.length(layout.full_width),
                            scale.length(layout.full_height)
                        ),
                        "{label}"
                    );
                    (layout.width, layout.height)
                })
            }
        };
        if let Ok((width, height)) = decoded {
            reached += 1;
            scales.push(scale);
            assert!(width > 0 && height > 0, "{label}: a zero-sized success");
        }
    }
    report("jpeg", files.len(), reached);
    println!("jpeg-seeds: the seeds that decode reach the scales {scales:?}");
}

#[test]
fn the_ascii_filter_seeds_reach_the_decoders() {
    let Some(files) = seeds("ascii_filters") else {
        println!("ascii_filters-seeds: SKIPPED (no fuzz/corpus/ascii_filters)");
        return;
    };
    let limits = Limits::new(1 << 20);
    let mut reached = 0;
    for (label, data) in &files {
        // These three never fail — they are lenient by contract — so "reached"
        // means "produced bytes", which for a corpus of text filters is the
        // same question one step less strictly asked.
        let hex = ascii_hex_decode(data, &limits);
        let a85 = ascii85_decode(data, &limits);
        let rle = run_length_decode(data, &limits);
        if !hex.data.is_empty() || !a85.data.is_empty() || !rle.data.is_empty() {
            reached += 1;
        }
        for out in [&hex, &a85, &rle] {
            assert!(
                out.data.len() <= limits.max_output,
                "{label}: a decoder exceeded its ceiling"
            );
        }
    }
    report("ascii_filters", files.len(), reached);
}

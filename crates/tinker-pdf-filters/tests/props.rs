//! The standing properties: no panic on arbitrary bytes, and no decoder ever
//! produces more than `Limits::max_output` (ruling 1, and the zip-bomb row of
//! the plan's risk table).

use proptest::prelude::*;
use tinker_pdf_filters::{
    apply_chain, ascii85_decode, ascii_hex_decode, bmp_decode, brotli_compress, brotli_decode,
    crc32, flate_decode, gif_decode, gzip_decode, gzip_member, jxr_decode, jxr_encode, lzw_decode,
    netpbm_decode, packbits_decode, predictor_decode, run_length_decode, tiff_decode, tiff_scan,
    webp_decode, webp_encode_lossless, BrotliLevel, ChainOutput, Filter, FilterSpec, GzipError,
    JxrBandQuantizers, JxrChannels, JxrCoding, JxrOptions, JxrOrder, JxrOverlap, JxrQuantizers,
    JxrSource, JxrTiles, Limits, PredictorParams, WebpEffort, WebpLosslessOptions, WebpSamples,
    WebpSource,
};

fn params_strategy() -> impl Strategy<Value = PredictorParams> {
    (
        // Valid predictors, an undefined one, and a wild one.
        prop::sample::select(vec![1i32, 2, 10, 11, 12, 13, 14, 15, 7, 999, -3]),
        0u32..6,
        prop::sample::select(vec![1u32, 2, 4, 8, 16, 3, 0]),
        0u32..24,
    )
        .prop_map(
            |(predictor, colors, bits_per_component, columns)| PredictorParams {
                predictor,
                colors,
                bits_per_component,
                columns,
            },
        )
}

fn filter_strategy() -> impl Strategy<Value = FilterSpec> {
    (
        prop::sample::select(vec![
            Filter::Flate,
            Filter::Lzw,
            Filter::Brotli,
            Filter::AsciiHex,
            Filter::Ascii85,
            Filter::RunLength,
            Filter::Dct,
            Filter::Jbig2,
        ]),
        prop::option::of(params_strategy()),
        any::<bool>(),
    )
        .prop_map(|(filter, predictor, early_change)| FilterSpec {
            filter,
            predictor,
            early_change,
        })
}

/// A valid raw-deflate stream of stored blocks, so arbitrary data can be fed
/// through the real block machinery without an encoder.
fn stored_blocks(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunks = data.chunks(7).peekable();
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
        return out;
    }
    while let Some(c) = chunks.next() {
        let last = u8::from(chunks.peek().is_none());
        let len = c.len() as u16;
        out.push(last);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(c);
    }
    out
}

/// Bytes with the repeats a compressor looks for: runs of noise, of one byte,
/// of words the format's own dictionary holds, and of what came before at some
/// distance.
fn brotli_input_strategy() -> impl Strategy<Value = Vec<u8>> {
    let piece = prop_oneof![
        prop::collection::vec(any::<u8>(), 1..40).prop_map(Piece::Bytes),
        (any::<u8>(), 1usize..120).prop_map(|(byte, count)| Piece::Bytes(vec![byte; count])),
        "( ?(the|The|of|information|HTTP|0|1|12) ?){1,6}"
            .prop_map(|words| Piece::Bytes(words.into_bytes())),
        (any::<prop::sample::Index>(), 1usize..150)
            .prop_map(|(distance, count)| Piece::Again(distance, count)),
    ];
    prop::collection::vec(piece, 0..12).prop_map(|pieces| {
        let mut out: Vec<u8> = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Bytes(bytes) => out.extend(bytes),
                Piece::Again(distance, count) if !out.is_empty() => {
                    let distance = 1 + distance.index(out.len());
                    for _ in 0..count {
                        out.push(out[out.len() - distance]);
                    }
                }
                Piece::Again(..) => {}
            }
        }
        out
    })
}

#[derive(Clone, Debug)]
enum Piece {
    Bytes(Vec<u8>),
    Again(prop::sample::Index, usize),
}

/// A gzip member (RFC 1952 2.3) around [`stored_blocks`]: a header with the
/// optional fields `flags` asks for, and the trailer of `data`'s CRC-32 and
/// length.
fn gzip_of(data: &[u8], flags: u8) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, flags & 0x1d, 0, 0, 0, 0, 0, 255];
    if flags & 0x04 != 0 {
        out.extend_from_slice(&[3, 0, b'X', b'y', 0]);
    }
    if flags & 0x08 != 0 {
        out.extend_from_slice(b"name\0");
    }
    if flags & 0x10 != 0 {
        out.extend_from_slice(b"comment\0");
    }
    out.extend_from_slice(&stored_blocks(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// A small picture's width and its pixels, red, green, blue and alpha: noise, a
/// few colours in runs, or rows like the ones above them.
fn picture_strategy() -> impl Strategy<Value = (usize, Vec<[u8; 4]>)> {
    let pixels = prop_oneof![
        prop::collection::vec(any::<[u8; 4]>(), 1..300),
        (
            prop::collection::vec(any::<[u8; 4]>(), 1..20),
            prop::collection::vec((0usize..20, 1usize..30), 1..40),
        )
            .prop_map(|(colours, runs)| {
                let runs = runs.into_iter();
                let runs = runs.map(|(at, long)| vec![colours[at % colours.len()]; long]);
                runs.collect::<Vec<_>>().concat()
            }),
        (prop::collection::vec(any::<[u8; 4]>(), 1..24), 1usize..20).prop_map(|(row, rows)| {
            let rows = (0..rows).map(|by| {
                let row = row.iter();
                row.map(move |pixel| pixel.map(|sample| sample.wrapping_add(by as u8)))
            });
            rows.flatten().collect()
        }),
    ];
    (1usize..30, pixels).prop_map(|(width, mut pixels)| {
        // Whole rows, one at least.
        let width = width.min(pixels.len());
        pixels.truncate(pixels.len() / width * width);
        (width, pixels)
    })
}

proptest! {
    // An encode is many times a decode's work, and most of it is the same
    // however small the picture.
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn a_lossless_webp_gives_back_every_sample(
        (width, pixels) in picture_strategy(),
        effort in prop::sample::select(WebpEffort::ALL.to_vec()),
    ) {
        let options = WebpLosslessOptions { effort, ..WebpLosslessOptions::default() };
        let source = WebpSource {
            width: width as u32,
            height: (pixels.len() / width) as u32,
            samples: WebpSamples::Rgba,
            stride: 4 * width,
            data: pixels.as_flattened(),
        };
        let file = webp_encode_lossless(&source, &options);
        let file = file.map_err(|error| TestCaseError::fail(error.to_string()))?;
        let image = webp_decode(&file, &Limits::new(1 << 16));
        let image = image.map_err(|error| TestCaseError::fail(error.to_string()))?;
        prop_assert!(image.complete && image.warnings.is_empty());
        let read: Vec<_> = (0..pixels.len()).map(|at| image.pixels.rgba_at(at)).collect();
        let expect: Vec<_> = pixels.iter().copied().map(Some).collect();
        prop_assert_eq!(read, expect);
    }
}

/// How a JPEG XR is coded, whatever its samples lose.
fn jxr_strategy() -> impl Strategy<Value = JxrOptions> {
    let tiles = (1u32..5, 1u32..5, any::<bool>());
    let tiles = tiles.prop_map(|(across, down, hard)| JxrTiles {
        size: (across, down),
        hard,
    });
    let overlaps = [
        JxrOverlap::None,
        JxrOverlap::Samples,
        JxrOverlap::SamplesAndMeans,
    ];
    (
        prop::sample::select(overlaps.to_vec()),
        prop::sample::select(vec![JxrOrder::Spatial, JxrOrder::Frequency]),
        prop::option::of(tiles),
    )
        .prop_map(|(overlap, order, tiles)| JxrOptions {
            overlap,
            order,
            tiles,
            ..JxrOptions::default()
        })
}

fn jxr_bands() -> impl Strategy<Value = JxrBandQuantizers> {
    (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(dc, lowpass, highpass)| JxrBandQuantizers {
        dc,
        lowpass,
        highpass,
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Any samples in any layout come back from a lossless file, and by any
    /// quantizers from a whole one of their size.
    #[test]
    fn a_jxr_gives_back_what_it_was_given(
        (width, pixels) in picture_strategy(),
        (channels, order) in prop::sample::select(vec![
            (JxrChannels::Gray, &[0usize][..]),
            (JxrChannels::Rgb, &[0, 1, 2]),
            (JxrChannels::Bgra, &[2, 1, 0, 3]),
        ]),
        options in jxr_strategy(),
        luma in jxr_bands(),
        chroma in [jxr_bands(), jxr_bands()],
        alpha in prop::option::of(jxr_bands()),
    ) {
        let data: Vec<u8> = pixels.iter().flat_map(|pixel| order.iter().map(|&at| pixel[at])).collect();
        let (width, height) = (width as u32, (pixels.len() / width) as u32);
        let source = JxrSource {
            width,
            height,
            channels,
            bits_per_component: 8,
            stride: width as usize * order.len(),
            data: &data,
        };
        let by = JxrQuantizers { luma, chroma, alpha };
        for coding in [JxrCoding::Lossless, JxrCoding::Lossy(by)] {
            let file = jxr_encode(&source, &JxrOptions { coding, ..options });
            let file = file.map_err(|error| TestCaseError::fail(error.to_string()))?;
            let image = jxr_decode(&file, &Limits::new(1 << 16));
            let image = image.map_err(|error| TestCaseError::fail(error.to_string()))?;
            prop_assert!(image.complete && image.warnings.is_empty());
            prop_assert_eq!((image.width, image.height), (width, height));
            prop_assert_eq!(image.format.channels, channels);
            if coding == JxrCoding::Lossless {
                prop_assert_eq!(&image.data, &data);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn flate_never_panics_and_respects_the_cap(data in prop::collection::vec(any::<u8>(), 0..512), cap in 0usize..4096) {
        let limits = Limits::new(cap);
        if let Ok(d) = flate_decode(&data, &limits, None) {
            prop_assert!(d.data.len() <= cap);
        }
    }

    #[test]
    fn flate_with_a_predictor_never_panics(
        data in prop::collection::vec(any::<u8>(), 0..512),
        p in params_strategy(),
    ) {
        let limits = Limits::new(4096);
        if let Ok(d) = flate_decode(&data, &limits, Some(&p)) {
            prop_assert!(d.data.len() <= 4096);
        }
    }

    #[test]
    fn predictors_never_panic(
        data in prop::collection::vec(any::<u8>(), 0..512),
        p in params_strategy(),
        cap in 0usize..1024,
    ) {
        let limits = Limits::new(cap);
        if let Ok(d) = predictor_decode(&data, &p, &limits) {
            prop_assert!(d.data.len() <= cap);
        }
    }

    #[test]
    fn every_decoder_respects_max_output(
        data in prop::collection::vec(any::<u8>(), 0..512),
        cap in 0usize..600,
        early in any::<bool>(),
    ) {
        let limits = Limits::new(cap);
        prop_assert!(ascii_hex_decode(&data, &limits).data.len() <= cap);
        prop_assert!(ascii85_decode(&data, &limits).data.len() <= cap);
        prop_assert!(run_length_decode(&data, &limits).data.len() <= cap);
        if let Ok(d) = flate_decode(&data, &limits, None) {
            prop_assert!(d.data.len() <= cap);
        }
        if let Ok(d) = lzw_decode(&data, &limits, early, None) {
            prop_assert!(d.data.len() <= cap);
        }
    }

    /// PackBits is the one decoder with **two** ceilings that can disagree —
    /// the strip's declared byte count and the caller's `max_output` — so the
    /// property is that the smaller of them always wins.
    #[test]
    fn packbits_never_panics_and_honours_the_smaller_of_two_ceilings(
        data in prop::collection::vec(any::<u8>(), 0..512),
        expected in 0usize..2048,
        cap in 0usize..600,
    ) {
        let d = packbits_decode(&data, expected, &Limits::new(cap));
        prop_assert!(d.data.len() <= cap.min(expected));
        prop_assert_eq!(d.complete, d.data.len() == expected);
    }

    /// A TIFF whose header is right and whose directory is arbitrary, which is
    /// the shape that reaches the parser at all — four bytes of magic gate
    /// everything, so a strategy over raw bytes would spend its whole budget
    /// being refused at the door. The two entry points must agree about
    /// whether a file decodes, because the pass-through holds one scan and
    /// chooses.
    #[test]
    fn tiff_never_panics_and_its_two_doors_agree(
        little in any::<bool>(),
        body in prop::collection::vec(any::<u8>(), 0..512),
        cap in 0usize..4096,
    ) {
        let mut file: Vec<u8> = if little { b"II* ".to_vec() } else { b"MM *".to_vec() };
        file.extend_from_slice(&if little { 8u32.to_le_bytes() } else { 8u32.to_be_bytes() });
        file.extend_from_slice(&body);

        let limits = Limits::new(cap);
        match tiff_scan(&file) {
            Ok(scan) => {
                let from_scan = scan.decode(&limits);
                prop_assert_eq!(from_scan.is_ok(), tiff_decode(&file, &limits).is_ok());
                if let Ok(image) = from_scan {
                    prop_assert!(image.data.len() <= cap);
                    let want = image.width as u64
                        * image.height as u64
                        * u64::from(image.colour.components())
                        * u64::from(image.bits_per_component / 8);
                    prop_assert_eq!(image.data.len() as u64, want);
                }
            }
            Err(_) => prop_assert!(tiff_decode(&file, &limits).is_err()),
        }
    }

    /// A BMP whose file header is well formed and whose info header is
    /// small and plausible, so the header layouts, both RLE codings and the
    /// bit-field masks are reached rather than every input being refused at
    /// `BM` or at the sample cap. The pixels, the table and whatever the rest
    /// of the header says are arbitrary.
    #[test]
    fn bmp_never_panics_and_respects_the_cap(
        size in prop::sample::select(vec![12u32, 16, 40, 52, 56, 64, 108, 124]),
        width in -2i32..40,
        height in -40i32..40,
        bits in prop::sample::select(vec![1u16, 2, 4, 8, 16, 24, 32, 64]),
        compression in 0u32..8,
        offset in 0u32..800,
        body in prop::collection::vec(any::<u8>(), 0..700),
        cap in 0usize..4096,
    ) {
        let mut info = Vec::new();
        info.extend_from_slice(&size.to_le_bytes());
        if size == 12 {
            info.extend_from_slice(&(width as u16).to_le_bytes());
            info.extend_from_slice(&(height as u16).to_le_bytes());
            info.extend_from_slice(&1u16.to_le_bytes());
            info.extend_from_slice(&bits.to_le_bytes());
        } else {
            info.extend_from_slice(&width.to_le_bytes());
            info.extend_from_slice(&height.to_le_bytes());
            info.extend_from_slice(&1u16.to_le_bytes());
            info.extend_from_slice(&bits.to_le_bytes());
            info.extend_from_slice(&compression.to_le_bytes());
        }
        let mut file = b"BM".to_vec();
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&offset.to_le_bytes());
        file.extend_from_slice(&info);
        file.extend_from_slice(&body);

        let limits = Limits::new(cap);
        if let Ok(image) = bmp_decode(&file, &limits) {
            let want = u64::from(image.width)
                * u64::from(image.height)
                * image.pixels.bytes_per_pixel() as u64;
            prop_assert_eq!(image.pixels.data().len() as u64, want);
            prop_assert!(image.pixels.data().len() <= cap);
        }
    }

    /// A GIF whose signature and logical screen are well formed and small,
    /// with an arbitrary block stream after them, so the extension walk, the
    /// image descriptor and the LZW are reached rather than every input being
    /// refused at the signature or at the sample cap.
    #[test]
    fn gif_never_panics_and_respects_the_cap(
        width in 0u16..48,
        height in 0u16..48,
        packed in any::<u8>(),
        body in prop::collection::vec(any::<u8>(), 0..700),
        cap in 0usize..4096,
    ) {
        let mut file = b"GIF89a".to_vec();
        file.extend_from_slice(&width.to_le_bytes());
        file.extend_from_slice(&height.to_le_bytes());
        file.extend_from_slice(&[packed, 0, 0]);
        file.extend_from_slice(&body);

        let limits = Limits::new(cap);
        if let Ok(image) = gif_decode(&file, &limits) {
            let want = u64::from(image.width)
                * u64::from(image.height)
                * image.pixels.bytes_per_pixel() as u64;
            prop_assert_eq!(image.pixels.data().len() as u64, want);
            prop_assert!(image.pixels.data().len() <= cap);
        }
    }

    /// A WebP whose container and VP8L header are well formed and small, with
    /// an arbitrary bitstream after them, so the transforms, the prefix codes
    /// and the pixel loop are reached rather than every input being refused
    /// at the signature or at the sample cap.
    #[test]
    fn webp_never_panics_and_respects_the_cap(
        width in 1u32..48,
        height in 1u32..48,
        body in prop::collection::vec(any::<u8>(), 0..700),
        cap in 0usize..16_384,
    ) {
        // The header is 40 bits: 0x2f, then fourteen and fourteen bits of
        // dimension less one, an alpha hint, and a three-bit version of 0.
        let packed = (width - 1) | ((height - 1) << 14) | (1 << 28);
        let mut stream = vec![0x2f];
        stream.extend_from_slice(&packed.to_le_bytes());
        stream.extend_from_slice(&body);
        let mut file = b"RIFF".to_vec();
        file.extend_from_slice(&(stream.len() as u32 + 12).to_le_bytes());
        file.extend_from_slice(b"WEBPVP8L");
        file.extend_from_slice(&(stream.len() as u32).to_le_bytes());
        file.extend_from_slice(&stream);

        let limits = Limits::new(cap);
        if let Ok(image) = webp_decode(&file, &limits) {
            prop_assert_eq!((image.width, image.height), (width, height));
            let want = u64::from(width) * u64::from(height) * image.pixels.bytes_per_pixel() as u64;
            prop_assert_eq!(image.pixels.data().len() as u64, want);
            prop_assert!(image.pixels.data().len() <= cap);
        }
    }

    /// A lossy WebP whose frame tag and key frame header are well formed and
    /// small — a key frame, shown, the start code, two dimensions — with an
    /// arbitrary first partition and token data after them, so the mode trees,
    /// the token decoder, prediction and the loop filter are reached.
    #[test]
    fn lossy_webp_never_panics_and_respects_the_cap(
        width in 1u16..80,
        height in 1u16..80,
        first in 0u32..600,
        body in prop::collection::vec(any::<u8>(), 0..900),
        cap in 0usize..65_536,
    ) {
        let tag = (first << 5) | (1 << 4);
        let mut frame = tag.to_le_bytes()[..3].to_vec();
        frame.extend_from_slice(&[0x9d, 0x01, 0x2a]);
        frame.extend_from_slice(&width.to_le_bytes());
        frame.extend_from_slice(&height.to_le_bytes());
        frame.extend_from_slice(&body);
        let mut file = b"RIFF".to_vec();
        file.extend_from_slice(&(frame.len() as u32 + 12).to_le_bytes());
        file.extend_from_slice(b"WEBPVP8 ");
        file.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        file.extend_from_slice(&frame);

        let limits = Limits::new(cap);
        if let Ok(image) = webp_decode(&file, &limits) {
            prop_assert_eq!((image.width, image.height), (u32::from(width), u32::from(height)));
            let want = u64::from(width) * u64::from(height) * image.pixels.bytes_per_pixel() as u64;
            prop_assert_eq!(image.pixels.data().len() as u64, want);
            prop_assert!(image.pixels.data().len() <= cap);
        }
    }

    /// A Netpbm header of each magic number, small and well formed but for
    /// what the strategy picks — a maxval or depth out of range, a tuple type
    /// this reader refuses — with an arbitrary raster after it, so every
    /// raster reader is reached rather than every input being refused at the
    /// magic number or at the sample cap.
    #[test]
    fn netpbm_never_panics_and_respects_the_cap(
        magic in prop::sample::select(vec!["P1", "P2", "P3", "P4", "P5", "P6", "P7", "PF", "Pf"]),
        width in 0u32..40,
        height in 0u32..40,
        maxval in prop::sample::select(vec![0u32, 1, 15, 255, 256, 65_535, 70_000]),
        depth in 0u32..7,
        tuple in prop::sample::select(vec!["GRAYSCALE", "RGB_ALPHA", "CMYK", "CMYK_ALPHA", "BLACKANDWHITE", "XYZ", ""]),
        body in prop::collection::vec(any::<u8>(), 0..700),
        cap in 0usize..8192,
    ) {
        let header = match magic {
            "P7" => format!(
                "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {maxval}\nTUPLTYPE {tuple}\nENDHDR\n"
            ),
            "PF" | "Pf" => format!(
                "{magic}\n{width} {height}\n{}\n",
                if maxval % 2 == 0 { "-1.0" } else { "1.0" }
            ),
            "P1" | "P4" => format!("{magic} {width} {height}\n"),
            _ => format!("{magic} {width} {height} {maxval}\n"),
        };
        let mut file = header.into_bytes();
        file.extend_from_slice(&body);

        let limits = Limits::new(cap);
        if let Ok(image) = netpbm_decode(&file, &limits) {
            let want = u64::from(image.width)
                * u64::from(image.height)
                * u64::from(image.colour.components())
                * u64::from(image.bits_per_component / 8);
            prop_assert_eq!(image.data.len() as u64, want);
            prop_assert!(image.data.len() <= cap);
        }
    }

    /// A Netpbm header made of the tokens its grammar is built from, in any
    /// order: every header path, the refusals and the comment and white-space
    /// rules among them, is reached, and none panics.
    #[test]
    fn netpbm_headers_never_panic(
        magic in prop::sample::select(vec![b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'F', b'f']),
        tokens in prop::collection::vec(
            prop::sample::select(vec![
                &b" "[..], b"\n", b"\r", b"\t", b"#c", b"0", b"7", b"65535", b"99999999999999999999",
                b"WIDTH", b"HEIGHT", b"DEPTH", b"MAXVAL", b"TUPLTYPE", b"ENDHDR", b"RGB", b"CMYK",
                b"-1.5", b"1e3", b".", b"\xff",
            ]),
            0..40,
        ),
        cap in 0usize..4096,
    ) {
        let mut file = vec![b'P', magic];
        for token in tokens {
            file.extend_from_slice(token);
        }
        if let Ok(image) = netpbm_decode(&file, &Limits::new(cap)) {
            prop_assert!(image.data.len() <= cap);
        }
    }

    #[test]
    fn chains_never_panic(
        data in prop::collection::vec(any::<u8>(), 0..256),
        chain in prop::collection::vec(filter_strategy(), 0..4),
        cap in 0usize..2048,
    ) {
        let limits = Limits::new(cap);
        match apply_chain(&data, &chain, &limits) {
            Ok(ChainOutput::Bytes(d)) => prop_assert!(d.data.len() <= cap),
            // Even a codec's still-encoded payload stays inside the ceiling.
            Ok(ChainOutput::EncodedImage { data, .. }) => prop_assert!(data.len() <= cap),
            Err(_) => {}
        }
    }

    /// RFC 1952: arbitrary bytes behind a gzip header's first two bytes reach
    /// every field of the reader, and none panics or inflates past the cap.
    #[test]
    fn gzip_never_panics_and_respects_the_cap(
        data in prop::collection::vec(any::<u8>(), 0..512),
        cap in 0usize..2048,
    ) {
        let mut member = vec![0x1f, 0x8b];
        member.extend_from_slice(&data);
        let limits = Limits::new(cap);
        for input in [&data[..], &member[..]] {
            if let Ok(read) = gzip_member(input, &limits) {
                prop_assert!(read.data.len() <= cap);
                prop_assert!(read.end <= input.len());
            }
            if let Ok(decoded) = gzip_decode(input, &limits) {
                prop_assert!(decoded.len() <= cap);
            }
        }
    }

    /// A member of any data under any of the optional fields reads back to
    /// that data, and every prefix of it short of the whole is refused.
    #[test]
    fn gzip_members_round_trip_and_every_prefix_is_refused(
        data in prop::collection::vec(any::<u8>(), 0..300),
        flags in 0u8..32,
    ) {
        let member = gzip_of(&data, flags & 0x1d);
        let read = gzip_member(&member, &Limits::new(1 << 16))
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(&read.data, &data);
        prop_assert_eq!(read.end, member.len());
        for end in 0..member.len() {
            prop_assert!(gzip_member(&member[..end], &Limits::new(1 << 16)).is_err());
        }
        // One byte under the data's length is refused, not cut.
        if let Some(short) = data.len().checked_sub(1) {
            prop_assert_eq!(
                gzip_member(&member, &Limits::new(short)),
                Err(GzipError::ExceedsOutputLimit { limit: short })
            );
        }
    }

    #[test]
    fn stored_blocks_round_trip(data in prop::collection::vec(any::<u8>(), 0..300)) {
        let stream = stored_blocks(&data);
        let d = flate_decode(&stream, &Limits::new(1 << 16), None).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(&d.data, &data);
        prop_assert!(d.complete);
    }

    #[test]
    fn brotli_round_trips_at_every_level(input in brotli_input_strategy()) {
        let limits = Limits::new(input.len().max(1));
        for level in BrotliLevel::ALL {
            let decoded = brotli_decode(&brotli_compress(&input, level), &limits);
            prop_assert_eq!(decoded.as_ref(), Ok(&input));
        }
    }

    #[test]
    fn any_prefix_of_a_valid_stream_decodes_to_a_prefix(
        data in prop::collection::vec(any::<u8>(), 1..300),
        cut in 0usize..64,
    ) {
        let stream = stored_blocks(&data);
        let n = stream.len().saturating_sub(cut);
        let d = flate_decode(&stream[..n], &Limits::new(1 << 16), None)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert!(data.starts_with(&d.data), "output is not a prefix of the input");
    }

    #[test]
    fn ascii_hex_round_trips(data in prop::collection::vec(any::<u8>(), 0..300)) {
        let mut enc = Vec::new();
        for b in &data {
            enc.extend_from_slice(format!("{b:02X}").as_bytes());
        }
        enc.push(b'>');
        let d = ascii_hex_decode(&enc, &Limits::new(1 << 16));
        prop_assert_eq!(&d.data, &data);
        prop_assert!(d.complete);
        prop_assert!(d.warnings.is_empty());
    }

    #[test]
    fn ascii85_round_trips(data in prop::collection::vec(any::<u8>(), 0..300)) {
        let mut enc = Vec::new();
        for chunk in data.chunks(4) {
            let mut buf = [0u8; 4];
            buf[..chunk.len()].copy_from_slice(chunk);
            let mut v = u32::from_be_bytes(buf);
            let mut group = [0u8; 5];
            for slot in group.iter_mut().rev() {
                *slot = b'!' + (v % 85) as u8;
                v /= 85;
            }
            enc.extend_from_slice(&group[..chunk.len() + 1]);
        }
        enc.extend_from_slice(b"~>");
        let d = ascii85_decode(&enc, &Limits::new(1 << 16));
        prop_assert_eq!(&d.data, &data);
        prop_assert!(d.complete);
    }

    #[test]
    fn run_length_round_trips(data in prop::collection::vec(any::<u8>(), 0..300)) {
        let mut enc = Vec::new();
        for chunk in data.chunks(128) {
            enc.push((chunk.len() - 1) as u8);
            enc.extend_from_slice(chunk);
        }
        enc.push(128);
        let d = run_length_decode(&enc, &Limits::new(1 << 16));
        prop_assert_eq!(&d.data, &data);
        prop_assert!(d.complete);
    }
}

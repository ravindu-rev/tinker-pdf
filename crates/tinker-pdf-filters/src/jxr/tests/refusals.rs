//! Every variant of [`JxrRefusal`] reached by a decode.
//!
//! `docs/features/filters.md` publishes the refusal list, and a published
//! list nothing reaches is a claim rather than a check. This file exists so
//! that a refusal which stops firing — because a later milestone made its
//! condition unreachable without removing the variant — fails a test instead
//! of quietly becoming decoration.

use super::writer::{entry_at, wrap, Codestream};
use crate::jxr::{jxr_decode, JxrError, JxrImage, JxrRefusal, JxrWarning};
use crate::Limits;

fn limits() -> Limits {
    Limits::new(1 << 24)
}

fn refusal_of(c: Codestream, guid_tail: u8) -> JxrRefusal {
    let file = wrap(&c.build(), guid_tail);
    match jxr_decode(&file, &limits()) {
        Err(JxrError::Unsupported(r)) => r,
        other => panic!("expected a named refusal, got {other:?}"),
    }
}

#[test]
fn an_interleaved_alpha_image_plane_is_refused_by_name() {
    assert_eq!(
        refusal_of(
            Codestream {
                alpha_plane: true,
                ..Codestream::default()
            },
            0x0F
        ),
        JxrRefusal::InterleavedAlphaPlane
    );
}

#[test]
fn an_unreadable_separate_alpha_plane_leaves_an_opaque_image_and_says_so() {
    // A.3.2: ALPHA_OFFSET points at a second CODED_IMAGE( ). This one points
    // at a single byte, which is not one.
    //
    // Ruling 2: an unreadable alpha plane costs *transparency*, not the
    // picture, so the image decodes opaque, `complete` is false, and
    // JxrWarning::AlphaPlaneDropped says which of the two it was. Refusing
    // the whole image would lose an illustration over a channel the caller
    // may not even use.
    let codestream = Codestream::default().build();
    let mut file = wrap(&codestream, 0x0F);
    // Rewrite IMAGE_BYTE_COUNT's entry (the fifth, tag 0xBCC1) into
    // ALPHA_OFFSET (0xBCC2) is not possible without breaking the required
    // set, so append a sixth entry instead by rebuilding the directory.
    let entries = u16::from_le_bytes([file[8], file[9]]);
    file[8..10].copy_from_slice(&(entries + 1).to_le_bytes());
    // The new entry replaces the ZERO_OR_NEXT_IFD_OFFSET slot, and a fresh
    // zero terminator is appended after it. 0xBCC2 sorts after 0xBCC1, so
    // A.7.2's ordering still holds.
    let dir_end = 10 + 12 * usize::from(entries);
    let mut entry = Vec::new();
    entry.extend_from_slice(&0xBCC2u16.to_le_bytes());
    entry.extend_from_slice(&4u16.to_le_bytes());
    entry.extend_from_slice(&1u32.to_le_bytes());
    entry.extend_from_slice(&0u32.to_le_bytes());
    let mut rebuilt = file[..dir_end].to_vec();
    rebuilt.extend_from_slice(&entry);
    rebuilt.extend_from_slice(&0u32.to_le_bytes());
    rebuilt.extend_from_slice(&file[dir_end + 4..]);
    // Everything after the directory moved by twelve bytes, so the two
    // offsets that point past it move with it.
    let fix = |v: &mut Vec<u8>, at: usize| {
        let old = u32::from_le_bytes([v[at], v[at + 1], v[at + 2], v[at + 3]]);
        v[at..at + 4].copy_from_slice(&(old + 12).to_le_bytes());
    };
    fix(&mut rebuilt, 10 + 8); // PIXEL_FORMAT's offset
    fix(&mut rebuilt, 10 + 12 * 3 + 8); // IMAGE_OFFSET

    // ALPHA_BYTE_COUNT, which is there when ALPHA_OFFSET is, the same way.
    let entries2 = u16::from_le_bytes([rebuilt[8], rebuilt[9]]);
    rebuilt[8..10].copy_from_slice(&(entries2 + 1).to_le_bytes());
    let dir_end2 = 10 + 12 * usize::from(entries2);
    let mut entry2 = Vec::new();
    entry2.extend_from_slice(&0xBCC3u16.to_le_bytes());
    entry2.extend_from_slice(&4u16.to_le_bytes());
    entry2.extend_from_slice(&1u32.to_le_bytes());
    entry2.extend_from_slice(&1u32.to_le_bytes());
    let mut final_file = rebuilt[..dir_end2].to_vec();
    final_file.extend_from_slice(&entry2);
    final_file.extend_from_slice(&0u32.to_le_bytes());
    final_file.extend_from_slice(&rebuilt[dir_end2 + 4..]);
    fix(&mut final_file, 10 + 8);
    fix(&mut final_file, 10 + 12 * 3 + 8);

    let image = jxr_decode(&final_file, &limits()).expect("the picture survives");
    assert!(
        image.warnings.contains(&JxrWarning::AlphaPlaneDropped),
        "the leniency must be named (ruling 10), not silent: {:?}",
        image.warnings
    );
    assert!(
        !image.complete,
        "a dropped alpha plane is not a whole decode"
    );
    assert!(image.format.channels.has_alpha(), "32bppBGRA has alpha");
    // Every alpha sample is the ceiling, which is what "opaque" means at this
    // depth — and is exactly what a caller sees when the plane is absent, so
    // the warning is the only thing that distinguishes the two.
    let channels = usize::from(image.channels());
    assert!(
        image
            .data
            .chunks_exact(channels)
            .all(|px| px[channels - 1] == 0xFF),
        "the fallback must be opaque"
    );
}

/// **A separate alpha plane the file ends before is one it has lost, and not
/// one it never had**: the picture is opaque and says so, wherever in the plane
/// the file ends.
#[test]
fn a_separate_alpha_plane_cut_short_is_named() {
    let file = include_bytes!("../../../tests/jxr/bgra32.jxr");
    let whole = jxr_decode(file, &limits()).expect("it decodes");
    assert_eq!((whole.complete, whole.warnings.len()), (true, 0));
    // The file's IMAGE_OFFSET, IMAGE_BYTE_COUNT, ALPHA_OFFSET and
    // ALPHA_BYTE_COUNT: the plane is the last thing in it.
    let (image_end, alpha_end) = (162 + 3660, 3822 + 1440);
    assert_eq!((image_end, alpha_end), (3822, file.len()));

    for end in [image_end, image_end + 1, 4000, alpha_end - 1] {
        let cut = jxr_decode(&file[..end], &limits()).expect("the picture survives");
        assert_eq!(cut.warnings, [JxrWarning::AlphaPlaneDropped], "{end}");
        assert!(!cut.complete, "{end}");
        let colours = |image: &crate::jxr::JxrImage| {
            let pixels = image.data.chunks_exact(4);
            pixels.map(|px| [px[0], px[1], px[2]]).collect::<Vec<_>>()
        };
        assert!(colours(&cut) == colours(&whole), "{end}");
        assert!(cut.data.chunks_exact(4).all(|px| px[3] == 0xFF), "{end}");
    }
    assert_eq!(
        jxr_decode(&file[..image_end - 1], &limits()),
        Err(JxrError::Truncated)
    );
}

/// **Either of a plane's offset and its count says that there is one** (A.7.29
/// and A.7.30, by which each is there when the other is). One that says where
/// it begins and not how long it is is read as far as the file goes; one that
/// does not say where it begins is lost, and is not one the file never had.
#[test]
fn a_separate_alpha_plane_half_stated_is_read_or_named() {
    let file = include_bytes!("../../../tests/jxr/bgra32.jxr");
    let whole = jxr_decode(file, &limits()).expect("it decodes");
    let [offset, count] = [0xBCC2, 0xBCC3].map(|tag| entry_at(file, tag));
    // The directory's last two entries, so that taking one out moves nothing
    // but the other.
    assert_eq!((offset + 12, count + 12), (count, 10 + 12 * 11));
    let without = |entry: usize| {
        let mut cut = file.to_vec();
        cut[8] -= 1;
        cut.copy_within(entry + 12..count + 12, entry);
        cut[count..count + 12].fill(0);
        cut
    };
    let with = |at: usize, bytes: [u8; 4]| {
        let mut changed = file.to_vec();
        changed[at..at + 4].copy_from_slice(&bytes);
        changed
    };

    for uncounted in [without(count), with(count + 8, [0; 4])] {
        let read = jxr_decode(&uncounted, &limits()).expect("it decodes");
        assert_eq!(read.warnings, [JxrWarning::AlphaPlaneUncounted]);
        assert!(read.complete);
        assert!(read.data == whole.data);
    }

    // Two numbers where the entry has one: an offset that says nothing.
    for unplaced in [without(offset), with(offset + 4, [2, 0, 0, 0])] {
        let read = jxr_decode(&unplaced, &limits()).expect("the picture survives");
        assert_eq!(read.warnings, [JxrWarning::AlphaPlaneDropped]);
        assert!(!read.complete);
        assert_opaque(&read, &whole);
    }

    // An image that states neither has no such plane, and is as its samples
    // are.
    let mut neither = without(count);
    neither[8] -= 1;
    neither[offset..offset + 12].fill(0);
    let read = jxr_decode(&neither, &limits()).expect("it decodes");
    assert_eq!((read.complete, read.warnings.len()), (true, 0));
    assert_opaque(&read, &whole);
}

/// Asserts that `image` has the colours of `whole` and hides nothing.
fn assert_opaque(image: &JxrImage, whole: &JxrImage) {
    let pairs = image.data.chunks_exact(4).zip(whole.data.chunks_exact(4));
    let kept = pairs.filter(|(a, b)| a[..3] == b[..3] && a[3] == 0xFF);
    assert_eq!(kept.count(), whole.data.len() / 4);
    assert_eq!(image.data.len(), whole.data.len());
}

#[test]
fn subsampled_internal_colour_formats_are_refused_by_name() {
    for internal in [1u64, 2] {
        assert_eq!(
            refusal_of(
                Codestream {
                    internal_clr_fmt: internal,
                    width: 32,
                    height: 32,
                    ..Codestream::default()
                },
                0x0D
            ),
            JxrRefusal::SubsampledInternalFormat,
            "INTERNAL_CLR_FMT {internal}"
        );
    }
    // And Table 28's YUVK, a four-component internal layout.
    assert_eq!(
        refusal_of(
            Codestream {
                internal_clr_fmt: 4,
                ..Codestream::default()
            },
            0x0D
        ),
        JxrRefusal::SubsampledInternalFormat
    );
}

#[test]
fn n_component_internal_format_is_refused_by_name() {
    assert_eq!(
        refusal_of(
            Codestream {
                internal_clr_fmt: 6,
                ..Codestream::default()
            },
            0x0D
        ),
        JxrRefusal::UnsupportedColourFormat
    );
}

#[test]
fn cmyk_and_rgbe_output_colour_formats_are_refused_by_name() {
    // Table 22 rows 4, 5, 6 and 8.
    for clr in [4u64, 5, 6, 8] {
        assert_eq!(
            refusal_of(
                Codestream {
                    output_clr_fmt: clr,
                    ..Codestream::default()
                },
                0x0D
            ),
            JxrRefusal::UnsupportedColourFormat,
            "OUTPUT_CLR_FMT {clr}"
        );
    }
}

#[test]
fn float_and_fixed_point_output_depths_are_refused_by_name() {
    // Table 23 rows 3, 4, 6 and 7: BD16S, BD16F, BD32S, BD32F.
    for depth in [3u64, 4, 6, 7] {
        assert_eq!(
            refusal_of(
                Codestream {
                    output_bitdepth: depth,
                    ..Codestream::default()
                },
                0x0D
            ),
            JxrRefusal::FloatOrFixedPointFormat,
            "OUTPUT_BITDEPTH {depth}"
        );
    }
}

#[test]
fn packed_output_depths_are_refused_by_name() {
    // Table 23 rows 0, 8, 9, 10 and 15: the sub-byte and cross-byte packings
    // of 9.10.8.3 to 9.10.8.6.
    for depth in [0u64, 8, 9, 10, 15] {
        assert_eq!(
            refusal_of(
                Codestream {
                    output_bitdepth: depth,
                    ..Codestream::default()
                },
                0x0D
            ),
            JxrRefusal::PackedOutputBitdepth,
            "OUTPUT_BITDEPTH {depth}"
        );
    }
}

#[test]
fn a_windowed_origin_is_refused_by_name() {
    // 6.3: a top or left margin shifts the whole sample grid. The bottom and
    // right margins are ordinary padding and cost nothing, which is why the
    // refusal names the origin rather than windowing.
    assert_eq!(
        refusal_of(
            Codestream {
                windowing: true,
                top_margin: 2,
                ..Codestream::default()
            },
            0x0D
        ),
        JxrRefusal::WindowedOrigin
    );
    assert_eq!(
        refusal_of(
            Codestream {
                windowing: true,
                left_margin: 2,
                ..Codestream::default()
            },
            0x0D
        ),
        JxrRefusal::WindowedOrigin
    );
}

#[test]
fn a_reserved_overlap_mode_refuses_rather_than_choosing_one() {
    // 8.3.10 reserves the value 3. Overlap filtering changes every sample
    // near a block edge, so guessing at an unknown mode returns an image
    // that is wrong exactly where a reader would not look.
    let file = wrap(
        &Codestream {
            overlap_mode: 3,
            ..Codestream::default()
        }
        .build(),
        0x0D,
    );
    assert_eq!(
        jxr_decode(&file, &limits()),
        Err(JxrError::ReservedValue("OVERLAP_MODE"))
    );
}

//! What the page semantics are held to, at the level below a rendered page.
//!
//! The pictures are asserted in `tests/cbz.rs`, where a real render can be
//! compared pixel for pixel against a document written out by hand. What lives
//! here is the half a render cannot see: the order the comparison puts names
//! in, which bytes count as an image, and the two bounds this module owns.
//!
//! Every expected value is written out from APPNOTE, from ISO/IEC 15948 and
//! from gap 29's own design section rather than read back from what the code
//! emitted.

use super::*;

// ---- What is refused ---------------------------------------------------

/// So that `?` hands each on as it does any other error, and each says what it is.
#[test]
fn what_a_call_refuses_with_is_a_std_error() {
    let all: &[Box<dyn std::error::Error + Send + Sync>] = &[
        ArchiveRefusal::Damaged.into(),
        #[cfg(feature = "comics")]
        ComicInfoDefect::TooLarge.into(),
        #[cfg(feature = "xps")]
        crate::xps::opc::PackageDefect::Missing.into(),
        #[cfg(feature = "xps")]
        crate::XpsElementDefect::TransformUnreadable.into(),
    ];
    for error in all {
        assert!(error.to_string().contains(' '), "{error:?}");
    }
}

// ---- Natural order -----------------------------------------------------

/// The plan's own worked example, and the one a lexicographic build fails.
///
/// `1.jpg` .. `12.jpg` reads lexicographically as 1, 10, 11, 12, 2, 3 … —
/// every page present, every page rendered correctly, and the comic
/// unreadable.
#[cfg(feature = "images")]
#[test]
fn a_dozen_unpadded_pages_read_one_to_twelve() {
    let mut names: Vec<String> = (1..=12).map(|n| format!("{n}.jpg")).collect();
    // Shuffled into the order a lexicographic sort would leave them, so a
    // build that never sorts at all fails this too.
    names.sort();
    let mut sorted = names.clone();
    sorted.sort_by(|a, b| natural_cmp(a, b));

    let expected: Vec<String> = (1..=12).map(|n| format!("{n}.jpg")).collect();
    assert_eq!(sorted, expected);
    assert_ne!(sorted, names, "and lexicographic is a different answer");
}

/// Zero-padded names sort identically under both orders, so a fixture that has
/// them proves **nothing** about ordering.
///
/// Stated as an assertion rather than left in a comment, the way gap 16's
/// `mixed_mode_rows_are_coded_the_way_their_tag_bit_says` documents its own
/// blind spot: a later reader who assumes the padded fixture covers this can
/// be pointed at the test that says it does not.
#[cfg(feature = "images")]
#[test]
fn a_padded_fixture_cannot_see_the_difference_and_says_so() {
    let mut padded: Vec<String> = (1..=12).map(|n| format!("page{n:03}.jpg")).collect();
    let mut lexicographic = padded.clone();
    padded.sort_by(|a, b| natural_cmp(a, b));
    lexicographic.sort();
    assert_eq!(
        padded, lexicographic,
        "padding hides the bug this comparison exists for"
    );
}

/// Digit runs compare by magnitude, and a forty-digit one is a legal filename.
///
/// `u64::from_str` is not a total function over one, which is why the rule is
/// "length after leading zeros are trimmed, then the bytes".
#[cfg(feature = "images")]
#[test]
fn a_digit_run_longer_than_any_integer_still_orders() {
    let small = format!("p{}.jpg", "9".repeat(39));
    let large = format!("p{}.jpg", "1".repeat(40));
    assert_eq!(natural_cmp(&small, &large), Ordering::Less);

    let padded = format!("p{}9.jpg", "0".repeat(60));
    assert_eq!(
        natural_cmp(&padded, "p10.jpg"),
        Ordering::Less,
        "sixty leading zeros are still a nine"
    );
}

/// Zeros trim to a magnitude rather than to nothing that compares wrong.
#[cfg(feature = "images")]
#[test]
fn zeros_are_a_magnitude_of_their_own() {
    assert_eq!(natural_cmp("p0.jpg", "p1.jpg"), Ordering::Less);
    assert_eq!(natural_cmp("p000.jpg", "p0.jpg"), Ordering::Greater);
    assert_eq!(
        natural_cmp("p0.jpg", "p00.jpg"),
        Ordering::Less,
        "equal by the digit rule, settled by the raw bytes so the order is total"
    );
}

/// The full stored path, so directories group rather than interleaving.
#[cfg(feature = "images")]
#[test]
fn the_whole_path_is_compared_so_directories_group() {
    let mut names = vec![
        "ch2/p1.jpg".to_string(),
        "ch10/p1.jpg".to_string(),
        "ch2/p10.jpg".to_string(),
        "ch2/p2.jpg".to_string(),
    ];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        names,
        ["ch2/p1.jpg", "ch2/p2.jpg", "ch2/p10.jpg", "ch10/p1.jpg"]
    );
}

/// Letters fold, and the fold is a tie-break rather than a loss of order.
#[cfg(feature = "images")]
#[test]
fn case_folds_and_then_breaks_the_tie_on_the_unfolded_bytes() {
    assert_eq!(natural_cmp("Page2.jpg", "page10.jpg"), Ordering::Less);
    assert_eq!(natural_cmp("A.jpg", "a.jpg"), Ordering::Less);
    assert_eq!(natural_cmp("a.jpg", "A.jpg"), Ordering::Greater);
    assert_eq!(natural_cmp("a.jpg", "a.jpg"), Ordering::Equal);
}

/// A run that runs out sorts first, and the comparison is a total order.
#[cfg(feature = "images")]
#[test]
fn the_comparison_is_total() {
    let names = [
        "", "a", "a1", "a01", "a2", "a10", "1", "01", "10", "A", "a/b", "a.b", "ﬀ",
    ];
    for x in names {
        assert_eq!(natural_cmp(x, x), Ordering::Equal, "{x} against itself");
        for y in names {
            let forward = natural_cmp(x, y);
            let backward = natural_cmp(y, x);
            assert_eq!(forward, backward.reverse(), "{x} against {y}");
            if x != y {
                assert_ne!(
                    forward,
                    Ordering::Equal,
                    "{x} and {y} are not the same name"
                );
            }
        }
    }
}

/// Two entries may legally carry the same name, so the tie breaks on the
/// central-directory position and the order stays total.
///
/// The `index` values below deliberately **disagree with the slice positions**,
/// and that is the whole design of the fixture. `sort_by` is stable, so a
/// comparison with no tie-break at all still returns equal names in the order
/// the slice happened to hold them — which is index order whenever the entries
/// arrived in index order, as they do from both of the archive reader's routes.
/// An earlier version of this test built them that way and could not see the
/// tie-break removed: the injection matrix reported it as surviving, correctly.
/// Scrambling the two apart is what makes stability and the tie-break disagree,
/// and only then does the assertion mean what its name says.
#[cfg(feature = "images")]
#[test]
fn equal_names_break_on_directory_position() {
    // Slice order: b.jpg, a.jpg(#7), a.jpg(#2). Directory order for the tie is
    // 2 before 7, which is the reverse of how the slice holds them.
    let entries: Vec<Listing> = [("b.jpg", 9usize), ("a.jpg", 7), ("a.jpg", 2)]
        .iter()
        .map(|(name, index)| Listing {
            name: (*name).to_string(),
            index: *index,
            directory: false,
        })
        .collect();
    // Both `a.jpg` records come first, the one written earlier in the
    // directory ahead of the other, and `b.jpg` last.
    assert_eq!(reading_order(&entries), vec![2, 1, 0]);
}

// ---- Classification ----------------------------------------------------

/// Magic bytes, and the extension is not consulted.
#[test]
fn the_first_bytes_decide_and_the_extension_does_not() {
    assert_eq!(
        image_format(&[0xFF, 0xD8, 0xFF, 0xE0]),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(
        image_format(b"\x89PNG\r\n\x1a\n"),
        Some(ImageFormat::Png),
        "the eight-byte signature of 5.2, not the first four"
    );
    assert_eq!(image_format(b"GIF89a\x01\x00"), Some(ImageFormat::Gif));
    assert_eq!(image_format(b"GIF87a\x01\x00"), Some(ImageFormat::Gif));
    assert_eq!(
        image_format(b"RIFF\x20\x00\x00\x00WEBPVP8 "),
        Some(ImageFormat::WebP)
    );
    assert_eq!(
        image_format(b"\x00\x00\x00\x20ftypavif\x00\x00\x00\x00"),
        Some(ImageFormat::Avif)
    );
    assert_eq!(image_format(b"II\x2a\x00\x08\x00"), Some(ImageFormat::Tiff));
    assert_eq!(image_format(b"MM\x00\x2a\x00\x00"), Some(ImageFormat::Tiff));
    // BigTIFF, both orders: magic 43 behind the same two bytes.
    assert_eq!(image_format(b"II\x2b\x00\x08\x00"), Some(ImageFormat::Tiff));
    assert_eq!(image_format(b"MM\x00\x2b\x00\x08"), Some(ImageFormat::Tiff));
    assert_eq!(
        image_format(&[0xFF, 0x4F, 0xFF, 0x51]),
        Some(ImageFormat::Jpeg2000)
    );
    assert_eq!(
        image_format(b"\x00\x00\x00\x0cjP  \r\n\x87\n"),
        Some(ImageFormat::Jpeg2000)
    );
    let mut bitmap = vec![0u8; 30];
    bitmap[..2].copy_from_slice(b"BM");
    assert_eq!(image_format(&bitmap), Some(ImageFormat::Bmp));

    // Neither of these is an image, whatever it is called.
    assert_eq!(image_format(b"<?xml version=\"1.0\"?>"), None);
    assert_eq!(image_format(b"\x00\x05\x16\x07AppleDouble"), None);
    assert_eq!(image_format(b""), None);
}

/// `RIFF` alone is not WebP, and `BM` alone is not a bitmap.
///
/// Both signatures are short enough to appear in ordinary data, so the second
/// half of each is what makes it a claim rather than a coincidence.
#[test]
fn a_short_signature_needs_its_second_half() {
    assert_eq!(image_format(b"RIFF\x20\x00\x00\x00WAVEfmt "), None);
    assert_eq!(image_format(b"BM"), None, "two bytes and no header");
    assert_eq!(
        image_format(b"\x00\x00\x00\x20ftypmp42\x00\x00\x00\x00"),
        None,
        "an MP4 is an ISO base media file and not an AVIF"
    );
}

/// A signature recognised from a prefix of itself is not recognised.
///
/// Every case here is a **near miss**: the bytes a shortened check would accept
/// and the full one refuses. The test above this one asserts the signatures
/// that work, and the injection matrix showed that is not the same thing --
/// truncating PNG's signature to its first four bytes and JPEG's to its first
/// two both survived a suite that asserted only the positives, because a
/// positive assertion cannot tell a check from a weaker check that agrees with
/// it on every valid file.
///
/// The PNG case is the one with a specification behind it. 15948 5.2 gives the
/// signature as eight bytes and says what the last four are *for*: `\r\n`
/// catches a transfer that translated line endings, `\x1a` stops the file
/// printing on DOS, and `\n` catches the reverse translation. A reader that
/// drops them throws away the corruption detection the signature exists to
/// provide, and then meets the damage further in, where it reads as a broken
/// image rather than as a mangled download.
#[test]
fn a_signature_shortened_to_a_prefix_is_not_a_signature() {
    // PNG: the eight bytes of 5.2, one short and one mangled.
    assert_eq!(
        image_format(b"\x89PNG"),
        None,
        "four bytes is not 5.2's eight"
    );
    assert_eq!(
        image_format(b"\x89PNG\r\n\x1a"),
        None,
        "seven bytes is not eight either"
    );
    assert_eq!(
        image_format(b"\x89PNG\n\n\x1a\n"),
        None,
        "a transfer that ate the carriage return is what 5.2 is watching for"
    );
    assert_eq!(
        image_format(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"),
        Some(ImageFormat::Png),
        "and the real one still passes"
    );

    // JPEG: SOI is two bytes and the marker after it makes three.
    assert_eq!(
        image_format(&[0xFF, 0xD8]),
        None,
        "SOI alone; the next byte must open a marker"
    );
    assert_eq!(
        image_format(&[0xFF, 0xD8, 0x00]),
        None,
        "0xFFD8 followed by something that is not a marker"
    );

    // GIF: the version is part of the signature, and 89b is not a version.
    assert_eq!(image_format(b"GIF"), None);
    assert_eq!(image_format(b"GIF89b\x01\x00"), None);

    // JPEG 2000's two entry points, each one byte short.
    assert_eq!(image_format(&[0xFF, 0x4F, 0xFF]), None);
    assert_eq!(image_format(b"\x00\x00\x00\x0cjP  \r\n\x87"), None);
}

/// The one place a name is consulted, and only for an entry with no bytes.
#[test]
fn an_extension_answers_only_the_narrow_question() {
    assert!(extension_claims_image("pages/p01.JPG"));
    assert!(extension_claims_image("p01.jpeg"));
    assert!(extension_claims_image("p01.png"));
    assert!(!extension_claims_image("ComicInfo.xml"));
    assert!(!extension_claims_image("README"));
    assert!(!extension_claims_image("Thumbs.db"));
    assert!(!extension_claims_image(".DS_Store"));
}

/// `.DS_Store` has no name before its dot, and `rsplit_once` would call
/// `DS_Store` an extension if the check were the other way round.
#[test]
fn a_leading_dot_is_not_an_extension() {
    assert!(!extension_claims_image(".png"));
}

// ---- The sniff ---------------------------------------------------------

/// Offset zero, and nowhere else.
#[test]
fn the_signature_is_read_at_a_fixed_position() {
    assert_eq!(container(b"PK\x03\x04rest"), Some(Container::Zip));
    assert_eq!(container(b"Rar!\x1a\x07\x00"), Some(Container::Rar));
    assert_eq!(container(b"7z\xbc\xaf\x27\x1c"), Some(Container::SevenZip));

    // One byte of anything in front and it is not a container.
    assert_eq!(container(b"\x00PK\x03\x04rest"), None);
    assert_eq!(container(b"%PDF-1.7\nPK\x03\x04"), None);
    assert_eq!(container(b""), None);
    assert_eq!(container(b"PK\x03"), None, "three of the four bytes");
    assert_eq!(container(b"PK\x01\x02"), None, "a central directory record");
}

/// tar's magic is a field of the first header block, at the offset POSIX
/// 1003.1 puts it and not one found by searching.
#[test]
fn tars_magic_is_a_field_and_not_a_search() {
    let mut block = vec![0u8; 512];
    block[257..262].copy_from_slice(b"ustar");
    assert_eq!(container(&block), Some(Container::Tar));

    let mut shifted = vec![0u8; 512];
    shifted[256..261].copy_from_slice(b"ustar");
    assert_eq!(container(&shifted), None, "one byte over is not a tar");
}

// ---- Bounds ------------------------------------------------------------

/// A cap at or above the archive reader's own entry cap could never fire,
/// which is gap 18a milestone 8's failure reached from the other direction.
///
/// Both relations are between constants, so they are checked in `const`
/// blocks: a build that broke either one would not compile, which is a
/// stronger place to catch it than a test run. The test remains so the
/// relation has a name in the suite and so the reason travels with it.
#[test]
fn the_page_cap_sits_below_the_cap_that_would_otherwise_stop_first() {
    const {
        assert!(
            MAX_CBZ_PAGES < zip_limits::MAX_ZIP_ENTRIES,
            "the page cap is at or above the entry cap, so it could never fire"
        );
        // And above what any comic is, so it refuses nothing real.
        assert!(
            MAX_CBZ_PAGES > 200 * 4,
            "the page cap would refuse an ordinary 200-page comic"
        );
    }
}

/// The synthesis cap has room for the yardstick archive the ledger names.
#[test]
fn the_synthesis_cap_has_room_for_a_two_hundred_page_comic() {
    let comic = 200 * (1_500_000 + PAGE_OVERHEAD) + DOCUMENT_OVERHEAD;
    assert!(
        comic < MAX_SYNTHESISED_PDF,
        "a 200-page comic charges {comic} against {MAX_SYNTHESISED_PDF}"
    );
    // And not so much room that it is decoration: the margin is under two.
    assert!(MAX_SYNTHESISED_PDF < comic * 2);
}

/// A little-endian TIFF of `directories` one-pixel bilevel directories, each
/// over the same one-byte uncompressed strip, chained by `NextIFD`.
#[cfg(feature = "images")]
fn tiff_of(directories: usize) -> Vec<u8> {
    // Tag, SHORT (3) or LONG (4), value. TIFF 6.0 §2: a count-1 SHORT sits
    // left-justified in the four-byte value field.
    let entries: [(u16, u16, u32); 7] = [
        (256, 3, 1), // ImageWidth
        (257, 3, 1), // ImageLength
        (259, 3, 1), // Compression: none
        (262, 3, 1), // PhotometricInterpretation: BlackIsZero
        (273, 4, 8), // StripOffsets: the byte after the header
        (278, 3, 1), // RowsPerStrip
        (279, 4, 1), // StripByteCounts
    ];
    let mut out = b"II\x2a\x00".to_vec();
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&[0xff, 0, 0, 0]); // the strip, and padding to 12
    for i in 0..directories {
        let at = out.len();
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for (tag, kind, value) in entries {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
            if kind == 3 {
                out.extend_from_slice(&(value as u16).to_le_bytes());
                out.extend_from_slice(&[0, 0]);
            } else {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        let next = if i + 1 < directories {
            at + 2 + 12 * entries.len() + 4
        } else {
            0
        };
        out.extend_from_slice(&(next as u32).to_le_bytes());
    }
    out
}

/// A TIFF's directories are charged one at a time, each before the next is
/// built, so the caps stop the **work** at the directory that spends them and
/// not only the answer.
///
/// Found by review: `tiff_plans` used to build every directory into a `Vec`
/// and the caller charged them after, so a stored CBZ holding one TIFF of 64
/// directories over a single 16 MiB strip peaked at 1 024 MiB before the
/// 512 MiB cap refused it — every copied strip alive at once. The order is
/// what this holds: the `admit` that refuses the third directory is the last
/// thing that happens, and directories four and five are never built.
#[cfg(feature = "images")]
#[test]
fn a_tiffs_directories_are_charged_before_the_next_is_built() {
    let data = tiff_of(5);
    assert_eq!(
        tinker_pdf_filters::tiff_scan_directory(&data, 0).map(|scan| scan.pages),
        Ok(5),
        "the fixture is five directories"
    );
    let built = std::cell::RefCell::new(Vec::new());
    let mut admitted = 0usize;
    let result = tiff_plans(
        &data,
        |directory| {
            built.borrow_mut().push(directory);
            placeholder_plan("a.tif", PageDefect::Undecodable)
        },
        &mut |_plan| {
            admitted += 1;
            // Every directory is built and then admitted, never two built
            // ahead of the one being charged.
            assert_eq!(built.borrow().len(), admitted, "built ahead of the charge");
            if admitted == 3 {
                Err(ArchiveRefusal::TooLarge)
            } else {
                Ok(())
            }
        },
    );
    assert_eq!(result, Err(ArchiveRefusal::TooLarge));
    assert_eq!(*built.borrow(), [0, 1, 2], "nothing built past the refusal");

    // And an entry the caps admit is every directory, in chain order.
    built.borrow_mut().clear();
    let mut pages = 0usize;
    let result: Result<(), ArchiveRefusal> = tiff_plans(
        &data,
        |directory| {
            built.borrow_mut().push(directory);
            placeholder_plan("a.tif", PageDefect::Undecodable)
        },
        &mut |_plan| {
            pages += 1;
            Ok(())
        },
    );
    assert_eq!(result, Ok(()));
    assert_eq!((pages, built.borrow().clone()), (5, vec![0, 1, 2, 3, 4]));
}

// ---- A comic by its entries ---------------------------------------------

/// A comic of these files, each stored or deflated.
#[cfg(feature = "comics")]
fn comic(files: &[(&str, &[u8], bool)], limits: &ZipLimits) -> Archive<'static> {
    use tinker_pdf_zip::write::{EntryOptions, Writer};
    let mut zip = Writer::new(Vec::new());
    for (name, data, deflated) in files {
        let options = match deflated {
            true => EntryOptions::DEFLATED,
            false => EntryOptions::STORED,
        };
        zip.add(name, data, &options).expect("an entry");
    }
    let bytes = zip.finish().expect("an archive");
    open_archive(bytes, limits).expect("an archive")
}

/// A grey JPEG file of `length` bytes, what is after the end of its picture among them.
#[cfg(feature = "comics")]
fn jpeg(length: usize) -> Vec<u8> {
    let source = tinker_pdf_filters::JpegSource {
        width: 8,
        height: 8,
        colour: tinker_pdf_filters::JpegSourceColour::Gray,
        stride: 8,
        data: &[90; 64],
    };
    let options = tinker_pdf_filters::JpegOptions::default();
    let mut file = tinker_pdf_filters::jpeg_encode(&source, &options).expect("a JPEG");
    assert!(file.len() <= length, "{}", file.len());
    file.resize(length, 0);
    file
}

/// **What a comic's directory says of its totals is judged when it is opened by ranges, as
/// it is when all of it is read**: at every bound for JPEG files, which go into the document
/// as they are, and for how many pictures there are whatever they are. What a name claims and
/// is not is no page of either.
#[cfg(feature = "comics")]
#[test]
fn a_directory_that_passes_a_total_is_refused_at_the_open() {
    let (small, large) = (jpeg(900), jpeg(2_500));
    let archive = comic(
        &[
            ("1.jpg", &small, false),
            ("2.jpg", b"This is no picture.", true),
            ("3.jpg", &large, true),
            ("4.png", &small, true),
            ("readme.txt", &[b'.'; 4_000], false),
            ("5.jpg", &large, false),
        ],
        &ZipLimits::DEFAULT,
    );
    let entries = ComicEntries::of(&archive);
    let compared = |limits: &Limits| {
        let whole = all_pages(archive.clone(), limits).err();
        let opened = entries.check(&archive, limits).err();
        assert_eq!(opened, whole.map(ArchiveRefusal::from), "{limits:?}");
        whole
    };
    for max_pages in 0..6 {
        let limits = Limits {
            max_pages,
            ..Limits::DEFAULT
        };
        let past = (max_pages < 4).then_some(Refused::Past(ArchiveTotal::Pages));
        assert_eq!(compared(&limits), past, "{max_pages}");
    }
    let all = DOCUMENT_OVERHEAD + 4 * PAGE_OVERHEAD + 2 * (900 + 2_500);
    for max_synthesised in (0..2 * all).step_by(100).chain([all - 1, all, all + 1]) {
        let limits = Limits {
            max_synthesised,
            ..Limits::DEFAULT
        };
        let past = (max_synthesised < all).then_some(Refused::Past(ArchiveTotal::Bytes));
        assert_eq!(compared(&limits), past, "{max_synthesised}");
    }
}

/// How long the picture of another kind is in a document, its file does not say, so that a
/// comic of those is refused for its length only when all of it is read; and it is never
/// refused for what all of it has room for.
#[cfg(feature = "comics")]
#[test]
fn a_length_that_no_directory_states_is_not_judged_by_it() {
    let bitmap = |shade: u8| {
        // Forty by forty pixels of twenty-four bits: a file header, and Windows' first
        // information header.
        let mut out = b"BM".to_vec();
        out.extend(4_854u32.to_le_bytes());
        out.extend([0; 4]);
        for field in [54u32, 40, 40, 40, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            out.extend(field.to_le_bytes());
        }
        out.resize(4_854, shade);
        out
    };
    let (one, other) = (bitmap(10), bitmap(200));
    let files = [("1.bmp", &one[..], true), ("2.bmp", &other[..], true)];
    let archive = comic(&files, &ZipLimits::DEFAULT);
    let entries = ComicEntries::of(&archive);
    let mut refused = 0;
    for max_synthesised in (6_144..16_000).step_by(50) {
        let limits = Limits {
            max_synthesised,
            ..Limits::DEFAULT
        };
        assert_eq!(entries.check(&archive, &limits), Ok(()));
        refused += usize::from(all_pages(archive.clone(), &limits).is_err());
    }
    assert!(refused > 0);
}

/// **An entry by itself is what it is after those before it**: one that the archive's total
/// has no room left for ([`ZipLimits::max_inflated_total`]) stands for itself in grey, by the
/// sizes that the directory states, and those after it are what is left for them.
#[cfg(feature = "comics")]
#[test]
fn an_entry_by_itself_is_what_it_is_after_those_before_it() {
    let (small, large) = (jpeg(900), jpeg(3_000));
    let pages = tiff_of(3);
    let limits = Limits {
        zip: ZipLimits {
            max_inflated_total: 8_000,
            ..ZipLimits::DEFAULT
        },
        ..Limits::DEFAULT
    };
    let archive = comic(
        &[
            (
                "ComicInfo.xml",
                b"<ComicInfo><Title>T</Title></ComicInfo>",
                true,
            ),
            ("1.jpg", &large, true),
            ("2.jpg", &large, false),
            ("3.txt", &[b'.'; 700], true),
            ("4.jpg", &large, true),
            // Past the total from here on, but for what is small enough.
            ("5.jpg", &large, true),
            ("6.tif", &pages, false),
            ("7.jpg", &small, true),
            ("8.jpg", &small, true),
            ("9.tif", &pages, true),
        ],
        &limits.zip,
    );
    let shown = |report: &ArchiveReport| -> Vec<Option<PageDefect>> {
        let defects = report
            .warnings()
            .iter()
            .filter_map(|warning| match warning {
                ArchiveWarning::PlaceholderPage { page, defect } => Some((*page as usize, *defect)),
                _ => None,
            });
        let defects: Vec<(usize, PageDefect)> = defects.collect();
        let of = |page| {
            defects
                .iter()
                .find(|(at, _)| *at == page)
                .map(|(_, defect)| *defect)
        };
        (0..report.pages().len()).map(of).collect()
    };
    let (_, whole) = all_pages(archive.clone(), &limits).expect("a comic");
    let whole = shown(&whole);
    let past = Some(PageDefect::EntryRefused(ZipEntryError::ArchiveBudgetSpent));
    let pages = [None, None, None, past, None, None, None, None, past];
    assert_eq!(whole[..], [&pages[..], &[None; 3]].concat()[..]);

    let entries = ComicEntries::of(&archive);
    let mut looked = entries.begun(&archive);
    let mut apart = Vec::new();
    for nth in 0..entries.len() {
        let part = entries.part(&archive, nth, &limits, &|| false);
        let part = shown(&part.expect("a part").1);
        assert_eq!(entries.pages_of(&mut looked, nth), part.len(), "{nth}");
        apart.extend(part);
    }
    assert_eq!(apart, whole);
}

// ---- ComicInfo.xml -----------------------------------------------------

/// The six elements this build maps, and the `/Info` keys they become.
///
/// Written out from the table in [`comic_info`]'s own header rather than read
/// back from what the code emitted: the mapping is a decision, and a test that
/// records the decision is the only thing that would notice it changing.
#[cfg(feature = "comics")]
#[test]
fn the_six_mapped_elements_become_four_info_keys() {
    let xml = br#"<?xml version="1.0"?>
        <ComicInfo>
          <Title>The Long Hallway</Title>
          <Series>Nightwatch</Series>
          <Number>12</Number>
          <Writer>A. Writer</Writer>
          <Penciller>B. Penciller</Penciller>
          <Summary>Somebody walks down a hallway.</Summary>
          <Publisher>Not mapped, deliberately</Publisher>
        </ComicInfo>"#;
    let info = comic_info::parse(xml, &tinker_pdf_xml::Limits::DEFAULT).expect("a ComicInfo");
    assert_eq!(info.title(), Some("The Long Hallway"));
    assert_eq!(info.series(), Some("Nightwatch"));
    assert_eq!(info.number(), Some("12"));
    assert_eq!(info.writer(), Some("A. Writer"));
    assert_eq!(info.penciller(), Some("B. Penciller"));
    assert_eq!(info.summary(), Some("Somebody walks down a hallway."));

    let entries: Vec<(&str, String)> = info
        .info_entries()
        .into_iter()
        .map(|(key, value)| (core::str::from_utf8(key).expect("ASCII"), value))
        .collect();
    assert_eq!(
        entries,
        vec![
            ("Title", "The Long Hallway".to_owned()),
            ("Author", "A. Writer, B. Penciller".to_owned()),
            ("Subject", "Somebody walks down a hallway.".to_owned()),
            ("Keywords", "Nightwatch #12".to_owned()),
        ],
        "the mapping in comic_info's header, as the builder is handed it"
    );
}

/// **The branch most real issues take.** No `<Title>`, so the series and the
/// number are the name of the book.
///
/// A viewer with an empty title bar falls back to the filename, which is the
/// one thing a synthesised document has no good answer for.
#[cfg(feature = "comics")]
#[test]
fn an_issue_with_no_title_is_named_by_its_series_and_number() {
    let xml = b"<ComicInfo><Series>Nightwatch</Series><Number>12</Number></ComicInfo>";
    let info = comic_info::parse(xml, &tinker_pdf_xml::Limits::DEFAULT).expect("a ComicInfo");
    assert_eq!(info.title(), None);
    let entries = info.info_entries();
    assert_eq!(entries.first().map(|(k, _)| *k), Some(b"Title".as_slice()));
    assert_eq!(
        entries.first().map(|(_, v)| v.as_str()),
        Some("Nightwatch #12")
    );
    // And the same string still reaches `/Keywords`, so the two branches
    // differ in what `/Title` says and in nothing else.
    assert!(entries
        .iter()
        .any(|(k, v)| *k == b"Keywords" && v == "Nightwatch #12"));
}

/// A number with no series names nothing, so it names nothing.
///
/// `#7` in a title bar is worse than the filename it replaced, which is the
/// only reason this case is written down at all.
#[cfg(feature = "comics")]
#[test]
fn a_number_with_no_series_titles_nothing() {
    let xml = b"<ComicInfo><Number>7</Number></ComicInfo>";
    let info = comic_info::parse(xml, &tinker_pdf_xml::Limits::DEFAULT).expect("a ComicInfo");
    assert_eq!(info.number(), Some("7"));
    assert!(info.info_entries().is_empty());
}

/// One person credited twice is one name, not two.
#[cfg(feature = "comics")]
#[test]
fn a_writer_who_is_also_the_penciller_is_named_once() {
    let xml = b"<ComicInfo><Writer>C. Both</Writer><Penciller>C. Both</Penciller></ComicInfo>";
    let info = comic_info::parse(xml, &tinker_pdf_xml::Limits::DEFAULT).expect("a ComicInfo");
    assert_eq!(
        info.info_entries(),
        vec![(b"Author".as_slice(), "C. Both".to_owned())]
    );
}

/// Text arrives in as many pieces as the reader chooses, and a reference is
/// its own piece.
#[cfg(feature = "comics")]
#[test]
fn an_entity_reference_inside_a_field_is_one_value() {
    let xml = b"<ComicInfo><Title>Tom &amp; Jerry</Title></ComicInfo>";
    let info = comic_info::parse(xml, &tinker_pdf_xml::Limits::DEFAULT).expect("a ComicInfo");
    assert_eq!(info.title(), Some("Tom & Jerry"));
}

/// The schema allows one of each, and a file with two has not said which.
/// Document order, first — the rule `epub::package` already takes for
/// `dc:title`.
#[cfg(feature = "comics")]
#[test]
fn the_first_of_two_titles_wins() {
    let xml = b"<ComicInfo><Title>First</Title><Title>Second</Title></ComicInfo>";
    let info = comic_info::parse(xml, &tinker_pdf_xml::Limits::DEFAULT).expect("a ComicInfo");
    assert_eq!(info.title(), Some("First"));
}

/// Every way it does not become metadata, each by its own name.
///
/// Collapsing these would tell a host that an archive carrying a title it
/// could not read is the same as one carrying no title, and those are the two
/// states ruling 10 exists to keep apart.
#[cfg(feature = "comics")]
#[test]
fn each_way_a_comic_info_fails_is_its_own_defect() {
    let limits = tinker_pdf_xml::Limits::DEFAULT;
    assert_eq!(
        comic_info::parse(b"<ComicInfo><Title>unclosed", &limits),
        Err(ComicInfoDefect::Unreadable)
    );
    assert_eq!(
        comic_info::parse(b"<comic-info><Title>x</Title></comic-info>", &limits),
        Err(ComicInfoDefect::NotComicInfo),
        "XML names are case sensitive and this is not the root the schema names"
    );
    // A document type declaration, refused before one byte past it is read.
    assert_eq!(
        comic_info::parse(b"<!DOCTYPE ComicInfo><ComicInfo/>", &limits),
        Err(ComicInfoDefect::Unreadable)
    );
    let big = vec![b' '; MAX_COMIC_INFO_BYTES + 1];
    assert_eq!(
        comic_info::parse(&big, &limits),
        Err(ComicInfoDefect::TooLarge),
        "the entry cap is decided before the parser sees a byte"
    );
}

/// **A `ComicInfo.xml` that names nothing is not a defect**, and this is the
/// distinction that decides whether ruling 10's warning fires.
///
/// Nothing was tolerated, repaired or lost — the file was read exactly as
/// written and it said nothing this build maps. Warning about it would be the
/// failure gap 29 named when it decided metadata entries are not warnings.
/// What the empty *value* buys is that a caller can still tell an empty
/// `ComicInfo.xml` from an archive that carries none.
#[cfg(feature = "comics")]
#[test]
fn a_comic_info_that_names_nothing_is_read_and_is_not_a_defect() {
    let limits = tinker_pdf_xml::Limits::DEFAULT;
    let empty = comic_info::parse(b"<ComicInfo/>", &limits).expect("read, and empty");
    assert!(empty.is_empty());
    assert!(empty.info_entries().is_empty());
    let unmapped = comic_info::parse(b"<ComicInfo><Publisher>x</Publisher></ComicInfo>", &limits)
        .expect("forty-odd elements this build does not map are the same answer as none");
    assert!(unmapped.is_empty());
}

/// The entry cap fires one byte past itself and not at itself.
#[cfg(feature = "comics")]
#[test]
fn the_comic_info_cap_admits_exactly_its_own_size() {
    let mut xml = b"<ComicInfo><Title>x</Title></ComicInfo>".to_vec();
    xml.resize(MAX_COMIC_INFO_BYTES, b' ');
    assert!(comic_info::parse(&xml, &tinker_pdf_xml::Limits::DEFAULT).is_ok());
    xml.push(b' ');
    assert_eq!(
        comic_info::parse(&xml, &tinker_pdf_xml::Limits::DEFAULT),
        Err(ComicInfoDefect::TooLarge)
    );
}

/// The name that is read, and the names that are not.
///
/// Narrow on purpose: a nested copy describes something that is not this
/// document, and picking one of several by directory order would make the
/// document's title depend on what a packing tool happened to walk first.
#[cfg(feature = "comics")]
#[test]
fn only_the_archive_root_names_the_metadata() {
    assert!(comic_info::is_comic_info("ComicInfo.xml"));
    assert!(comic_info::is_comic_info("comicinfo.xml"));
    assert!(comic_info::is_comic_info("COMICINFO.XML"));
    assert!(!comic_info::is_comic_info("chapter1/ComicInfo.xml"));
    assert!(!comic_info::is_comic_info("./ComicInfo.xml"));
    assert!(!comic_info::is_comic_info("ComicInfo.xml.bak"));
    assert!(!comic_info::is_comic_info("ComicInfo"));
}

/// **And it is still not a page**, which is the distinction this milestone had
/// to add a reader without blurring.
///
/// Three separate claims, and the middle one is the one that would have gone
/// quietly: the name answers the metadata question, the *extension* still
/// answers `false` to the image question, and the bytes are not an image
/// either.
#[cfg(feature = "comics")]
#[test]
fn the_metadata_entry_is_read_and_is_still_not_a_page() {
    assert!(comic_info::is_comic_info("ComicInfo.xml"));
    assert!(!extension_claims_image("ComicInfo.xml"));
    assert_eq!(image_format(b"<?xml version=\"1.0\"?><ComicInfo/>"), None);
}

// ---- An animated picture -------------------------------------------------

/// **An animated picture stops at a bound where a comic is refused**: the pages
/// before it are the document, and the report counts the frames that are on none.
/// A document of no page at all is refused as every other is.
#[cfg(feature = "images")]
#[test]
fn an_animated_picture_stops_at_a_bound_and_counts_what_is_past_it() {
    // The `gif` fuzz target's seed behind its first byte: six images on a screen
    // of four pixels.
    let seed: &[u8] = include_bytes!("../../../../fuzz/corpus/gif/every-disposal");
    let gif = &seed[1..];
    let pages = |limits: &Limits| {
        let (pdf, report) = pages_from_picture(gif, limits).expect("a document");
        let document = tinker_pdf_cos::CosDocument::open(pdf).expect("it opens");
        let count = tinker_pdf_cos::pages::collect(&document).len();
        assert_eq!(count, report.pages().len());
        (count, report.warnings().to_vec())
    };
    let left = |frames| vec![ArchiveWarning::FramesLeftOut { frames }];
    let own = Limits::DEFAULT;
    assert_eq!(pages(&own), (6, vec![]));
    for most in 1..6 {
        let limits = Limits {
            max_pages: most,
            ..own
        };
        assert_eq!(pages(&limits), (most, left(6 - most)));
    }
    // Room for what three pages undertake, their few bytes of samples included,
    // and not for a fourth.
    let limits = Limits {
        max_synthesised: DOCUMENT_OVERHEAD + 3 * PAGE_OVERHEAD + PAGE_OVERHEAD / 2,
        ..own
    };
    assert_eq!(pages(&limits), (3, left(3)));
    // The first image is a sample a pixel, and a screen to put others on is four.
    let limits = Limits {
        zip: ZipLimits {
            max_entry_bytes: 15,
            ..own.zip
        },
        ..own
    };
    assert_eq!(pages(&limits), (1, left(5)));
    let limits = Limits {
        max_pages: 0,
        ..own
    };
    let refused = pages_from_picture(gif, &limits).err();
    assert_eq!(refused, Some(ArchiveRefusal::TooLarge));
}

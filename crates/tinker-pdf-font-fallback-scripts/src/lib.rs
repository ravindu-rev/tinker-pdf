//! The Noto faces of UAX #31's Recommended Scripts in WOFF2: the fallback
//! faces `tinker-pdf-font`'s `fallback-scripts` feature carries for each of
//! those scripts but `Common`, `Inherited` and the CJK scripts, whose faces
//! are FT-01's (`docs/design/fallback-faces.md`, "The candidates").
//!
//! Feature documentation: `docs/features/fonts.md`.
//!
//! Each face is its family's Regular as the Noto project publishes it, in
//! `fonts/<Family>/unhinted/ttf/` of `notofonts/notofonts.github.io` at
//! `3460ae9`, made WOFF2 by the reference encoder, `woff2_compress`, whose
//! version `THIRDPARTY.md` records. Each one's font data are the published
//! face's apart from the compression, which
//! `crates/tinker-pdf/tests/fallback_tables.rs` holds table by table through
//! the engine's own WOFF2 reader. They are licensed under the SIL Open Font
//! License 1.1, whose text, upstream's `fonts/LICENSE`, is
//! `data/noto/LICENSE`.
//!
//! Nothing here reads the bytes: `tinker-pdf-font` decodes a face once a
//! process, on its first request.

#![no_std]
#![forbid(unsafe_code)]

/// A face's row of [`FACES`]: its family, its file's name, and its bytes,
/// read from that file.
macro_rules! face {
    ($family:literal, $stem:literal) => {
        (
            $family,
            concat!($stem, ".woff2"),
            include_bytes!(concat!("../data/noto/", $stem, ".woff2")),
        )
    };
}

/// How many faces the group carries.
pub const COUNT: usize = 22;

/// The group's faces, in the design's order, each its family, as the
/// design's tables and the lookup name it; the file it is stored as, the
/// published face's stem with `.woff2`, beside which `THIRDPARTY.md` records
/// its SHA-256; and its WOFF2 bytes.
///
/// A `static` rather than a `const`, so the bytes are carried once whatever
/// a caller's crate inlines (`tinker-pdf-font`'s `bundled.rs` says why).
pub static FACES: [(&str, &str, &[u8]); COUNT] = [
    face!("Noto Sans Arabic", "NotoSansArabic-Regular"),
    face!("Noto Sans Armenian", "NotoSansArmenian-Regular"),
    face!("Noto Sans Bengali", "NotoSansBengali-Regular"),
    face!("Noto Sans", "NotoSans-Regular"),
    face!("Noto Sans Devanagari", "NotoSansDevanagari-Regular"),
    face!("Noto Sans Ethiopic", "NotoSansEthiopic-Regular"),
    face!("Noto Sans Georgian", "NotoSansGeorgian-Regular"),
    face!("Noto Sans Gujarati", "NotoSansGujarati-Regular"),
    face!("Noto Sans Gurmukhi", "NotoSansGurmukhi-Regular"),
    face!("Noto Sans Hebrew", "NotoSansHebrew-Regular"),
    face!("Noto Sans Kannada", "NotoSansKannada-Regular"),
    face!("Noto Sans Khmer", "NotoSansKhmer-Regular"),
    face!("Noto Sans Lao", "NotoSansLao-Regular"),
    face!("Noto Sans Malayalam", "NotoSansMalayalam-Regular"),
    face!("Noto Sans Myanmar", "NotoSansMyanmar-Regular"),
    face!("Noto Sans Oriya", "NotoSansOriya-Regular"),
    face!("Noto Sans Sinhala", "NotoSansSinhala-Regular"),
    face!("Noto Sans Tamil", "NotoSansTamil-Regular"),
    face!("Noto Sans Telugu", "NotoSansTelugu-Regular"),
    face!("Noto Sans Thaana", "NotoSansThaana-Regular"),
    face!("Noto Sans Thai", "NotoSansThai-Regular"),
    face!("Noto Serif Tibetan", "NotoSerifTibetan-Regular"),
];

//! The Noto faces of UAX #31's Limited Use Scripts in WOFF2: the fallback
//! faces `tinker-pdf-font`'s `fallback-scripts-limited` feature carries for
//! each of those scripts but Bopomofo, whose faces are FT-01's
//! (`docs/design/fallback-faces.md`, "The candidates").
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
pub const COUNT: usize = 34;

/// The group's faces, in the design's order, each its family, as the
/// design's tables and the lookup name it; the file it is stored as, the
/// published face's stem with `.woff2`, beside which `THIRDPARTY.md` records
/// its SHA-256; and its WOFF2 bytes.
///
/// A `static` rather than a `const`, so the bytes are carried once whatever
/// a caller's crate inlines (`tinker-pdf-font`'s `bundled.rs` says why).
pub static FACES: [(&str, &str, &[u8]); COUNT] = [
    face!("Noto Sans Adlam", "NotoSansAdlam-Regular"),
    face!("Noto Sans Balinese", "NotoSansBalinese-Regular"),
    face!("Noto Sans Bamum", "NotoSansBamum-Regular"),
    face!("Noto Sans Batak", "NotoSansBatak-Regular"),
    face!("Noto Sans Chakma", "NotoSansChakma-Regular"),
    face!(
        "Noto Sans Canadian Aboriginal",
        "NotoSansCanadianAboriginal-Regular"
    ),
    face!("Noto Sans Cham", "NotoSansCham-Regular"),
    face!("Noto Sans Cherokee", "NotoSansCherokee-Regular"),
    face!("Noto Serif NP Hmong", "NotoSerifNPHmong-Regular"),
    face!("Noto Sans Javanese", "NotoSansJavanese-Regular"),
    face!("Noto Sans Kayah Li", "NotoSansKayahLi-Regular"),
    face!("Noto Sans Tai Tham", "NotoSansTaiTham-Regular"),
    face!("Noto Sans Lepcha", "NotoSansLepcha-Regular"),
    face!("Noto Sans Limbu", "NotoSansLimbu-Regular"),
    face!("Noto Sans Lisu", "NotoSansLisu-Regular"),
    face!("Noto Sans Mandaic", "NotoSansMandaic-Regular"),
    face!("Noto Sans Meetei Mayek", "NotoSansMeeteiMayek-Regular"),
    face!("Noto Sans Newa", "NotoSansNewa-Regular"),
    face!("Noto Sans NKo", "NotoSansNKo-Regular"),
    face!("Noto Sans Ol Chiki", "NotoSansOlChiki-Regular"),
    face!("Noto Sans Osage", "NotoSansOsage-Regular"),
    face!("Noto Sans Miao", "NotoSansMiao-Regular"),
    face!(
        "Noto Sans Hanifi Rohingya",
        "NotoSansHanifiRohingya-Regular"
    ),
    face!("Noto Sans Saurashtra", "NotoSansSaurashtra-Regular"),
    face!("Noto Sans Sundanese", "NotoSansSundanese-Regular"),
    face!("Noto Sans Syloti Nagri", "NotoSansSylotiNagri-Regular"),
    face!("Noto Sans Syriac", "NotoSansSyriac-Regular"),
    face!("Noto Sans Tai Le", "NotoSansTaiLe-Regular"),
    face!("Noto Sans New Tai Lue", "NotoSansNewTaiLue-Regular"),
    face!("Noto Sans Tai Viet", "NotoSansTaiViet-Regular"),
    face!("Noto Sans Tifinagh", "NotoSansTifinagh-Regular"),
    face!("Noto Sans Vai", "NotoSansVai-Regular"),
    face!("Noto Sans Wancho", "NotoSansWancho-Regular"),
    face!("Noto Sans Yi", "NotoSansYi-Regular"),
];

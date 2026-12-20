//! The Noto faces of UAX #31's Excluded Scripts in WOFF2: the fallback faces
//! `tinker-pdf-font`'s `fallback-scripts-historic` feature carries for each
//! of those scripts that an admitted face covers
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
pub const COUNT: usize = 98;

/// The group's faces, in the design's order, each its family, as the
/// design's tables and the lookup name it; the file it is stored as, the
/// published face's stem with `.woff2`, beside which `THIRDPARTY.md` records
/// its SHA-256; and its WOFF2 bytes.
///
/// A `static` rather than a `const`, so the bytes are carried once whatever
/// a caller's crate inlines (`tinker-pdf-font`'s `bundled.rs` says why).
pub static FACES: [(&str, &str, &[u8]); COUNT] = [
    face!(
        "Noto Sans Caucasian Albanian",
        "NotoSansCaucasianAlbanian-Regular"
    ),
    face!("Noto Serif Ahom", "NotoSerifAhom-Regular"),
    face!(
        "Noto Sans Imperial Aramaic",
        "NotoSansImperialAramaic-Regular"
    ),
    face!("Noto Sans Avestan", "NotoSansAvestan-Regular"),
    face!("Noto Sans Bassa Vah", "NotoSansBassaVah-Regular"),
    face!("Noto Sans Bhaiksuki", "NotoSansBhaiksuki-Regular"),
    face!("Noto Sans Brahmi", "NotoSansBrahmi-Regular"),
    face!("Noto Sans Buginese", "NotoSansBuginese-Regular"),
    face!("Noto Sans Buhid", "NotoSansBuhid-Regular"),
    face!("Noto Sans Carian", "NotoSansCarian-Regular"),
    face!("Noto Sans Chorasmian", "NotoSansChorasmian-Regular"),
    face!("Noto Sans Coptic", "NotoSansCoptic-Regular"),
    face!("Noto Sans Cypro Minoan", "NotoSansCyproMinoan-Regular"),
    face!("Noto Sans Cypriot", "NotoSansCypriot-Regular"),
    face!("Noto Serif Dives Akuru", "NotoSerifDivesAkuru-Regular"),
    face!("Noto Serif Dogra", "NotoSerifDogra-Regular"),
    face!("Noto Sans Deseret", "NotoSansDeseret-Regular"),
    face!("Noto Sans Duployan", "NotoSansDuployan-Regular"),
    face!(
        "Noto Sans Egyptian Hieroglyphs",
        "NotoSansEgyptianHieroglyphs-Regular"
    ),
    face!("Noto Sans Elbasan", "NotoSansElbasan-Regular"),
    face!("Noto Sans Elymaic", "NotoSansElymaic-Regular"),
    face!("Noto Sans Glagolitic", "NotoSansGlagolitic-Regular"),
    face!("Noto Sans Gunjala Gondi", "NotoSansGunjalaGondi-Regular"),
    face!("Noto Sans Masaram Gondi", "NotoSansMasaramGondi-Regular"),
    face!("Noto Sans Gothic", "NotoSansGothic-Regular"),
    face!("Noto Sans Grantha", "NotoSansGrantha-Regular"),
    face!("Noto Sans Hanunoo", "NotoSansHanunoo-Regular"),
    face!("Noto Sans Hatran", "NotoSansHatran-Regular"),
    face!(
        "Noto Sans Anatolian Hieroglyphs",
        "NotoSansAnatolianHieroglyphs-Regular"
    ),
    face!("Noto Sans Pahawh Hmong", "NotoSansPahawhHmong-Regular"),
    face!("Noto Sans Old Hungarian", "NotoSansOldHungarian-Regular"),
    face!("Noto Sans Old Italic", "NotoSansOldItalic-Regular"),
    face!("Noto Sans Kawi", "NotoSansKawi-Regular"),
    face!("Noto Sans Kharoshthi", "NotoSansKharoshthi-Regular"),
    face!("Noto Sans Khojki", "NotoSansKhojki-Regular"),
    face!(
        "Noto Serif Khitan Small Script",
        "NotoSerifKhitanSmallScript-Regular"
    ),
    face!("Noto Sans Kaithi", "NotoSansKaithi-Regular"),
    face!("Noto Sans Linear A", "NotoSansLinearA-Regular"),
    face!("Noto Sans Linear B", "NotoSansLinearB-Regular"),
    face!("Noto Sans Lycian", "NotoSansLycian-Regular"),
    face!("Noto Sans Lydian", "NotoSansLydian-Regular"),
    face!("Noto Serif Makasar", "NotoSerifMakasar-Regular"),
    face!("Noto Sans Mahajani", "NotoSansMahajani-Regular"),
    face!("Noto Sans Manichaean", "NotoSansManichaean-Regular"),
    face!("Noto Sans Marchen", "NotoSansMarchen-Regular"),
    face!("Noto Sans Medefaidrin", "NotoSansMedefaidrin-Regular"),
    face!("Noto Sans Mende Kikakui", "NotoSansMendeKikakui-Regular"),
    face!("Noto Sans Meroitic", "NotoSansMeroitic-Regular"),
    face!("Noto Sans Modi", "NotoSansModi-Regular"),
    face!("Noto Sans Mongolian", "NotoSansMongolian-Regular"),
    face!("Noto Sans Mro", "NotoSansMro-Regular"),
    face!("Noto Sans Multani", "NotoSansMultani-Regular"),
    face!("Noto Sans Nag Mundari", "NotoSansNagMundari-Regular"),
    face!(
        "Noto Sans Old North Arabian",
        "NotoSansOldNorthArabian-Regular"
    ),
    face!("Noto Sans Nandinagari", "NotoSansNandinagari-Regular"),
    face!("Noto Sans Nabataean", "NotoSansNabataean-Regular"),
    face!("Noto Sans Nushu", "NotoSansNushu-Regular"),
    face!("Noto Sans Ogham", "NotoSansOgham-Regular"),
    face!("Noto Sans Old Turkic", "NotoSansOldTurkic-Regular"),
    face!("Noto Sans Osmanya", "NotoSansOsmanya-Regular"),
    face!("Noto Serif Old Uyghur", "NotoSerifOldUyghur-Regular"),
    face!("Noto Sans Palmyrene", "NotoSansPalmyrene-Regular"),
    face!("Noto Sans Pau Cin Hau", "NotoSansPauCinHau-Regular"),
    face!("Noto Sans Old Permic", "NotoSansOldPermic-Regular"),
    face!("Noto Sans Phags Pa", "NotoSansPhagsPa-Regular"),
    face!(
        "Noto Sans Inscriptional Pahlavi",
        "NotoSansInscriptionalPahlavi-Regular"
    ),
    face!(
        "Noto Sans Psalter Pahlavi",
        "NotoSansPsalterPahlavi-Regular"
    ),
    face!("Noto Sans Phoenician", "NotoSansPhoenician-Regular"),
    face!(
        "Noto Sans Inscriptional Parthian",
        "NotoSansInscriptionalParthian-Regular"
    ),
    face!("Noto Sans Rejang", "NotoSansRejang-Regular"),
    face!("Noto Sans Runic", "NotoSansRunic-Regular"),
    face!("Noto Sans Samaritan", "NotoSansSamaritan-Regular"),
    face!(
        "Noto Sans Old South Arabian",
        "NotoSansOldSouthArabian-Regular"
    ),
    face!("Noto Sans Sign Writing", "NotoSansSignWriting-Regular"),
    face!("Noto Sans Shavian", "NotoSansShavian-Regular"),
    face!("Noto Sans Sharada", "NotoSansSharada-Regular"),
    face!("Noto Sans Siddham", "NotoSansSiddham-Regular"),
    face!("Noto Sans Khudawadi", "NotoSansKhudawadi-Regular"),
    face!("Noto Sans Sora Sompeng", "NotoSansSoraSompeng-Regular"),
    face!("Noto Sans Sogdian", "NotoSansSogdian-Regular"),
    face!("Noto Sans Old Sogdian", "NotoSansOldSogdian-Regular"),
    face!("Noto Sans Soyombo", "NotoSansSoyombo-Regular"),
    face!("Noto Sans Sunuwar", "NotoSansSunuwar-Regular"),
    face!("Noto Sans Tagbanwa", "NotoSansTagbanwa-Regular"),
    face!("Noto Sans Takri", "NotoSansTakri-Regular"),
    face!("Noto Serif Tangut", "NotoSerifTangut-Regular"),
    face!("Noto Sans Tagalog", "NotoSansTagalog-Regular"),
    face!("Noto Sans Tirhuta", "NotoSansTirhuta-Regular"),
    face!("Noto Sans Tangsa", "NotoSansTangsa-Regular"),
    face!("Noto Serif Todhri", "NotoSerifTodhri-Regular"),
    face!("Noto Serif Toto", "NotoSerifToto-Regular"),
    face!("Noto Sans Ugaritic", "NotoSansUgaritic-Regular"),
    face!("Noto Sans Vithkuqi", "NotoSansVithkuqi-Regular"),
    face!("Noto Sans Warang Citi", "NotoSansWarangCiti-Regular"),
    face!("Noto Sans Old Persian", "NotoSansOldPersian-Regular"),
    face!("Noto Sans Cuneiform", "NotoSansCuneiform-Regular"),
    face!("Noto Serif Yezidi", "NotoSerifYezidi-Regular"),
    face!(
        "Noto Sans Zanabazar Square",
        "NotoSansZanabazarSquare-Regular"
    ),
];

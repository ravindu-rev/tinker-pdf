//! Noto Emoji in WOFF2: the fallback face `tinker-pdf-font`'s
//! `fallback-emoji` feature carries, a monochrome outline face, for emoji
//! presentation and, after the symbol faces, for a pictograph asked in text
//! presentation (`docs/design/fallback-faces.md`, "The class groups").
//!
//! Feature documentation: `docs/features/fonts.md`.
//!
//! The face is the variable face Google Fonts publishes,
//! `ofl/notoemoji/NotoEmoji[wght].ttf` of `google/fonts` at `29b4ec6`, which
//! draws its Regular at its default instance, made WOFF2 by the reference
//! encoder, `woff2_compress`, whose version `THIRDPARTY.md` records. Its font
//! data are the published face's apart from the compression, which
//! `crates/tinker-pdf/tests/fallback_tables.rs` holds table by table through
//! the engine's own WOFF2 reader. It is licensed under the SIL Open Font
//! License 1.1, whose text, upstream's `OFL.txt`, is
//! `data/noto-emoji/LICENSE`.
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
            include_bytes!(concat!("../data/noto-emoji/", $stem, ".woff2")),
        )
    };
}

/// How many faces the group carries.
pub const COUNT: usize = 1;

/// The group's face, in the design's order, each its family, as the
/// design's tables and the lookup name it; the file it is stored as, the
/// published face's stem with `.woff2`, beside which `THIRDPARTY.md` records
/// its SHA-256; and its WOFF2 bytes.
///
/// A `static` rather than a `const`, so the bytes are carried once whatever
/// a caller's crate inlines (`tinker-pdf-font`'s `bundled.rs` says why).
pub static FACES: [(&str, &str, &[u8]); COUNT] = [face!("Noto Emoji", "NotoEmoji[wght]")];

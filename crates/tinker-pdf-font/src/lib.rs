//! Font-program parsing: bytes in, metrics and outlines out — and a TrueType
//! glyph's points as stored or at an instance, in integer font units, for
//! the shaper's AAT attachments (`glyf::points`, `glyf::points_at`); no PDF
//! types.
//!
//! Feature documentation: `docs/features/fonts.md`.

#![forbid(unsafe_code)]

pub mod agl;
pub mod autohint;
pub mod base14;
pub mod box_drawing;
/// The faces a build carries: with `bundled-fonts`, the twelve Liberation
/// faces (9.6.2.2's standard 14, less the two symbolic ones); with
/// `cjk-fonts`, which `bundled-fonts` turns on, the four CJK fallback faces;
/// and with each of the seven fallback groups' features, which
/// `fallback-fonts` turns on together, that group's faces
/// (`docs/design/fallback-faces.md`).
#[cfg(any(
    feature = "bundled-fonts",
    feature = "cjk-fonts",
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
))]
pub mod bundled;
pub mod cbdt;
pub mod cff;
pub mod cff2;
pub mod cff_subset;
pub mod cmap;
pub mod colr;
pub mod container;
pub mod cpal;
pub mod encoding;
pub mod face;
pub mod facts;
pub mod glyf;
pub mod hint;
pub mod instance;
pub mod math_table;
pub mod outline;
pub mod outline_match;
mod predefined;
pub mod sbix;
pub mod sfnt;
mod sort;
pub mod stem_hints;
pub mod subset;
pub mod svg_table;
pub mod symbolic;
pub mod type1;
pub mod type1_subset;
pub mod type1_to_cff;
pub mod type42;
pub mod unite;
pub mod variation;
pub mod woff;

pub use base14::Standard14;
pub use cbdt::{
    Bearings, BitmapMetrics, BitmapStrike, CbdtComponent, CbdtGlyph, CbdtImage, CbdtRefusal,
    ColourBitmaps,
};
pub use cff::Cff;
pub use cff2::Cff2;
pub use cff_subset::{subset_cff, subset_cff_with};
pub use cmap::CMap;
pub use colr::{ColourIndex, Colr, Layer, LayerColour};
pub use cpal::{Cpal, PaletteChoice, PaletteType, Rgba};
pub use encoding::{
    base_char, base_glyph_name, glyph_name_for_char, glyph_name_reading, glyph_name_text,
    glyph_name_to_char, mac_os_roman_char, BaseEncoding, BuiltInCode, BuiltInEncoding,
};
pub use face::face_of;
pub use facts::{face_facts, FaceFacts};
pub use instance::{instantiate, InstanceError};
pub use math_table::{
    GlyphAssembly, GlyphConstruction, GlyphPart, GlyphVariant, GrowthAxis, KernCorner,
    MathConstant, MathTable,
};
pub use outline::{Outline, Segment};
pub use sbix::{Graphic, Sbix, SbixGlyph, SbixRefusal, SbixStrike, StrikeChoice};
pub use sfnt::{Sfnt, VerticalOrigins};
pub use subset::{
    extend_subset, glyphs_for, glyphs_kept, subset, subset_with, symbol_cmap, ExtendRefusal,
    Extended, Reshape,
};
pub use svg_table::{SvgDocument, SvgRecord, SvgRefusal, SvgTable, SvgWarning, MAX_SVG_DOCUMENT};
pub use symbolic::{substitute_glyph, SymbolRoute};
pub use type1::{Blend, Instance, InstanceRefusal, Type1};
pub use type1_subset::{subset_type1, Type1Refusal, Type1Subset};
pub use type1_to_cff::{type1_to_cff, Type1Cff, Type1CffRefusal};
pub use type42::{Type42, Type42Refusal};
pub use unite::{Part, Union, UnionRefusal};
pub use woff::{packaging, Packaging, WoffError};

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tinker_pdf_filters::GzipError;

    use super::*;

    /// So that `?` hands each on as it does any other error, and each says what it is.
    #[test]
    fn what_a_call_refuses_with_is_a_std_error() {
        let all: [Box<dyn std::error::Error + Send + Sync>; 12] = [
            CbdtRefusal::BitDepth(8).into(),
            SbixRefusal::GraphicType(*b"mask").into(),
            SvgRefusal::TooLarge.into(),
            Type1Refusal::LenIv.into(),
            Type1CffRefusal::MultipleMaster.into(),
            Type42Refusal::Sfnts.into(),
            type1::InstanceRefusal::NoDesign.into(),
            UnionRefusal::Code.into(),
            ExtendRefusal::Format.into(),
            WoffError::Truncated.into(),
            hint::Unhinted::NoProfile.into(),
            hint::Error::StackOverflow.into(),
        ];
        for error in &all {
            assert!(error.to_string().contains(' '), "{error:?}");
        }
        let within = SvgRefusal::Gzip(GzipError::NotGzip);
        assert!(within.source().is_some_and(|gzip| gzip.is::<GzipError>()));
    }
}

//! Barcode symbologies: data in, modules out.
//!
//! Feature documentation: `docs/design/barcodes.md`.
//!
//! **A leaf** (ruling 8): it takes a caller's data and plain options and
//! returns the modules of a symbol, the clear space around them and the text
//! printed with them, and knows nothing of pages, paths or files. It holds no
//! floating point, so a symbol is the same symbol on every target (ruling 9),
//! no `unsafe` and no third-party crate.
//!
//! Every symbology is held to the worked examples of its own specification,
//! transcribed into the tests beside its encoder.

#![forbid(unsafe_code)]

pub mod postal;
pub mod reed_solomon;
mod symbol;

use std::fmt;

pub use symbol::{Bar, ClearSpace, FourStateBars, Modules, Place, Rectangle, Symbol, Text};

/// Why data makes no symbol: the rule of its symbology it breaks.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::BarcodeError;
///
/// let why = |tracking: &str| intelligent_mail(tracking, "").err();
/// let (field, takes) = ("tracking code", "20 digits");
/// assert_eq!(why("0123"), Some(BarcodeError::Length { field, characters: 4, takes }));
/// let (position, character) = (19, 'x');
/// let refused = BarcodeError::Character { field, position, character };
/// assert_eq!(why("0123456709498765432x"), Some(refused));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BarcodeError {
    /// A character its field cannot hold there, `position` characters in.
    ///
    /// Remedy: leave the character out, or use a symbology that has it: QR and
    /// Data Matrix hold any byte.
    Character {
        field: &'static str,
        position: usize,
        character: char,
    },
    /// A field of a length it does not take.
    ///
    /// Remedy: give the field as many characters as its symbology takes.
    Length {
        field: &'static str,
        characters: usize,
        takes: &'static str,
    },
    /// A field that comes to more bars than the format has for it.
    ///
    /// Remedy: shorten the data, or use a symbology that holds more.
    TooLong {
        field: &'static str,
        bars: usize,
        holds: usize,
    },
    /// Words the error-correction code refused.
    Code(reed_solomon::CodeError),
}

impl fmt::Display for BarcodeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BarcodeError::Character {
                field,
                position,
                character,
            } => write!(
                out,
                "the {field} cannot hold {character:?} as its character {}",
                position + 1
            ),
            BarcodeError::Length {
                field,
                characters,
                takes,
            } => write!(
                out,
                "the {field} has {characters} digits, and takes {takes}"
            ),
            BarcodeError::TooLong { field, bars, holds } => {
                write!(
                    out,
                    "the {field} comes to {bars} bars, and the format holds {holds}"
                )
            }
            BarcodeError::Code(error) => write!(out, "the error correction refused {error}"),
        }
    }
}

impl std::error::Error for BarcodeError {}

impl From<reed_solomon::CodeError> for BarcodeError {
    fn from(error: reed_solomon::CodeError) -> BarcodeError {
        BarcodeError::Code(error)
    }
}

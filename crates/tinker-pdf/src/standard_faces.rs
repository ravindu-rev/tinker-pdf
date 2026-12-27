//! The text faces of the standard 14 (9.6.2.2), and how wide each sets a character: what a book
//! is set in where it brings no face of its own, and what a text is read in on a page that has
//! no face at hand to draw it.

use tinker_pdf_font::base14::Standard14;
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};
use tinker_pdf_unicode::unicode::is_east_asian;

/// Which of the three generic families a run resolved to.
///
/// `cursive` and `fantasy` are `css-fonts-4` generic families this build has
/// no face for, and they resolve to `serif` — **which is what a reading system
/// with no such face does**, and is the one place here where a value is mapped
/// onto a neighbour. It is recorded rather than silent: the resolution is a
/// property of having only the standard 14, and a book that embeds a face
/// under a family name it also lists gets that face instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Generic {
    /// `serif`, and the initial value.
    Serif,
    /// `sans-serif`.
    SansSerif,
    /// `monospace`.
    Monospace,
}

/// One of the twelve text faces of the standard 14.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Face {
    /// The generic family.
    pub generic: Generic,
    /// `font-weight` at or above 600, which is `css-fonts-4` §2.2's own
    /// threshold for a face that has only two weights.
    pub bold: bool,
    /// `font-style` other than `normal`. Times has an italic and Helvetica an
    /// oblique, and `css-fonts-4` §5.2 makes either an acceptable match for
    /// the other.
    pub italic: bool,
}

impl Face {
    /// The `/BaseFont` name, from Annex D.1's table.
    #[must_use]
    pub fn base_font(self) -> &'static [u8] {
        match (self.generic, self.bold, self.italic) {
            (Generic::Serif, false, false) => b"Times-Roman",
            (Generic::Serif, false, true) => b"Times-Italic",
            (Generic::Serif, true, false) => b"Times-Bold",
            (Generic::Serif, true, true) => b"Times-BoldItalic",
            (Generic::SansSerif, false, false) => b"Helvetica",
            (Generic::SansSerif, false, true) => b"Helvetica-Oblique",
            (Generic::SansSerif, true, false) => b"Helvetica-Bold",
            (Generic::SansSerif, true, true) => b"Helvetica-BoldOblique",
            (Generic::Monospace, false, false) => b"Courier",
            (Generic::Monospace, false, true) => b"Courier-Oblique",
            (Generic::Monospace, true, false) => b"Courier-Bold",
            (Generic::Monospace, true, true) => b"Courier-BoldOblique",
        }
    }

    /// The face whose **advances** this one shares.
    ///
    /// Helvetica and Helvetica-Oblique publish the same widths and so do the
    /// four Couriers, which is why [`Standard14`] has nine variants for twelve
    /// faces rather than twelve.
    #[must_use]
    pub fn standard(self) -> Standard14 {
        match (self.generic, self.bold, self.italic) {
            (Generic::Serif, false, false) => Standard14::TimesRoman,
            (Generic::Serif, false, true) => Standard14::TimesItalic,
            (Generic::Serif, true, false) => Standard14::TimesBold,
            (Generic::Serif, true, true) => Standard14::TimesBoldItalic,
            (Generic::SansSerif, false, _) => Standard14::Helvetica,
            (Generic::SansSerif, true, _) => Standard14::HelveticaBold,
            (Generic::Monospace, _, _) => Standard14::Courier,
        }
    }
}

/// How wide `face` sets `ch` where no stand-in of it draws the character, in thousandths of an
/// em. The one number for both ends of a book: it is measured with it, and the `/Widths` of the
/// font for the characters outside its face's encoding are written from it, so the pen that
/// layout moved and the pen a reader moves agree.
///
/// - **A nonspacing mark (`Bidi_Class` `NSM`) is zero.** It has no advance of its own, and the
///   standard 14 have no glyph for one to say otherwise; [`Standard14::advance`] answers with a
///   space's width for any character its table lacks, and a Hebrew point measured that way would
///   be a glyph as wide as a letter, drawn after its letter and read with the one that follows.
///   Zero, it is drawn on its letter. The class is the one that a reader pairs a mark with its
///   letter by (ruling 14), and it comes first: a combining kana voiced sound mark is `W` to UAX
///   #11 and a mark all the same.
/// - **An East Asian character is one em**, in every face that has one, and the standard 14 have
///   none at all, so the number cannot come from `Standard14`, which would set a Japanese line
///   at a third of its width. UAX #11's own classification is what decides.
/// - **Anything else is `Standard14`'s**: Adobe's published advance, or its base letter's, or a
///   space's.
///
/// Not [`Standard14::advance`] itself, which a PDF *read* without `/Widths` also asks: a leaf
/// crate has no `Bidi_Class` table, and whether a document that names a standard face and maps a
/// code to a mark meant it to advance is that document's to say.
pub(crate) fn standard_width(face: Face, ch: char) -> f64 {
    if bidi_class(ch) == BidiClass::NSM {
        return 0.0;
    }
    if is_east_asian(ch) {
        return 1000.0;
    }
    f64::from(face.standard().advance(ch).0)
}

/// A `/BaseFont` name for an embedded face, from the family the book declared.
///
/// Reduced to the characters a PDF name may hold without escaping, because a
/// family name is an author's string and may contain a space, a `#` or a
/// parenthesis. An empty result becomes `Embedded`, so a face declared under a
/// family of punctuation still gets a name rather than an empty one.
pub(crate) fn base_font_name(family: &str) -> Vec<u8> {
    let cleaned: String = family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if cleaned.is_empty() {
        b"Embedded".to_vec()
    } else {
        cleaned.into_bytes()
    }
}

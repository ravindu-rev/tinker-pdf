//! Metrics for the 14 standard fonts (9.6.2.2, Annex D.5).
//!
//! A simple font may omit `/Widths` entirely when it names one of these, and
//! plenty do, so the numbers have to live somewhere. They are Adobe's
//! published AFM advance widths in 1/1000 em (`THIRDPARTY.md` records the
//! files).
//!
//! **A text face is measured by character**, every one its AFM file lists a
//! glyph for: the printable ASCII range in a table a face, and the rest, the
//! accented letters and the punctuation among them, in [`LATIN`]. An accented
//! letter the files do not list is approximated by its base letter, and any
//! other character by the space; an approximation is reported, never silent:
//! see [`Standard14::advance`]'s flag.
//!
//! **Symbol and ZapfDingbats are measured by glyph name**, every name their
//! AFM files list ([`Standard14::advance_of_name`]): their codes name glyphs
//! no text encoding knows (Annex D.5 and D.6), so a code is measured by the
//! name the document or the font's built-in encoding gives it
//! (`docs/design/symbol-faces.md`).

use crate::encoding::{glyph_name_to_char, is_standard_latin, BuiltInEncoding};

mod ink;

pub use ink::StandardGlyph;

/// Which of the standard faces a font resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standard14 {
    /// Helvetica, and its oblique, which share advances.
    Helvetica,
    /// Helvetica-Bold and Helvetica-BoldOblique.
    HelveticaBold,
    /// Times-Roman.
    TimesRoman,
    /// Times-Bold.
    TimesBold,
    /// Times-Italic.
    TimesItalic,
    /// Times-BoldItalic.
    TimesBoldItalic,
    /// Any Courier, all of which are monospaced at 600.
    Courier,
    /// Symbol.
    Symbol,
    /// ZapfDingbats.
    ZapfDingbats,
}

/// Advances for codes 32..=126, in 1/1000 em.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, //
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, //
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, //
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, //
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, //
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, //
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, //
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, //
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, //
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, //
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];

const TIMES_ROMAN: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, //
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, //
    921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, //
    556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, //
    333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, //
    500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

const TIMES_BOLD: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, //
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, //
    930, 722, 667, 722, 722, 667, 611, 778, 778, 389, 500, 778, 667, 944, 722, 778, //
    611, 778, 722, 556, 667, 722, 722, 1000, 722, 722, 667, 333, 278, 333, 581, 500, //
    333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556, 278, 833, 556, 500, //
    556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];

const TIMES_ITALIC: [u16; 95] = [
    250, 333, 420, 500, 500, 833, 778, 214, 333, 333, 500, 675, 250, 333, 250, 278, //
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 675, 675, 675, 500, //
    920, 611, 611, 667, 722, 611, 611, 722, 722, 333, 444, 667, 556, 833, 667, 722, //
    611, 722, 611, 500, 556, 722, 611, 833, 611, 556, 556, 389, 278, 389, 422, 500, //
    333, 500, 500, 444, 500, 444, 278, 500, 500, 278, 278, 444, 278, 722, 500, 500, //
    500, 500, 389, 389, 278, 500, 444, 667, 444, 444, 389, 400, 275, 400, 541,
];

const TIMES_BOLD_ITALIC: [u16; 95] = [
    250, 389, 555, 500, 500, 833, 778, 278, 333, 333, 500, 570, 250, 333, 250, 278, //
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, //
    832, 667, 667, 667, 722, 667, 667, 722, 778, 389, 500, 667, 611, 889, 722, 722, //
    611, 722, 667, 556, 611, 722, 667, 889, 667, 611, 611, 333, 278, 333, 570, 500, //
    333, 500, 500, 444, 500, 444, 333, 500, 556, 278, 278, 500, 278, 778, 556, 500, //
    500, 500, 389, 389, 278, 556, 444, 667, 500, 444, 389, 348, 220, 348, 570,
];

/// The six proportional text faces' advances for every character past ASCII
/// their AFM files list a glyph for, in 1/1000 em, sorted by character: in
/// Helvetica, Helvetica-Bold, Times-Roman, Times-Bold, Times-Italic and
/// Times-BoldItalic. `commaaccent` alone of those glyphs is no character.
const LATIN: [(char, [u16; 6]); 219] = [
    ('¡', [333, 333, 333, 333, 389, 389]),
    ('¢', [556, 556, 500, 500, 500, 500]),
    ('£', [556, 556, 500, 500, 500, 500]),
    ('¤', [556, 556, 500, 500, 500, 500]),
    ('¥', [556, 556, 500, 500, 500, 500]),
    ('¦', [260, 280, 200, 220, 275, 220]),
    ('§', [556, 556, 500, 500, 500, 500]),
    ('¨', [333, 333, 333, 333, 333, 333]),
    ('©', [737, 737, 760, 747, 760, 747]),
    ('ª', [370, 370, 276, 300, 276, 266]),
    ('«', [556, 556, 500, 500, 500, 500]),
    ('¬', [584, 584, 564, 570, 675, 606]),
    ('®', [737, 737, 760, 747, 760, 747]),
    ('¯', [333, 333, 333, 333, 333, 333]),
    ('°', [400, 400, 400, 400, 400, 400]),
    ('±', [584, 584, 564, 570, 675, 570]),
    ('²', [333, 333, 300, 300, 300, 300]),
    ('³', [333, 333, 300, 300, 300, 300]),
    ('´', [333, 333, 333, 333, 333, 333]),
    ('µ', [556, 611, 500, 556, 500, 576]),
    ('¶', [537, 556, 453, 540, 523, 500]),
    ('·', [278, 278, 250, 250, 250, 250]),
    ('¸', [333, 333, 333, 333, 333, 333]),
    ('¹', [333, 333, 300, 300, 300, 300]),
    ('º', [365, 365, 310, 330, 310, 300]),
    ('»', [556, 556, 500, 500, 500, 500]),
    ('¼', [834, 834, 750, 750, 750, 750]),
    ('½', [834, 834, 750, 750, 750, 750]),
    ('¾', [834, 834, 750, 750, 750, 750]),
    ('¿', [611, 611, 444, 500, 500, 500]),
    ('À', [667, 722, 722, 722, 611, 667]),
    ('Á', [667, 722, 722, 722, 611, 667]),
    ('Â', [667, 722, 722, 722, 611, 667]),
    ('Ã', [667, 722, 722, 722, 611, 667]),
    ('Ä', [667, 722, 722, 722, 611, 667]),
    ('Å', [667, 722, 722, 722, 611, 667]),
    ('Æ', [1000, 1000, 889, 1000, 889, 944]),
    ('Ç', [722, 722, 667, 722, 667, 667]),
    ('È', [667, 667, 611, 667, 611, 667]),
    ('É', [667, 667, 611, 667, 611, 667]),
    ('Ê', [667, 667, 611, 667, 611, 667]),
    ('Ë', [667, 667, 611, 667, 611, 667]),
    ('Ì', [278, 278, 333, 389, 333, 389]),
    ('Í', [278, 278, 333, 389, 333, 389]),
    ('Î', [278, 278, 333, 389, 333, 389]),
    ('Ï', [278, 278, 333, 389, 333, 389]),
    ('Ð', [722, 722, 722, 722, 722, 722]),
    ('Ñ', [722, 722, 722, 722, 667, 722]),
    ('Ò', [778, 778, 722, 778, 722, 722]),
    ('Ó', [778, 778, 722, 778, 722, 722]),
    ('Ô', [778, 778, 722, 778, 722, 722]),
    ('Õ', [778, 778, 722, 778, 722, 722]),
    ('Ö', [778, 778, 722, 778, 722, 722]),
    ('×', [584, 584, 564, 570, 675, 570]),
    ('Ø', [778, 778, 722, 778, 722, 722]),
    ('Ù', [722, 722, 722, 722, 722, 722]),
    ('Ú', [722, 722, 722, 722, 722, 722]),
    ('Û', [722, 722, 722, 722, 722, 722]),
    ('Ü', [722, 722, 722, 722, 722, 722]),
    ('Ý', [667, 667, 722, 722, 556, 611]),
    ('Þ', [667, 667, 556, 611, 611, 611]),
    ('ß', [611, 611, 500, 556, 500, 500]),
    ('à', [556, 556, 444, 500, 500, 500]),
    ('á', [556, 556, 444, 500, 500, 500]),
    ('â', [556, 556, 444, 500, 500, 500]),
    ('ã', [556, 556, 444, 500, 500, 500]),
    ('ä', [556, 556, 444, 500, 500, 500]),
    ('å', [556, 556, 444, 500, 500, 500]),
    ('æ', [889, 889, 667, 722, 667, 722]),
    ('ç', [500, 556, 444, 444, 444, 444]),
    ('è', [556, 556, 444, 444, 444, 444]),
    ('é', [556, 556, 444, 444, 444, 444]),
    ('ê', [556, 556, 444, 444, 444, 444]),
    ('ë', [556, 556, 444, 444, 444, 444]),
    ('ì', [278, 278, 278, 278, 278, 278]),
    ('í', [278, 278, 278, 278, 278, 278]),
    ('î', [278, 278, 278, 278, 278, 278]),
    ('ï', [278, 278, 278, 278, 278, 278]),
    ('ð', [556, 611, 500, 500, 500, 500]),
    ('ñ', [556, 611, 500, 556, 500, 556]),
    ('ò', [556, 611, 500, 500, 500, 500]),
    ('ó', [556, 611, 500, 500, 500, 500]),
    ('ô', [556, 611, 500, 500, 500, 500]),
    ('õ', [556, 611, 500, 500, 500, 500]),
    ('ö', [556, 611, 500, 500, 500, 500]),
    ('÷', [584, 584, 564, 570, 675, 570]),
    ('ø', [611, 611, 500, 500, 500, 500]),
    ('ù', [556, 611, 500, 556, 500, 556]),
    ('ú', [556, 611, 500, 556, 500, 556]),
    ('û', [556, 611, 500, 556, 500, 556]),
    ('ü', [556, 611, 500, 556, 500, 556]),
    ('ý', [500, 556, 500, 500, 444, 444]),
    ('þ', [556, 611, 500, 556, 500, 500]),
    ('ÿ', [500, 556, 500, 500, 444, 444]),
    ('Ā', [667, 722, 722, 722, 611, 667]),
    ('ā', [556, 556, 444, 500, 500, 500]),
    ('Ă', [667, 722, 722, 722, 611, 667]),
    ('ă', [556, 556, 444, 500, 500, 500]),
    ('Ą', [667, 722, 722, 722, 611, 667]),
    ('ą', [556, 556, 444, 500, 500, 500]),
    ('Ć', [722, 722, 667, 722, 667, 667]),
    ('ć', [500, 556, 444, 444, 444, 444]),
    ('Č', [722, 722, 667, 722, 667, 667]),
    ('č', [500, 556, 444, 444, 444, 444]),
    ('Ď', [722, 722, 722, 722, 722, 722]),
    ('ď', [643, 743, 588, 672, 544, 608]),
    ('Đ', [722, 722, 722, 722, 722, 722]),
    ('đ', [556, 611, 500, 556, 500, 500]),
    ('Ē', [667, 667, 611, 667, 611, 667]),
    ('ē', [556, 556, 444, 444, 444, 444]),
    ('Ė', [667, 667, 611, 667, 611, 667]),
    ('ė', [556, 556, 444, 444, 444, 444]),
    ('Ę', [667, 667, 611, 667, 611, 667]),
    ('ę', [556, 556, 444, 444, 444, 444]),
    ('Ě', [667, 667, 611, 667, 611, 667]),
    ('ě', [556, 556, 444, 444, 444, 444]),
    ('Ğ', [778, 778, 722, 778, 722, 722]),
    ('ğ', [556, 611, 500, 500, 500, 500]),
    ('Ģ', [778, 778, 722, 778, 722, 722]),
    ('ģ', [556, 611, 500, 500, 500, 500]),
    ('Ī', [278, 278, 333, 389, 333, 389]),
    ('ī', [278, 278, 278, 278, 278, 278]),
    ('Į', [278, 278, 333, 389, 333, 389]),
    ('į', [222, 278, 278, 278, 278, 278]),
    ('İ', [278, 278, 333, 389, 333, 389]),
    ('ı', [278, 278, 278, 278, 278, 278]),
    ('Ķ', [667, 722, 722, 778, 667, 667]),
    ('ķ', [500, 556, 500, 556, 444, 500]),
    ('Ĺ', [556, 611, 611, 667, 556, 611]),
    ('ĺ', [222, 278, 278, 278, 278, 278]),
    ('Ļ', [556, 611, 611, 667, 556, 611]),
    ('ļ', [222, 278, 278, 278, 278, 278]),
    ('Ľ', [556, 611, 611, 667, 611, 611]),
    ('ľ', [299, 400, 344, 394, 300, 382]),
    ('Ł', [556, 611, 611, 667, 556, 611]),
    ('ł', [222, 278, 278, 278, 278, 278]),
    ('Ń', [722, 722, 722, 722, 667, 722]),
    ('ń', [556, 611, 500, 556, 500, 556]),
    ('Ņ', [722, 722, 722, 722, 667, 722]),
    ('ņ', [556, 611, 500, 556, 500, 556]),
    ('Ň', [722, 722, 722, 722, 667, 722]),
    ('ň', [556, 611, 500, 556, 500, 556]),
    ('Ō', [778, 778, 722, 778, 722, 722]),
    ('ō', [556, 611, 500, 500, 500, 500]),
    ('Ő', [778, 778, 722, 778, 722, 722]),
    ('ő', [556, 611, 500, 500, 500, 500]),
    ('Œ', [1000, 1000, 889, 1000, 944, 944]),
    ('œ', [944, 944, 722, 722, 667, 722]),
    ('Ŕ', [722, 722, 667, 722, 611, 667]),
    ('ŕ', [333, 389, 333, 444, 389, 389]),
    ('Ŗ', [722, 722, 667, 722, 611, 667]),
    ('ŗ', [333, 389, 333, 444, 389, 389]),
    ('Ř', [722, 722, 667, 722, 611, 667]),
    ('ř', [333, 389, 333, 444, 389, 389]),
    ('Ś', [667, 667, 556, 556, 500, 556]),
    ('ś', [500, 556, 389, 389, 389, 389]),
    ('Ş', [667, 667, 556, 556, 500, 556]),
    ('ş', [500, 556, 389, 389, 389, 389]),
    ('Š', [667, 667, 556, 556, 500, 556]),
    ('š', [500, 556, 389, 389, 389, 389]),
    ('Ţ', [611, 611, 611, 667, 556, 611]),
    ('ţ', [278, 333, 278, 333, 278, 278]),
    ('Ť', [611, 611, 611, 667, 556, 611]),
    ('ť', [317, 389, 326, 416, 300, 366]),
    ('Ū', [722, 722, 722, 722, 722, 722]),
    ('ū', [556, 611, 500, 556, 500, 556]),
    ('Ů', [722, 722, 722, 722, 722, 722]),
    ('ů', [556, 611, 500, 556, 500, 556]),
    ('Ű', [722, 722, 722, 722, 722, 722]),
    ('ű', [556, 611, 500, 556, 500, 556]),
    ('Ų', [722, 722, 722, 722, 722, 722]),
    ('ų', [556, 611, 500, 556, 500, 556]),
    ('Ÿ', [667, 667, 722, 722, 556, 611]),
    ('Ź', [611, 611, 611, 667, 556, 611]),
    ('ź', [500, 500, 444, 444, 389, 389]),
    ('Ż', [611, 611, 611, 667, 556, 611]),
    ('ż', [500, 500, 444, 444, 389, 389]),
    ('Ž', [611, 611, 611, 667, 556, 611]),
    ('ž', [500, 500, 444, 444, 389, 389]),
    ('ƒ', [556, 556, 500, 500, 500, 500]),
    ('Ș', [667, 667, 556, 556, 500, 556]),
    ('ș', [500, 556, 389, 389, 389, 389]),
    ('ˆ', [333, 333, 333, 333, 333, 333]),
    ('ˇ', [333, 333, 333, 333, 333, 333]),
    ('˘', [333, 333, 333, 333, 333, 333]),
    ('˙', [333, 333, 333, 333, 333, 333]),
    ('˚', [333, 333, 333, 333, 333, 333]),
    ('˛', [333, 333, 333, 333, 333, 333]),
    ('˜', [333, 333, 333, 333, 333, 333]),
    ('˝', [333, 333, 333, 333, 333, 333]),
    ('–', [556, 556, 500, 500, 500, 500]),
    ('—', [1000, 1000, 1000, 1000, 889, 1000]),
    ('‘', [222, 278, 333, 333, 333, 333]),
    ('’', [222, 278, 333, 333, 333, 333]),
    ('‚', [222, 278, 333, 333, 333, 333]),
    ('“', [333, 500, 444, 500, 556, 500]),
    ('”', [333, 500, 444, 500, 556, 500]),
    ('„', [333, 500, 444, 500, 556, 500]),
    ('†', [556, 556, 500, 500, 500, 500]),
    ('‡', [556, 556, 500, 500, 500, 500]),
    ('•', [350, 350, 350, 350, 350, 350]),
    ('…', [1000, 1000, 1000, 1000, 889, 1000]),
    ('‰', [1000, 1000, 1000, 1000, 1000, 1000]),
    ('‹', [333, 333, 333, 333, 333, 333]),
    ('›', [333, 333, 333, 333, 333, 333]),
    ('⁄', [167, 167, 167, 167, 167, 167]),
    ('€', [556, 556, 500, 500, 500, 500]),
    ('™', [1000, 1000, 980, 1000, 980, 1000]),
    ('∂', [476, 494, 476, 494, 476, 494]),
    ('∆', [612, 612, 612, 612, 612, 612]),
    ('∑', [600, 600, 600, 600, 600, 600]),
    ('−', [584, 584, 564, 570, 675, 606]),
    ('√', [453, 549, 453, 549, 453, 549]),
    ('≠', [549, 549, 549, 549, 549, 549]),
    ('≤', [549, 549, 549, 549, 549, 549]),
    ('≥', [549, 549, 549, 549, 549, 549]),
    ('◊', [471, 494, 471, 494, 471, 494]),
    ('ﬁ', [500, 611, 556, 556, 500, 556]),
    ('ﬂ', [500, 611, 556, 556, 500, 556]),
];

/// Symbol's advances by glyph name, in 1/1000 em, sorted by name: Adobe's
/// published `Symbol.afm`, every name it lists — Table D.5's 189 and `apple`,
/// which no code encodes. `THIRDPARTY.md` records the file.
const SYMBOL_ADVANCES: [(&str, u16); 190] = [
    ("Alpha", 722),
    ("Beta", 667),
    ("Chi", 722),
    ("Delta", 612),
    ("Epsilon", 611),
    ("Eta", 722),
    ("Euro", 750),
    ("Gamma", 603),
    ("Ifraktur", 686),
    ("Iota", 333),
    ("Kappa", 722),
    ("Lambda", 686),
    ("Mu", 889),
    ("Nu", 722),
    ("Omega", 768),
    ("Omicron", 722),
    ("Phi", 763),
    ("Pi", 768),
    ("Psi", 795),
    ("Rfraktur", 795),
    ("Rho", 556),
    ("Sigma", 592),
    ("Tau", 611),
    ("Theta", 741),
    ("Upsilon", 690),
    ("Upsilon1", 620),
    ("Xi", 645),
    ("Zeta", 611),
    ("aleph", 823),
    ("alpha", 631),
    ("ampersand", 778),
    ("angle", 768),
    ("angleleft", 329),
    ("angleright", 329),
    ("apple", 790),
    ("approxequal", 549),
    ("arrowboth", 1042),
    ("arrowdblboth", 1042),
    ("arrowdbldown", 603),
    ("arrowdblleft", 987),
    ("arrowdblright", 987),
    ("arrowdblup", 603),
    ("arrowdown", 603),
    ("arrowhorizex", 1000),
    ("arrowleft", 987),
    ("arrowright", 987),
    ("arrowup", 603),
    ("arrowvertex", 603),
    ("asteriskmath", 500),
    ("bar", 200),
    ("beta", 549),
    ("braceex", 494),
    ("braceleft", 480),
    ("braceleftbt", 494),
    ("braceleftmid", 494),
    ("bracelefttp", 494),
    ("braceright", 480),
    ("bracerightbt", 494),
    ("bracerightmid", 494),
    ("bracerighttp", 494),
    ("bracketleft", 333),
    ("bracketleftbt", 384),
    ("bracketleftex", 384),
    ("bracketlefttp", 384),
    ("bracketright", 333),
    ("bracketrightbt", 384),
    ("bracketrightex", 384),
    ("bracketrighttp", 384),
    ("bullet", 460),
    ("carriagereturn", 658),
    ("chi", 549),
    ("circlemultiply", 768),
    ("circleplus", 768),
    ("club", 753),
    ("colon", 278),
    ("comma", 250),
    ("congruent", 549),
    ("copyrightsans", 790),
    ("copyrightserif", 790),
    ("degree", 400),
    ("delta", 494),
    ("diamond", 753),
    ("divide", 549),
    ("dotmath", 250),
    ("eight", 500),
    ("element", 713),
    ("ellipsis", 1000),
    ("emptyset", 823),
    ("epsilon", 439),
    ("equal", 549),
    ("equivalence", 549),
    ("eta", 603),
    ("exclam", 333),
    ("existential", 549),
    ("five", 500),
    ("florin", 500),
    ("four", 500),
    ("fraction", 167),
    ("gamma", 411),
    ("gradient", 713),
    ("greater", 549),
    ("greaterequal", 549),
    ("heart", 753),
    ("infinity", 713),
    ("integral", 274),
    ("integralbt", 686),
    ("integralex", 686),
    ("integraltp", 686),
    ("intersection", 768),
    ("iota", 329),
    ("kappa", 549),
    ("lambda", 549),
    ("less", 549),
    ("lessequal", 549),
    ("logicaland", 603),
    ("logicalnot", 713),
    ("logicalor", 603),
    ("lozenge", 494),
    ("minus", 549),
    ("minute", 247),
    ("mu", 576),
    ("multiply", 549),
    ("nine", 500),
    ("notelement", 713),
    ("notequal", 549),
    ("notsubset", 713),
    ("nu", 521),
    ("numbersign", 500),
    ("omega", 686),
    ("omega1", 713),
    ("omicron", 549),
    ("one", 500),
    ("parenleft", 333),
    ("parenleftbt", 384),
    ("parenleftex", 384),
    ("parenlefttp", 384),
    ("parenright", 333),
    ("parenrightbt", 384),
    ("parenrightex", 384),
    ("parenrighttp", 384),
    ("partialdiff", 494),
    ("percent", 833),
    ("period", 250),
    ("perpendicular", 658),
    ("phi", 521),
    ("phi1", 603),
    ("pi", 549),
    ("plus", 549),
    ("plusminus", 549),
    ("product", 823),
    ("propersubset", 713),
    ("propersuperset", 713),
    ("proportional", 713),
    ("psi", 686),
    ("question", 444),
    ("radical", 549),
    ("radicalex", 500),
    ("reflexsubset", 713),
    ("reflexsuperset", 713),
    ("registersans", 790),
    ("registerserif", 790),
    ("rho", 549),
    ("second", 411),
    ("semicolon", 278),
    ("seven", 500),
    ("sigma", 603),
    ("sigma1", 439),
    ("similar", 549),
    ("six", 500),
    ("slash", 278),
    ("space", 250),
    ("spade", 753),
    ("suchthat", 439),
    ("summation", 713),
    ("tau", 439),
    ("therefore", 863),
    ("theta", 521),
    ("theta1", 631),
    ("three", 500),
    ("trademarksans", 786),
    ("trademarkserif", 890),
    ("two", 500),
    ("underscore", 500),
    ("union", 768),
    ("universal", 713),
    ("upsilon", 576),
    ("weierstrass", 987),
    ("xi", 493),
    ("zero", 500),
    ("zeta", 494),
];

/// ZapfDingbats' advances by glyph name, in 1/1000 em, sorted by name:
/// Adobe's published `ZapfDingbats.afm`, every name it lists — Table D.6's
/// 188 and the fourteen it encodes at 128 to 141, which the table does not.
const DINGBATS_ADVANCES: [(&str, u16); 202] = [
    ("a1", 974),
    ("a10", 692),
    ("a100", 668),
    ("a101", 732),
    ("a102", 544),
    ("a103", 544),
    ("a104", 910),
    ("a105", 911),
    ("a106", 667),
    ("a107", 760),
    ("a108", 760),
    ("a109", 626),
    ("a11", 960),
    ("a110", 694),
    ("a111", 595),
    ("a112", 776),
    ("a117", 690),
    ("a118", 791),
    ("a119", 790),
    ("a12", 939),
    ("a120", 788),
    ("a121", 788),
    ("a122", 788),
    ("a123", 788),
    ("a124", 788),
    ("a125", 788),
    ("a126", 788),
    ("a127", 788),
    ("a128", 788),
    ("a129", 788),
    ("a13", 549),
    ("a130", 788),
    ("a131", 788),
    ("a132", 788),
    ("a133", 788),
    ("a134", 788),
    ("a135", 788),
    ("a136", 788),
    ("a137", 788),
    ("a138", 788),
    ("a139", 788),
    ("a14", 855),
    ("a140", 788),
    ("a141", 788),
    ("a142", 788),
    ("a143", 788),
    ("a144", 788),
    ("a145", 788),
    ("a146", 788),
    ("a147", 788),
    ("a148", 788),
    ("a149", 788),
    ("a15", 911),
    ("a150", 788),
    ("a151", 788),
    ("a152", 788),
    ("a153", 788),
    ("a154", 788),
    ("a155", 788),
    ("a156", 788),
    ("a157", 788),
    ("a158", 788),
    ("a159", 788),
    ("a16", 933),
    ("a160", 894),
    ("a161", 838),
    ("a162", 924),
    ("a163", 1016),
    ("a164", 458),
    ("a165", 924),
    ("a166", 918),
    ("a167", 927),
    ("a168", 928),
    ("a169", 928),
    ("a17", 945),
    ("a170", 834),
    ("a171", 873),
    ("a172", 828),
    ("a173", 924),
    ("a174", 917),
    ("a175", 930),
    ("a176", 931),
    ("a177", 463),
    ("a178", 883),
    ("a179", 836),
    ("a18", 974),
    ("a180", 867),
    ("a181", 696),
    ("a182", 874),
    ("a183", 760),
    ("a184", 946),
    ("a185", 865),
    ("a186", 967),
    ("a187", 831),
    ("a188", 873),
    ("a189", 927),
    ("a19", 755),
    ("a190", 970),
    ("a191", 918),
    ("a192", 748),
    ("a193", 836),
    ("a194", 771),
    ("a195", 888),
    ("a196", 748),
    ("a197", 771),
    ("a198", 888),
    ("a199", 867),
    ("a2", 961),
    ("a20", 846),
    ("a200", 696),
    ("a201", 874),
    ("a202", 974),
    ("a203", 762),
    ("a204", 759),
    ("a205", 509),
    ("a206", 410),
    ("a21", 762),
    ("a22", 761),
    ("a23", 571),
    ("a24", 677),
    ("a25", 763),
    ("a26", 760),
    ("a27", 759),
    ("a28", 754),
    ("a29", 786),
    ("a3", 980),
    ("a30", 788),
    ("a31", 788),
    ("a32", 790),
    ("a33", 793),
    ("a34", 794),
    ("a35", 816),
    ("a36", 823),
    ("a37", 789),
    ("a38", 841),
    ("a39", 823),
    ("a4", 719),
    ("a40", 833),
    ("a41", 816),
    ("a42", 831),
    ("a43", 923),
    ("a44", 744),
    ("a45", 723),
    ("a46", 749),
    ("a47", 790),
    ("a48", 792),
    ("a49", 695),
    ("a5", 789),
    ("a50", 776),
    ("a51", 768),
    ("a52", 792),
    ("a53", 759),
    ("a54", 707),
    ("a55", 708),
    ("a56", 682),
    ("a57", 701),
    ("a58", 826),
    ("a59", 815),
    ("a6", 494),
    ("a60", 789),
    ("a61", 789),
    ("a62", 707),
    ("a63", 687),
    ("a64", 696),
    ("a65", 689),
    ("a66", 786),
    ("a67", 787),
    ("a68", 713),
    ("a69", 791),
    ("a7", 552),
    ("a70", 785),
    ("a71", 791),
    ("a72", 873),
    ("a73", 761),
    ("a74", 762),
    ("a75", 759),
    ("a76", 892),
    ("a77", 892),
    ("a78", 788),
    ("a79", 784),
    ("a8", 537),
    ("a81", 438),
    ("a82", 138),
    ("a83", 277),
    ("a84", 415),
    ("a85", 509),
    ("a86", 410),
    ("a87", 234),
    ("a88", 234),
    ("a89", 390),
    ("a9", 577),
    ("a90", 390),
    ("a91", 276),
    ("a92", 276),
    ("a93", 317),
    ("a94", 317),
    ("a95", 334),
    ("a96", 334),
    ("a97", 392),
    ("a98", 392),
    ("a99", 668),
    ("space", 278),
];

/// The advance every Courier glyph has: it is a monospaced face.
const COURIER_ADVANCE: u16 = 600;

/// What a Symbol or ZapfDingbats glyph the metrics do not name is laid out
/// with, reported as inexact, and what a character of either is measured with:
/// their glyphs are measured by name, and a character names none of them.
const SYMBOLIC_DEFAULT: u16 = 600;

impl Standard14 {
    /// Matches a `/BaseFont` name, including the common aliases documents use.
    ///
    /// Subset prefixes (`ABCDEF+Helvetica`) are stripped, style words are read
    /// from whatever separator the producer chose, and the substitutions every
    /// viewer makes — Arial for Helvetica, TimesNewRoman for Times — are
    /// applied, because a document naming Arial with no `/Widths` still has to
    /// lay out.
    #[must_use]
    pub fn from_base_font(name: &str) -> Option<Standard14> {
        // 9.6.4: a subset name is six uppercase letters and a plus sign.
        let name = name.split_once('+').map_or(name, |(_, rest)| rest);
        let lower = name.to_ascii_lowercase();
        let lower = lower.replace([' ', '-', '_', ','], "");

        let bold = lower.contains("bold") || lower.contains("black") || lower.contains("heavy");
        let italic = lower.contains("italic") || lower.contains("oblique");

        if lower.contains("courier") || lower.contains("mono") {
            return Some(Standard14::Courier);
        }
        if lower.contains("zapf") || lower.contains("dingbat") {
            return Some(Standard14::ZapfDingbats);
        }
        if lower.starts_with("symbol") {
            return Some(Standard14::Symbol);
        }
        if lower.contains("times") || lower.contains("serif") || lower.contains("roman") {
            return Some(match (bold, italic) {
                (true, true) => Standard14::TimesBoldItalic,
                (true, false) => Standard14::TimesBold,
                (false, true) => Standard14::TimesItalic,
                (false, false) => Standard14::TimesRoman,
            });
        }
        if lower.contains("helvetica") || lower.contains("arial") || lower.contains("sans") {
            return Some(if bold {
                Standard14::HelveticaBold
            } else {
                Standard14::Helvetica
            });
        }
        None
    }

    /// The built-in encoding (Annex D.5, D.6) of the symbolic standard font
    /// `base_font` names — Symbol's or ZapfDingbats' — which a face
    /// substituted for it is read by and its codes are measured by, or `None`
    /// for every other name.
    ///
    /// Narrower than [`Standard14::from_base_font`], which reads any name
    /// holding `zapf` as ZapfDingbats and so takes Zapf Chancery, a text face,
    /// for it: here a name is ZapfDingbats only where it names dingbats, so a
    /// text face keeps the readings a text face gets.
    #[must_use]
    pub fn built_in_encoding_of(base_font: &str) -> Option<BuiltInEncoding> {
        match Standard14::from_base_font(base_font)? {
            Standard14::Symbol => Some(BuiltInEncoding::Symbol),
            Standard14::ZapfDingbats if base_font.to_ascii_lowercase().contains("dingbat") => {
                Some(BuiltInEncoding::ZapfDingbats)
            }
            _ => None,
        }
    }

    /// The advance of the glyph `name` names, in 1/1000 em, and whether it is
    /// the published one, for Symbol and ZapfDingbats: the advance Adobe's
    /// Core 14 metrics give the name, and for a name they do not list the
    /// face-wide 600, reported as inexact. `None` for every other face, whose
    /// glyphs are measured by character ([`Standard14::advance`]).
    #[must_use]
    pub fn advance_of_name(self, name: &str) -> Option<(u16, bool)> {
        let table: &[(&str, u16)] = match self {
            Standard14::Symbol => &SYMBOL_ADVANCES,
            Standard14::ZapfDingbats => &DINGBATS_ADVANCES,
            _ => return None,
        };
        let found = table
            .binary_search_by(|(listed, _)| (*listed).cmp(name))
            .ok()
            .and_then(|at| table.get(at));
        Some(found.map_or((SYMBOLIC_DEFAULT, false), |(_, advance)| (*advance, true)))
    }

    /// The encoding the font has of its own where that is not StandardEncoding:
    /// Symbol's or ZapfDingbats' (Annex D.5, D.6).
    #[must_use]
    pub fn built_in_encoding(self) -> Option<BuiltInEncoding> {
        match self {
            Standard14::Symbol => Some(BuiltInEncoding::Symbol),
            Standard14::ZapfDingbats => Some(BuiltInEncoding::ZapfDingbats),
            _ => None,
        }
    }

    /// The advance of the glyph that the font has under `name`, in 1/1000 em:
    /// one of Annex D.2's characters, or of the encoding of its own that a
    /// symbolic one has. `None` for a name it has no glyph of, and for one whose
    /// published advance these tables do not hold.
    #[must_use]
    pub fn published_advance(self, name: &str) -> Option<u16> {
        let (advance, is_published) = match self.built_in_encoding() {
            Some(own) => {
                let has = own.codes().iter().any(|code| code.name == name);
                has.then(|| self.advance_of_name(name))??
            }
            None => {
                let named = glyph_name_to_char(name).filter(|_| is_standard_latin(name));
                self.advance(named?)
            }
        };
        is_published.then_some(advance)
    }

    /// A proportional text face's advances for ASCII, and its place in
    /// [`LATIN`]'s rows.
    fn table(self) -> Option<(&'static [u16; 95], usize)> {
        match self {
            Standard14::Helvetica => Some((&HELVETICA, 0)),
            Standard14::HelveticaBold => Some((&HELVETICA_BOLD, 1)),
            Standard14::TimesRoman => Some((&TIMES_ROMAN, 2)),
            Standard14::TimesBold => Some((&TIMES_BOLD, 3)),
            Standard14::TimesItalic => Some((&TIMES_ITALIC, 4)),
            Standard14::TimesBoldItalic => Some((&TIMES_BOLD_ITALIC, 5)),
            Standard14::Courier | Standard14::Symbol | Standard14::ZapfDingbats => None,
        }
    }

    /// The advance of the character `c`, in 1/1000 em, and whether the number
    /// is the published one rather than an approximation.
    #[must_use]
    pub fn advance(self, c: char) -> (u16, bool) {
        self.advance_of(c).unwrap_or_else(|| {
            // A space-like or unknown character: the face's own space advance
            // is the least wrong constant available.
            let space = self.table().and_then(|(table, _)| table.first().copied());
            (space.unwrap_or(SYMBOLIC_DEFAULT), false)
        })
    }

    /// [`Standard14::advance`], and `None` where the face's metrics have
    /// neither the character nor the letter it is built on: a caller with a
    /// better guess than the space's advance makes it.
    #[must_use]
    pub fn advance_of(self, c: char) -> Option<(u16, bool)> {
        if self == Standard14::Courier {
            return Some((COURIER_ADVANCE, true));
        }
        let (table, face) = self.table()?;

        let index = |ch: char| -> Option<usize> {
            let code = u32::from(ch);
            (32..=126).contains(&code).then(|| (code - 32) as usize)
        };

        if let Some(w) = index(c).and_then(|i| table.get(i).copied()) {
            return Some((w, true));
        }

        let listed = LATIN.binary_search_by_key(&c, |(listed, _)| *listed);
        if let Some(w) = listed
            .ok()
            .and_then(|at| LATIN.get(at)?.1.get(face).copied())
        {
            return Some((w, true));
        }

        // One no file lists, approximate from the base letter: an accented
        // glyph carries its base's advance in these faces.
        let w = base_letter(c)
            .and_then(index)
            .and_then(|i| table.get(i).copied())?;
        Some((w, false))
    }
}

/// The unaccented letter an accented character is built on.
///
/// Deliberately small: it covers Latin-1 and Latin Extended-A, which is what
/// the base-14 faces can render at all.
fn base_letter(c: char) -> Option<char> {
    let table: &[(&str, char)] = &[
        ("ÀÁÂÃÄÅĀĂĄ", 'A'),
        ("àáâãäåāăą", 'a'),
        ("ÈÉÊËĒĔĖĘĚ", 'E'),
        ("èéêëēĕėęě", 'e'),
        ("ÌÍÎÏĨĪĬĮİ", 'I'),
        ("ìíîïĩīĭįı", 'i'),
        ("ÒÓÔÕÖØŌŎŐ", 'O'),
        ("òóôõöøōŏő", 'o'),
        ("ÙÚÛÜŨŪŬŮŰŲ", 'U'),
        ("ùúûüũūŭůűų", 'u'),
        ("ÝŶŸ", 'Y'),
        ("ýÿŷ", 'y'),
        ("ÑŃŅŇ", 'N'),
        ("ñńņň", 'n'),
        ("ÇĆĈĊČ", 'C'),
        ("çćĉċč", 'c'),
        ("ŚŜŞŠ", 'S'),
        ("śŝşš", 's'),
        ("ŹŻŽ", 'Z'),
        ("źżž", 'z'),
        ("ĜĞĠĢ", 'G'),
        ("ĝğġģ", 'g'),
        ("ŔŖŘ", 'R'),
        ("ŕŗř", 'r'),
        ("ĹĻĽŁ", 'L'),
        ("ĺļľł", 'l'),
        ("ŢŤ", 'T'),
        ("ţť", 't'),
        ("Ď", 'D'),
        ("ď", 'd'),
        ("Ĥ", 'H'),
        ("ĥ", 'h'),
        ("Ĵ", 'J'),
        ("ĵ", 'j'),
        ("Ķ", 'K'),
        ("ķ", 'k'),
        ("Ŵ", 'W'),
        ("ŵ", 'w'),
    ];
    table
        .iter()
        .find(|(set, _)| set.chars().any(|x| x == c))
        .map(|(_, base)| *base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helvetica_advances_match_the_published_metrics() {
        let f = Standard14::Helvetica;
        assert_eq!(f.advance(' '), (278, true));
        assert_eq!(f.advance('A'), (667, true));
        assert_eq!(f.advance('i'), (222, true));
        assert_eq!(f.advance('m'), (833, true));
        assert_eq!(f.advance('W'), (944, true));
        assert_eq!(f.advance('.'), (278, true));
    }

    #[test]
    fn times_and_courier_differ_as_they_should() {
        assert_eq!(Standard14::TimesRoman.advance('A'), (722, true));
        assert_eq!(Standard14::TimesRoman.advance('i'), (278, true));
        // Courier is monospaced, so every glyph is the same width.
        for c in ['A', 'i', 'W', ' ', '.'] {
            assert_eq!(Standard14::Courier.advance(c), (600, true));
        }
    }

    #[test]
    fn tables_are_the_right_length() {
        for table in [
            &HELVETICA,
            &HELVETICA_BOLD,
            &TIMES_ROMAN,
            &TIMES_BOLD,
            &TIMES_ITALIC,
            &TIMES_BOLD_ITALIC,
        ] {
            assert_eq!(table.len(), 95, "codes 32..=126 inclusive");
        }
    }

    #[test]
    fn an_accented_character_no_file_lists_borrows_its_base_advance_and_says_so() {
        let f = Standard14::Helvetica;
        let (w, exact) = f.advance('ĝ');
        assert_eq!(w, f.advance('g').0);
        assert!(!exact, "an approximation must report itself");
        assert!(f.advance('g').1, "the base letter is exact");
        assert_eq!(f.advance('\u{5D0}'), (278, false), "any other, the space's");
    }

    /// Past ASCII a character has the advance its glyph has in Adobe's published
    /// metrics, and not its base letter's or the space's: Helvetica's `iacute` is as
    /// wide as `dotlessi` and not as `i`, `lcaron` is wider than `l`, a ligature is one
    /// glyph, and a dash is as long as it is.
    #[test]
    fn characters_past_ascii_have_the_published_advances() {
        assert!(
            LATIN.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "sorted by character, each character once"
        );
        let faces = [
            Standard14::Helvetica,
            Standard14::HelveticaBold,
            Standard14::TimesRoman,
            Standard14::TimesBold,
            Standard14::TimesItalic,
            Standard14::TimesBoldItalic,
        ];
        for (c, want) in [
            ('é', [556, 556, 444, 444, 444, 444]),
            ('í', [278; 6]),
            ('Æ', [1000, 1000, 889, 1000, 889, 944]),
            ('ø', [611, 611, 500, 500, 500, 500]),
            ('ł', [222, 278, 278, 278, 278, 278]),
            ('ľ', [299, 400, 344, 394, 300, 382]),
            ('—', [1000, 1000, 1000, 1000, 889, 1000]),
            ('“', [333, 500, 444, 500, 556, 500]),
            ('•', [350; 6]),
            ('€', [556, 556, 500, 500, 500, 500]),
            ('™', [1000, 1000, 980, 1000, 980, 1000]),
            ('ﬁ', [500, 611, 556, 556, 500, 556]),
            ('−', [584, 584, 564, 570, 675, 606]),
        ] {
            for (face, want) in faces.into_iter().zip(want) {
                assert_eq!(face.advance(c), (want, true), "{face:?}'s {c}");
            }
        }
        assert_eq!(Standard14::Courier.advance('—'), (600, true));
    }

    /// A glyph of a standard font is measured by its name: one of Annex D.2's
    /// characters, or of the encoding that a symbolic font has of its own. A name
    /// the font has no glyph of has no advance, whatever character it stands for.
    #[test]
    fn a_glyph_has_the_advance_published_under_its_name() {
        for (face, name, advance) in [
            (Standard14::Helvetica, "A", Some(667)),
            (Standard14::HelveticaBold, "quotesingle", Some(238)),
            (Standard14::TimesRoman, "space", Some(250)),
            (Standard14::TimesItalic, "at", Some(920)),
            (Standard14::Courier, "Eacute", Some(600)),
            (Standard14::Courier, "minus", Some(600)),
            (Standard14::Courier, "alpha", None),
            (Standard14::Helvetica, "Alpha", None),
            (Standard14::Helvetica, "uni0041", None),
            (Standard14::Helvetica, ".notdef", None),
            (Standard14::Symbol, "alpha", Some(631)),
            (Standard14::Symbol, "A", None),
            (Standard14::ZapfDingbats, "a1", Some(974)),
            (Standard14::ZapfDingbats, "alpha", None),
        ] {
            assert_eq!(face.published_advance(name), advance, "{face:?} {name}");
        }
        for (face, own) in [
            (Standard14::Helvetica, None),
            (Standard14::Symbol, Some(BuiltInEncoding::Symbol)),
            (
                Standard14::ZapfDingbats,
                Some(BuiltInEncoding::ZapfDingbats),
            ),
        ] {
            assert_eq!(face.built_in_encoding(), own, "{face:?}");
            // Each that a reader takes the font's own code for is measured.
            let codes = own.map(BuiltInEncoding::codes).unwrap_or_default();
            let is_measured = |name| face.published_advance(name).is_some();
            assert!(codes.iter().all(|code| is_measured(code.name)), "{face:?}");
        }
    }

    /// **The symbolic faces' advances are read by name** (FT-03.4): Adobe's
    /// published metrics, each name once and in order, so the tables are
    /// searched; every name of each built-in encoding has its advance, and the
    /// names no code of the tables encodes keep theirs; a name the metrics do
    /// not list is the face-wide default, reported as inexact; and a text face
    /// measures nothing by name.
    #[test]
    fn the_symbolic_faces_advances_are_read_by_name() {
        for (table, count) in [
            (&SYMBOL_ADVANCES[..], 190usize),
            (&DINGBATS_ADVANCES[..], 202),
        ] {
            assert_eq!(table.len(), count);
            assert!(
                table.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "sorted by name, each name once"
            );
        }
        let symbol = Standard14::Symbol;
        for (name, want) in [
            ("space", 250),
            ("exclam", 333),
            ("universal", 713),
            ("Alpha", 722),
            ("Beta", 667),
            ("alpha", 631),
            ("Euro", 750),
            ("fraction", 167),
            ("integral", 274),
            ("arrowboth", 1042),
            ("trademarkserif", 890),
            ("apple", 790),
        ] {
            assert_eq!(
                symbol.advance_of_name(name),
                Some((want, true)),
                "Symbol's {name}"
            );
        }
        let dingbats = Standard14::ZapfDingbats;
        for (name, want) in [
            ("space", 278),
            ("a1", 974),
            ("a2", 961),
            ("a20", 846),
            ("a82", 138),
            ("a163", 1016),
            ("a191", 918),
            ("a85", 509),
            ("a96", 334),
        ] {
            assert_eq!(
                dingbats.advance_of_name(name),
                Some((want, true)),
                "ZapfDingbats' {name}"
            );
        }
        for (face, encoding) in [
            (symbol, BuiltInEncoding::Symbol),
            (dingbats, BuiltInEncoding::ZapfDingbats),
        ] {
            for entry in encoding.codes() {
                assert!(
                    face.advance_of_name(entry.name)
                        .is_some_and(|(_, exact)| exact),
                    "{face:?}'s {}",
                    entry.name
                );
            }
        }
        assert_eq!(
            symbol.advance_of_name("a1"),
            Some((600, false)),
            "a ZapfDingbats name in Symbol"
        );
        assert_eq!(dingbats.advance_of_name("alpha"), Some((600, false)));
        assert_eq!(symbol.advance_of_name(""), Some((600, false)));
        assert_eq!(Standard14::Helvetica.advance_of_name("space"), None);
        assert_eq!(Standard14::Courier.advance_of_name("a1"), None);
    }

    /// A name takes a built-in encoding only where it names Symbol or
    /// ZapfDingbats: aliases, subset tags and style suffixes included, and
    /// Zapf Chancery, which the looser match reads as ZapfDingbats, not.
    #[test]
    fn only_symbol_and_dingbats_names_take_a_built_in_encoding() {
        for name in ["Symbol", "SymbolMT", "ABCDEF+Symbol", "Symbol,Bold"] {
            assert_eq!(
                Standard14::built_in_encoding_of(name),
                Some(BuiltInEncoding::Symbol),
                "{name}"
            );
        }
        for name in [
            "ZapfDingbats",
            "ITCZapfDingbats",
            "ZapfDingbatsITC",
            "Dingbats",
            "ABCDEF+ZapfDingbats",
        ] {
            assert_eq!(
                Standard14::built_in_encoding_of(name),
                Some(BuiltInEncoding::ZapfDingbats),
                "{name}"
            );
        }
        for name in [
            "ZapfChancery-MediumItalic",
            "Helvetica",
            "Times-Roman",
            "Courier",
            "Wingdings",
            "SomeEmbeddedFont",
            "",
        ] {
            assert_eq!(Standard14::built_in_encoding_of(name), None, "{name}");
        }
        assert_eq!(
            Standard14::from_base_font("ZapfChancery-MediumItalic"),
            Some(Standard14::ZapfDingbats),
            "the looser match, whose character widths Zapf Chancery keeps"
        );
    }

    #[test]
    fn base_font_names_resolve_through_their_aliases() {
        let cases = [
            ("Helvetica", Standard14::Helvetica),
            ("Helvetica-Oblique", Standard14::Helvetica),
            ("Helvetica-Bold", Standard14::HelveticaBold),
            ("ABCDEF+Helvetica", Standard14::Helvetica),
            ("Arial", Standard14::Helvetica),
            ("ArialMT", Standard14::Helvetica),
            ("Arial-BoldMT", Standard14::HelveticaBold),
            ("Times-Roman", Standard14::TimesRoman),
            ("TimesNewRoman", Standard14::TimesRoman),
            ("TimesNewRoman,BoldItalic", Standard14::TimesBoldItalic),
            ("Times-Italic", Standard14::TimesItalic),
            ("Courier", Standard14::Courier),
            ("CourierNew-Bold", Standard14::Courier),
            ("Symbol", Standard14::Symbol),
            ("ZapfDingbats", Standard14::ZapfDingbats),
        ];
        for (name, want) in cases {
            assert_eq!(
                Standard14::from_base_font(name),
                Some(want),
                "matching {name}"
            );
        }
        assert_eq!(Standard14::from_base_font("SomeEmbeddedFont"), None);
    }
}

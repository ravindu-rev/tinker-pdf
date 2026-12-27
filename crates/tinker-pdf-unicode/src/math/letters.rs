//! The Mathematical Alphanumeric Symbols: the letters mathematics tells apart
//! by their style, each its own character.
//!
//! MathML Core's `text-transform: math-auto` (4.2) draws a single-letter
//! identifier as its italic one, by the table of its Appendix C.1, and names
//! the rest of these characters as the way to write the styles MathML 3's
//! `mathvariant` attribute stood for. Books still write the attribute, so
//! [`Variant`] reads it as those characters: the character is what is drawn
//! and what a reader of the page extracts, where a style on a plain letter
//! would lose which letter it was.
//!
//! The Unicode Standard lays the block out as whole alphabets in one order,
//! so each is a start and the alphabet's own order, but for the letters it had
//! encoded before the block and left out of it (chapter 22.2, *Mathematical
//! Alphanumeric Symbols*), which [`letter`] lists.

/// A value of MathML 3's `mathvariant` (3.2.2) but `normal`, which is no
/// change of character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// `bold`
    Bold,
    /// `italic`, and what `text-transform: math-auto` gives a lone letter.
    Italic,
    /// `bold-italic`
    BoldItalic,
    /// `double-struck`
    DoubleStruck,
    /// `bold-fraktur`
    BoldFraktur,
    /// `script`
    Script,
    /// `bold-script`
    BoldScript,
    /// `fraktur`
    Fraktur,
    /// `sans-serif`
    SansSerif,
    /// `bold-sans-serif`
    BoldSansSerif,
    /// `sans-serif-italic`
    SansSerifItalic,
    /// `sans-serif-bold-italic`
    SansSerifBoldItalic,
    /// `monospace`
    Monospace,
    /// `initial`, an Arabic letter's form.
    Initial,
    /// `tailed`
    Tailed,
    /// `looped`
    Looped,
    /// `stretched`
    Stretched,
}

impl Variant {
    /// The value an attribute names, ASCII case-insensitively as MathML Core
    /// compares its keywords. `None` for `normal` and for no value of the
    /// attribute.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Variant> {
        const NAMES: [(&str, Variant); 17] = [
            ("bold", Variant::Bold),
            ("italic", Variant::Italic),
            ("bold-italic", Variant::BoldItalic),
            ("double-struck", Variant::DoubleStruck),
            ("bold-fraktur", Variant::BoldFraktur),
            ("script", Variant::Script),
            ("bold-script", Variant::BoldScript),
            ("fraktur", Variant::Fraktur),
            ("sans-serif", Variant::SansSerif),
            ("bold-sans-serif", Variant::BoldSansSerif),
            ("sans-serif-italic", Variant::SansSerifItalic),
            ("sans-serif-bold-italic", Variant::SansSerifBoldItalic),
            ("monospace", Variant::Monospace),
            ("initial", Variant::Initial),
            ("tailed", Variant::Tailed),
            ("looped", Variant::Looped),
            ("stretched", Variant::Stretched),
        ];
        let name = name.trim();
        NAMES
            .iter()
            .find(|(known, _)| name.eq_ignore_ascii_case(known))
            .map(|(_, variant)| *variant)
    }

    /// `text` in this style: each character that has one, and the rest as they
    /// are.
    #[must_use]
    pub fn of(self, text: &str) -> String {
        text.chars().map(|c| self.of_char(c).unwrap_or(c)).collect()
    }

    /// One character in this style, where Unicode has it.
    #[must_use]
    pub fn of_char(self, c: char) -> Option<char> {
        letter(self, c)
            .or_else(|| greek(self, c))
            .or_else(|| digit(self, c))
            .or_else(|| arabic(self, c))
    }
}

/// `text-transform: math-auto` (4.2): a text of one character that has a
/// mathematical italic form is that form; any other text is itself.
#[must_use]
pub fn automatic(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => Variant::Italic.of_char(only),
        _ => None,
    }
}

/// The plain character a mathematical one is a style of, and which style:
/// what [`Variant::of_char`] makes it from. `None` for a character that is no
/// style of another, and for the Arabic forms.
#[must_use]
pub fn plain(c: char) -> Option<(char, Variant)> {
    use Variant::{
        Bold, BoldFraktur, BoldItalic, BoldSansSerif, BoldScript, DoubleStruck, Fraktur, Italic,
        Monospace, SansSerif, SansSerifBoldItalic, SansSerifItalic, Script,
    };
    // The block's order: whole alphabets one after another.
    const LATIN: [Variant; 13] = [
        Bold,
        Italic,
        BoldItalic,
        Script,
        BoldScript,
        Fraktur,
        DoubleStruck,
        BoldFraktur,
        SansSerif,
        BoldSansSerif,
        SansSerifItalic,
        SansSerifBoldItalic,
        Monospace,
    ];
    const GREEK: [Variant; 5] = [Bold, Italic, BoldItalic, BoldSansSerif, SansSerifBoldItalic];
    const DIGITS: [Variant; 5] = [Bold, DoubleStruck, SansSerif, BoldSansSerif, Monospace];
    let latin = || ('A'..='Z').chain('a'..='z');
    let within = |start: u32, styles: &[Variant], size: u32| -> Option<(u32, Variant)> {
        let at = u32::from(c).checked_sub(start)?;
        let style = styles.get(usize::try_from(at / size).ok()?)?;
        Some((at % size, *style))
    };
    let (base, style) = match u32::from(c) {
        0x1D6A4 => ('\u{0131}', Italic),
        0x1D6A5 => ('\u{0237}', Italic),
        0x1D7CA => ('\u{03DC}', Bold),
        0x1D7CB => ('\u{03DD}', Bold),
        0x1D400..=0x1D6A3 => {
            let (at, style) = within(0x1D400, &LATIN, 52)?;
            (latin().nth(at as usize)?, style)
        }
        0x1D6A8..=0x1D7C9 => {
            let (at, style) = within(0x1D6A8, &GREEK, 58)?;
            (GREEK_ORDER.chars().nth(at as usize)?, style)
        }
        0x1D7CE..=0x1D7FF => {
            let (at, style) = within(0x1D7CE, &DIGITS, 10)?;
            (char::from_digit(at, 10)?, style)
        }
        // The Letterlike Symbols the block leaves out.
        0x2100..=0x213F => {
            return [Italic, Script, Fraktur, DoubleStruck]
                .into_iter()
                .find_map(|style| {
                    latin()
                        .find(|base| letter(style, *base) == Some(c))
                        .map(|base| (base, style))
                });
        }
        _ => return None,
    };
    // A place the block leaves unassigned is no character of it.
    (style.of_char(base) == Some(c)).then_some((base, style))
}

/// The order each Greek alphabet of the block is in.
const GREEK_ORDER: &str = "\u{0391}\u{0392}\u{0393}\u{0394}\u{0395}\u{0396}\u{0397}\u{0398}\
     \u{0399}\u{039A}\u{039B}\u{039C}\u{039D}\u{039E}\u{039F}\u{03A0}\u{03A1}\u{03F4}\
     \u{03A3}\u{03A4}\u{03A5}\u{03A6}\u{03A7}\u{03A8}\u{03A9}\u{2207}\
     \u{03B1}\u{03B2}\u{03B3}\u{03B4}\u{03B5}\u{03B6}\u{03B7}\u{03B8}\u{03B9}\u{03BA}\
     \u{03BB}\u{03BC}\u{03BD}\u{03BE}\u{03BF}\u{03C0}\u{03C1}\u{03C2}\u{03C3}\u{03C4}\
     \u{03C5}\u{03C6}\u{03C7}\u{03C8}\u{03C9}\
     \u{2202}\u{03F5}\u{03D1}\u{03F0}\u{03D5}\u{03F1}\u{03D6}";

/// `start` plus `at`, as a character.
fn from(start: u32, at: u32) -> Option<char> {
    char::from_u32(start + at)
}

/// The Latin alphabets, `A` to `Z` and then `a` to `z`.
fn letter(variant: Variant, c: char) -> Option<char> {
    // The dotless letters an accented i and j are set as have an italic each
    // and no other form.
    if variant == Variant::Italic {
        match c {
            '\u{0131}' => return Some('\u{1D6A4}'),
            '\u{0237}' => return Some('\u{1D6A5}'),
            _ => {}
        }
    }
    let at = match c {
        'A'..='Z' => u32::from(c) - u32::from('A'),
        'a'..='z' => u32::from(c) - u32::from('a') + 26,
        _ => return None,
    };
    let start = match variant {
        Variant::Bold => 0x1D400,
        Variant::Italic => 0x1D434,
        Variant::BoldItalic => 0x1D468,
        Variant::Script => 0x1D49C,
        Variant::BoldScript => 0x1D4D0,
        Variant::Fraktur => 0x1D504,
        Variant::DoubleStruck => 0x1D538,
        Variant::BoldFraktur => 0x1D56C,
        Variant::SansSerif => 0x1D5A0,
        Variant::BoldSansSerif => 0x1D5D4,
        Variant::SansSerifItalic => 0x1D608,
        Variant::SansSerifBoldItalic => 0x1D63C,
        Variant::Monospace => 0x1D670,
        Variant::Initial | Variant::Tailed | Variant::Looped | Variant::Stretched => return None,
    };
    // The letters the standard had before the block, in the Letterlike
    // Symbols, whose places in the block are left unassigned.
    let encoded_before = match (variant, c) {
        (Variant::Italic, 'h') => '\u{210E}',
        (Variant::Script, 'B') => '\u{212C}',
        (Variant::Script, 'E') => '\u{2130}',
        (Variant::Script, 'F') => '\u{2131}',
        (Variant::Script, 'H') => '\u{210B}',
        (Variant::Script, 'I') => '\u{2110}',
        (Variant::Script, 'L') => '\u{2112}',
        (Variant::Script, 'M') => '\u{2133}',
        (Variant::Script, 'R') => '\u{211B}',
        (Variant::Script, 'e') => '\u{212F}',
        (Variant::Script, 'g') => '\u{210A}',
        (Variant::Script, 'o') => '\u{2134}',
        (Variant::Fraktur, 'C') => '\u{212D}',
        (Variant::Fraktur, 'H') => '\u{210C}',
        (Variant::Fraktur, 'I') => '\u{2111}',
        (Variant::Fraktur, 'R') => '\u{211C}',
        (Variant::Fraktur, 'Z') => '\u{2128}',
        (Variant::DoubleStruck, 'C') => '\u{2102}',
        (Variant::DoubleStruck, 'H') => '\u{210D}',
        (Variant::DoubleStruck, 'N') => '\u{2115}',
        (Variant::DoubleStruck, 'P') => '\u{2119}',
        (Variant::DoubleStruck, 'Q') => '\u{211A}',
        (Variant::DoubleStruck, 'R') => '\u{211D}',
        (Variant::DoubleStruck, 'Z') => '\u{2124}',
        _ => return from(start, at),
    };
    Some(encoded_before)
}

/// The Greek alphabets: the capitals with theta's symbol after rho, nabla, the
/// small letters, and then the partial differential and the five symbol forms.
fn greek(variant: Variant, c: char) -> Option<char> {
    let start = match variant {
        Variant::Bold => 0x1D6A8,
        Variant::Italic => 0x1D6E2,
        Variant::BoldItalic => 0x1D71C,
        Variant::BoldSansSerif => 0x1D756,
        Variant::SansSerifBoldItalic => 0x1D790,
        _ => return None,
    };
    // Digamma came later, and in bold alone.
    if variant == Variant::Bold {
        match c {
            '\u{03DC}' => return Some('\u{1D7CA}'),
            '\u{03DD}' => return Some('\u{1D7CB}'),
            _ => {}
        }
    }
    let at = GREEK_ORDER.chars().position(|known| known == c)?;
    from(start, at as u32)
}

/// The five styles of the decimal digits.
fn digit(variant: Variant, c: char) -> Option<char> {
    let start = match variant {
        Variant::Bold => 0x1D7CE,
        Variant::DoubleStruck => 0x1D7D8,
        Variant::SansSerif => 0x1D7E2,
        Variant::BoldSansSerif => 0x1D7EC,
        Variant::Monospace => 0x1D7F6,
        _ => return None,
    };
    from(start, c.to_digit(10)?)
}

/// The Arabic Mathematical Alphabetic Symbols: each form's letters in one
/// order, the traditional one of their numeral values, with the places of the
/// letters a form does not have left unassigned.
fn arabic(variant: Variant, c: char) -> Option<char> {
    let start = match variant {
        Variant::Initial => 0x1EE20,
        Variant::Tailed => 0x1EE40,
        Variant::Stretched => 0x1EE60,
        Variant::Looped => 0x1EE80,
        Variant::DoubleStruck => 0x1EEA0,
        _ => return None,
    };
    let at = [
        '\u{0627}', '\u{0628}', '\u{062C}', '\u{062F}', '\u{0647}', '\u{0648}', '\u{0632}',
        '\u{062D}', '\u{0637}', '\u{064A}', '\u{0643}', '\u{0644}', '\u{0645}', '\u{0646}',
        '\u{0633}', '\u{0639}', '\u{0641}', '\u{0635}', '\u{0642}', '\u{0631}', '\u{0634}',
        '\u{062A}', '\u{062B}', '\u{062E}', '\u{0630}', '\u{0636}', '\u{0638}', '\u{063A}',
        '\u{066E}', '\u{06BA}', '\u{06A1}', '\u{066F}',
    ]
    .iter()
    .position(|letter| *letter == c)? as u32;
    // Which of the thirty-two each form has, a bit a letter from the lowest.
    let assigned: u32 = match variant {
        Variant::Initial => 0x0AF7_FE96,
        Variant::Tailed => 0xAA96_EA84,
        Variant::Stretched => 0x5EF7_F796,
        Variant::Looped => 0x0FFF_FBFF,
        Variant::DoubleStruck => 0x0FFF_FBEE,
        _ => 0,
    };
    (assigned >> at & 1 == 1).then(|| from(start, at)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of MathML Core's Appendix C.1, first and last of each run and
    /// every one that breaks a run.
    #[test]
    fn the_automatic_italic_is_the_appendixs_table() {
        for (original, italic) in [
            ('A', 0x1D434),
            ('Z', 0x1D44D),
            ('a', 0x1D44E),
            ('g', 0x1D454),
            ('h', 0x210E),
            ('i', 0x1D456),
            ('x', 0x1D465),
            ('z', 0x1D467),
            ('\u{0131}', 0x1D6A4),
            ('\u{0237}', 0x1D6A5),
            ('\u{0391}', 0x1D6E2),
            ('\u{03A1}', 0x1D6F2),
            ('\u{03F4}', 0x1D6F3),
            ('\u{03A3}', 0x1D6F4),
            ('\u{03A9}', 0x1D6FA),
            ('\u{2207}', 0x1D6FB),
            ('\u{03B1}', 0x1D6FC),
            ('\u{03C9}', 0x1D714),
            ('\u{2202}', 0x1D715),
            ('\u{03F5}', 0x1D716),
            ('\u{03D1}', 0x1D717),
            ('\u{03F0}', 0x1D718),
            ('\u{03D5}', 0x1D719),
            ('\u{03F1}', 0x1D71A),
            ('\u{03D6}', 0x1D71B),
        ] {
            assert_eq!(
                automatic(&original.to_string()).map(u32::from),
                Some(italic),
                "{original}"
            );
        }
        for untouched in ["", "ab", "1", "\u{221E}", "\u{03A2}", "x\u{0302}"] {
            assert_eq!(automatic(untouched), None, "{untouched:?}");
        }
    }

    /// Every character a style has goes back to the one it was made from, and
    /// the places the block leaves empty are nothing.
    #[test]
    fn a_styled_character_is_a_style_of_a_plain_one() {
        let all = [
            Variant::Bold,
            Variant::Italic,
            Variant::BoldItalic,
            Variant::DoubleStruck,
            Variant::BoldFraktur,
            Variant::Script,
            Variant::BoldScript,
            Variant::Fraktur,
            Variant::SansSerif,
            Variant::BoldSansSerif,
            Variant::SansSerifItalic,
            Variant::SansSerifBoldItalic,
            Variant::Monospace,
        ];
        let mut styled = 0;
        for variant in all {
            for base in ('\u{30}'..='\u{3FF}').chain(['\u{2202}', '\u{2207}']) {
                if let Some(c) = variant.of_char(base) {
                    assert_eq!(plain(c), Some((base, variant)), "{c}");
                    styled += 1;
                }
            }
        }
        // 13 Latin alphabets, 5 Greek, 5 of digits, the two dotless letters
        // and the two digammas.
        assert_eq!(styled, 13 * 52 + 5 * 58 + 5 * 10 + 4);
        // Where the italic h, the script B and the unassigned U+1D6A6 would be.
        for c in [
            '\u{1D455}',
            '\u{1D49D}',
            '\u{1D6A6}',
            'x',
            '\u{2116}',
            '\u{1D7CC}',
        ] {
            assert_eq!(plain(c), None, "{c:?}");
        }
    }

    /// Names the Unicode Standard gives, one of each style, and the letters it
    /// encoded before the block.
    #[test]
    fn each_variant_has_its_own_characters() {
        for (variant, original, styled) in [
            ("bold", "Az9", "\u{1D400}\u{1D433}\u{1D7D7}"),
            ("bold-italic", "Az", "\u{1D468}\u{1D49B}"),
            (
                "double-struck",
                "ARzN0",
                "\u{1D538}\u{211D}\u{1D56B}\u{2115}\u{1D7D8}",
            ),
            ("script", "ALo", "\u{1D49C}\u{2112}\u{2134}"),
            ("bold-script", "Lo", "\u{1D4DB}\u{1D4F8}"),
            ("fraktur", "gC", "\u{1D524}\u{212D}"),
            ("bold-fraktur", "C", "\u{1D56E}"),
            ("sans-serif", "x1", "\u{1D5D1}\u{1D7E3}"),
            (
                "bold-sans-serif",
                "x1\u{03B1}",
                "\u{1D605}\u{1D7ED}\u{1D770}",
            ),
            ("sans-serif-italic", "x", "\u{1D639}"),
            ("sans-serif-bold-italic", "x\u{03C9}", "\u{1D66D}\u{1D7C2}"),
            ("monospace", "x1", "\u{1D6A1}\u{1D7F7}"),
            ("ITALIC", "h", "\u{210E}"),
            ("bold", "\u{03DC}+", "\u{1D7CA}+"),
            ("initial", "\u{0628}\u{0627}", "\u{1EE21}\u{0627}"),
            ("tailed", "\u{062C}", "\u{1EE42}"),
            ("looped", "\u{0627}\u{0643}", "\u{1EE80}\u{0643}"),
            ("stretched", "\u{066E}", "\u{1EE7C}"),
            ("double-struck", "\u{0628}", "\u{1EEA1}"),
        ] {
            let read = Variant::from_name(variant).expect("a value of the attribute");
            assert_eq!(read.of(original), styled, "{variant}");
        }
        assert_eq!(Variant::from_name("normal"), None);
        assert_eq!(Variant::from_name("oblique"), None);
    }
}

//! What mathematics has a character be: the operator dictionary, the letters that differ by
//! their style, and the lengths and booleans that MathML's attributes are written in.
//!
//! Formulas are laid out by `tinker-pdf-layout`, which re-exports all of this, and read off
//! pages by the facade, which lays none out. Both ask how an operator is spaced and which way it
//! grows, and which letter a character is that its style tells apart, and a build that reads
//! formulas need not have what lays them out: so the tables are here, in the leaf below both.
//!
//! - [`operators`]: MathML's operator dictionary and what the characters that stretch are built
//!   of (MathML Core 3.2.4.2, Appendix B).
//! - [`letters`]: the Mathematical Alphanumeric Symbols, by the letter and the style each is.

pub mod letters;
pub mod operators;

/// The direction an operator stretches in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StretchAxis {
    /// The line's own: an arrow over a word, a brace over a sum.
    Inline,
    /// Across it: a fence round a fraction, a radical.
    Block,
}

/// A `<length-percentage>` a MathML attribute states (MathML Core 2.1.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MathLength {
    /// An absolute length, in CSS pixels.
    Px(f64),
    /// A multiple of the element's own font size.
    Em(f64),
    /// A percentage, of what each attribute says it is of.
    Percent(f64),
}

/// The largest a number of a formula is read as, which is past what a page
/// could show and keeps every position made of it a number.
pub const FARTHEST: f64 = 1e9;

impl MathLength {
    /// Reads an attribute's value: a number and a CSS unit or `%`, a bare
    /// zero, or one of the spaces MathML 3 names (2.1.5.2), which books write
    /// where Core has only the length each stands for. `None` for anything
    /// else, which leaves the attribute without effect.
    ///
    /// An `ex` is half an em, as it is to this build's cascade. A unit that
    /// depends on more than the element's own size — `rem`, the viewport's —
    /// is not read.
    #[must_use]
    pub fn read(value: &str) -> Option<MathLength> {
        let value = value.trim();
        const SPACES: [(&str, f64); 7] = [
            ("veryverythinmathspace", 1.0),
            ("verythinmathspace", 2.0),
            ("thinmathspace", 3.0),
            ("mediummathspace", 4.0),
            ("thickmathspace", 5.0),
            ("verythickmathspace", 6.0),
            ("veryverythickmathspace", 7.0),
        ];
        let (name, sign) = match value.strip_prefix("negative") {
            Some(name) => (name, -1.0),
            None => (value, 1.0),
        };
        if let Some((_, eighteenths)) = SPACES.iter().find(|(known, _)| *known == name) {
            return Some(MathLength::Em(sign * eighteenths / 18.0));
        }
        let digits = value
            .char_indices()
            .find(|(at, c)| {
                !(c.is_ascii_digit() || *c == '.' || (*at == 0 && matches!(c, '+' | '-')))
            })
            .map_or(value.len(), |(at, _)| at);
        let (number, unit) = value.split_at(digits);
        // CSS's `<number>`: digits on at least one side of the point, and
        // after it if it is written.
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if !digit(number.chars().last()) {
            return None;
        }
        let number = number.parse::<f64>().ok()?.clamp(-FARTHEST, FARTHEST);
        let px = |per: f64| Some(MathLength::Px(number * per));
        match unit.to_ascii_lowercase().as_str() {
            "" => (number == 0.0).then_some(MathLength::Px(0.0)),
            "%" => Some(MathLength::Percent(number)),
            "em" => Some(MathLength::Em(number)),
            "ex" => Some(MathLength::Em(number * 0.5)),
            "px" => px(1.0),
            "in" => px(96.0),
            "cm" => px(96.0 / 2.54),
            "mm" => px(96.0 / 25.4),
            "q" => px(96.0 / 101.6),
            "pt" => px(96.0 / 72.0),
            "pc" => px(16.0),
            _ => None,
        }
    }

    /// The length in CSS pixels, for an element whose font size is `em` and an
    /// attribute whose percentages are of `whole`.
    #[must_use]
    pub fn resolve(self, em: f64, whole: f64) -> f64 {
        match self {
            MathLength::Px(px) => px,
            MathLength::Em(ems) => ems * em,
            MathLength::Percent(percent) => whole * percent / 100.0,
        }
    }
}

/// MathML's booleans (2.1.2): `true` and `false`, ASCII case-insensitively.
#[must_use]
pub fn boolean(value: Option<&str>) -> Option<bool> {
    let value = value?.trim();
    if value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// U+2061 to U+2064: function application, invisible times, invisible
/// separator and invisible plus, which are operators of the formula and no
/// ink on the page.
#[must_use]
pub fn is_invisible_operator(c: char) -> bool {
    matches!(c, '\u{2061}'..='\u{2064}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values MathML's attributes take: lengths, the named spaces of MathML 3, and
    /// what is no value.
    #[test]
    fn an_attribute_is_a_length_or_nothing() {
        let cases = [
            ("12px", Some(MathLength::Px(12.0))),
            (" 1.5em ", Some(MathLength::Em(1.5))),
            ("2ex", Some(MathLength::Em(1.0))),
            ("-.5EM", Some(MathLength::Em(-0.5))),
            ("50%", Some(MathLength::Percent(50.0))),
            ("0", Some(MathLength::Px(0.0))),
            ("72pt", Some(MathLength::Px(96.0))),
            ("1in", Some(MathLength::Px(96.0))),
            ("6pc", Some(MathLength::Px(96.0))),
            ("thickmathspace", Some(MathLength::Em(5.0 / 18.0))),
            ("negativethinmathspace", Some(MathLength::Em(-3.0 / 18.0))),
            ("3", None),
            ("1.px", None),
            ("px", None),
            ("", None),
            ("2rem", None),
            ("1e3px", None),
            ("\u{0661}px", None),
        ];
        for (value, expected) in cases {
            assert_eq!(MathLength::read(value), expected, "{value:?}");
        }
        assert_eq!(boolean(Some(" TRUE ")), Some(true));
        assert_eq!(boolean(Some("yes")), None);
    }
}

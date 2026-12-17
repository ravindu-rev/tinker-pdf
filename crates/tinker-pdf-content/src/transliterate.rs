//! Transliteration for a character an encoding lacks
//! (`docs/design/layout-text.md`, *Transliteration*; ROADMAP row FT-19).
//!
//! Two published tables, both under the Unicode Licence v3, which
//! `deny.toml` admits, compiled by `build.rs` and never read at run time:
//!
//! 1. **The UCD's decomposition mappings**, field 5 of the `UnicodeData.txt`
//!    `data/ucd` vendors: a character's canonical and compatibility mappings
//!    applied until none applies — `ﬁ` to `fi`, `²` to `2`, `…` to `...`, `é`
//!    to `e` and U+0301.
//! 2. **CLDR's `Latin-ASCII` transform**, `data/cldr/Latin-ASCII.xml`: its
//!    rules whose source is one code point and which carry no context, for
//!    the letters and punctuation the UCD gives no decomposition — `Ł` to
//!    `L`, `Ø` to `O`, `ß` to `ss`, `“` and `”` to `"`, the dashes to `-`. A
//!    rule with a context, which chooses by a neighbour, is read as its
//!    context-free twin where the file states one and not at all where it
//!    does not.
//!
//! [`replacement`] reads them for a character an encoding lacks: its full
//! decomposition — the character itself where it has none — a character at a
//! time, one the encoding holds kept, a mark (`General_Category` `Mn` or
//! `Me`) dropped, and any other replaced by its `Latin-ASCII` rule where the
//! encoding holds every character the rule gives. The result is the
//! replacement where no character was left without one and it is not empty;
//! otherwise the character has none. Transliterating between scripts is no
//! part of it: the tables are for a character an encoding lacks, never a
//! choice of script.

use crate::layout_text::RIDING_MARKS;
use crate::words::member;

include!(concat!(env!("OUT_DIR"), "/transliterate.rs"));

/// What the tables give `c` in an encoding that holds the characters `holds`
/// answers true for, as the module documentation states, or `None` where
/// they give nothing whose every character it holds, or nothing at all.
///
/// `c` is a character the encoding lacks: one it holds is its own
/// replacement, and is not asked about.
#[must_use]
pub fn replacement(c: char, holds: impl Fn(char) -> bool) -> Option<String> {
    let alone = [c];
    let decomposed = TRANSLIT_DECOMPOSED
        .binary_search_by_key(&c, |&(from, _)| from)
        .ok()
        .and_then(|at| TRANSLIT_DECOMPOSED.get(at))
        .map_or(&alone[..], |&(_, parts)| parts);
    let mut out = String::new();
    for &part in decomposed {
        if holds(part) {
            out.push(part);
        } else if !member(RIDING_MARKS, u32::from(part)) {
            let rule = latin_ascii(part).filter(|to| to.chars().all(&holds))?;
            out.push_str(rule);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The `Latin-ASCII` rule for `c`, where the transform has one.
fn latin_ascii(c: char) -> Option<&'static str> {
    LATIN_ASCII
        .binary_search_by_key(&c, |&(from, _)| from)
        .ok()
        .and_then(|at| LATIN_ASCII.get(at))
        .map(|&(_, to)| to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds ASCII alone.
    fn ascii(c: char) -> bool {
        c.is_ascii()
    }

    /// The tables were compiled from the files: a decomposition and a rule
    /// of each kind the module documentation names.
    #[test]
    fn the_tables_were_compiled_from_the_files() {
        assert_eq!(replacement('\u{FB01}', ascii).as_deref(), Some("fi"));
        assert_eq!(replacement('\u{B2}', ascii).as_deref(), Some("2"));
        assert_eq!(replacement('\u{2026}', ascii).as_deref(), Some("..."));
        assert_eq!(replacement('\u{E9}', ascii).as_deref(), Some("e"));
        assert_eq!(replacement('\u{141}', ascii).as_deref(), Some("L"));
        assert_eq!(replacement('\u{D8}', ascii).as_deref(), Some("O"));
        assert_eq!(replacement('\u{DF}', ascii).as_deref(), Some("ss"));
        assert_eq!(replacement('\u{201C}', ascii).as_deref(), Some("\""));
        assert_eq!(replacement('\u{2014}', ascii).as_deref(), Some("-"));
        assert_eq!(latin_ascii('\u{FE68}'), Some("\\"));
        assert_eq!(latin_ascii('a'), None);
    }

    /// A decomposition is read a character at a time: one the encoding holds
    /// is kept, a mark it lacks dropped, and any other replaced by its rule;
    /// where one is left without one, or nothing is left, there is no
    /// replacement.
    #[test]
    fn a_decomposition_is_read_a_character_at_a_time() {
        // `½` is `1`, FRACTION SLASH and `2`, the slash by its rule.
        assert_eq!(replacement('\u{BD}', ascii).as_deref(), Some("1/2"));
        // `Ǆ` is `D`, `Z` and a caron, the caron dropped.
        assert_eq!(replacement('\u{1C4}', ascii).as_deref(), Some("DZ"));
        // A mark the encoding holds is kept.
        let with_acute = |c: char| c.is_ascii() || c == '\u{301}';
        assert_eq!(
            replacement('\u{E9}', with_acute).as_deref(),
            Some("e\u{301}")
        );
        // OHM SIGN decomposes to the Greek capital it is, kept where held,
        // and no rule gives it otherwise.
        let greek = |c: char| c.is_ascii() || c == '\u{3A9}';
        assert_eq!(replacement('\u{2126}', greek).as_deref(), Some("\u{3A9}"));
        assert_eq!(replacement('\u{2126}', ascii), None);
        // A mark alone leaves nothing; a letter of another script, a symbol
        // and an emoji have no replacement.
        assert_eq!(replacement('\u{301}', ascii), None);
        for none in ['\u{416}', '\u{2713}', '\u{20AC}', '\u{1F600}'] {
            assert_eq!(replacement(none, ascii), None, "{none:?}");
        }
        // A rule is taken only where every character it gives is held.
        assert_eq!(replacement('\u{141}', |c| c == 'x'), None);
    }
}

//! `css-text-3` §2.1's `text-transform`, over Unicode's full case mappings.
//!
//! # What "full" buys, and why `char::to_uppercase` is not it
//!
//! §2.1 makes the mapping Unicode's *full* case mapping (§3.13), which is
//! longer than one character exactly where a naive one is wrong: `ß` uppercases
//! to `SS`, the `ﬁ` ligature to `FI`, `ŉ` to `ʼN`. The standard library has
//! the same algorithm, but over the table of whatever Unicode version the
//! compiler shipped, and this repository pins one version across three
//! vendored trees (`tinker-pdf-shape/tests/ucd_version.rs`) — a casing table
//! a version apart from the line breaker that measures its output is the skew
//! that test exists to stop. So the tables are `build.rs`'s, from this crate's
//! own `UnicodeData.txt`, `SpecialCasing.txt` and `DerivedCoreProperties.txt`.
//!
//! # The mappings that have a condition
//!
//! **Final_Sigma**: Σ lowercases to ς when a cased letter precedes it (across any
//! case-ignorable characters) and none follows, which is §3.13 Table 3-17's
//! definition. It is the one conditional mapping in `SpecialCasing.txt` that names no
//! language.
//!
//! **A language's.** §2.1.1: *"if (and only if) the content language of the element is,
//! according to the rules of the document language, known, then any appropriate
//! language-specific rules must be applied as well"*, of which the file has three
//! languages': Turkish and Azeri, whose `i` is dotted in both cases and dotless in both,
//! and Lithuanian, whose `i` keeps its dot under an accent. Their rows are tabled as they
//! are, and one applies where its context holds, before the mapping that is every
//! language's. A tag that names another script than Latin has none of them, for they are
//! of the *"modern Latin-based writing system"*.
//!
//! # The two mappings to other forms
//!
//! `full-width` and then `full-size-kana` are applied to what the casing leaves (§2.1.2):
//! the first by the compatibility decompositions of `UnicodeData.txt`, and the second by
//! the table of Appendix G. A space is widened where white space is preserved and left
//! where it collapses, since *"full-width only transforms spaces (U+0020) to U+3000
//! IDEOGRAPHIC SPACE within preserved white space"*.
//!
//! # What a word is
//!
//! §2.1 leaves *word* to the user agent. Here it is a maximal run of
//! characters that are not white space, and `capitalize` titlecases the first
//! *typographic letter unit* in it — the first letter or number, so the `(` of
//! `(hello` is passed over and the `1` of `1st` is the unit, which is not
//! lowercase and so is left alone. *"If lowercase"* is §2.1's own condition:
//! `ǆ` becomes `ǅ` and an already-capital `Ǆ` stays `Ǆ`, which is why
//! `capitalize` reads the titlecase mapping and is not `uppercase` on one
//! letter. A hyphen does not start a word here, so `well-known` is
//! `Well-known`; a user agent that split at the hyphen would set
//! `Well-Known`, and §2.1 permits either.

use tinker_pdf_css::property::{CaseTransform, TextTransform};

use crate::unicode::{self, CombiningClass, LanguageCase};

/// What a transform needs to know about the text before the run in hand.
///
/// One per inline formatting context, carried run to run by
/// [`crate::text::Collapser`]. What it answers is all about characters already
/// passed: whether a word is open, and what precedes, across the characters that
/// each condition passes over.
#[derive(Clone, Copy, Debug, Default)]
pub struct CaseContext {
    /// A word is open: the last character was not white space.
    in_word: bool,
    /// The open word has had its first letter unit.
    letter_seen: bool,
    /// The last character, or one that the marks since are on, was put in titlecase.
    titled: bool,
    /// Final_Sigma's *before* condition: the last character that was not
    /// case-ignorable was cased.
    after_cased: bool,
    /// After_Soft_Dotted: the last character of combining class 0 or 230 was soft-dotted.
    after_soft_dotted: bool,
    /// After_I: it was an uppercase I.
    after_i: bool,
}

impl CaseContext {
    /// Moves the context past one character of the **source**, which is what
    /// all the conditions are stated over.
    fn advance(&mut self, c: char) {
        if c.is_whitespace() {
            self.in_word = false;
            self.letter_seen = false;
        } else {
            self.in_word = true;
        }
        if unicode::is_cased(c) {
            self.after_cased = true;
        } else if !unicode::is_case_ignorable(c) {
            self.after_cased = false;
        }
        if unicode::combining_class(c) != CombiningClass::Other {
            self.after_soft_dotted = unicode::is_soft_dotted(c);
            self.after_i = c == 'I';
        }
        self.titled &= unicode::is_mark(c);
    }

    /// The row of `SpecialCasing.txt` that a language has for `c` here, where `rest`
    /// follows it.
    fn by_language(
        &self,
        language: Option<&str>,
        c: char,
        rest: &[char],
    ) -> Option<&'static LanguageCase> {
        use crate::unicode::CaseContext as When;
        // The first after `c` that the condition does not pass over.
        let next = || {
            let mut rest = rest.iter().copied();
            rest.find(|c| *c == '\u{307}' || unicode::combining_class(*c) != CombiningClass::Other)
        };
        let holds = |row: &&LanguageCase| match row.when {
            When::Always => true,
            When::AfterSoftDotted => self.after_soft_dotted,
            When::AfterI => self.after_i,
            When::MoreAbove => {
                next().is_some_and(|c| unicode::combining_class(c) == CombiningClass::Above)
            }
            When::NotBeforeDot => next() != Some('\u{307}'),
        };
        unicode::language_cases(language?, c).find(holds)
    }
}

/// What the text of a run is, beside what its style transforms it to.
#[derive(Clone, Copy, Debug, Default)]
pub struct Written<'a> {
    /// The content language, a BCP 47 tag, where it is known.
    pub language: Option<&'a str>,
    /// Whether its white space is preserved ([`crate::text::collapses`]).
    pub is_preserved: bool,
}

/// The language whose casing a tag asks for: Lithuanian, Turkish or Azeri, by the primary
/// subtag, unless the tag has a script (RFC 5646 §2.2.3) that is not Latin.
fn casing_of(tag: &str) -> Option<&'static str> {
    // An extension and private use begin with a subtag of one character.
    let mut subtags = tag.split('-').take_while(|subtag| subtag.len() > 1);
    let primary = subtags.next()?;
    let named = ["lt", "tr", "az"].into_iter();
    let language = named
        .into_iter()
        .find(|named| primary.eq_ignore_ascii_case(named))?;
    let is_script =
        |subtag: &&str| subtag.len() == 4 && subtag.bytes().all(|byte| byte.is_ascii_alphabetic());
    let is_latin = |script: &str| script.eq_ignore_ascii_case("latn");
    subtags
        .find(is_script)
        .is_none_or(is_latin)
        .then_some(language)
}

/// One run of already-collapsed text, transformed.
///
/// `none` returns the text unchanged and still advances the context, for the
/// reason [`crate::text::Collapser::push_transformed`] gives.
#[must_use]
pub fn transform(
    text: &str,
    how: TextTransform,
    written: Written<'_>,
    context: &mut CaseContext,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    // MathML Core 4.2: the whole of a one-letter text, and of no other.
    let automatic = match how.case {
        CaseTransform::MathAuto => crate::math::letters::automatic(text),
        _ => None,
    };
    let language = match how.case {
        CaseTransform::None | CaseTransform::MathAuto => None,
        _ => written.language.and_then(casing_of),
    };
    let form = |c: char| {
        let c = match how.full_width && (c != ' ' || written.is_preserved) {
            true => unicode::to_full_width(c).unwrap_or(c),
            false => c,
        };
        match how.full_size_kana {
            true => full_size(c).unwrap_or(c),
            false => c,
        }
    };
    for (at, &c) in chars.iter().enumerate() {
        let rest = &chars[at + 1..];
        let row = || context.by_language(language, c, rest);
        let mapped = match how.case {
            CaseTransform::None => None,
            CaseTransform::MathAuto => {
                out.push(form(automatic.unwrap_or(c)));
                context.advance(c);
                continue;
            }
            CaseTransform::Uppercase => match row() {
                Some(row) => Some(row.upper),
                None => unicode::to_upper(c),
            },
            CaseTransform::Lowercase => match row() {
                Some(row) => Some(row.lower),
                // Unicode §3.13 Table 3-17, Final_Sigma: SpecialCasing.txt's
                // one language-independent condition.
                None if c == '\u{3a3}' && context.after_cased && !cased_follows(rest) => {
                    Some("\u{3c2}")
                }
                None => unicode::to_lower(c),
            },
            CaseTransform::Capitalize => {
                let first_unit =
                    !c.is_whitespace() && !context.letter_seen && unicode::is_letter_or_number(c);
                if first_unit && unicode::is_lowercase(c) {
                    context.titled = true;
                    match context.by_language(language, c, rest) {
                        Some(row) => Some(row.title),
                        None => unicode::to_title(c),
                    }
                } else if context.titled && unicode::is_mark(c) {
                    // The rest of the letter's unit, of which a language may leave some off
                    // over a capital.
                    row().map(|row| row.title)
                } else {
                    None
                }
            }
        };
        match mapped {
            Some(mapped) => out.extend(mapped.chars().map(form)),
            None => out.push(form(c)),
        }
        // The first-unit flag is set by the character whether or not it was
        // changed: a word whose first letter is already a capital has had its
        // first letter, and the next lowercase one in it is not a second.
        let starts = !context.letter_seen && unicode::is_letter_or_number(c);
        let titled = context.titled && (starts || unicode::is_mark(c));
        context.advance(c);
        context.titled = titled;
        if starts && context.in_word {
            context.letter_seen = true;
        }
    }
    out
}

/// The small kana of `css-text-3` Appendix G, and under each its full-size one.
const SMALL_KANA: &str = "ぁぃぅぇぉゕゖ\u{1b132}っゃゅょゎ\u{1b150}\u{1b151}\u{1b152}\
                          ァィゥェォヵㇰヶ\u{1b155}ㇱㇲッㇳㇴㇵㇶㇷㇸㇹㇺャュョㇻㇼㇽㇾㇿヮ\
                          \u{1b164}\u{1b165}\u{1b166}\u{1b167}ｧｨｩｪｫｯｬｭｮ";
const FULL_SIZE_KANA: &str = "あいうえおかけこつやゆよわゐゑを\
                              アイウエオカクケコシスツトヌハヒフヘホムヤユヨラリルレロワ\
                              ヰヱヲンｱｲｳｴｵﾂﾔﾕﾖ";

/// The full-size kana of a small one, or `None` for any other character.
fn full_size(c: char) -> Option<char> {
    let at = SMALL_KANA.chars().position(|small| small == c)?;
    FULL_SIZE_KANA.chars().nth(at)
}

/// Final_Sigma's *after* condition, negated: a cased letter follows across any
/// case-ignorable characters.
///
/// Only the rest of this run is visible, so a sigma that is the last letter of
/// a run whose word continues into the next element's run is taken as final.
/// That is a word split across two inline boxes mid-letter, which a book does
/// not write; recorded rather than carried, because carrying it would mean
/// transforming a run after the next one had been read.
fn cased_follows(rest: &[char]) -> bool {
    for &c in rest {
        if unicode::is_cased(c) {
            return true;
        }
        if !unicode::is_case_ignorable(c) {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, case: CaseTransform) -> String {
        set(text, TextTransform::casing(case), Written::default())
    }

    fn set(text: &str, how: TextTransform, written: Written<'_>) -> String {
        transform(text, how, written, &mut CaseContext::default())
    }

    /// The runs one after another, each with its casing.
    fn runs<const N: usize>(runs: [(&str, CaseTransform); N]) -> String {
        let mut context = CaseContext::default();
        let mut one = |(text, case): (&str, CaseTransform)| {
            let how = TextTransform::casing(case);
            transform(text, how, Written::default(), &mut context)
        };
        runs.map(&mut one).concat()
    }

    /// **The mappings that are longer than the character**, which are the ones
    /// a one-to-one table gets wrong while passing every English test.
    #[test]
    fn uppercase_is_the_full_mapping_and_not_the_simple_one() {
        assert_eq!(run("straße", CaseTransform::Uppercase), "STRASSE");
        assert_eq!(run("\u{fb01}ne", CaseTransform::Uppercase), "FINE");
        assert_eq!(run("\u{149}", CaseTransform::Uppercase), "\u{2bc}N");
        // U+0390, iota with dialytika and tonos: Greek has no precomposed
        // capital for it, so it is three characters.
        assert_eq!(
            run("\u{390}", CaseTransform::Uppercase),
            "\u{399}\u{308}\u{301}"
        );
        assert_eq!(
            run("hello, world", CaseTransform::Uppercase),
            "HELLO, WORLD"
        );
        // `İ` lowercases to `i` and a combining dot above: SpecialCasing.txt's
        // unconditional row, not the Turkish one.
        assert_eq!(run("\u{130}", CaseTransform::Lowercase), "i\u{307}");
    }

    /// **Final_Sigma**: Σ is ς at the end of a word and σ inside one, and the
    /// condition is stated over cased and case-ignorable characters rather
    /// than over letters and spaces.
    #[test]
    fn a_capital_sigma_lowercases_to_the_final_form_only_at_the_end_of_a_word() {
        assert_eq!(run("ΟΔΟΣ", CaseTransform::Lowercase), "οδος");
        assert_eq!(run("ΟΔΟΣ ΟΔΟΣ", CaseTransform::Lowercase), "οδος οδος");
        assert_eq!(run("ΣΑΣ", CaseTransform::Lowercase), "σας");
        // An apostrophe is case-ignorable, so a sigma before one with a letter
        // after is not final; a full stop after it is, and a sigma with no
        // cased letter before it is not final either.
        assert_eq!(run("ΟΣ'Α", CaseTransform::Lowercase), "οσ'α");
        assert_eq!(run("ΟΣ.", CaseTransform::Lowercase), "ος.");
        assert_eq!(run("Σ", CaseTransform::Lowercase), "σ");
        // And the *before* half is carried from the previous run.
        let lower = CaseTransform::Lowercase;
        assert_eq!(runs([("ΟΔΟ", lower), ("Σ", lower)]), "οδος");
    }

    /// **`capitalize` titlecases the first letter unit of each word, if it is
    /// lowercase**, and nothing else.
    #[test]
    fn capitalize_reads_the_titlecase_mapping_of_the_first_letter_unit() {
        assert_eq!(
            run("the sea, the sea", CaseTransform::Capitalize),
            "The Sea, The Sea"
        );
        // Everything after the first unit is left as it is: `capitalize` is
        // not `lowercase` on the rest.
        assert_eq!(run("mcDONALD", CaseTransform::Capitalize), "McDONALD");
        // The first *letter unit*, so the parenthesis is passed over and the
        // digit counts as the unit.
        assert_eq!(run("(hello) 1st", CaseTransform::Capitalize), "(Hello) 1st");
        // `ǆ` is a digraph whose titlecase is not its uppercase.
        assert_eq!(run("\u{1c6}ak", CaseTransform::Capitalize), "\u{1c5}ak");
        // `ß` titlecases to `Ss`, one of SpecialCasing.txt's rows.
        assert_eq!(run("ßa", CaseTransform::Capitalize), "Ssa");
        assert_eq!(run("well-known", CaseTransform::Capitalize), "Well-known");
    }

    /// **A word is the text's and not the element's.** The second half of a
    /// word set in its own element is still the middle of the word, and the
    /// first word of an element that follows a space is a new one.
    #[test]
    fn a_word_continues_across_runs_and_a_none_run_still_moves_the_context() {
        let (none, capitalize) = (CaseTransform::None, CaseTransform::Capitalize);
        assert_eq!(
            runs([("he", none), ("llo world", capitalize)]),
            "hello World"
        );
        assert_eq!(runs([("one ", none), ("two", capitalize)]), "one Two");
    }

    fn in_language(tag: &str, text: &str, case: CaseTransform) -> String {
        let written = Written {
            language: Some(tag),
            is_preserved: false,
        };
        set(text, TextTransform::casing(case), written)
    }

    /// **Turkish and Azeri have two letters `i`**, and each keeps its dot, or its want of
    /// one, in both cases: with the dot written into the letter or as a mark after it, with
    /// marks below between the two, and not in another language or a tag of another script.
    #[test]
    fn an_i_of_turkish_or_azeri_keeps_its_dot() {
        let (upper, lower) = (CaseTransform::Uppercase, CaseTransform::Lowercase);
        for tag in ["tr", "az", "TR-cy", "az-Latn-AZ", "tr-x-cyrl"] {
            assert_eq!(in_language(tag, "ılık iniş", upper), "ILIK İNİŞ", "{tag}");
            assert_eq!(in_language(tag, "ILIK İNİŞ", lower), "ılık iniş", "{tag}");
            assert_eq!(in_language(tag, "I\u{307}N", lower), "in", "{tag}");
            assert_eq!(
                in_language(tag, "I\u{323}\u{307}N", lower),
                "i\u{323}n",
                "{tag}"
            );
            assert_eq!(
                in_language(tag, "I\u{301}\u{307}", lower),
                "ı\u{301}\u{307}",
                "{tag}"
            );
            let titled = in_language(tag, "istanbul ırmak", CaseTransform::Capitalize);
            assert_eq!(titled, "İstanbul Irmak", "{tag}");
        }
        for tag in ["en", "tt", "az-Cyrl", "az-arab-IR", "", "trk"] {
            assert_eq!(in_language(tag, "ini", upper), "INI", "{tag}");
            assert_eq!(in_language(tag, "INI", lower), "ini", "{tag}");
        }
    }

    /// **Lithuanian keeps the dot of an `i` or a `j` under an accent**, and has none over a
    /// capital: the dot is a mark of its own between the letter and what is above it.
    #[test]
    fn an_i_of_lithuanian_has_a_dot_under_an_accent() {
        let (upper, lower) = (CaseTransform::Uppercase, CaseTransform::Lowercase);
        for (large, small) in [
            ("I\u{301}", "i\u{307}\u{301}"),
            ("J\u{303}", "j\u{307}\u{303}"),
            ("Į\u{301}", "į\u{307}\u{301}"),
            ("I\u{328}\u{300}", "i\u{307}\u{328}\u{300}"),
            ("\u{cd}", "i\u{307}\u{301}"),
            ("\u{cc}", "i\u{307}\u{300}"),
            ("\u{128}", "i\u{307}\u{303}"),
            ("JI Į", "ji į"),
            ("A\u{301}", "a\u{301}"),
        ] {
            assert_eq!(in_language("lt", large, lower), small, "{large}");
            let back = in_language("lt-LT", small, upper);
            // A letter with its accent in one character is given back as the two.
            let apart = |text: &str| match text {
                "\u{cd}" => "I\u{301}".to_owned(),
                "\u{cc}" => "I\u{300}".to_owned(),
                "\u{128}" => "I\u{303}".to_owned(),
                text => text.to_owned(),
            };
            assert_eq!(back, apart(large), "{small}");
        }
        let titled = in_language(
            "lt",
            "i\u{307}\u{301}ki i\u{307}\u{301}",
            CaseTransform::Capitalize,
        );
        assert_eq!(titled, "I\u{301}ki I\u{301}");
        // A dot that is no `i`'s stays, and so does one in another language.
        assert_eq!(in_language("lt", "e\u{307}", upper), "E\u{307}");
        assert_eq!(in_language("en", "i\u{307}", upper), "I\u{307}");
    }

    /// **`full-width`** has a full-width form of each character that has one, after its
    /// casing, and of a space where that is preserved.
    #[test]
    fn full_width_is_the_wide_form_after_the_casing() {
        let wide = |case| TextTransform {
            full_width: true,
            ..TextTransform::casing(case)
        };
        let kept = Written {
            language: None,
            is_preserved: true,
        };
        let none = wide(CaseTransform::None);
        assert_eq!(set("Ab 1~é漢", none, Written::default()), "Ａｂ １～é漢");
        assert_eq!(set("a b", none, kept), "ａ\u{3000}ｂ");
        assert_eq!(set("¥₩ｶﾞ", none, kept), "￥￦カ\u{3099}");
        assert_eq!(set("abß", wide(CaseTransform::Uppercase), kept), "ＡＢＳＳ");
    }

    /// **`full-size-kana`** is Appendix G's table, applied after the other two.
    #[test]
    fn full_size_kana_is_the_table_of_the_appendix() {
        assert_eq!(SMALL_KANA.chars().count(), FULL_SIZE_KANA.chars().count());
        let kana = TextTransform {
            full_size_kana: true,
            ..TextTransform::NONE
        };
        assert_eq!(set(SMALL_KANA, kana, Written::default()), FULL_SIZE_KANA);
        assert_eq!(set("じゅう ｷｬ", kana, Written::default()), "じゆう ｷﾔ");
        let both = TextTransform {
            full_width: true,
            ..kana
        };
        assert_eq!(set("ｷｬ", both, Written::default()), "キヤ");
    }
}

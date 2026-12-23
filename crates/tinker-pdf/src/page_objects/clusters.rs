//! Which characters of a text belong together: those one font has to show all of,
//! and those whose glyph is another beside others.

use tinker_pdf_shape::unicode::{
    bidi_class, default_ignorable, indic_positional, indic_syllabic, joining_type, mark_category,
    vertical_orientation, BidiClass, IndicPositional, IndicSyllabic, JoiningType,
    VerticalOrientation,
};

/// How many characters are taken together at most. UAX #15's stream-safe text has
/// at most 30 marks in a row.
const LONGEST: usize = 32;

/// Where each cluster of `characters` begins: a character, and those after it that
/// are drawn on it or with it as one.
pub(super) fn clusters(characters: &[char]) -> Vec<usize> {
    let mut begins: Vec<usize> = Vec::new();
    for (at, c) in characters.iter().enumerate() {
        let cluster = begins.last().and_then(|begin| characters.get(*begin..at));
        let goes_on =
            cluster.is_some_and(|cluster| cluster.len() < LONGEST && goes_on(cluster, *c));
        if !goes_on {
            begins.push(at);
        }
    }
    begins
}

/// Whether `c` belongs to `cluster`, the characters just before it: a mark, what
/// draws nothing and what comes after nothing else, an emoji's skin tone, a letter
/// a virama or a joiner joins to the one before, a jamo of a syllable begun, and
/// the second letter of a flag.
fn goes_on(cluster: &[char], c: char) -> bool {
    let Some(before) = cluster.last().copied() else {
        return false;
    };
    let joined = before == '\u{200D}' || is_stacker(before);
    let is_regional = |c: char| matches!(c, '\u{1F1E6}'..='\u{1F1FF}');
    let nothing_yet = || cluster.iter().all(|c| default_ignorable(*c));
    mark_category(c).is_some()
        || default_ignorable(c)
        || nothing_yet()
        || matches!(c, '\u{1F3FB}'..='\u{1F3FF}')
        || (joined && !c.is_whitespace())
        || syllable_goes_on(before, c)
        || (is_regional(c) && matches!(cluster, [first] if is_regional(*first)))
}

/// Whether `c` stacks the consonants either side of it.
fn is_stacker(c: char) -> bool {
    matches!(
        indic_syllabic(c),
        IndicSyllabic::Virama | IndicSyllabic::InvisibleStacker
    )
}

/// Whether `c` goes on with the Hangul syllable `before` ends (UAX #29, GB6 to
/// GB8).
fn syllable_goes_on(before: char, c: char) -> bool {
    let leads = |c| matches!(c, '\u{1100}'..='\u{115F}' | '\u{A960}'..='\u{A97C}');
    let is_vowel = |c| matches!(c, '\u{1160}'..='\u{11A7}' | '\u{D7B0}'..='\u{D7C6}');
    let trails = |c| matches!(c, '\u{11A8}'..='\u{11FF}' | '\u{D7CB}'..='\u{D7FB}');
    let is_syllable = |c| matches!(c, '\u{AC00}'..='\u{D7A3}');
    // The first of each 28 has no consonant after its vowel.
    let is_open = |c| is_syllable(c) && (u32::from(c) - 0xAC00) % 28 == 0;
    let after_lead = leads(before) && (leads(c) || is_vowel(c) || is_syllable(c));
    let after_vowel = (is_vowel(before) || is_open(before)) && (is_vowel(c) || trails(c));
    after_lead || after_vowel || ((trails(before) || is_syllable(before)) && trails(c))
}

/// Whether the glyph that draws a character is another beside other characters,
/// or stands elsewhere than after them, so that no code alone says it: a letter
/// that joins the ones beside it, a jamo that makes a syllable with them, a sign
/// drawn before the letter it follows or that makes one of two, and, in a line
/// drawn from its end, a mark.
pub(super) fn leans_on_others(c: char, turns: bool) -> bool {
    if default_ignorable(c) {
        return false;
    }
    let joins = !matches!(joining_type(c), JoiningType::U | JoiningType::T);
    let jamo =
        matches!(c, '\u{1100}'..='\u{11FF}' | '\u{A960}'..='\u{A97F}' | '\u{D7B0}'..='\u{D7FF}');
    let before = matches!(
        indic_positional(c),
        IndicPositional::Left
            | IndicPositional::LeftAndRight
            | IndicPositional::TopAndLeft
            | IndicPositional::TopAndLeftAndRight
            | IndicPositional::BottomAndLeft
            | IndicPositional::TopAndBottomAndLeft
    );
    let mark = turns && is_drawn_over(c);
    joins || jamo || is_stacker(c) || before || mark
}

/// Whether `c` is a mark drawn over the letter it follows, which it moves nothing
/// on from.
pub(super) fn is_drawn_over(c: char) -> bool {
    bidi_class(c) == BidiClass::NSM
}

/// Whether a font may have another glyph for `c` down a column than along a line (UAX #50):
/// a small kana and a full stop stand in another corner there, and a bracket or a dash is
/// turned. A letter, a figure and an ideograph have the one.
pub(super) fn stands_otherwise(c: char) -> bool {
    match vertical_orientation(c) {
        VerticalOrientation::Tu | VerticalOrientation::Tr => true,
        VerticalOrientation::R => {
            let has_nothing = c.is_whitespace() || c.is_control() || default_ignorable(c);
            !c.is_alphanumeric() && !has_nothing && mark_category(c).is_none()
        }
        VerticalOrientation::U => false,
    }
}

/// Whether the letter `before` ends in joins the one `after` begins with, `after`
/// being read next.
pub(super) fn join(before: &str, after: &str) -> bool {
    let joining = |c: &char| joining_type(*c) != JoiningType::T;
    let ends = before.chars().rev().find(joining).map(joining_type);
    let begins = after.chars().find(joining).map(joining_type);
    matches!(
        (ends, begins),
        (
            Some(JoiningType::D | JoiningType::L | JoiningType::C),
            Some(JoiningType::D | JoiningType::R | JoiningType::C)
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **What a font may draw otherwise down a column is told from what it does not**: the
    /// marks, the brackets and the dashes of a text and its small kana are, and its kana,
    /// its ideographs, its letters and its figures are not.
    #[test]
    fn what_a_column_has_a_glyph_of_its_own_for() {
        for c in "、。，．「」（）ーゃッ〜…—‥".chars() {
            assert!(stands_otherwise(c), "{c}");
        }
        for c in "あカ漢한Aé7７ \u{3000}\u{301}\u{200B}\u{AD}".chars() {
            assert!(!stands_otherwise(c), "{c:?}");
        }
    }

    /// Characters drawn as one stand together: a letter with its marks and with
    /// what draws nothing, consonants a virama or a joiner joins, a syllable's
    /// jamos, a flag's two letters and an emoji's skin tone; and nothing else does,
    /// nor more of them than a text that can be streamed has.
    #[test]
    fn what_is_drawn_as_one_stands_together() {
        let cut = |text: &str| -> Vec<String> {
            let characters: Vec<char> = text.chars().collect();
            let mut begins = clusters(&characters);
            begins.push(characters.len());
            let each = begins.windows(2);
            each.map(|ends| characters[ends[0]..ends[1]].iter().collect())
                .collect()
        };
        for (text, clusters) in [
            ("", &[][..]),
            ("ab ", &["a", "b", " "]),
            ("e\u{301}\u{327}a", &["e\u{301}\u{327}", "a"]),
            (
                "\u{200B}\u{200B}a\u{200B}b",
                &["\u{200B}\u{200B}a\u{200B}", "b"],
            ),
            (
                "\u{915}\u{94D}\u{937}\u{93F}\u{915}",
                &["\u{915}\u{94D}\u{937}\u{93F}", "\u{915}"],
            ),
            // Told not to join, they do not.
            (
                "\u{915}\u{94D}\u{200C}\u{937}",
                &["\u{915}\u{94D}\u{200C}", "\u{937}"],
            ),
            (
                "\u{915}\u{94D} \u{915}",
                &["\u{915}\u{94D}", " ", "\u{915}"],
            ),
            (
                "\u{1112}\u{1161}\u{11AB}\u{1100}",
                &["\u{1112}\u{1161}\u{11AB}", "\u{1100}"],
            ),
            (
                "\u{D558}\u{11AB}\u{D55C}\u{1161}",
                &["\u{D558}\u{11AB}", "\u{D55C}", "\u{1161}"],
            ),
            (
                "\u{1F1F1}\u{1F1F0}\u{1F1EB}\u{1F1F7}",
                &["\u{1F1F1}\u{1F1F0}", "\u{1F1EB}\u{1F1F7}"],
            ),
            (
                "\u{1F469}\u{1F3FD}\u{200D}\u{1F4BB}!",
                &["\u{1F469}\u{1F3FD}\u{200D}\u{1F4BB}", "!"],
            ),
        ] {
            assert_eq!(cut(text), clusters, "{text}");
        }
        let marks = format!("a{}", "\u{301}".repeat(100));
        let lengths = cut(&marks)
            .into_iter()
            .map(|cluster| cluster.chars().count());
        assert_eq!(lengths.collect::<Vec<_>>(), [32, 32, 32, 5]);
    }

    /// Two letters join where the first does on the side of the next, marks
    /// between them or not, and that one on the side of the first.
    #[test]
    fn letters_that_join_are_told() {
        for (before, after, joins) in [
            ("\u{628}", "\u{627}", true),
            ("\u{628}\u{64E}", "\u{628}", true),
            ("\u{627}", "\u{628}", false),
            ("\u{628}", " ", false),
            ("a", "b", false),
            ("\u{5D0}", "\u{5D1}", false),
        ] {
            assert_eq!(join(before, after), joins, "{before} {after}");
        }
    }
}

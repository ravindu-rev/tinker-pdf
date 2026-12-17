//! The OpenType Indic model: the second cluster model, for the nine scripts
//! Microsoft's Indic specifications define.
//!
//! `docs/design/shaping.md`, *The second cluster model: the OpenType Indic
//! scripts*, reads it from *Developing OpenType Fonts for Kannada Script* and
//! the same document for Bengali, Devanagari, Gujarati, Gurmukhi, Malayalam,
//! Odia, Tamil and Telugu, and from no implementation of it (ruling 21). The
//! Universal Shaping Engine's table of registered tags lists none of the
//! nine, and the corpus says why they need a model of their own: a Kannada
//! matra has to be next to its base before the presentation features run
//! (`SHKNDA-2`), and Tai Tham wants the opposite order for the same shape
//! (`SHLANA-2/6`). What separates the two is the engine the script belongs
//! to, and `crate::shape` gives a run of one of the nine `Plan::Indic` where
//! its face declares the script ([`takes`]).
//!
//! # What a syllable is here
//!
//! *Find next syllable in the input*, transcribed: three patterns over the
//! classes [`Category`] reads off `Indic_Syllabic_Category`, with the
//! specification's notation (`{ }` zero or more, `[ ]` optional, `< | >` one
//! of, `( )` one or two):
//!
//! | Syllable | Pattern |
//! | --- | --- |
//! | Consonant | `{C+[N]+<H+[<ZWNJ\|ZWJ>]\|<ZWNJ\|ZWJ>+H>} + C+[N]+[A] + [< H+[<ZWNJ\|ZWJ>] \| {M}+[N]+[H]>]+[SM]+[(VD)]` |
//! | Vowel-based | `[Ra+H]+V+[N]+[<[<ZWJ\|ZWNJ>]+H+C\|ZWJ+C>]+[{M}+[N]+[H]]+[SM]+[(VD)]` |
//! | Stand-alone, at a word's start only | `[Ra+H]+NBSP+[N]+[<[<ZWJ\|ZWNJ>]+H+C>]+[{M}+[N]+[H]]+[SM]+[(VD)]` |
//!
//! The longest match is taken at each start. Two readings are this crate's,
//! each from a sentence of the same document:
//!
//! - **A nukta may follow each matra.** *Indic clusters are subject to the
//!   following constraints* puts a nukta "on a consonant, matra or independent
//!   vowel", so `{M}+[N]` is read as a matra and its nukta, repeated:
//!   `SHKNDA-2/6` types `JA I NUKTA LENGTH` and its fixture draws one cluster.
//! - **A typed dotted circle carries marks wherever it stands.** The
//!   stand-alone cluster is a word's first, and U+25CC is the base *Invalid
//!   combining marks* puts a stray mark on; a dotted circle typed inside a
//!   word stands for exactly that base, and a second one would be drawn for
//!   its mark if it did not.
//!
//! A sequence no pattern takes that starts with what only follows a base — a
//! nukta, a halant, a matra, a modifier or a Vedic sign — is a broken syllable:
//! it is cut as though a placeholder stood in front of it, and `crate::shape`
//! puts the face's dotted circle there, as *Invalid combining marks* allows.
//! Every other character stands outside every syllable.
//!
//! `CGJ` and the variation selectors change nothing a syllable's grammar
//! reads, and are read through wherever they stand inside one.
//!
//! # What the run is bounded by
//!
//! The walk is linear: each start is tried once per pattern and the walk
//! moves past what the longest took. A broken syllable's dotted circle is
//! spent from `Limits::max_glyphs`, as the Universal Shaping Engine's is.

use crate::unicode::{
    general_class, indic_syllabic, mark_category, GeneralClass, IndicSyllabic, MarkCategory, Script,
};
use crate::universal::ClusterType;

/// The nine scripts the OpenType Indic specifications define, which no table
/// of the Universal Shaping Engine's lists.
const SCRIPTS: [Script; 9] = [
    Script::Bengali,
    Script::Devanagari,
    Script::Gujarati,
    Script::Gurmukhi,
    Script::Kannada,
    Script::Malayalam,
    Script::Oriya,
    Script::Tamil,
    Script::Telugu,
];

/// Whether a run of `script` is one the OpenType Indic model shapes, where its
/// face declares the script: Bengali, Devanagari, Gujarati, Gurmukhi,
/// Kannada, Malayalam, Odia, Tamil or Telugu.
pub(crate) fn takes(script: Script) -> bool {
    SCRIPTS.contains(&script)
}

/// What a character is to *Find next syllable in the input*.
///
/// The specification's classes, read off `Indic_Syllabic_Category`; its
/// `Ra` is a consonant, told apart by [`is_ra`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Category {
    /// `C`: `Consonant`, `Consonant_Dead` and `Consonant_With_Stacker`.
    Consonant,
    /// `V`, an independent vowel.
    Vowel,
    /// `N`, a nukta.
    Nukta,
    /// `H`, a halant: the virama.
    Halant,
    /// `ZWNJ`.
    Zwnj,
    /// `ZWJ`.
    Zwj,
    /// `M`, a matra: `Vowel_Dependent`, with the two signs that hang off a
    /// consonant as a matra does, Gurmukhi's yakash (`Consonant_Medial`) and
    /// Malayalam's two killers that stack nothing (`Pure_Killer`).
    Matra,
    /// `SM`, a syllable modifier: `Bindu`, `Visarga`, `Syllable_Modifier` and
    /// `Gemination_Mark`.
    Modifier,
    /// `VD`, a Vedic sign: `Cantillation_Mark`, and any combining mark the
    /// nine scripts' text carries that has no category of its own.
    Vedic,
    /// `A`, U+0952 DEVANAGARI STRESS SIGN ANUDATTA.
    Anudatta,
    /// `NBSP`: U+00A0, and every other `Consonant_Placeholder`, U+25CC DOTTED
    /// CIRCLE among them.
    Placeholder,
    /// U+0D4E MALAYALAM LETTER DOT REPH, `Consonant_Preceding_Repha`: a reph
    /// typed as one, in front of the consonants it stands on.
    Repha,
    /// `CGJ` and the variation selectors, read through.
    Transparent,
    /// Anything else, outside every syllable.
    #[default]
    Other,
}

/// What `c` is to the syllable grammar.
pub(crate) fn category(c: char) -> Category {
    match c {
        '\u{0952}' => return Category::Anudatta,
        '\u{034F}' | '\u{FE00}'..='\u{FE0F}' => return Category::Transparent,
        _ => {}
    }
    match indic_syllabic(c) {
        IndicSyllabic::Consonant
        | IndicSyllabic::ConsonantDead
        | IndicSyllabic::ConsonantWithStacker => Category::Consonant,
        IndicSyllabic::VowelIndependent => Category::Vowel,
        IndicSyllabic::Nukta => Category::Nukta,
        IndicSyllabic::Virama => Category::Halant,
        IndicSyllabic::NonJoiner => Category::Zwnj,
        IndicSyllabic::Joiner => Category::Zwj,
        IndicSyllabic::VowelDependent
        | IndicSyllabic::ConsonantMedial
        | IndicSyllabic::PureKiller => Category::Matra,
        IndicSyllabic::Bindu
        | IndicSyllabic::Visarga
        | IndicSyllabic::SyllableModifier
        | IndicSyllabic::GeminationMark => Category::Modifier,
        IndicSyllabic::CantillationMark => Category::Vedic,
        IndicSyllabic::ConsonantPlaceholder => Category::Placeholder,
        IndicSyllabic::ConsonantPrecedingRepha => Category::Repha,
        _ if matches!(mark_category(c), Some(MarkCategory::Mn | MarkCategory::Mc)) => {
            Category::Vedic
        }
        _ => Category::Other,
    }
}

/// Whether `c` is its script's RA: the consonant a reph is formed from, and
/// the one the vowel-based and stand-alone syllables' `[Ra+H]` names.
///
/// One for each of the nine scripts, and Assamese's RA beside Bengali's, which
/// the Bengali document's reordering table lists with it.
pub(crate) fn is_ra(c: char) -> bool {
    matches!(
        c,
        '\u{0930}'
            | '\u{09B0}'
            | '\u{09F0}'
            | '\u{0A30}'
            | '\u{0AB0}'
            | '\u{0B30}'
            | '\u{0BB0}'
            | '\u{0C30}'
            | '\u{0CB0}'
            | '\u{0D30}'
    )
}

/// The kinds of syllable *Find next syllable in the input* names, and the
/// broken one *Invalid combining marks* allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Syllable {
    /// A consonant syllable: a halant chain and its main consonant, and what
    /// hangs off it.
    Consonant,
    /// A vowel-based syllable: an independent vowel and what hangs off it.
    Vowel,
    /// A stand-alone cluster: marks on a no-break space, at a word's start,
    /// or on a typed dotted circle.
    StandAlone,
    /// What only follows a base, with none before it: it stands on the face's
    /// dotted circle.
    Broken,
    /// Outside every syllable.
    #[default]
    Other,
}

impl Syllable {
    /// The cluster type `crate::buffer::Buffer` carries for a syllable of this
    /// kind: what the dotted circle is inserted for, and what stands outside
    /// every cluster.
    pub(crate) const fn cluster_type(self) -> ClusterType {
        match self {
            Syllable::Consonant | Syllable::Vowel | Syllable::StandAlone => ClusterType::Standard,
            Syllable::Broken => ClusterType::Broken,
            Syllable::Other => ClusterType::Independent,
        }
    }
}

/// Each character's syllable, numbered from one, and the syllable's kind.
///
/// Zero is "in no syllable", what a character outside every syllable gets,
/// so a space or a danda restricts nothing. The numbering saturates at
/// [`u16::MAX`], as `crate::universal::clusters`' does, and for its reason.
pub(crate) fn syllables(text: &[char]) -> Vec<(u16, Syllable)> {
    let categories: Vec<Category> = text.iter().map(|c| category(*c)).collect();
    let mut out = vec![(0u16, Syllable::Other); text.len()];
    let mut number = 0u16;
    let mut at = 0usize;
    while at < text.len() {
        let (end, kind) = recognise(text, &categories, at);
        // A match always takes the character it starts at.
        let end = end.max(at.saturating_add(1)).min(text.len());
        let numbered = kind != Syllable::Other;
        if numbered {
            number = number.saturating_add(1);
        }
        for slot in out.get_mut(at..end).into_iter().flatten() {
            *slot = (if numbered { number } else { 0 }, kind);
        }
        at = end;
    }
    out
}

/// The syllable that starts at `at`: where it ends, and its kind. The longest
/// pattern wins, and the first listed of two that tie.
fn recognise(text: &[char], categories: &[Category], at: usize) -> (usize, Syllable) {
    let walk = Walk::new(text, categories, at);
    let candidates = [
        (consonant(walk), Syllable::Consonant),
        (vowel(walk), Syllable::Vowel),
        (stand_alone(walk), Syllable::StandAlone),
        (broken(walk), Syllable::Broken),
    ];
    let mut best: Option<(usize, Syllable)> = None;
    for (end, kind) in candidates {
        if let Some(end) = end {
            if best.is_none_or(|(longest, _)| end > longest) {
                best = Some((end, kind));
            }
        }
    }
    best.unwrap_or((at.saturating_add(1), Syllable::Other))
}

/// Whether the character before `at` leaves `at` at a word's start: there is
/// none, or it is no letter, mark or Indic character.
fn starts_word(text: &[char], at: usize) -> bool {
    let Some(previous) = at.checked_sub(1).and_then(|before| text.get(before)) else {
        return true;
    };
    indic_syllabic(*previous) == IndicSyllabic::Other
        && mark_category(*previous).is_none()
        && general_class(*previous) != Some(GeneralClass::Lo)
}

/// A walk over one syllable's characters, reading through the transparent
/// ones.
#[derive(Clone, Copy)]
struct Walk<'a> {
    text: &'a [char],
    categories: &'a [Category],
    /// The next character to read.
    at: usize,
    /// One past the last character taken.
    taken: usize,
}

impl<'a> Walk<'a> {
    const fn new(text: &'a [char], categories: &'a [Category], at: usize) -> Self {
        Self {
            text,
            categories,
            at,
            taken: at,
        }
    }

    /// The next character's position past any transparent one, and its
    /// category.
    fn next(&self) -> Option<(usize, Category)> {
        let mut at = self.at;
        loop {
            let class = self.categories.get(at).copied()?;
            if class != Category::Transparent {
                return Some((at, class));
            }
            at = at.saturating_add(1);
        }
    }

    /// The next character's category.
    fn peek(&self) -> Option<Category> {
        self.next().map(|(_, class)| class)
    }

    /// Whether the next character is its script's RA.
    fn peek_ra(&self) -> bool {
        self.next()
            .and_then(|(at, _)| self.text.get(at))
            .is_some_and(|c| is_ra(*c))
    }

    /// Takes the next character.
    fn take(&mut self) {
        if let Some((at, _)) = self.next() {
            self.at = at.saturating_add(1);
            self.taken = self.at;
        }
    }

    /// Takes the next character where it is `class`.
    fn accept(&mut self, class: Category) -> bool {
        if self.peek() == Some(class) {
            self.take();
            true
        } else {
            false
        }
    }

    /// Takes a joiner, `ZWNJ` or `ZWJ`, where one is next.
    fn accept_joiner(&mut self) -> bool {
        self.accept(Category::Zwnj) || self.accept(Category::Zwj)
    }

    /// One past the last character taken, and the transparent characters
    /// straight after it, which stay with the syllable they follow.
    fn end(&self) -> usize {
        let mut end = self.taken;
        while self.categories.get(end) == Some(&Category::Transparent) {
            end = end.saturating_add(1);
        }
        end
    }
}

/// `[Ra+H]`, taken where both are next.
fn ra_halant(walk: &mut Walk<'_>) {
    let before = *walk;
    if !(walk.peek_ra() && walk.accept(Category::Consonant) && walk.accept(Category::Halant)) {
        *walk = before;
    }
}

/// The tail every pattern shares after its base: `{M}+[N]+[H]` (a nukta on
/// each matra), then `[SM]+[(VD)]`. A consonant syllable's own alternative,
/// `H+[<ZWNJ|ZWJ>]`, is taken where `halant_ends` allows it and a halant is
/// next.
fn tail(walk: &mut Walk<'_>, halant_ends: bool) {
    if halant_ends && walk.accept(Category::Halant) {
        walk.accept_joiner();
    } else {
        while walk.accept(Category::Matra) {
            walk.accept(Category::Nukta);
        }
        walk.accept(Category::Halant);
    }
    walk.accept(Category::Modifier);
    if walk.accept(Category::Vedic) {
        walk.accept(Category::Vedic);
    }
}

/// `{C+[N]+<H+[<ZWNJ|ZWJ>]|<ZWNJ|ZWJ>+H>} + C+[N]+[A] + [< H+[<ZWNJ|ZWJ>] |
/// {M}+[N]+[H]>]+[SM]+[(VD)]`, after a typed dot reph where one is first.
fn consonant(mut walk: Walk<'_>) -> Option<usize> {
    walk.accept(Category::Repha);
    // The halant chain: each consonant linked to the next by a halant, a
    // joiner on either side of it or none. The last link's consonant is the
    // main one where no consonant follows the chain.
    let mut last_link: Option<Walk<'_>> = None;
    loop {
        let start = walk;
        if !walk.accept(Category::Consonant) {
            break;
        }
        walk.accept(Category::Nukta);
        let linked = if walk.accept(Category::Halant) {
            walk.accept_joiner();
            true
        } else {
            let joined = walk;
            if walk.accept_joiner() && walk.accept(Category::Halant) {
                true
            } else {
                walk = joined;
                false
            }
        };
        if !linked {
            walk = start;
            break;
        }
        last_link = Some(start);
    }
    if walk.peek() != Some(Category::Consonant) {
        walk = last_link?;
    }
    walk.accept(Category::Consonant);
    walk.accept(Category::Nukta);
    walk.accept(Category::Anudatta);
    tail(&mut walk, true);
    Some(walk.end())
}

/// `[Ra+H]+V+[N]+[<[<ZWJ|ZWNJ>]+H+C|ZWJ+C>]+[{M}+[N]+[H]]+[SM]+[(VD)]`.
fn vowel(mut walk: Walk<'_>) -> Option<usize> {
    ra_halant(&mut walk);
    if !walk.accept(Category::Vowel) {
        return None;
    }
    walk.accept(Category::Nukta);
    let before = walk;
    walk.accept_joiner();
    if !(walk.accept(Category::Halant) && walk.accept(Category::Consonant)) {
        walk = before;
        if !(walk.accept(Category::Zwj) && walk.accept(Category::Consonant)) {
            walk = before;
        }
    }
    tail(&mut walk, false);
    Some(walk.end())
}

/// `#[Ra+H]+NBSP+[N]+[<[<ZWJ|ZWNJ>]+H+C>]+[{M}+[N]+[H]]+[SM]+[(VD)]`: a
/// placeholder at a word's start, or a typed dotted circle anywhere.
fn stand_alone(mut walk: Walk<'_>) -> Option<usize> {
    let start = walk.at;
    ra_halant(&mut walk);
    let (at, class) = walk.next()?;
    let circle = walk.text.get(at) == Some(&'\u{25CC}');
    if class != Category::Placeholder || !(circle || starts_word(walk.text, start)) {
        return None;
    }
    walk.take();
    walk.accept(Category::Nukta);
    let before = walk;
    walk.accept_joiner();
    if !(walk.accept(Category::Halant) && walk.accept(Category::Consonant)) {
        walk = before;
    }
    tail(&mut walk, false);
    Some(walk.end())
}

/// What only follows a base, with no base before it: read as the consonant
/// syllable's tail after a placeholder, `[N]+[A]` and on.
fn broken(mut walk: Walk<'_>) -> Option<usize> {
    let first = walk.peek()?;
    if !matches!(
        first,
        Category::Nukta
            | Category::Halant
            | Category::Matra
            | Category::Modifier
            | Category::Vedic
            | Category::Anudatta
    ) {
        return None;
    }
    walk.accept(Category::Nukta);
    walk.accept(Category::Anudatta);
    tail(&mut walk, true);
    Some(walk.end())
}

#[cfg(test)]
mod tests {
    use super::{category, is_ra, syllables, takes, Category, Syllable};
    use crate::unicode::Script;

    /// `text`'s syllables.
    fn cut(text: &str) -> Vec<(u16, Syllable)> {
        syllables(&text.chars().collect::<Vec<char>>())
    }

    /// The nine scripts the Indic documents define take the model, and the
    /// scripts the Universal Shaping Engine lists do not.
    #[test]
    fn the_model_takes_the_nine_scripts_the_specifications_define() {
        for script in [
            Script::Bengali,
            Script::Devanagari,
            Script::Gujarati,
            Script::Gurmukhi,
            Script::Kannada,
            Script::Malayalam,
            Script::Oriya,
            Script::Tamil,
            Script::Telugu,
        ] {
            assert!(takes(script), "{script:?}");
        }
        for script in [
            Script::TaiTham,
            Script::Balinese,
            Script::Sinhala,
            Script::Myanmar,
            Script::Latin,
        ] {
            assert!(!takes(script), "{script:?}");
        }
    }

    /// Each class, read off `Indic_Syllabic_Category` on a Kannada or
    /// Devanagari character.
    #[test]
    fn each_class_is_the_syllabic_category() {
        for (c, expected) in [
            ('\u{0C95}', Category::Consonant),   // KANNADA LETTER KA
            ('\u{0CDD}', Category::Consonant),   // KANNADA LETTER NAKAARA POLLU, dead
            ('\u{0CF1}', Category::Consonant),   // KANNADA SIGN JIHVAMULIYA, with stacker
            ('\u{0C85}', Category::Vowel),       // KANNADA LETTER A
            ('\u{0CBC}', Category::Nukta),       // KANNADA SIGN NUKTA
            ('\u{0CCD}', Category::Halant),      // KANNADA SIGN VIRAMA
            ('\u{200C}', Category::Zwnj),        // ZERO WIDTH NON-JOINER
            ('\u{200D}', Category::Zwj),         // ZERO WIDTH JOINER
            ('\u{0CBE}', Category::Matra),       // KANNADA VOWEL SIGN AA
            ('\u{0A75}', Category::Matra),       // GURMUKHI SIGN YAKASH
            ('\u{0D3B}', Category::Matra),       // MALAYALAM SIGN VERTICAL BAR VIRAMA
            ('\u{0C82}', Category::Modifier),    // KANNADA SIGN ANUSVARA
            ('\u{0C83}', Category::Modifier),    // KANNADA SIGN VISARGA
            ('\u{0A71}', Category::Modifier),    // GURMUKHI ADDAK
            ('\u{0951}', Category::Vedic),       // DEVANAGARI STRESS SIGN UDATTA
            ('\u{0953}', Category::Vedic),       // DEVANAGARI GRAVE ACCENT, a mark
            ('\u{0952}', Category::Anudatta),    // DEVANAGARI STRESS SIGN ANUDATTA
            ('\u{00A0}', Category::Placeholder), // NO-BREAK SPACE
            ('\u{25CC}', Category::Placeholder), // DOTTED CIRCLE
            ('\u{0D4E}', Category::Repha),       // MALAYALAM LETTER DOT REPH
            ('\u{034F}', Category::Transparent), // COMBINING GRAPHEME JOINER
            ('\u{FE00}', Category::Transparent), // VARIATION SELECTOR-1
            ('\u{0CE6}', Category::Other),       // KANNADA DIGIT ZERO
            ('\u{0964}', Category::Other),       // DEVANAGARI DANDA
            (' ', Category::Other),
        ] {
            assert_eq!(category(c), expected, "U+{:04X}", c as u32);
        }
        for ra in ['\u{0930}', '\u{09B0}', '\u{09F0}', '\u{0CB0}', '\u{0D30}'] {
            assert!(is_ra(ra) && category(ra) == Category::Consonant);
        }
        assert!(!is_ra('\u{0C95}'));
    }

    /// The consonant syllable: its halant chain, its main consonant and what
    /// hangs off it, and the main consonant's own halant where nothing
    /// follows it.
    #[test]
    fn a_consonant_syllable_takes_its_halant_chain_and_its_matras() {
        use Syllable::Consonant;
        // `SHKNDA-2/1`, NA VIRAMA NA AA: one syllable.
        assert_eq!(cut("\u{0CA8}\u{0CCD}\u{0CA8}\u{0CBE}"), [(1, Consonant); 4]);
        // `SHKNDA-2/8`'s second syllable, NA VIRAMA PHA VIRAMA LA E.
        assert_eq!(
            cut("\u{0CA8}\u{0CCD}\u{0CAB}\u{0CCD}\u{0CB2}\u{0CC6}"),
            [(1, Consonant); 6]
        );
        // `SHKNDA-2/12`: MA AA, then RA VIRAMA CHA VIRAMA, the chain ending in
        // the halant its last consonant takes.
        assert_eq!(
            cut("\u{0CAE}\u{0CBE}\u{0CB0}\u{0CCD}\u{0C9A}\u{0CCD}"),
            [
                (1, Consonant),
                (1, Consonant),
                (2, Consonant),
                (2, Consonant),
                (2, Consonant),
                (2, Consonant)
            ]
        );
        // `SHKNDA-3/31`'s last: SA VIRAMA ZWNJ, the joiner after the halant.
        assert_eq!(cut("\u{0CB8}\u{0CCD}\u{200C}"), [(1, Consonant); 3]);
        // A nukta on each matra, `SHKNDA-2/6`'s JA I NUKTA LENGTH, and a
        // modifier and two Vedic signs to close it.
        assert_eq!(
            cut("\u{0C9C}\u{0CBF}\u{0CBC}\u{0CD5}\u{0C82}"),
            [(1, Consonant); 5]
        );
        assert_eq!(
            cut("\u{0915}\u{093E}\u{0902}\u{0951}\u{0951}"),
            [(1, Consonant); 5]
        );
        // A joiner on either side of a halant links the chain.
        assert_eq!(cut("\u{0915}\u{200D}\u{094D}\u{0937}"), [(1, Consonant); 4]);
        // Two consonants with nothing between them are two syllables.
        assert_eq!(cut("\u{0C95}\u{0C95}"), [(1, Consonant), (2, Consonant)]);
    }

    /// The vowel-based syllable: an independent vowel, one consonant a
    /// halant joins to it, and its tail. `SHKNDA-3/31` opens with one,
    /// `AA VIRAMA YA`.
    #[test]
    fn a_vowel_based_syllable_takes_one_consonant_through_a_halant() {
        use Syllable::{Consonant, Vowel};
        assert_eq!(cut("\u{0C86}\u{0CCD}\u{0CAF}"), [(1, Vowel); 3]);
        // A reph on the vowel, and a matra and a modifier after it.
        assert_eq!(cut("\u{0930}\u{094D}\u{0905}\u{0902}"), [(1, Vowel); 4]);
        // Only one consonant joins: a second halant link starts nothing of
        // the vowel's, and the next consonant is a syllable of its own.
        assert_eq!(
            cut("\u{0C86}\u{0CCD}\u{0CAF}\u{0CCD}\u{0C95}"),
            [
                (1, Vowel),
                (1, Vowel),
                (1, Vowel),
                (1, Vowel),
                (2, Consonant)
            ]
        );
    }

    /// The stand-alone cluster: marks on a no-break space at a word's start,
    /// and on a typed dotted circle anywhere.
    #[test]
    fn a_stand_alone_cluster_stands_on_a_placeholder_at_a_words_start() {
        use Syllable::{Broken, Consonant, Other, StandAlone};
        // NBSP I: the matra on its own, drawn on the space and not on a
        // dotted circle.
        assert_eq!(cut("\u{00A0}\u{0CBF}"), [(1, StandAlone); 2]);
        assert_eq!(
            cut(" \u{00A0}\u{0CBF}"),
            [(0, Other), (1, StandAlone), (1, StandAlone)]
        );
        // NBSP ZWJ VIRAMA RA, a below-base form shown alone.
        assert_eq!(
            cut("\u{00A0}\u{200D}\u{0CCD}\u{0CB0}"),
            [(1, StandAlone); 4]
        );
        // Inside a word a no-break space is no base, and the matra after it is
        // broken.
        assert_eq!(
            cut("\u{0C95}\u{00A0}\u{0CBF}"),
            [(1, Consonant), (0, Other), (2, Broken)]
        );
        // A typed dotted circle carries its mark wherever it stands.
        assert_eq!(
            cut("\u{0C95}\u{25CC}\u{0CBF}"),
            [(1, Consonant), (2, StandAlone), (2, StandAlone)]
        );
    }

    /// What only follows a base, with none before it, is one broken syllable
    /// for each such run of marks, whatever starts it.
    #[test]
    fn a_sequence_no_pattern_takes_is_a_broken_syllable() {
        use Syllable::{Broken, Consonant, Other};
        // A matra with no base, and a matra and a modifier: one broken
        // syllable each, the modifier with its matra.
        assert_eq!(cut("\u{0CBF}"), [(1, Broken)]);
        assert_eq!(cut("\u{0CBF}\u{0C82}"), [(1, Broken); 2]);
        // A second modifier after a syllable's one is broken.
        assert_eq!(
            cut("\u{0C95}\u{0C82}\u{0C82}"),
            [(1, Consonant), (1, Consonant), (2, Broken)]
        );
        // A halant, a nukta and a Vedic sign each break a syllable alike.
        for mark in ['\u{0CCD}', '\u{0CBC}', '\u{0951}'] {
            assert_eq!(cut(&format!(" {mark}")), [(0, Other), (1, Broken)]);
        }
        // A joiner on its own is no mark and stands outside every syllable.
        assert_eq!(cut("\u{200D}"), [(0, Other)]);
    }

    /// What is not part of any pattern is in no syllable, and the transparent
    /// characters stay with the syllable they stand in or after.
    #[test]
    fn what_no_pattern_takes_is_in_no_syllable() {
        use Syllable::{Consonant, Other};
        assert_eq!(
            cut("\u{0C95} \u{0CE6}\u{0964}a"),
            [
                (1, Consonant),
                (0, Other),
                (0, Other),
                (0, Other),
                (0, Other)
            ]
        );
        assert_eq!(
            cut("\u{0C95}\u{034F}\u{0CCD}\u{0C95}\u{FE00}"),
            [(1, Consonant); 5]
        );
    }
}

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

use crate::common::Tag;
use crate::unicode::{
    canonical_decomposition, general_class, indic_positional, indic_syllabic, mark_category,
    GeneralClass, IndicPositional, IndicSyllabic, MarkCategory, Script,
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
pub(crate) fn starts_word(text: &[char], at: usize) -> bool {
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

// --- initial reordering (FT-08.13) ----------------------------------------

/// Where a member of a syllable stands once initial reordering has put it in
/// place, in the order members are drawn.
///
/// *Identify key positions inside syllable* gives the structure — `Reph +
/// HalfConsonant(s) + MainConsonant(s) + BelowBaseConsonant(s) +
/// PostBaseConsonant(s) + PreBaseReorderingRa + MatrasAndSigns`, each
/// consonant part with its halants and nuktas — and *Decompose and reorder
/// Matras* puts each matra and sign by its script's *Character reordering
/// classes*: before the first half form, after the main consonant, after the
/// subjoined consonants, after the post-base ones. A matra's class is its
/// position here, and a reph's class ([`reph_position`]) is read at final
/// reordering ([`final_order`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Position {
    /// The reph: RA and its halant opening the syllable, or a typed dot reph.
    /// It stays first until final reordering moves it.
    Reph,
    /// A pre-base matra: class `BeforeHalf`, and Tamil's and Malayalam's
    /// `BeforeMain`, both "before first half form in the syllable".
    PreBaseMatra,
    /// A consonant before the main one, with its nukta, its halant and a
    /// joiner after it.
    Half,
    /// The main consonant — or the independent vowel or placeholder a
    /// syllable stands on — and its nukta.
    Base,
    /// A matra of class `AfterMain`.
    AfterMain,
    /// A matra or sign of class `BeforeSubscript`.
    BeforeSubscript,
    /// A below-base consonant, with the halant before it.
    BelowBase,
    /// A matra or sign of class `AfterSubscript`.
    AfterSubscript,
    /// The class `BeforePostscript`, which only a reph takes
    /// ([`reph_position`]).
    BeforePostscript,
    /// A post-base consonant, with the halant before it, and a pre-base
    /// reordering one where it has no below-base form.
    PostBase,
    /// A matra or sign of class `AfterPostscript`.
    AfterPostscript,
    /// A syllable modifier or Vedic sign that no class moves: last, where the
    /// grammar puts it.
    #[default]
    Modifier,
}

/// Each script's *Character reordering classes*, transcribed from its
/// document: the matras and signs it lists, by the position their class puts
/// them in. A character a table does not list is placed by [`class`]. RA,
/// the reph, is [`reph_position`]'s.
static CLASSES: &[(u32, u32, Position)] = {
    use Position::{AfterMain, AfterPostscript, AfterSubscript, BeforeSubscript, PreBaseMatra};
    &[
        // Devanagari: 093F BeforeHalf; 0945-0948, 0941-0944, 0962, 0963,
        // 093E, 0940, 0949-094C AfterSubscript.
        (0x093E, 0x093E, AfterSubscript),
        (0x093F, 0x093F, PreBaseMatra),
        (0x0940, 0x094C, AfterSubscript),
        (0x0962, 0x0963, AfterSubscript),
        // Bengali: 09BF, 09C7, 09C8 BeforeHalf; 09C1-09C4, 09E2, 09E3
        // AfterSubscript; 09BE, 09C0, 09D7 and 0981 AfterPostscript.
        (0x0981, 0x0981, AfterPostscript),
        (0x09BE, 0x09BE, AfterPostscript),
        (0x09BF, 0x09BF, PreBaseMatra),
        (0x09C0, 0x09C0, AfterPostscript),
        (0x09C1, 0x09C4, AfterSubscript),
        (0x09C7, 0x09C8, PreBaseMatra),
        (0x09D7, 0x09D7, AfterPostscript),
        (0x09E2, 0x09E3, AfterSubscript),
        // Gurmukhi: 0A3F BeforeHalf; 0A47, 0A48, 0A4B, 0A4C AfterSubscript;
        // 0A41, 0A42, 0A3E, 0A40 and 0A01, 0A02, 0A70, 0A71 AfterPostscript.
        (0x0A01, 0x0A02, AfterPostscript),
        (0x0A3E, 0x0A3E, AfterPostscript),
        (0x0A3F, 0x0A3F, PreBaseMatra),
        (0x0A40, 0x0A42, AfterPostscript),
        (0x0A47, 0x0A48, AfterSubscript),
        (0x0A4B, 0x0A4C, AfterSubscript),
        (0x0A70, 0x0A71, AfterPostscript),
        // Gujarati: 0ABF BeforeHalf; 0AC5, 0AC7, 0AC8 AfterSubscript (the
        // document's table prints the middle one as "0AC"); 0AC1-0AC4, 0AE2,
        // 0AE3, 0ABE, 0AC0, 0AC9, 0ACB, 0ACC AfterPostscript.
        (0x0ABE, 0x0ABE, AfterPostscript),
        (0x0ABF, 0x0ABF, PreBaseMatra),
        (0x0AC0, 0x0AC4, AfterPostscript),
        (0x0AC5, 0x0AC5, AfterSubscript),
        (0x0AC7, 0x0AC8, AfterSubscript),
        (0x0AC9, 0x0AC9, AfterPostscript),
        (0x0ACB, 0x0ACC, AfterPostscript),
        (0x0AE2, 0x0AE3, AfterPostscript),
        // Odia: 0B47 BeforeHalf; 0B3F, 0B56 AfterMain; 0B41-0B43
        // AfterSubscript; 0B3E, 0B40, 0B57 AfterPostscript; 0B01
        // BeforeSubscript.
        (0x0B01, 0x0B01, BeforeSubscript),
        (0x0B3E, 0x0B3E, AfterPostscript),
        (0x0B3F, 0x0B3F, AfterMain),
        (0x0B40, 0x0B40, AfterPostscript),
        (0x0B41, 0x0B43, AfterSubscript),
        (0x0B47, 0x0B47, PreBaseMatra),
        (0x0B56, 0x0B56, AfterMain),
        (0x0B57, 0x0B57, AfterPostscript),
        // Tamil: 0BC6-0BC8 BeforeMain; 0BC0 AfterSubscript; 0BBF, 0BC1, 0BC2,
        // 0BBE, 0BD7 AfterPostscript.
        (0x0BBE, 0x0BBF, AfterPostscript),
        (0x0BC0, 0x0BC0, AfterSubscript),
        (0x0BC1, 0x0BC2, AfterPostscript),
        (0x0BC6, 0x0BC8, PreBaseMatra),
        (0x0BD7, 0x0BD7, AfterPostscript),
        // Telugu: 0C3E, 0C3F, 0C40, 0C46, 0C47, 0C4A-0C4C, 0C55, 0C56, 0C41,
        // 0C42 BeforeSubscript; 0C43, 0C44 AfterSubscript.
        (0x0C3E, 0x0C42, BeforeSubscript),
        (0x0C43, 0x0C44, AfterSubscript),
        (0x0C46, 0x0C47, BeforeSubscript),
        (0x0C4A, 0x0C4C, BeforeSubscript),
        (0x0C55, 0x0C56, BeforeSubscript),
        // Kannada: 0CBF, 0CC6, 0CCC, 0CBE, 0CE2, 0CE3, 0CC1, 0CC2
        // BeforeSubscript; 0CC3, 0CC4, 0CD5, 0CD6 AfterSubscript.
        (0x0CBE, 0x0CBF, BeforeSubscript),
        (0x0CC1, 0x0CC2, BeforeSubscript),
        (0x0CC3, 0x0CC4, AfterSubscript),
        (0x0CC6, 0x0CC6, BeforeSubscript),
        (0x0CCC, 0x0CCC, BeforeSubscript),
        (0x0CD5, 0x0CD6, AfterSubscript),
        (0x0CE2, 0x0CE3, BeforeSubscript),
        // Malayalam: 0D46, 0D47, 0D48 BeforeMain; 0D3E-0D43, 0D57
        // AfterPostscript.
        (0x0D3E, 0x0D43, AfterPostscript),
        (0x0D46, 0x0D48, PreBaseMatra),
        (0x0D57, 0x0D57, AfterPostscript),
    ]
};

/// The position a table of [`CLASSES`] lists `c` at.
fn listed(c: char) -> Option<Position> {
    let code = c as u32;
    CLASSES
        .iter()
        .find(|(first, last, _)| (*first..=*last).contains(&code))
        .map(|(_, _, position)| *position)
}

/// Where initial reordering puts a matra or a sign of `category`: its
/// script's class; for a two- or three-part matra the face could not
/// decompose, the class of its first part, since *Indic clusters are subject
/// to the following constraints* treats "a composite matra ... as belonging
/// to all the classes from which its components belong" and the first is
/// drawn first; for a matra no table lists, before the half forms where
/// `Indic_Positional_Category` draws it left of its base, and where it was
/// typed otherwise. Every other member is placed by [`initial`], and a sign
/// no table lists stays last.
fn class(c: char, category: Category) -> Position {
    if !matches!(
        category,
        Category::Matra | Category::Modifier | Category::Vedic
    ) {
        return Position::Modifier;
    }
    if let Some(position) = listed(c) {
        return position;
    }
    let first_part = canonical_decomposition(c).and_then(|parts| parts.first().copied());
    if let Some(position) = first_part.and_then(listed) {
        return position;
    }
    match category {
        Category::Matra if indic_positional(c) == IndicPositional::Left => Position::PreBaseMatra,
        Category::Matra => Position::AfterPostscript,
        _ => Position::Modifier,
    }
}

/// What the OpenType Indic model reads of a member of a syllable, carried on
/// its glyph through every substitution (`crate::buffer::Buffer::set_indic`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// Its character's class.
    pub(crate) category: Category,
    /// Whether its character is its script's RA ([`is_ra`]).
    pub(crate) ra: bool,
    /// Its position: a matra's or a sign's class until [`initial`] places
    /// the syllable, and after it the position it gave.
    pub(crate) position: Position,
    /// Whether its syllable starts a word ([`starts_word`]), which is where
    /// Bengali's `init` reaches a pre-base matra.
    pub(crate) opens_word: bool,
    /// Whether the glyph is what the face's `pref` made of a pre-base
    /// reordering consonant and its halant, which final reordering moves.
    pub(crate) pref: bool,
}

impl Place {
    /// The place of `c`, in a syllable that starts a word or not.
    pub(crate) fn of(c: char, opens_word: bool) -> Place {
        let category = category(c);
        Place {
            category,
            ra: is_ra(c),
            position: class(c, category),
            opens_word,
            pref: false,
        }
    }
}

/// A form a consonant may take, which the face's features say it does or
/// not: *Retrieving dynamic character properties*.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Form {
    /// A reph, `rphf`.
    Reph,
    /// A pre-base reordering form, `pref`.
    PreBase,
    /// A below-base form, `blwf`.
    BelowBase,
    /// A post-base form, `pstf`.
    PostBase,
}

impl Form {
    /// The feature that forms it.
    pub(crate) const fn feature(self) -> Tag {
        match self {
            Form::Reph => Tag::new(b"rphf"),
            Form::PreBase => Tag::new(b"pref"),
            Form::BelowBase => Tag::new(b"blwf"),
            Form::PostBase => Tag::new(b"pstf"),
        }
    }

    /// Whether the feature is asked of a consonant and the halant after it,
    /// as `rphf` is, rather than of a halant and the consonant after it, as
    /// `pref`, `blwf` and `pstf` are — in the version-2 model; "for fonts that
    /// support the old implementation, all features are applied to Consonant
    /// + Halant sequences".
    pub(crate) const fn consonant_first(self) -> bool {
        matches!(self, Form::Reph)
    }
}

/// The positional features a member of a syllable is offered, each a mask
/// bit `crate::shape` gives its glyph, so that a feature reaches one position
/// of a syllable and not all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Offered {
    /// `rphf`: the syllable-initial RA and its halant, where they are a reph.
    pub(crate) reph: bool,
    /// `half`: the consonants before the main one, with their halants,
    /// unless a `ZWNJ` follows the halant.
    pub(crate) half: bool,
    /// `blwf`: the halant and consonant pairs after the main consonant.
    pub(crate) below: bool,
    /// `pstf`: the same pairs.
    pub(crate) post: bool,
    /// `pref`: the pre-base reordering consonant and its halant.
    pub(crate) pref: bool,
    /// `init`: a Bengali pre-base matra in a syllable that starts a word.
    pub(crate) initial: bool,
}

/// What initial reordering decides for one syllable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Initial {
    /// Each member's position, in the order the members came.
    pub(crate) positions: Vec<Position>,
    /// The features each member is offered, in the same order.
    pub(crate) offered: Vec<Offered>,
    /// The order the members are put in: the member drawn `n`th is
    /// `order[n]`.
    pub(crate) order: Vec<usize>,
    /// Whether the syllable opens with a typed dot reph, a reph already.
    pub(crate) typed_reph: bool,
}

/// *Reorder characters*, steps 1 to 3, over one syllable's members, each
/// with its glyph: the reph, the base consonant, each member's position, the
/// features each is offered, and the order the syllable is put in.
///
/// `forms` answers whether a consonant's glyph takes a form, given the halant
/// glyph beside it — the face's answer, which `crate::shape` asks through
/// `Layout::would_substitute`. `old_model` is a face that declares only the
/// original script tag, whose below- and post-base features are written for a
/// consonant and then its halant, so each such pair is put in that order.
///
/// - **The reph** is RA and a halant opening the syllable, no joiner after
///   them, a consonant, vowel or placeholder later in it, and the face giving
///   RA a reph form; or a typed dot reph. A joiner after the halant "should
///   prevent formation and re-ordering of reph".
/// - **The base**, step 1: the independent vowel or placeholder a vowel-based
///   or stand-alone syllable stands on, or a broken one's dotted circle;
///   otherwise "starting from the end of the syllable, move backwards until a
///   consonant is found that does not have a below-base or post-base form
///   (post-base forms have to follow below-base forms), or that is not a
///   pre-base reordering Ra, or arrive at the first consonant", the reph's RA
///   no candidate. A consonant has a below-base, post-base or pre-base form
///   only where a halant stands right before it, the halant and consonant
///   pair the features are written for.
/// - **The positions**, step 2: the consonants before the base are half
///   forms, those after it below-base or post-base by their forms; a halant
///   goes with the consonant after it where it opens a pair after the base
///   and with what is before it otherwise; a nukta, a joiner and the
///   anudatta go with what is before them; each matra and sign at its class.
///   The members are sorted by position, those of one position keeping their
///   order, and step 3 then puts a nukta before a halant or a Vedic sign it
///   follows.
/// - **The offers**: see [`Offered`].
///
/// A syllable with no base — a broken one where the face has no dotted
/// circle — is left as it came, offered nothing.
pub(crate) fn initial(
    members: &[(Place, u16)],
    script: Script,
    old_model: bool,
    forms: &mut dyn FnMut(Form, u16, u16) -> bool,
) -> Initial {
    let count = members.len();
    let category = |at: usize| members.get(at).map(|(place, _)| place.category);
    let glyph = |at: usize| members.get(at).map_or(0, |(_, glyph)| *glyph);
    let based = |at: usize| {
        matches!(
            category(at),
            Some(Category::Consonant | Category::Vowel | Category::Placeholder)
        )
    };
    let mut positions: Vec<Position> = members.iter().map(|(place, _)| place.position).collect();
    let mut offered = vec![Offered::default(); count];
    let unmoved: Vec<usize> = (0..count).collect();

    // The reph.
    let typed_reph = category(0) == Some(Category::Repha);
    let formed_reph = !typed_reph
        && members
            .first()
            .is_some_and(|(place, _)| place.category == Category::Consonant && place.ra)
        && category(1) == Some(Category::Halant)
        && !matches!(category(2), Some(Category::Zwj | Category::Zwnj))
        && (2..count).any(based)
        && forms(Form::Reph, glyph(0), glyph(1));
    let start = if typed_reph {
        1
    } else if formed_reph {
        2
    } else {
        0
    };
    for slot in positions.iter_mut().take(start) {
        *slot = Position::Reph;
    }
    if formed_reph {
        for offer in offered.iter_mut().take(2) {
            offer.reph = true;
        }
    }

    // The base, and the forms of the consonants after it. A consonant has a
    // below-base, post-base or pre-base form only where a halant stands right
    // before it.
    let ask = |at: usize, forms: &mut dyn FnMut(Form, u16, u16) -> bool| -> (bool, bool, bool) {
        let halant = at.saturating_sub(1);
        if at <= start || category(halant) != Some(Category::Halant) {
            return (false, false, false);
        }
        let (consonant, halant) = (glyph(at), glyph(halant));
        (
            forms(Form::BelowBase, consonant, halant),
            forms(Form::PostBase, consonant, halant),
            forms(Form::PreBase, consonant, halant),
        )
    };
    let mut after: Vec<(usize, Position)> = Vec::new();
    let mut pref: Option<usize> = None;
    let consonants: Vec<usize> = (start..count)
        .filter(|at| category(*at) == Some(Category::Consonant))
        .collect();
    let stands_on = (start..count)
        .find(|at| matches!(category(*at), Some(Category::Vowel | Category::Placeholder)));
    let base = if let Some(base) = stands_on {
        for &at in consonants.iter().filter(|at| **at > base) {
            let (below, _, is_pref) = ask(at, forms);
            after.push((
                at,
                if below {
                    Position::BelowBase
                } else {
                    Position::PostBase
                },
            ));
            if is_pref && pref.is_none() {
                pref = Some(at);
            }
        }
        Some(base)
    } else if let Some(&first) = consonants.first() {
        let mut base = first;
        let mut seen_below = false;
        for &at in consonants.iter().rev() {
            if at == first {
                break;
            }
            let (below, post, is_pref) = ask(at, forms);
            let position = if below {
                seen_below = true;
                Position::BelowBase
            } else if (post && !seen_below) || is_pref {
                Position::PostBase
            } else {
                base = at;
                break;
            };
            after.push((at, position));
            if is_pref && pref.is_none() {
                pref = Some(at);
            }
        }
        Some(base)
    } else {
        None
    };
    let Some(base) = base else {
        return Initial {
            positions,
            offered,
            order: unmoved,
            typed_reph,
        };
    };

    // Each member's position: the consonants, vowels and placeholders first,
    // then the halants, which take the consonant after them, then what goes
    // with whatever is before it.
    let of_consonant = |at: usize| {
        after
            .iter()
            .find(|(consonant, _)| *consonant == at)
            .map_or(Position::PostBase, |(_, position)| *position)
    };
    for (at, slot) in positions.iter_mut().enumerate().skip(start) {
        if based(at) {
            *slot = match at.cmp(&base) {
                core::cmp::Ordering::Less => Position::Half,
                core::cmp::Ordering::Equal => Position::Base,
                core::cmp::Ordering::Greater => of_consonant(at),
            };
        }
    }
    for at in start..count {
        let previous = at
            .checked_sub(1)
            .filter(|before| *before >= start)
            .and_then(|before| positions.get(before).copied())
            .unwrap_or(Position::Base);
        let placed = match category(at) {
            Some(Category::Halant) => {
                let next = (at.saturating_add(1)..count).find(|next| {
                    !matches!(
                        category(*next),
                        Some(Category::Zwj | Category::Zwnj | Category::Transparent)
                    )
                });
                match next {
                    Some(next) if at > base && category(next) == Some(Category::Consonant) => {
                        positions.get(next).copied()
                    }
                    _ => Some(previous),
                }
            }
            Some(
                Category::Nukta
                | Category::Zwj
                | Category::Zwnj
                | Category::Transparent
                | Category::Anudatta
                | Category::Repha
                | Category::Other,
            ) => Some(previous),
            _ => None,
        };
        if let (Some(placed), Some(slot)) = (placed, positions.get_mut(at)) {
            *slot = placed;
        }
    }

    // The offers.
    for (at, offer) in offered.iter_mut().enumerate().take(base).skip(start) {
        offer.half = positions.get(at) == Some(&Position::Half);
    }
    // A half form is refused a consonant whose halant a `ZWNJ` follows: the
    // whole group, from its consonant to the joiner.
    for at in start..base {
        if category(at) != Some(Category::Zwnj) {
            continue;
        }
        let mut back = at;
        loop {
            if let Some(offer) = offered.get_mut(back) {
                offer.half = false;
            }
            if back <= start || category(back) == Some(Category::Consonant) {
                break;
            }
            back -= 1;
        }
    }
    for (at, offer) in offered.iter_mut().enumerate().skip(base.saturating_add(1)) {
        if matches!(
            positions.get(at),
            Some(Position::BelowBase | Position::PostBase)
        ) {
            offer.below = true;
            offer.post = true;
        }
    }
    if let Some(at) = pref {
        let halant = at.saturating_sub(1);
        let pair = if category(halant) == Some(Category::Halant) {
            halant..at.saturating_add(1)
        } else {
            at..at.saturating_add(1)
        };
        for offer in offered.get_mut(pair).into_iter().flatten() {
            offer.pref = true;
        }
    }
    if script == Script::Bengali && members.first().is_some_and(|(place, _)| place.opens_word) {
        for (offer, position) in offered.iter_mut().zip(&positions) {
            offer.initial = *position == Position::PreBaseMatra;
        }
    }

    // The order: sorted by position, a position's members in the order they
    // came; then a nukta before the halant or Vedic sign it follows, and an
    // original-model face's halant after the below- or post-base consonant it
    // precedes.
    let mut order = unmoved;
    crate::sort::by_key(&mut order, |at| {
        positions.get(*at).copied().unwrap_or_default()
    });
    for n in 1..count {
        let Some(pair) = order.get_mut(n - 1..=n) else {
            continue;
        };
        let (first, second) = match pair {
            [first, second] => (*first, *second),
            _ => continue,
        };
        let nukta_late = category(second) == Some(Category::Nukta)
            && matches!(category(first), Some(Category::Halant | Category::Vedic));
        let pair_after_base = old_model
            && category(first) == Some(Category::Halant)
            && category(second) == Some(Category::Consonant)
            && matches!(
                positions.get(second),
                Some(Position::BelowBase | Position::PostBase)
            );
        if nukta_late || pair_after_base {
            pair.reverse();
        }
    }
    Initial {
        positions,
        offered,
        order,
        typed_reph,
    }
}

// --- final reordering (FT-08.14) ------------------------------------------

/// Where each script's reph goes, its document's *Character reordering
/// classes* row for RA: Devanagari's and Gujarati's `BeforePostscript`,
/// Bengali's `AfterSubscript`, Gurmukhi's `BeforeSubscript`, Odia's and
/// Malayalam's `AfterMain`, and Kannada's, Tamil's and Telugu's
/// `AfterPostscript`.
pub(crate) fn reph_position(script: Script) -> Position {
    match script {
        Script::Devanagari | Script::Gujarati => Position::BeforePostscript,
        Script::Bengali => Position::AfterSubscript,
        Script::Gurmukhi => Position::BeforeSubscript,
        Script::Oriya | Script::Malayalam => Position::AfterMain,
        _ => Position::AfterPostscript,
    }
}

/// What final reordering reads of a glyph of a syllable once the basic
/// shaping forms have run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// Its place: a substitution's output keeps its input's, a ligature its
    /// first component's.
    pub(crate) place: Place,
    /// Whether it is the syllable's reph, what `rphf` made or a typed dot
    /// reph.
    pub(crate) repha: bool,
    /// Whether it is a ligature of more than one glyph; a halant that is one
    /// is no standalone halant.
    pub(crate) ligature: bool,
}

impl Settled {
    /// A glyph the main consonant can be: a consonant, an independent vowel
    /// or a placeholder, or a ligature that starts with one.
    const fn based(self) -> bool {
        matches!(
            self.place.category,
            Category::Consonant | Category::Vowel | Category::Placeholder
        )
    }

    /// A halant that is a glyph of its own: one no basic form took into a
    /// ligature, which says its consonant took no half form.
    const fn standalone_halant(self) -> bool {
        matches!(self.place.category, Category::Halant) && !self.ligature
    }

    /// A joiner.
    const fn joiner(self) -> bool {
        matches!(self.place.category, Category::Zwj | Category::Zwnj)
    }

    /// A matra, a syllable modifier or a Vedic sign.
    const fn sign(self) -> bool {
        matches!(
            self.place.category,
            Category::Matra | Category::Modifier | Category::Vedic | Category::Anudatta
        )
    }
}

/// *Reorder characters*, step 4, final reordering, over one syllable's glyphs
/// after the basic shaping forms: the order they are put in before the
/// presentation forms run, the glyph drawn `n`th being `order[n]`.
///
/// The main consonant is the last glyph that initial reordering put at the
/// base or before it and that a consonant, vowel or placeholder starts — a
/// conjunct of half forms and the base is one glyph standing at the first
/// one's place — the reph aside. A standalone halant is one no basic form
/// took into a ligature: its consonant took no half form.
///
/// - **Reorder matras.** A pre-base matra is moved "after last standalone
///   halant glyph, after initial matra position and before the main
///   consonant", and after a `ZWJ` or `ZWNJ` that follows that halant; with
///   no such halant it stays where initial reordering put it.
/// - **Reorder reph**, to its script's class ([`reph_position`]): where the
///   class is not after the post-base forms, after the first standalone
///   halant between the first consonant after the reph and the main one, and
///   after a joiner that follows it; else, for a class after the main
///   consonant, before the first consonant after it not ligated with it and
///   not a pre-base reordering one, and for a class before the post-base
///   forms, before the first post-base one; else "immediately before the
///   first post-base matra, syllable modifier sign or vedic sign that has a
///   reordering class *after* the intended reph position", so that a matra
///   of the reph's own class is passed over; "otherwise, ... to the end of
///   the syllable".
/// - **Reorder pre-base reordering consonants.** Only a glyph `pref` made
///   ([`Place::pref`]) is moved: after the last standalone halant before the
///   main consonant and after the pre-base matra and reph positions, and
///   after a joiner that follows it, or "immediately before main consonant"
///   where there is no such halant.
///
/// A syllable with no main consonant — a broken one where the face has no
/// dotted circle — is left as it is.
pub(crate) fn final_order(glyphs: &[Settled], script: Script) -> Vec<usize> {
    let mut order: Vec<usize> = (0..glyphs.len()).collect();
    let settled = |order: &[usize], n: usize| -> Settled {
        order
            .get(n)
            .and_then(|at| glyphs.get(*at))
            .copied()
            .unwrap_or_default()
    };
    let main = |order: &[usize]| {
        (0..order.len()).rev().find(|n| {
            let glyph = settled(order, *n);
            glyph.place.position <= Position::Base && !glyph.repha && glyph.based()
        })
    };
    // Past a halant at `n`, and past a joiner straight after it.
    let past = |order: &[usize], n: usize| {
        let next = n.saturating_add(1);
        if settled(order, next).joiner() {
            next.saturating_add(1)
        } else {
            next
        }
    };

    // Reorder matras.
    if let Some(base) = main(&order) {
        let matras: Vec<usize> = (0..base)
            .filter(|n| settled(&order, *n).place.position == Position::PreBaseMatra)
            .collect();
        if let Some(last) = matras.last().copied() {
            let halant = (last.saturating_add(1)..base)
                .rev()
                .find(|n| settled(&order, *n).standalone_halant());
            if let Some(halant) = halant {
                let target = past(&order, halant);
                let moving: Vec<usize> = matras
                    .iter()
                    .filter_map(|n| order.get(*n).copied())
                    .collect();
                order.retain(|at| !moving.contains(at));
                let at = target.saturating_sub(moving.len()).min(order.len());
                order.splice(at..at, moving);
            }
        }
    }

    // Reorder reph.
    let reph = (0..order.len()).find(|n| settled(&order, *n).repha);
    if let (Some(reph), Some(base)) = (reph, main(&order)) {
        let class = reph_position(script);
        let target = reph_target(&order, &settled, &past, reph, base, class);
        move_before(&mut order, reph, target);
    }

    // Reorder pre-base reordering consonants.
    let pref = (0..order.len()).find(|n| settled(&order, *n).place.pref);
    if let (Some(pref), Some(base)) = (pref, main(&order)) {
        if pref > base {
            let from = (0..base)
                .rev()
                .find(|n| {
                    matches!(
                        settled(&order, *n).place.position,
                        Position::Reph | Position::PreBaseMatra
                    )
                })
                .map_or(0, |n| n.saturating_add(1));
            let target = (from..base)
                .rev()
                .find(|n| settled(&order, *n).standalone_halant())
                .map_or(base, |halant| past(&order, halant));
            move_before(&mut order, pref, target);
        }
    }
    order
}

/// Where final reordering puts the reph at `reph`, the main consonant at
/// `base`: the index of the glyph it goes before, or the syllable's length.
/// See [`final_order`].
fn reph_target(
    order: &[usize],
    settled: &dyn Fn(&[usize], usize) -> Settled,
    past: &dyn Fn(&[usize], usize) -> usize,
    reph: usize,
    base: usize,
    class: Position,
) -> usize {
    let count = order.len();
    if class != Position::AfterPostscript {
        // After the first standalone halant between the first consonant after
        // the reph and the main one.
        let first = (reph.saturating_add(1)..=base).find(|n| settled(order, *n).based());
        let halant =
            first.and_then(|first| (first..base).find(|n| settled(order, *n).standalone_halant()));
        if let Some(halant) = halant {
            return past(order, halant);
        }
        // Before the first consonant after the main one that the class puts
        // the reph before.
        let wanted = |glyph: Settled| {
            !glyph.place.pref
                && match class {
                    Position::AfterMain | Position::BeforeSubscript => matches!(
                        glyph.place.position,
                        Position::BelowBase | Position::PostBase
                    ),
                    Position::AfterSubscript | Position::BeforePostscript => {
                        glyph.place.position == Position::PostBase
                    }
                    _ => false,
                }
        };
        if let Some(consonant) =
            (base.saturating_add(1)..count).find(|n| wanted(settled(order, *n)))
        {
            return consonant;
        }
    }
    (base.saturating_add(1)..count)
        .find(|n| {
            let glyph = settled(order, *n);
            glyph.sign() && glyph.place.position > class
        })
        .unwrap_or(count)
}

/// Moves the member at `from` of `order` to stand before the one at
/// `before`, `before` read as the order stood.
fn move_before(order: &mut Vec<usize>, from: usize, before: usize) {
    if from >= order.len() {
        return;
    }
    let moved = order.remove(from);
    let before = if before > from {
        before.saturating_sub(1)
    } else {
        before
    };
    order.insert(before.min(order.len()), moved);
}

#[cfg(test)]
mod tests {
    use super::{
        category, class, final_order, initial, is_ra, reph_position, syllables, takes, Category,
        Form, Initial, Offered, Place, Position, Settled, Syllable,
    };
    use crate::common::Tag;
    use crate::limits::Limits;
    use crate::unicode::Script;
    use crate::Layout;
    use tinker_pdf_font::Sfnt;

    /// The Kannada face `SHKNDA-2` and `SHKNDA-3` shape against, which
    /// declares `knd2`.
    const KANNADA_FACE: &[u8] =
        include_bytes!("../data/text-rendering-tests/fonts/NotoSansKannada-Regular.ttf");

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

    /// One syllable of `text` placed through `NotoSansKannada`, the face
    /// answering each form as `crate::shape` asks it.
    fn kannada(text: &str) -> Initial {
        let face = Sfnt::parse(KANNADA_FACE).expect("the face parses");
        let layout = Layout::parse(&face);
        let members: Vec<(Place, u16)> = text
            .chars()
            .map(|c| (Place::of(c, true), face.glyph_for_char(c).unwrap_or(0)))
            .collect();
        let mut forms = |form: Form, consonant: u16, halant: u16| {
            let pair = if form.consonant_first() {
                [consonant, halant]
            } else {
                [halant, consonant]
            };
            layout.would_substitute(
                Tag::new(b"knd2"),
                None,
                &[Tag::new(b"locl"), form.feature()],
                &pair,
                Limits::DEFAULT,
            )
        };
        initial(&members, Script::Kannada, false, &mut forms)
    }

    /// The members of `text`, glyph `n + 1` for its `n`th character, placed
    /// with the forms `has` states.
    fn stated(text: &str, script: Script, old_model: bool, has: &[(Form, u16)]) -> Initial {
        let members: Vec<(Place, u16)> = text
            .chars()
            .zip(1u16..)
            .map(|(c, glyph)| (Place::of(c, true), glyph))
            .collect();
        let mut forms = |form: Form, consonant: u16, _halant: u16| {
            has.iter()
                .any(|(stated, glyph)| *stated == form && *glyph == consonant)
        };
        initial(&members, script, old_model, &mut forms)
    }

    /// Who is offered a feature, as the indices of the members offered it.
    fn offered(placed: &Initial, which: fn(&Offered) -> bool) -> Vec<usize> {
        (0..placed.offered.len())
            .filter(|at| placed.offered.get(*at).is_some_and(which))
            .collect()
    }

    /// FT-08.13: the base, found from the end of the syllable through
    /// `NotoSansKannada`'s `blwf`, which gives every Kannada consonant after a
    /// halant a below-base form, so the first consonant is the base.
    /// `SHKNDA-2/1`'s NA VIRAMA NA AA puts the matra next to its base, as
    /// Kannada's `BeforeSubscript` has it, and `SHKNDA-2/8`'s second syllable,
    /// NA VIRAMA PHA VIRAMA LA E, likewise.
    #[test]
    fn the_base_is_the_first_consonant_where_the_rest_take_below_base_forms() {
        use Position::{Base, BeforeSubscript, BelowBase};
        let placed = kannada("\u{0CA8}\u{0CCD}\u{0CA8}\u{0CBE}");
        assert_eq!(
            placed.positions,
            [Base, BelowBase, BelowBase, BeforeSubscript]
        );
        assert_eq!(placed.order, [0, 3, 1, 2]);
        assert_eq!(offered(&placed, |offer| offer.below), [1, 2]);
        assert_eq!(offered(&placed, |offer| offer.post), [1, 2]);
        assert!(offered(&placed, |offer| offer.half).is_empty());

        let placed = kannada("\u{0CA8}\u{0CCD}\u{0CAB}\u{0CCD}\u{0CB2}\u{0CC6}");
        assert_eq!(
            placed.positions,
            [
                Base,
                BelowBase,
                BelowBase,
                BelowBase,
                BelowBase,
                BeforeSubscript
            ]
        );
        assert_eq!(placed.order, [0, 5, 1, 2, 3, 4]);
        assert_eq!(offered(&placed, |offer| offer.below), [1, 2, 3, 4]);
    }

    /// `SHKNDA-3/31`'s KA VIRAMA SSA I: the akhand pair's SSA has a below-base
    /// form, KA is the base, and the matra goes between them, where the
    /// face's `akhn` reads past it; a syllable with no consonant after its
    /// base moves nothing, `SHKNDA-2/5`'s DDA and the three parts of OO.
    #[test]
    fn each_matra_goes_where_its_class_puts_it() {
        use Position::{AfterSubscript, Base, BeforeSubscript, BelowBase, Modifier};
        let placed = kannada("\u{0C95}\u{0CCD}\u{0CB7}\u{0CBF}");
        assert_eq!(
            placed.positions,
            [Base, BelowBase, BelowBase, BeforeSubscript]
        );
        assert_eq!(placed.order, [0, 3, 1, 2]);
        let placed = kannada("\u{0CA1}\u{0CC6}\u{0CC2}\u{0CD5}\u{0C82}");
        assert_eq!(
            placed.positions,
            [
                Base,
                BeforeSubscript,
                BeforeSubscript,
                AfterSubscript,
                Modifier
            ]
        );
        assert_eq!(placed.order, [0, 1, 2, 3, 4]);
    }

    /// The reph: RA and its halant opening a syllable with a consonant after
    /// them, `SHKNDA-2/12`'s second syllable, where the face's `rphf` forms
    /// one; with nothing after them, `SHKNDA-2/7`'s end, they are the base and
    /// its halant; a joiner after the halant forbids it.
    #[test]
    fn a_reph_is_ra_and_its_halant_before_a_base() {
        use Position::{Base, BelowBase, Half, Reph};
        let placed = kannada("\u{0CB0}\u{0CCD}\u{0C9A}\u{0CCD}");
        assert_eq!(placed.positions, [Reph, Reph, Base, Base]);
        assert_eq!(offered(&placed, |offer| offer.reph), [0, 1]);
        assert_eq!(placed.order, [0, 1, 2, 3]);

        let placed = kannada("\u{0CB0}\u{0CCD}");
        assert_eq!(placed.positions, [Base, Base]);
        assert!(offered(&placed, |offer| offer.reph).is_empty());

        let placed = kannada("\u{0CB0}\u{0CCD}\u{200D}\u{0C95}");
        assert!(offered(&placed, |offer| offer.reph).is_empty());
        assert_eq!(placed.positions, [Half, Half, Half, Base]);

        // RA, VIRAMA, KA, VIRAMA, NA: the reph, the base after it, and a
        // below-base NA.
        let placed = kannada("\u{0CB0}\u{0CCD}\u{0C95}\u{0CCD}\u{0CA8}");
        assert_eq!(placed.positions, [Reph, Reph, Base, BelowBase, BelowBase]);
    }

    /// A vowel-based syllable stands on its vowel: `SHKNDA-3/31`'s AA VIRAMA
    /// YA, YA below it.
    #[test]
    fn a_vowel_based_syllable_stands_on_its_vowel() {
        use Position::{Base, BelowBase};
        let placed = kannada("\u{0C86}\u{0CCD}\u{0CAF}");
        assert_eq!(placed.positions, [Base, BelowBase, BelowBase]);
        assert_eq!(offered(&placed, |offer| offer.below), [1, 2]);
    }

    /// "Post-base forms have to follow below-base forms": walking back from
    /// the end, a consonant that has only a post-base form before one that
    /// has a below-base form is the base; after it, it is post-base.
    #[test]
    fn post_base_forms_have_to_follow_below_base_ones() {
        use Position::{Base, BelowBase, Half, PostBase};
        // KA VIRAMA KHA VIRAMA GA: KHA (glyph 3) post-base, GA (5) below-base.
        let text = "\u{0C95}\u{0CCD}\u{0C96}\u{0CCD}\u{0C97}";
        let has = [(Form::PostBase, 3), (Form::BelowBase, 5)];
        let placed = stated(text, Script::Kannada, false, &has);
        assert_eq!(placed.positions, [Half, Half, Base, BelowBase, BelowBase]);
        assert_eq!(offered(&placed, |offer| offer.half), [0, 1]);
        // The other way round: KHA below-base, GA post-base after it.
        let has = [(Form::BelowBase, 3), (Form::PostBase, 5)];
        let placed = stated(text, Script::Kannada, false, &has);
        assert_eq!(
            placed.positions,
            [Base, BelowBase, BelowBase, PostBase, PostBase]
        );
    }

    /// A pre-base reordering consonant is no base and is offered `pref` with
    /// its halant; a consonant with none of the three forms is the base.
    #[test]
    fn a_pre_base_reordering_consonant_is_no_base() {
        use Position::{Base, Half, PostBase};
        // KA VIRAMA RA, RA (glyph 3) with a pre-base reordering form.
        let placed = stated(
            "\u{0C95}\u{0CCD}\u{0CB0}",
            Script::Kannada,
            false,
            &[(Form::PreBase, 3)],
        );
        assert_eq!(placed.positions, [Base, PostBase, PostBase]);
        assert_eq!(offered(&placed, |offer| offer.pref), [1, 2]);
        // With no form at all the last consonant is the base.
        let placed = stated("\u{0C95}\u{0CCD}\u{0CB0}", Script::Kannada, false, &[]);
        assert_eq!(placed.positions, [Half, Half, Base]);
    }

    /// "The shaping engine must take specific actions to prevent half forms
    /// for a sequence of Consonant + Halant + ZWNJ": no `half` there, and
    /// `half` with a `ZWJ`, which asks for one. A consonant a joiner keeps
    /// from its halant has no below-base form, and is the base.
    #[test]
    fn a_non_joiner_after_a_halant_refuses_a_half_form() {
        use Position::{Base, Half};
        let below = [(Form::BelowBase, 4)];
        let placed = stated(
            "\u{0915}\u{094D}\u{200C}\u{0937}",
            Script::Devanagari,
            false,
            &below,
        );
        assert_eq!(placed.positions, [Half, Half, Half, Base]);
        assert!(offered(&placed, |offer| offer.half).is_empty());
        let placed = stated(
            "\u{0915}\u{094D}\u{200D}\u{0937}",
            Script::Devanagari,
            false,
            &below,
        );
        assert_eq!(placed.positions, [Half, Half, Half, Base]);
        assert_eq!(offered(&placed, |offer| offer.half), [0, 1, 2]);
    }

    /// A face that declares only the original tag has its pairs after the
    /// base put consonant first, as its features are written.
    #[test]
    fn an_original_model_face_takes_its_pairs_consonant_first() {
        let text = "\u{0C95}\u{0CCD}\u{0CA8}";
        let has = [(Form::BelowBase, 3)];
        assert_eq!(stated(text, Script::Kannada, false, &has).order, [0, 1, 2]);
        assert_eq!(stated(text, Script::Kannada, true, &has).order, [0, 2, 1]);
    }

    /// A pre-base matra goes before the half forms, after the reph; Bengali's
    /// `init` reaches it where its syllable starts a word.
    #[test]
    fn a_pre_base_matra_goes_before_the_half_forms() {
        use Position::{Base, Half, PreBaseMatra, Reph};
        // RA VIRAMA KA VIRAMA TA I, in Devanagari, KA with no form: the reph,
        // KA a half form, TA the base, I before KA.
        let placed = stated(
            "\u{0930}\u{094D}\u{0915}\u{094D}\u{0924}\u{093F}",
            Script::Devanagari,
            false,
            &[(Form::Reph, 1)],
        );
        assert_eq!(
            placed.positions,
            [Reph, Reph, Half, Half, Base, PreBaseMatra]
        );
        assert_eq!(placed.order, [0, 1, 5, 2, 3, 4]);
        assert!(offered(&placed, |offer| offer.initial).is_empty());
        // Bengali KA E, at a word's start and not.
        let placed = stated("\u{0995}\u{09C7}", Script::Bengali, false, &[]);
        assert_eq!(placed.order, [1, 0]);
        assert_eq!(offered(&placed, |offer| offer.initial), [1]);
        let members: Vec<(Place, u16)> = "\u{0995}\u{09C7}"
            .chars()
            .zip(1u16..)
            .map(|(c, glyph)| (Place::of(c, false), glyph))
            .collect();
        let placed = initial(&members, Script::Bengali, false, &mut |_, _, _| false);
        assert!(offered(&placed, |offer| offer.initial).is_empty());
    }

    /// A typed dot reph is the reph, and a nukta goes before a halant it
    /// follows; a broken syllable with no dotted circle has no base and is
    /// left as it came.
    #[test]
    fn a_typed_reph_is_one_and_a_nukta_precedes_its_halant() {
        use Position::{Base, Reph};
        let placed = stated("\u{0D4E}\u{0D15}", Script::Malayalam, false, &[]);
        assert!(placed.typed_reph);
        assert_eq!(placed.positions, [Reph, Base]);
        let members: Vec<(Place, u16)> = "\u{0C95}\u{0CCD}\u{0CBC}"
            .chars()
            .zip(1u16..)
            .map(|(c, glyph)| (Place::of(c, true), glyph))
            .collect();
        let placed = initial(&members, Script::Kannada, false, &mut |_, _, _| false);
        assert_eq!(placed.order, [0, 2, 1]);
        let placed = stated("\u{0CBF}\u{0C82}", Script::Kannada, false, &[]);
        assert_eq!(placed.order, [0, 1]);
        assert_eq!(placed.offered, [Offered::default(); 2]);
    }

    /// Each script's reordering classes, a row of each table, and what a
    /// character no table lists takes.
    #[test]
    fn each_matra_takes_its_scripts_class() {
        use Position::{
            AfterMain, AfterPostscript, AfterSubscript, BeforeSubscript, Modifier, PreBaseMatra,
        };
        for (c, expected) in [
            ('\u{093F}', PreBaseMatra),    // DEVANAGARI I
            ('\u{0940}', AfterSubscript),  // DEVANAGARI II
            ('\u{09BE}', AfterPostscript), // BENGALI AA
            ('\u{0981}', AfterPostscript), // BENGALI CANDRABINDU
            ('\u{0A3F}', PreBaseMatra),    // GURMUKHI I
            ('\u{0A47}', AfterSubscript),  // GURMUKHI EE
            ('\u{0AC7}', AfterSubscript),  // GUJARATI E
            ('\u{0AC1}', AfterPostscript), // GUJARATI U
            ('\u{0B3F}', AfterMain),       // ORIYA I
            ('\u{0B01}', BeforeSubscript), // ORIYA CANDRABINDU
            ('\u{0BC6}', PreBaseMatra),    // TAMIL E
            ('\u{0BC0}', AfterSubscript),  // TAMIL II
            ('\u{0C43}', AfterSubscript),  // TELUGU VOCALIC R
            ('\u{0C41}', BeforeSubscript), // TELUGU U
            ('\u{0CC6}', BeforeSubscript), // KANNADA E
            ('\u{0CD5}', AfterSubscript),  // KANNADA LENGTH MARK
            ('\u{0D46}', PreBaseMatra),    // MALAYALAM E
            ('\u{0D57}', AfterPostscript), // MALAYALAM AU LENGTH MARK
            ('\u{0CCA}', BeforeSubscript), // KANNADA O, undecomposed: its E
            ('\u{094E}', PreBaseMatra),    // DEVANAGARI PRISHTHAMATRA E, Left
            ('\u{0955}', AfterPostscript), // DEVANAGARI CANDRA LONG E, unlisted
            ('\u{0902}', Modifier),        // DEVANAGARI ANUSVARA, unlisted
            ('\u{0915}', Modifier),        // a consonant: initial reordering's
        ] {
            assert_eq!(class(c, category(c)), expected, "U+{:04X}", c as u32);
        }
    }

    /// A glyph of a syllable after the basic shaping forms, of `category` at
    /// `position`.
    fn glyph(category: Category, position: Position) -> Settled {
        Settled {
            place: Place {
                category,
                position,
                ..Place::default()
            },
            ..Settled::default()
        }
    }

    /// The reph `rphf` made, where initial reordering left it.
    fn reph() -> Settled {
        Settled {
            repha: true,
            ..glyph(Category::Consonant, Position::Reph)
        }
    }

    /// A ligature a basic form made of a halant and a consonant after the
    /// base, at `position`.
    fn form(position: Position) -> Settled {
        Settled {
            ligature: true,
            ..glyph(Category::Halant, position)
        }
    }

    /// FT-08.14: for every reph position the specifications give — after the
    /// main consonant (Malayalam and Odia), before the subscripts (Gurmukhi),
    /// after them (Bengali), before the post-base forms (Devanagari and
    /// Gujarati), after them (Kannada, Tamil, Telugu) — a syllable built for
    /// it puts the reph there, through each sub-step that reaches it.
    #[test]
    fn each_reph_position_is_the_specifications() {
        use Category::{Consonant, Halant, Matra, Modifier as Sign, Zwj};
        use Position::{
            AfterMain, AfterPostscript, AfterSubscript, Base, BeforePostscript, BeforeSubscript,
            BelowBase, Half, Modifier, PostBase,
        };
        // Each script's class.
        for (script, class) in [
            (Script::Malayalam, AfterMain),
            (Script::Oriya, AfterMain),
            (Script::Gurmukhi, BeforeSubscript),
            (Script::Bengali, AfterSubscript),
            (Script::Devanagari, BeforePostscript),
            (Script::Gujarati, BeforePostscript),
            (Script::Kannada, AfterPostscript),
            (Script::Tamil, AfterPostscript),
            (Script::Telugu, AfterPostscript),
        ] {
            assert_eq!(reph_position(script), class, "{script:?}");
        }

        // The reph, the main consonant, a matra of each class after it, a
        // below-base and a post-base form, and a modifier.
        let full = [
            reph(),                        // 0
            glyph(Consonant, Base),        // 1, the main consonant
            glyph(Matra, AfterMain),       // 2
            form(BelowBase),               // 3
            glyph(Matra, AfterSubscript),  // 4
            form(PostBase),                // 5
            glyph(Matra, AfterPostscript), // 6
            glyph(Sign, Modifier),         // 7
        ];
        // After the main consonant and before the subscripts: before the
        // first consonant after it (sub-step 3).
        for script in [Script::Malayalam, Script::Gurmukhi] {
            assert_eq!(
                final_order(&full, script),
                [1, 2, 0, 3, 4, 5, 6, 7],
                "{script:?}"
            );
        }
        // After the subscripts and before the post-base forms: before the
        // first post-base one (sub-step 4).
        for script in [Script::Bengali, Script::Devanagari] {
            assert_eq!(
                final_order(&full, script),
                [1, 2, 3, 4, 0, 5, 6, 7],
                "{script:?}"
            );
        }
        // After the post-base forms: before the first sign of a later class,
        // the modifier (sub-step 5).
        assert_eq!(
            final_order(&full, Script::Kannada),
            [1, 2, 3, 4, 5, 6, 0, 7]
        );

        // With no consonant after the main one, each class goes before the
        // first matra or sign of a later class than its own, a matra of its
        // own class passed over (sub-step 5).
        let signs = [
            reph(),
            glyph(Consonant, Base),
            glyph(Matra, AfterMain),
            glyph(Matra, AfterSubscript),
            glyph(Matra, AfterPostscript),
            glyph(Sign, Modifier),
        ];
        for (script, expected) in [
            (Script::Malayalam, [1, 2, 0, 3, 4, 5]),
            (Script::Gurmukhi, [1, 2, 0, 3, 4, 5]),
            (Script::Bengali, [1, 2, 3, 0, 4, 5]),
            (Script::Devanagari, [1, 2, 3, 0, 4, 5]),
            (Script::Kannada, [1, 2, 3, 4, 0, 5]),
        ] {
            assert_eq!(final_order(&signs, script), expected, "{script:?}");
        }

        // Nothing after the main consonant but its halant: the end of the
        // syllable (sub-step 6), `SHKNDA-2/12`'s RA VIRAMA CHA VIRAMA.
        let dead = [reph(), glyph(Consonant, Base), glyph(Halant, Base)];
        for script in [Script::Kannada, Script::Devanagari, Script::Malayalam] {
            assert_eq!(final_order(&dead, script), [1, 2, 0], "{script:?}");
        }

        // A consonant before the main one that took no half form keeps its
        // halant: a reph whose class is not after the post-base forms goes
        // after that halant, and after a joiner that follows it (sub-step 2);
        // Kannada's goes on to sub-step 5.
        let explicit = [
            reph(),
            glyph(Consonant, Half),
            glyph(Halant, Half),
            glyph(Consonant, Base),
            glyph(Sign, Modifier),
        ];
        assert_eq!(final_order(&explicit, Script::Devanagari), [1, 2, 0, 3, 4]);
        assert_eq!(final_order(&explicit, Script::Kannada), [1, 2, 3, 0, 4]);
        let joined = [
            reph(),
            glyph(Consonant, Half),
            glyph(Halant, Half),
            glyph(Zwj, Half),
            glyph(Consonant, Base),
        ];
        assert_eq!(final_order(&joined, Script::Bengali), [1, 2, 3, 0, 4]);
    }

    /// A pre-base matra moves after the last standalone halant before the
    /// main consonant, and stays before a half form.
    #[test]
    fn a_pre_base_matra_moves_to_the_last_standalone_halant() {
        use Category::{Consonant, Halant, Matra};
        use Position::{Base, Half, PreBaseMatra};
        let explicit = [
            glyph(Matra, PreBaseMatra),
            glyph(Consonant, Half),
            glyph(Halant, Half),
            glyph(Consonant, Base),
        ];
        assert_eq!(final_order(&explicit, Script::Devanagari), [1, 2, 0, 3]);
        // The half form made: one ligature, no standalone halant, and the
        // matra stays in front of it.
        let half = [
            glyph(Matra, PreBaseMatra),
            Settled {
                ligature: true,
                ..glyph(Consonant, Half)
            },
            glyph(Consonant, Base),
        ];
        assert_eq!(final_order(&half, Script::Devanagari), [0, 1, 2]);
        // With a reph: the matra moves first, then the reph after the halant.
        let both = [
            reph(),
            glyph(Matra, PreBaseMatra),
            glyph(Consonant, Half),
            glyph(Halant, Half),
            glyph(Consonant, Base),
        ];
        assert_eq!(final_order(&both, Script::Devanagari), [2, 3, 0, 1, 4]);
    }

    /// Only the glyph `pref` made moves, before the main consonant, after a
    /// pre-base matra, or after the last standalone halant before it.
    #[test]
    fn a_pre_base_reordering_form_moves_before_the_main_consonant() {
        use Category::{Consonant, Halant, Matra};
        use Position::{Base, Half, PostBase, PreBaseMatra};
        let pref = Settled {
            place: Place {
                pref: true,
                ..form(PostBase).place
            },
            ..form(PostBase)
        };
        assert_eq!(
            final_order(&[glyph(Consonant, Base), pref], Script::Malayalam),
            [1, 0]
        );
        // Malayalam E, KA and a pre-base RA: E, the RA, KA.
        assert_eq!(
            final_order(
                &[glyph(Matra, PreBaseMatra), glyph(Consonant, Base), pref],
                Script::Malayalam
            ),
            [0, 2, 1]
        );
        // After the halant a consonant before the main one kept.
        assert_eq!(
            final_order(
                &[
                    glyph(Consonant, Half),
                    glyph(Halant, Half),
                    glyph(Consonant, Base),
                    pref
                ],
                Script::Telugu
            ),
            [0, 1, 3, 2]
        );
        // The same pair that `pref` left two glyphs is not moved.
        assert_eq!(
            final_order(
                &[
                    glyph(Consonant, Base),
                    glyph(Halant, PostBase),
                    glyph(Consonant, PostBase)
                ],
                Script::Malayalam
            ),
            [0, 1, 2]
        );
    }
}

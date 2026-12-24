//! The vendored UCD, compiled into static ranges by `build.rs`.
//!
//! Nothing here decides anything: it answers *what property does this
//! character have*, and [`crate::bidi`] and [`crate::shape`] are where the
//! answers turn into embedding levels and glyph runs. The split is the same
//! one `tinker-pdf-layout`'s `unicode` module draws, and for the same reason —
//! the tables are somebody else's published facts and the algorithm is ours,
//! and the two are wrong in completely different ways.
//!
//! # Why the generated table names variants rather than indices
//!
//! `build.rs` writes `BidiClass::AL` and `Script::Ethiopic` into every row
//! rather than a number, so a value this crate has never heard of **fails to
//! build**. Unicode 6.3 added `LRI`, `RLI`, `FSI` and `PDI`, and an
//! implementation that mapped an unknown class onto a default would have
//! resolved every isolate as `ON` — a paragraph that reorders plausibly and
//! wrongly, which is the shape of failure this whole crate is organised
//! around.

use std::borrow::Cow;

/// UAX #9's `Bidi_Class`, at Unicode 17.0's twenty-three values.
///
/// The names are the specification's abbreviations rather than spelled-out
/// ones, because every rule in [`crate::bidi`] is written in them and a
/// translation layer between the rule text and the code is a place for a
/// transcription error to hide.
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BidiClass {
    /// Arabic letter: strong right-to-left, and the one that makes a following
    /// European number behave as an Arabic one (W2).
    AL,
    /// Arabic number.
    AN,
    /// Paragraph separator.
    B,
    /// Boundary neutral: removed by X9 and, in this implementation, kept in
    /// place and ignored. See [`crate::bidi`] for why.
    BN,
    /// Common number separator.
    CS,
    /// European number.
    EN,
    /// European number separator.
    ES,
    /// European number terminator.
    ET,
    /// First strong isolate.
    FSI,
    /// Left-to-right: the strong class of Latin, Greek, Cyrillic and most of
    /// the world's scripts.
    L,
    /// Left-to-right embedding.
    LRE,
    /// Left-to-right isolate.
    LRI,
    /// Left-to-right override.
    LRO,
    /// Non-spacing mark, which W1 resolves to whatever it follows.
    NSM,
    /// Other neutral.
    ON,
    /// Pop directional format.
    PDF,
    /// Pop directional isolate.
    PDI,
    /// Right-to-left: the strong class of Hebrew.
    R,
    /// Right-to-left embedding.
    RLE,
    /// Right-to-left isolate.
    RLI,
    /// Right-to-left override.
    RLO,
    /// Segment separator.
    S,
    /// Whitespace.
    WS,
}

impl BidiClass {
    /// Whether this class is one of the five X9 removes: the three embeddings
    /// and overrides that are not isolates, `PDF`, and `BN`.
    #[must_use]
    pub const fn is_removed_by_x9(self) -> bool {
        matches!(
            self,
            BidiClass::RLE | BidiClass::LRE | BidiClass::RLO | BidiClass::LRO | BidiClass::PDF
        ) || matches!(self, BidiClass::BN)
    }

    /// Whether this class is one of the three isolate initiators.
    #[must_use]
    pub const fn is_isolate_initiator(self) -> bool {
        matches!(self, BidiClass::LRI | BidiClass::RLI | BidiClass::FSI)
    }
}

/// Which end of a bracket pair a character is (`Bidi_Paired_Bracket_Type`).
///
/// The property's third value, `None`, is the absence of a row rather than a
/// variant: a character with no `Bidi_Paired_Bracket` is not in the table at
/// all, so [`bracket`] returns `None` for it and nothing has to distinguish
/// "not a bracket" from "a bracket of type none".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BracketKind {
    /// Opens a pair.
    Open,
    /// Closes one.
    Close,
}

/// A character's `Joining_Type`: which side of it a cursive script joins on.
///
/// The names are the UCD's own one-letter abbreviations rather than the long
/// forms, because the Arabic joining state machine in [`crate::shape`] is a
/// table indexed by them and a translation layer between the property and the
/// table would be a place for a transcription error to hide — the same reason
/// [`BidiClass`] is spelled `AL` and not `Arabic_Letter`.
///
/// `Join_Causing` (`C`) is not a separate column of that table: the standard's
/// own state machine treats a join-causing character exactly as it treats a
/// dual-joining one, which is what makes `U+0640 ARABIC TATWEEL` and
/// `U+200D ZERO WIDTH JOINER` keep a word connected through them.
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum JoiningType {
    /// Join_Causing: tatweel, and `ZWJ`.
    C,
    /// Dual_Joining: joins on both sides. Most Arabic letters.
    D,
    /// Left_Joining: joins only on its left. Five characters, all Mongolian.
    L,
    /// Right_Joining: joins only on its right. Alef, dal, waw and their kin.
    R,
    /// Transparent: a combining mark, which the state machine steps over
    /// without changing state.
    T,
    /// Non_Joining: everything else, including `ZWNJ`. The `@missing` value,
    /// so it is what a character the table does not list gets.
    U,
}

/// The `Joining_Group` values kashida's ranking reads
/// (`docs/design/shaping.md`, *Kashida: opportunities and their ranking*):
/// Beh's skeleton — `BEH`, `NOON` and `YEH` — the six groups a join after it
/// is never elongated before, and the six it is approved or authorised
/// before. Every other group is the absence of a row, as with
/// [`GeneralClass`]: [`joining_group`] answers `None` for a letter of none of
/// the fifteen. The names are the UCD's, in title case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum JoiningGroup {
    /// `AIN`: ain and ghain.
    Ain,
    /// `ALEF`.
    Alef,
    /// `BEH`: beh, teh, theh and their kin.
    Beh,
    /// `DAL`: dal and thal.
    Dal,
    /// `FEH`.
    Feh,
    /// `HAH`: hah, jeem and khah.
    Hah,
    /// `KAF`.
    Kaf,
    /// `LAM`.
    Lam,
    /// `NOON`.
    Noon,
    /// `QAF`.
    Qaf,
    /// `REH`: reh and zain.
    Reh,
    /// `SAD`: sad and dad.
    Sad,
    /// `SEEN`: seen and sheen.
    Seen,
    /// `TAH`: tah and zah.
    Tah,
    /// `YEH`.
    Yeh,
}

/// `Indic_Syllabic_Category`: what a character *is*, in a Brahmic script.
///
/// The names are the UCD's own, minus their underscores. The Universal Shaping
/// Engine's cluster model is written in terms of this and
/// [`IndicPositional`] together, and neither is enough alone: this one
/// separates a dependent vowel from a virama from a consonant, and the other
/// says which side of the consonant the vowel is drawn on.
///
/// `Other` is the `@missing` value and covers every character outside the
/// Brahmic and Southeast Asian blocks — which is almost all of Unicode, and
/// why [`indic_syllabic`] is a sparse table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IndicSyllabic {
    /// `Avagraha`.
    Avagraha,
    /// `Bindu`: a nasalisation mark, which may sit before the base.
    Bindu,
    /// `Brahmi_Joining_Number`.
    BrahmiJoiningNumber,
    /// `Cantillation_Mark`.
    CantillationMark,
    /// `Consonant`: the ordinary base of a syllable.
    Consonant,
    /// `Consonant_Dead`.
    ConsonantDead,
    /// `Consonant_Final`.
    ConsonantFinal,
    /// `Consonant_Head_Letter`.
    ConsonantHeadLetter,
    /// `Consonant_Initial_Postfixed`.
    ConsonantInitialPostfixed,
    /// `Consonant_Killer`.
    ConsonantKiller,
    /// `Consonant_Medial`.
    ConsonantMedial,
    /// `Consonant_Placeholder`: dotted circle and its relatives, which stand
    /// in for a base where a cluster has none.
    ConsonantPlaceholder,
    /// `Consonant_Preceding_Repha`.
    ConsonantPrecedingRepha,
    /// `Consonant_Prefixed`.
    ConsonantPrefixed,
    /// `Consonant_Subjoined`.
    ConsonantSubjoined,
    /// `Consonant_Succeeding_Repha`.
    ConsonantSucceedingRepha,
    /// `Consonant_With_Stacker`.
    ConsonantWithStacker,
    /// `Gemination_Mark`.
    GeminationMark,
    /// `Invisible_Stacker`: a virama that is never drawn, such as Tai Tham's
    /// sakot.
    InvisibleStacker,
    /// `Joiner`: `ZWJ`.
    Joiner,
    /// `Modifying_Letter`.
    ModifyingLetter,
    /// `Non_Joiner`: `ZWNJ`.
    NonJoiner,
    /// `Nukta`.
    Nukta,
    /// `Number`.
    Number,
    /// `Number_Joiner`.
    NumberJoiner,
    /// The `@missing` value: not a Brahmic character at all.
    Other,
    /// `Pure_Killer`.
    PureKiller,
    /// `Register_Shifter`.
    RegisterShifter,
    /// `Reordering_Killer`.
    ReorderingKiller,
    /// `Syllable_Modifier`.
    SyllableModifier,
    /// `Tone_Letter`.
    ToneLetter,
    /// `Tone_Mark`.
    ToneMark,
    /// `Virama`: the consonant-killer that stacks the next consonant under
    /// this one.
    Virama,
    /// `Visarga`.
    Visarga,
    /// `Vowel`.
    Vowel,
    /// `Vowel_Dependent`: a matra, which hangs off a consonant and may be
    /// drawn on any side of it — including *before* it, which is the whole
    /// reason the shaper reorders.
    VowelDependent,
    /// `Vowel_Independent`.
    VowelIndependent,
}

/// `Indic_Positional_Category`: which side of its base a mark is drawn on.
///
/// The `@missing` value is `Not_Applicable`, which is every character that is
/// not a dependent mark.
///
/// [`IndicPositional::Left`] is the one that costs work: a mark drawn to the
/// left of its consonant is *typed* after it and *drawn* before it, so the
/// shaper has to move it. [`IndicPositional::VisualOrderLeft`] is the opposite
/// case and is the reason the two are different values — those characters are
/// already stored in the order they are drawn, and moving one would be a bug.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IndicPositional {
    /// `Bottom`.
    Bottom,
    /// `Bottom_And_Left`.
    BottomAndLeft,
    /// `Bottom_And_Right`.
    BottomAndRight,
    /// `Left`: drawn before the base, typed after it.
    Left,
    /// `Left_And_Right`.
    LeftAndRight,
    /// The `@missing` value.
    NotApplicable,
    /// `Overstruck`.
    Overstruck,
    /// `Right`.
    Right,
    /// `Top`.
    Top,
    /// `Top_And_Bottom`.
    TopAndBottom,
    /// `Top_And_Bottom_And_Left`.
    TopAndBottomAndLeft,
    /// `Top_And_Bottom_And_Right`.
    TopAndBottomAndRight,
    /// `Top_And_Left`.
    TopAndLeft,
    /// `Top_And_Left_And_Right`.
    TopAndLeftAndRight,
    /// `Top_And_Right`.
    TopAndRight,
    /// `Visual_Order_Left`: drawn before the base **and already typed there**,
    /// so nothing reorders it.
    VisualOrderLeft,
}

/// UAX #50's `Vertical_Orientation`: how a character stands in a column.
///
/// The names are the UCD's own abbreviations, as [`BidiClass`]'s are, and the
/// four meanings are UAX #50's table 1. **Three of the four are set
/// upright**: CSS Writing Modes 3 §5.1.2 typesets a character upright in mixed
/// orientation when its value is `U`, `Tu` or `Tr`, and sideways when it is
/// `R` — [`VerticalOrientation::is_upright`].
///
/// `R` is the property's `@missing` value, so it is what every code point
/// the file does not list has; the unassigned code points of the CJK blocks
/// and the private use areas are listed, as `U`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VerticalOrientation {
    /// Rotated 90° clockwise compared to the code charts: Latin, Arabic,
    /// Mongolian, most punctuation.
    R,
    /// Transformed typographically, with a rotated fallback: a face is
    /// expected to give it a vertical form, and without one it would be
    /// turned — parentheses, the long vowel mark.
    Tr,
    /// Transformed typographically, with an upright fallback — the
    /// ideographic comma and full stop, the small kana.
    Tu,
    /// Upright, as the code charts show it: Han, kana, Hangul.
    U,
}

impl VerticalOrientation {
    /// Whether a character of this value stands upright in a column.
    ///
    /// `U`, `Tu` and `Tr` (CSS Writing Modes 3 §5.1.2). A `Tr` character whose
    /// face has no vertical form still stands upright: §5.1.1 says a layout
    /// engine "is not expected to" synthesize the rotated fallback, and an
    /// itemizer that sees text and no face could not.
    #[must_use]
    pub const fn is_upright(self) -> bool {
        !matches!(self, VerticalOrientation::R)
    }
}

/// The three `General_Category` values of a mark.
///
/// What continues a grapheme cluster, for UAX #50 §3.2.1's orientation of one:
/// a cluster stands as its first character does, or upright where it holds an
/// enclosing mark, which is why [`MarkCategory::Me`] is told from the other
/// two. Every character that is not a mark has no value here at all —
/// [`mark_category`] answers `None` for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MarkCategory {
    /// `Spacing_Mark`.
    Mc,
    /// `Enclosing_Mark`: a combining enclosing circle, square or keycap.
    Me,
    /// `Nonspacing_Mark`.
    Mn,
}

/// The three `General_Category` values of a cased letter, from field 2 of
/// the vendored `UnicodeData.txt`: what metric-matched substitution scales a
/// substituted glyph's height by (`docs/design/metric-substitution.md`,
/// "Heights"), the x-height for a lowercase letter and the cap height for an
/// uppercase or titlecase one.
///
/// Every other value is the absence of a row, as with [`MarkCategory`]:
/// [`letter_case`] answers `None` for a character that is none of the three.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LetterCase {
    /// `Lowercase_Letter`.
    Ll,
    /// `Titlecase_Letter`: a digraph whose first letter is a capital, `ǅ`.
    Lt,
    /// `Uppercase_Letter`.
    Lu,
}

/// The five `General_Category` values the Universal Shaping Engine's
/// character classification reads besides the marks ([`MarkCategory`]).
///
/// Every other value is the absence of a row, as with [`MarkCategory`]:
/// [`general_class`] answers `None` for a character that is none of the five.
/// The names are the UCD's abbreviations, as [`BidiClass`]'s are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GeneralClass {
    /// `Other_Letter`: a letter with no case. What tells a dependent sign
    /// that is a letter in its own right — Thai's spacing vowels — from one
    /// that is a mark.
    Lo,
    /// `Other_Punctuation`, which the classification makes a standalone base.
    Po,
    /// `Currency_Symbol`, a symbol to the classification.
    Sc,
    /// `Other_Symbol`, likewise.
    So,
    /// `Space_Separator`, an other.
    Zs,
}

/// UAX #24's `Script`, at Unicode 17.0's 175 values.
///
/// `Katakana_Or_Hiragana` is deliberately absent: it is a union value that
/// exists for `Script_Extensions` and that no character carries, so a variant
/// for it could never be produced. `build.rs` drops it by name rather than by
/// accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Script {
    /// `Adlam`, ISO 15924 `Adlm`.
    Adlam,
    /// `Ahom`, ISO 15924 `Ahom`.
    Ahom,
    /// `Anatolian_Hieroglyphs`, ISO 15924 `Hluw`.
    AnatolianHieroglyphs,
    /// `Arabic`, ISO 15924 `Arab`.
    Arabic,
    /// `Armenian`, ISO 15924 `Armn`.
    Armenian,
    /// `Avestan`, ISO 15924 `Avst`.
    Avestan,
    /// `Balinese`, ISO 15924 `Bali`.
    Balinese,
    /// `Bamum`, ISO 15924 `Bamu`.
    Bamum,
    /// `Bassa_Vah`, ISO 15924 `Bass`.
    BassaVah,
    /// `Batak`, ISO 15924 `Batk`.
    Batak,
    /// `Bengali`, ISO 15924 `Beng`.
    Bengali,
    /// `Beria_Erfe`, ISO 15924 `Berf`.
    BeriaErfe,
    /// `Bhaiksuki`, ISO 15924 `Bhks`.
    Bhaiksuki,
    /// `Bopomofo`, ISO 15924 `Bopo`.
    Bopomofo,
    /// `Brahmi`, ISO 15924 `Brah`.
    Brahmi,
    /// `Braille`, ISO 15924 `Brai`.
    Braille,
    /// `Buginese`, ISO 15924 `Bugi`.
    Buginese,
    /// `Buhid`, ISO 15924 `Buhd`.
    Buhid,
    /// `Canadian_Aboriginal`, ISO 15924 `Cans`.
    CanadianAboriginal,
    /// `Carian`, ISO 15924 `Cari`.
    Carian,
    /// `Caucasian_Albanian`, ISO 15924 `Aghb`.
    CaucasianAlbanian,
    /// `Chakma`, ISO 15924 `Cakm`.
    Chakma,
    /// `Cham`, ISO 15924 `Cham`.
    Cham,
    /// `Cherokee`, ISO 15924 `Cher`.
    Cherokee,
    /// `Chorasmian`, ISO 15924 `Chrs`.
    Chorasmian,
    /// `Common`, ISO 15924 `Zyyy`.
    Common,
    /// `Coptic`, ISO 15924 `Copt`.
    Coptic,
    /// `Cuneiform`, ISO 15924 `Xsux`.
    Cuneiform,
    /// `Cypriot`, ISO 15924 `Cprt`.
    Cypriot,
    /// `Cypro_Minoan`, ISO 15924 `Cpmn`.
    CyproMinoan,
    /// `Cyrillic`, ISO 15924 `Cyrl`.
    Cyrillic,
    /// `Deseret`, ISO 15924 `Dsrt`.
    Deseret,
    /// `Devanagari`, ISO 15924 `Deva`.
    Devanagari,
    /// `Dives_Akuru`, ISO 15924 `Diak`.
    DivesAkuru,
    /// `Dogra`, ISO 15924 `Dogr`.
    Dogra,
    /// `Duployan`, ISO 15924 `Dupl`.
    Duployan,
    /// `Egyptian_Hieroglyphs`, ISO 15924 `Egyp`.
    EgyptianHieroglyphs,
    /// `Elbasan`, ISO 15924 `Elba`.
    Elbasan,
    /// `Elymaic`, ISO 15924 `Elym`.
    Elymaic,
    /// `Ethiopic`, ISO 15924 `Ethi`.
    Ethiopic,
    /// `Garay`, ISO 15924 `Gara`.
    Garay,
    /// `Georgian`, ISO 15924 `Geor`.
    Georgian,
    /// `Glagolitic`, ISO 15924 `Glag`.
    Glagolitic,
    /// `Gothic`, ISO 15924 `Goth`.
    Gothic,
    /// `Grantha`, ISO 15924 `Gran`.
    Grantha,
    /// `Greek`, ISO 15924 `Grek`.
    Greek,
    /// `Gujarati`, ISO 15924 `Gujr`.
    Gujarati,
    /// `Gunjala_Gondi`, ISO 15924 `Gong`.
    GunjalaGondi,
    /// `Gurmukhi`, ISO 15924 `Guru`.
    Gurmukhi,
    /// `Gurung_Khema`, ISO 15924 `Gukh`.
    GurungKhema,
    /// `Han`, ISO 15924 `Hani`.
    Han,
    /// `Hangul`, ISO 15924 `Hang`.
    Hangul,
    /// `Hanifi_Rohingya`, ISO 15924 `Rohg`.
    HanifiRohingya,
    /// `Hanunoo`, ISO 15924 `Hano`.
    Hanunoo,
    /// `Hatran`, ISO 15924 `Hatr`.
    Hatran,
    /// `Hebrew`, ISO 15924 `Hebr`.
    Hebrew,
    /// `Hiragana`, ISO 15924 `Hira`.
    Hiragana,
    /// `Imperial_Aramaic`, ISO 15924 `Armi`.
    ImperialAramaic,
    /// `Inherited`, ISO 15924 `Zinh`.
    Inherited,
    /// `Inscriptional_Pahlavi`, ISO 15924 `Phli`.
    InscriptionalPahlavi,
    /// `Inscriptional_Parthian`, ISO 15924 `Prti`.
    InscriptionalParthian,
    /// `Javanese`, ISO 15924 `Java`.
    Javanese,
    /// `Kaithi`, ISO 15924 `Kthi`.
    Kaithi,
    /// `Kannada`, ISO 15924 `Knda`.
    Kannada,
    /// `Katakana`, ISO 15924 `Kana`.
    Katakana,
    /// `Kawi`, ISO 15924 `Kawi`.
    Kawi,
    /// `Kayah_Li`, ISO 15924 `Kali`.
    KayahLi,
    /// `Kharoshthi`, ISO 15924 `Khar`.
    Kharoshthi,
    /// `Khitan_Small_Script`, ISO 15924 `Kits`.
    KhitanSmallScript,
    /// `Khmer`, ISO 15924 `Khmr`.
    Khmer,
    /// `Khojki`, ISO 15924 `Khoj`.
    Khojki,
    /// `Khudawadi`, ISO 15924 `Sind`.
    Khudawadi,
    /// `Kirat_Rai`, ISO 15924 `Krai`.
    KiratRai,
    /// `Lao`, ISO 15924 `Laoo`.
    Lao,
    /// `Latin`, ISO 15924 `Latn`.
    Latin,
    /// `Lepcha`, ISO 15924 `Lepc`.
    Lepcha,
    /// `Limbu`, ISO 15924 `Limb`.
    Limbu,
    /// `Linear_A`, ISO 15924 `Lina`.
    LinearA,
    /// `Linear_B`, ISO 15924 `Linb`.
    LinearB,
    /// `Lisu`, ISO 15924 `Lisu`.
    Lisu,
    /// `Lycian`, ISO 15924 `Lyci`.
    Lycian,
    /// `Lydian`, ISO 15924 `Lydi`.
    Lydian,
    /// `Mahajani`, ISO 15924 `Mahj`.
    Mahajani,
    /// `Makasar`, ISO 15924 `Maka`.
    Makasar,
    /// `Malayalam`, ISO 15924 `Mlym`.
    Malayalam,
    /// `Mandaic`, ISO 15924 `Mand`.
    Mandaic,
    /// `Manichaean`, ISO 15924 `Mani`.
    Manichaean,
    /// `Marchen`, ISO 15924 `Marc`.
    Marchen,
    /// `Masaram_Gondi`, ISO 15924 `Gonm`.
    MasaramGondi,
    /// `Medefaidrin`, ISO 15924 `Medf`.
    Medefaidrin,
    /// `Meetei_Mayek`, ISO 15924 `Mtei`.
    MeeteiMayek,
    /// `Mende_Kikakui`, ISO 15924 `Mend`.
    MendeKikakui,
    /// `Meroitic_Cursive`, ISO 15924 `Merc`.
    MeroiticCursive,
    /// `Meroitic_Hieroglyphs`, ISO 15924 `Mero`.
    MeroiticHieroglyphs,
    /// `Miao`, ISO 15924 `Plrd`.
    Miao,
    /// `Modi`, ISO 15924 `Modi`.
    Modi,
    /// `Mongolian`, ISO 15924 `Mong`.
    Mongolian,
    /// `Mro`, ISO 15924 `Mroo`.
    Mro,
    /// `Multani`, ISO 15924 `Mult`.
    Multani,
    /// `Myanmar`, ISO 15924 `Mymr`.
    Myanmar,
    /// `Nabataean`, ISO 15924 `Nbat`.
    Nabataean,
    /// `Nag_Mundari`, ISO 15924 `Nagm`.
    NagMundari,
    /// `Nandinagari`, ISO 15924 `Nand`.
    Nandinagari,
    /// `New_Tai_Lue`, ISO 15924 `Talu`.
    NewTaiLue,
    /// `Newa`, ISO 15924 `Newa`.
    Newa,
    /// `Nko`, ISO 15924 `Nkoo`.
    Nko,
    /// `Nushu`, ISO 15924 `Nshu`.
    Nushu,
    /// `Nyiakeng_Puachue_Hmong`, ISO 15924 `Hmnp`.
    NyiakengPuachueHmong,
    /// `Ogham`, ISO 15924 `Ogam`.
    Ogham,
    /// `Ol_Chiki`, ISO 15924 `Olck`.
    OlChiki,
    /// `Ol_Onal`, ISO 15924 `Onao`.
    OlOnal,
    /// `Old_Hungarian`, ISO 15924 `Hung`.
    OldHungarian,
    /// `Old_Italic`, ISO 15924 `Ital`.
    OldItalic,
    /// `Old_North_Arabian`, ISO 15924 `Narb`.
    OldNorthArabian,
    /// `Old_Permic`, ISO 15924 `Perm`.
    OldPermic,
    /// `Old_Persian`, ISO 15924 `Xpeo`.
    OldPersian,
    /// `Old_Sogdian`, ISO 15924 `Sogo`.
    OldSogdian,
    /// `Old_South_Arabian`, ISO 15924 `Sarb`.
    OldSouthArabian,
    /// `Old_Turkic`, ISO 15924 `Orkh`.
    OldTurkic,
    /// `Old_Uyghur`, ISO 15924 `Ougr`.
    OldUyghur,
    /// `Oriya`, ISO 15924 `Orya`.
    Oriya,
    /// `Osage`, ISO 15924 `Osge`.
    Osage,
    /// `Osmanya`, ISO 15924 `Osma`.
    Osmanya,
    /// `Pahawh_Hmong`, ISO 15924 `Hmng`.
    PahawhHmong,
    /// `Palmyrene`, ISO 15924 `Palm`.
    Palmyrene,
    /// `Pau_Cin_Hau`, ISO 15924 `Pauc`.
    PauCinHau,
    /// `Phags_Pa`, ISO 15924 `Phag`.
    PhagsPa,
    /// `Phoenician`, ISO 15924 `Phnx`.
    Phoenician,
    /// `Psalter_Pahlavi`, ISO 15924 `Phlp`.
    PsalterPahlavi,
    /// `Rejang`, ISO 15924 `Rjng`.
    Rejang,
    /// `Runic`, ISO 15924 `Runr`.
    Runic,
    /// `Samaritan`, ISO 15924 `Samr`.
    Samaritan,
    /// `Saurashtra`, ISO 15924 `Saur`.
    Saurashtra,
    /// `Sharada`, ISO 15924 `Shrd`.
    Sharada,
    /// `Shavian`, ISO 15924 `Shaw`.
    Shavian,
    /// `Siddham`, ISO 15924 `Sidd`.
    Siddham,
    /// `Sidetic`, ISO 15924 `Sidt`.
    Sidetic,
    /// `SignWriting`, ISO 15924 `Sgnw`.
    SignWriting,
    /// `Sinhala`, ISO 15924 `Sinh`.
    Sinhala,
    /// `Sogdian`, ISO 15924 `Sogd`.
    Sogdian,
    /// `Sora_Sompeng`, ISO 15924 `Sora`.
    SoraSompeng,
    /// `Soyombo`, ISO 15924 `Soyo`.
    Soyombo,
    /// `Sundanese`, ISO 15924 `Sund`.
    Sundanese,
    /// `Sunuwar`, ISO 15924 `Sunu`.
    Sunuwar,
    /// `Syloti_Nagri`, ISO 15924 `Sylo`.
    SylotiNagri,
    /// `Syriac`, ISO 15924 `Syrc`.
    Syriac,
    /// `Tagalog`, ISO 15924 `Tglg`.
    Tagalog,
    /// `Tagbanwa`, ISO 15924 `Tagb`.
    Tagbanwa,
    /// `Tai_Le`, ISO 15924 `Tale`.
    TaiLe,
    /// `Tai_Tham`, ISO 15924 `Lana`.
    TaiTham,
    /// `Tai_Viet`, ISO 15924 `Tavt`.
    TaiViet,
    /// `Tai_Yo`, ISO 15924 `Tayo`.
    TaiYo,
    /// `Takri`, ISO 15924 `Takr`.
    Takri,
    /// `Tamil`, ISO 15924 `Taml`.
    Tamil,
    /// `Tangsa`, ISO 15924 `Tnsa`.
    Tangsa,
    /// `Tangut`, ISO 15924 `Tang`.
    Tangut,
    /// `Telugu`, ISO 15924 `Telu`.
    Telugu,
    /// `Thaana`, ISO 15924 `Thaa`.
    Thaana,
    /// `Thai`, ISO 15924 `Thai`.
    Thai,
    /// `Tibetan`, ISO 15924 `Tibt`.
    Tibetan,
    /// `Tifinagh`, ISO 15924 `Tfng`.
    Tifinagh,
    /// `Tirhuta`, ISO 15924 `Tirh`.
    Tirhuta,
    /// `Todhri`, ISO 15924 `Todr`.
    Todhri,
    /// `Tolong_Siki`, ISO 15924 `Tols`.
    TolongSiki,
    /// `Toto`, ISO 15924 `Toto`.
    Toto,
    /// `Tulu_Tigalari`, ISO 15924 `Tutg`.
    TuluTigalari,
    /// `Ugaritic`, ISO 15924 `Ugar`.
    Ugaritic,
    /// `Unknown`, ISO 15924 `Zzzz`.
    Unknown,
    /// `Vai`, ISO 15924 `Vaii`.
    Vai,
    /// `Vithkuqi`, ISO 15924 `Vith`.
    Vithkuqi,
    /// `Wancho`, ISO 15924 `Wcho`.
    Wancho,
    /// `Warang_Citi`, ISO 15924 `Wara`.
    WarangCiti,
    /// `Yezidi`, ISO 15924 `Yezi`.
    Yezidi,
    /// `Yi`, ISO 15924 `Yiii`.
    Yi,
    /// `Zanabazar_Square`, ISO 15924 `Zanb`.
    ZanabazarSquare,
}

impl Script {
    /// The script's ISO 15924 code, from `PropertyValueAliases.txt`.
    #[must_use]
    pub const fn iso15924(self) -> [u8; 4] {
        iso15924(self)
    }

    /// The OpenType script tag a face is asked for when a run is in this
    /// script, by the registry's default rule.
    ///
    /// The OpenType script tags are a Microsoft registry, not a Unicode
    /// property, and the registry's own default is the ISO 15924 code in lower
    /// case: `Ethi` becomes `ethi`, `Arab` becomes `arab`, `Latn` becomes
    /// `latn`. That is what this returns, straight from the vendored alias
    /// file, so no list of tags is written out here to fall out of date.
    ///
    /// **This is not the tag to ask a face for.** The registry departs from
    /// the default rule in a bounded set of cases, and a shaper has to try
    /// several tags in order and take the first the face declares. That is
    /// [`Script::opentype_tags`], and it is what [`crate::shape::Shaper`]
    /// calls; this is kept because it is the rule the others are exceptions
    /// to, and because two of the tests below are written against it.
    #[must_use]
    pub const fn opentype_tag(self) -> crate::Tag {
        let mut code = self.iso15924();
        let mut at = 0;
        while at < 4 {
            code[at] = code[at].to_ascii_lowercase();
            at += 1;
        }
        crate::Tag::new(&code)
    }

    /// Every OpenType script tag this script may be declared under, **most
    /// preferred first**.
    ///
    /// A shaper asks the face for each in turn and uses the first one it
    /// declares, falling back to `DFLT`. The order is the registry's own and
    /// the reason it matters is Indic: a face that declares `knd2` was written
    /// for the reformed Kannada model and a face that declares only `knda` was
    /// written for the old one, and asking for the wrong one gets a face's
    /// features in the wrong order rather than not at all.
    ///
    /// # The exceptions, and where each comes from
    ///
    /// Everything not named here is [`Script::opentype_tag`]. The registry's
    /// departures from that rule are three shapes:
    ///
    /// - **The ten Indic version-2 tags.** `bng2`, `dev2`, `gjr2`, `gur2`,
    ///   `knd2`, `mlm2`, `mym2`, `ory2`, `taml`→`tml2`, `telu`→`tel2`. Each is
    ///   listed *before* the v1 tag of the same script, because that is the
    ///   preference the registry states. Sinhala deliberately has no v2 tag,
    ///   and is therefore not here.
    /// - **Tags shorter than four letters, space-padded.** N'Ko is `nko `
    ///   where its ISO code is `Nkoo`, Lao is `lao ` where its code is `Laoo`,
    ///   and Yi is `yi  ` where its code is `Yiii`. Lower-casing the ISO code
    ///   gets all three wrong, and a face declaring `nko ` would have been
    ///   asked for `nkoo` and given `DFLT`.
    /// - **Two scripts to one tag.** Hiragana and Katakana are both `kana`;
    ///   the registry has no `hira`.
    ///
    /// # What this list is not
    ///
    /// It is not the whole registry. The registry also carries tags for things
    /// that are not UAX #24 scripts at all — `math`, `DFLT`, and the private
    /// `Harf`/`HARF` and `Buzz`/`BUZZ` tags one implementation uses to detect
    /// itself — and none of those can be reached from a `Script`, so none is
    /// here. `knd3`, which one text-rendering-tests face declares, is likewise
    /// not in the registry; see `tests/text_rendering.rs` for what that face
    /// is for.
    #[must_use]
    pub fn opentype_tags(self) -> Vec<crate::Tag> {
        use crate::Tag;
        let exceptions: &[Tag] = match self {
            // The ten version-2 Indic tags, newest first.
            Script::Bengali => &[Tag::new(b"bng2"), Tag::new(b"beng")],
            Script::Devanagari => &[Tag::new(b"dev2"), Tag::new(b"deva")],
            Script::Gujarati => &[Tag::new(b"gjr2"), Tag::new(b"gujr")],
            Script::Gurmukhi => &[Tag::new(b"gur2"), Tag::new(b"guru")],
            Script::Kannada => &[Tag::new(b"knd2"), Tag::new(b"knda")],
            Script::Malayalam => &[Tag::new(b"mlm2"), Tag::new(b"mlym")],
            Script::Myanmar => &[Tag::new(b"mym2"), Tag::new(b"mymr")],
            Script::Oriya => &[Tag::new(b"ory2"), Tag::new(b"orya")],
            Script::Tamil => &[Tag::new(b"tml2"), Tag::new(b"taml")],
            Script::Telugu => &[Tag::new(b"tel2"), Tag::new(b"telu")],
            // The space-padded three.
            Script::Nko => &[Tag::new(b"nko ")],
            Script::Lao => &[Tag::new(b"lao ")],
            Script::Yi => &[Tag::new(b"yi  ")],
            // The two that share one.
            Script::Hiragana | Script::Katakana => &[Tag::new(b"kana")],
            // Everything else is the default rule and nothing else. The
            // default is deliberately **not** appended to the lists above:
            // no face declares `nkoo`, and asking for a tag the registry
            // does not have would be this crate inventing one.
            _ => return vec![self.opentype_tag()],
        };
        exceptions.to_vec()
    }
}

/// A character's canonical decomposition, fully expanded, or `None`.
///
/// `Canonical_Decomposition_Mapping` from the vendored `UnicodeData.txt`, with
/// the compatibility mappings excluded and the canonical ones expanded until
/// nothing in them decomposes further — `build.rs` does both and says why.
///
/// # What this is and is not
///
/// It is **not** NFD on its own. NFD is this followed by the canonical
/// ordering of `Canonical_Combining_Class`, which is [`canonical_order`]'s:
/// `crate::shape` applies both, in that order, to a run the cluster model
/// shapes.
///
/// Hangul syllables decompose too, and **not here**: the Unicode Standard's
/// §3.12 states their mapping arithmetically and `UnicodeData.txt` lists none,
/// so a Hangul syllable comes back `None` rather than as its jamo, and
/// [`hangul_decomposition`] is the arithmetic.
#[must_use]
pub(crate) fn canonical_decomposition(c: char) -> Option<&'static [char]> {
    CANONICAL_DECOMPOSITION
        .binary_search_by_key(&c, |(code, _)| *code)
        .ok()
        .and_then(|at| CANONICAL_DECOMPOSITION.get(at))
        .map(|(_, parts)| *parts)
}

/// The one character canonically equivalent to `sequence`, a base and the
/// marks after it, where there is one (the Unicode Standard's §3.7, D70):
/// the character whose full canonical decomposition is the sequence's NFD,
/// each character decomposed and the marks put in canonical order
/// ([`canonical_order`]). The lowest such character where two are, as
/// U+00C5 is before U+212B. The letters of a Hangul syllable are equivalent to
/// it, as [`hangul_composition`] has it. `None` for a sequence of fewer than two
/// characters, and where none is equivalent — `css-fonts-4` §5.4's step 1.2
/// asks a face for this character.
#[must_use]
pub fn canonical_composite(sequence: &[char]) -> Option<char> {
    if sequence.len() < 2 {
        return None;
    }
    if let Some(syllable) = hangul_composition(sequence) {
        return Some(syllable);
    }
    let mut decomposed: Vec<(char, u32)> = Vec::with_capacity(sequence.len() + 2);
    for &c in sequence {
        match canonical_decomposition(c) {
            Some(parts) => decomposed.extend(parts.iter().map(|part| (*part, 0))),
            None => decomposed.push((c, 0)),
        }
    }
    canonical_order(&mut decomposed);
    CANONICAL_DECOMPOSITION
        .iter()
        .find(|(_, parts)| {
            parts.len() == decomposed.len()
                && parts
                    .iter()
                    .zip(&decomposed)
                    .all(|(part, (c, _))| part == c)
        })
        .map(|(c, _)| *c)
}

/// `text` in Normalization Form D (UAX #15): each character fully
/// decomposed, a Hangul syllable to its jamo, and each run of marks put in
/// canonical order ([`canonical_order`]). Two texts are canonically
/// equivalent (the Unicode Standard's D70) exactly where this makes one text
/// of both. Borrowed where nothing changes.
#[must_use]
pub fn decomposed(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let mut characters: Vec<(char, u32)> = Vec::with_capacity(text.len());
    for c in text.chars() {
        if let Some((lead, vowel, trail)) = hangul_decomposition(c) {
            characters.extend([(lead, 0), (vowel, 0)]);
            characters.extend(trail.map(|trail| (trail, 0)));
        } else if let Some(parts) = canonical_decomposition(c) {
            characters.extend(parts.iter().map(|part| (*part, 0)));
        } else {
            characters.push((c, 0));
        }
    }
    canonical_order(&mut characters);
    if characters.iter().map(|(c, _)| *c).eq(text.chars()) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(characters.into_iter().map(|(c, _)| c).collect())
}

/// A character's `Canonical_Combining_Class`, from field 3 of the vendored
/// `UnicodeData.txt`: 0 for a starter and for every code point the file does
/// not list, which is the property's own default.
#[must_use]
pub(crate) fn combining_class(c: char) -> u8 {
    lookup(CANONICAL_COMBINING_CLASS, c as u32, 0)
}

/// Puts each run of characters whose [`combining_class`] is not 0 in
/// canonical order: the Unicode Standard's §3.11 Canonical Ordering
/// Algorithm, which exchanges every reorderable pair (D108) — two adjacent
/// characters whose first class is greater than the second, the second not
/// 0 — until none is left.
///
/// Exchanging until none is left is a stable sort of each run by class, and
/// that is how it is done: a run already in order is read once and left
/// alone, and any other is sorted with the crate's one stable sort, so a run
/// of `n` marks costs on the order of `n log n` comparisons where exchanging
/// pairs one at a time costs `n²`. A starter (class 0) is never moved and
/// never crossed, and marks of one class keep the order they were typed in.
///
/// Every character keeps the cluster it stands for, except that a run the
/// ordering changes takes the smallest cluster in it, as
/// `crate::buffer::Buffer::reorder` gives a range it reorders: the run's
/// clusters stay monotonic, and the cluster they share stands for the whole
/// of the run's text.
pub(crate) fn canonical_order(characters: &mut [(char, u32)]) {
    let marks =
        |a: &(char, u32), b: &(char, u32)| combining_class(a.0) != 0 && combining_class(b.0) != 0;
    for run in characters.chunk_by_mut(marks) {
        let in_order = run.windows(2).all(|pair| match pair {
            [a, b] => {
                compared();
                combining_class(a.0) <= combining_class(b.0)
            }
            _ => true,
        });
        if in_order {
            continue;
        }
        crate::sort::by(run, |a, b| {
            compared();
            combining_class(a.0).cmp(&combining_class(b.0))
        });
        let cluster = run.iter().map(|(_, cluster)| *cluster).min().unwrap_or(0);
        for (_, at) in run.iter_mut() {
            *at = cluster;
        }
    }
}

/// One comparison of two characters' classes by [`canonical_order`], counted
/// on the thread that made it where the crate's tests are built.
fn compared() {
    #[cfg(test)]
    tests::COMPARISONS.with(|comparisons| comparisons.set(comparisons.get() + 1));
}

/// A precomposed Hangul syllable's conjoining jamo — its leading consonant,
/// its vowel and, where it has one, its trailing consonant — or `None` for any
/// character outside U+AC00 to U+D7A3.
///
/// The Unicode Standard's §3.12, *Hangul Syllable Decomposition*, which
/// states the mapping as arithmetic rather than as a table: with `SBase`
/// U+AC00, `LBase` U+1100, `VBase` U+1161, `TBase` U+11A7, `TCount` 28,
/// `NCount` 588 and `SCount` 11 172, a syllable `S` is `LBase + (S − SBase) /
/// NCount`, `VBase + ((S − SBase) % NCount) / TCount` and, where `(S − SBase) %
/// TCount` is not 0, `TBase` plus it. The standard's worked example takes
/// U+D4DB to U+1111 U+1171 U+11B6.
#[must_use]
pub fn hangul_decomposition(c: char) -> Option<(char, char, Option<char>)> {
    const S_BASE: u32 = 0xAC00;
    const L_BASE: u32 = 0x1100;
    const V_BASE: u32 = 0x1161;
    const T_BASE: u32 = 0x11A7;
    const T_COUNT: u32 = 28;
    const N_COUNT: u32 = 588;
    const S_COUNT: u32 = 11_172;
    let index = (c as u32)
        .checked_sub(S_BASE)
        .filter(|index| *index < S_COUNT)?;
    let lead = char::from_u32(L_BASE + index / N_COUNT)?;
    let vowel = char::from_u32(V_BASE + (index % N_COUNT) / T_COUNT)?;
    let trail = match index % T_COUNT {
        0 => None,
        t => Some(char::from_u32(T_BASE + t)?),
    };
    Some((lead, vowel, trail))
}

/// The Hangul syllable that a leading consonant, a vowel and maybe a trailing consonant are, or
/// that one without a trailing consonant and the one it takes are: what
/// [`hangul_decomposition`] takes apart, by the same arithmetic. `None` for any other
/// characters.
#[must_use]
pub fn hangul_composition(jamo: &[char]) -> Option<char> {
    let index = |c: char, base: u32, count: u32| {
        u32::from(c)
            .checked_sub(base)
            .filter(|index| *index < count)
    };
    // The trailing consonants are counted from one: none is zero.
    let last = |c: char| Some(1 + index(c, 0x11A8, 27)?);
    let open = |lead: char, vowel: char| {
        Some((index(lead, 0x1100, 19)? * 21 + index(vowel, 0x1161, 21)?) * 28)
    };
    let of = match *jamo {
        [lead, vowel, end] => open(lead, vowel)? + last(end)?,
        [first, second] => match index(first, 0xAC00, 11_172) {
            Some(of) => of + last(second).filter(|_| of % 28 == 0)?,
            None => open(first, second)?,
        },
        _ => return None,
    };
    char::from_u32(0xAC00 + of)
}

include!(concat!(env!("OUT_DIR"), "/ucd.rs"));

/// A code point's value in a sorted `(first, last, value)` table.
fn lookup<T: Copy>(table: &[(u32, u32, T)], code: u32, default: T) -> T {
    find(table, code).unwrap_or(default)
}

/// A code point's value in a sorted `(first, last, value)` table, or `None`
/// where no range holds it.
fn find<T: Copy>(table: &[(u32, u32, T)], code: u32) -> Option<T> {
    let mut low = 0usize;
    let mut high = table.len();
    while low < high {
        let middle = (low + high) / 2;
        let (first, last, value) = table[middle];
        if code < first {
            high = middle;
        } else if code > last {
            low = middle + 1;
        } else {
            return Some(value);
        }
    }
    None
}

/// The second column of a sorted `(key, value, extra)` table.
fn paired<T: Copy>(table: &[(u32, u32, T)], code: u32) -> Option<(u32, T)> {
    let mut low = 0usize;
    let mut high = table.len();
    while low < high {
        let middle = (low + high) / 2;
        let (key, value, extra) = table[middle];
        if code < key {
            high = middle;
        } else if code > key {
            low = middle + 1;
        } else {
            return Some((value, extra));
        }
    }
    None
}

/// The character's `Bidi_Class`.
///
/// Total: every code point has one, because `build.rs` applied the property's
/// own `@missing` defaults before merging, so there is no "not in the table"
/// case for a caller to guess about.
#[must_use]
pub fn bidi_class(c: char) -> BidiClass {
    lookup(BIDI_CLASS, c as u32, BidiClass::L)
}

/// The character this one is paired with, and which end of the pair it is.
///
/// `None` for everything that is not a bracket, which is all but sixty-odd
/// characters.
#[must_use]
pub fn bracket(c: char) -> Option<(char, BracketKind)> {
    let (code, kind) = paired(BRACKETS, c as u32)?;
    Some((char::from_u32(code)?, kind))
}

/// Whether the character opens something: its `General_Category` is `Ps`, an
/// opening bracket (every `Bidi_Paired_Bracket_Type` `Open` character is one)
/// or a low-9 quotation mark such as `„`, or `Pi`, an initial quotation mark
/// such as `“` or `«`.
///
/// From field 2 of the vendored `UnicodeData.txt`. The straight quotation
/// marks `"` and `'` are `Po`: they open and close alike, and are not here.
#[must_use]
pub(crate) fn opens(c: char) -> bool {
    OPENING_PUNCTUATION.binary_search(&(c as u32)).is_ok()
}

/// The character this one becomes when the run reads right to left (rule L4).
///
/// A *character*, not a glyph: UAX #9 says the mirroring is a rendering
/// operation and that a font may hold the mirrored form itself. This is the
/// character-level answer, which is the one a leaf crate can give.
#[must_use]
pub fn mirrored(c: char) -> Option<char> {
    let mut low = 0usize;
    let mut high = MIRRORING.len();
    let code = c as u32;
    while low < high {
        let middle = (low + high) / 2;
        let (key, value) = MIRRORING[middle];
        if code < key {
            high = middle;
        } else if code > key {
            low = middle + 1;
        } else {
            return char::from_u32(value);
        }
    }
    None
}

/// The character's UAX #24 `Script`.
///
/// [`Script::Unknown`] where `Scripts.txt` lists nothing, which is the value
/// the property itself gives an unassigned code point.
#[must_use]
pub fn script(c: char) -> Script {
    lookup(SCRIPT, c as u32, Script::Unknown)
}

/// A character's `Joining_Type`, which Arabic cursive joining is written in.
///
/// `U` — Non_Joining — for everything the vendored file does not list, which
/// is its own `@missing` line and therefore every character outside the
/// cursive scripts. See `build.rs` for why the derived file is read for it
/// rather than `ArabicShaping.txt`, which is read for [`joining_group`].
#[must_use]
pub fn joining_type(c: char) -> JoiningType {
    lookup(JOINING, c as u32, JoiningType::U)
}

/// A character's `Joining_Group`, from the vendored `ArabicShaping.txt`,
/// where it is one of the fifteen [`JoiningGroup`] names; `None` for every
/// other character.
#[must_use]
pub fn joining_group(c: char) -> Option<JoiningGroup> {
    find(JOINING_GROUP, c as u32)
}

/// A character's `Indic_Syllabic_Category`.
///
/// [`IndicSyllabic::Other`] — the `@missing` value — for everything the
/// vendored file does not list, which is every character outside the Brahmic
/// and Southeast Asian blocks.
#[must_use]
pub fn indic_syllabic(c: char) -> IndicSyllabic {
    lookup(INDIC_SYLLABIC, c as u32, IndicSyllabic::Other)
}

/// A character's `Indic_Positional_Category`.
///
/// [`IndicPositional::NotApplicable`] — the `@missing` value — for everything
/// that is not a dependent mark.
#[must_use]
pub fn indic_positional(c: char) -> IndicPositional {
    lookup(INDIC_POSITIONAL, c as u32, IndicPositional::NotApplicable)
}

/// A character's UAX #50 `Vertical_Orientation`.
///
/// Total, as [`bidi_class`] is: `build.rs` applied the file's `@missing`
/// default before its rows, so every code point has a value and the `R` this
/// falls back to is never reached.
#[must_use]
pub fn vertical_orientation(c: char) -> VerticalOrientation {
    lookup(VERTICAL_ORIENTATION, c as u32, VerticalOrientation::R)
}

/// A character's `General_Category` where it is a mark, from field 2 of the
/// vendored `UnicodeData.txt`; `None` for every character that is not one.
#[must_use]
pub fn mark_category(c: char) -> Option<MarkCategory> {
    find(MARKS, c as u32)
}

/// A character's `General_Category` where it is one of the five
/// [`GeneralClass`] names, from field 2 of the vendored `UnicodeData.txt`;
/// `None` for every other character.
#[must_use]
pub fn general_class(c: char) -> Option<GeneralClass> {
    find(GENERAL_CLASSES, c as u32)
}

/// A character's `General_Category` where it is a cased letter's — `Ll`,
/// `Lu` or `Lt` ([`LetterCase`]) — from field 2 of the vendored
/// `UnicodeData.txt`; `None` for every other character.
#[must_use]
pub fn letter_case(c: char) -> Option<LetterCase> {
    find(LETTER_CASES, c as u32)
}

/// Whether the character is `Default_Ignorable_Code_Point`, from the vendored
/// `DerivedCoreProperties.txt`: one a run draws nothing for unless a face
/// gives it a use, which [`crate::shape`] carries through `GSUB` for the
/// lookups that read it and removes after.
#[must_use]
pub fn default_ignorable(c: char) -> bool {
    let code = c as u32;
    DEFAULT_IGNORABLE
        .binary_search_by(|(first, last)| {
            if *last < code {
                core::cmp::Ordering::Less
            } else if *first > code {
                core::cmp::Ordering::Greater
            } else {
                core::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::{bidi_class, bracket, mirrored, script, BidiClass, BracketKind, Script};
    use std::cell::Cell;

    std::thread_local! {
        /// How many class comparisons [`super::canonical_order`] made on this
        /// thread.
        pub(super) static COMPARISONS: Cell<usize> = const { Cell::new(0) };
    }

    /// The groups kashida's ranking reads are `ArabicShaping.txt`'s field 3
    /// for the letters the file lists, a letter of another group has none —
    /// `MEEM`, `FARSI YEH`, keheh's `GAF` — and so has tatweel, of
    /// `No_Joining_Group`, and a letter of no cursive script.
    #[test]
    fn the_joining_groups_kashida_reads_are_the_files() {
        use super::{joining_group, JoiningGroup};
        for (c, group) in [
            ('\u{0627}', JoiningGroup::Alef),
            ('\u{0628}', JoiningGroup::Beh),
            ('\u{062A}', JoiningGroup::Beh),
            ('\u{062D}', JoiningGroup::Hah),
            ('\u{062F}', JoiningGroup::Dal),
            ('\u{0631}', JoiningGroup::Reh),
            ('\u{0633}', JoiningGroup::Seen),
            ('\u{0634}', JoiningGroup::Seen),
            ('\u{0635}', JoiningGroup::Sad),
            ('\u{0637}', JoiningGroup::Tah),
            ('\u{0639}', JoiningGroup::Ain),
            ('\u{0641}', JoiningGroup::Feh),
            ('\u{0642}', JoiningGroup::Qaf),
            ('\u{0643}', JoiningGroup::Kaf),
            ('\u{0644}', JoiningGroup::Lam),
            ('\u{0646}', JoiningGroup::Noon),
            ('\u{0649}', JoiningGroup::Yeh),
            ('\u{064A}', JoiningGroup::Yeh),
        ] {
            assert_eq!(joining_group(c), Some(group), "{c:?}");
        }
        for c in ['\u{0645}', '\u{06CC}', '\u{06A9}', '\u{0640}', 'a'] {
            assert_eq!(joining_group(c), None, "{c:?}");
        }
    }

    #[test]
    fn the_classes_of_the_characters_uax9s_own_examples_use() {
        assert_eq!(bidi_class('a'), BidiClass::L);
        // HEBREW LETTER ALEF.
        assert_eq!(bidi_class('\u{05D0}'), BidiClass::R);
        // ARABIC LETTER ALEF.
        assert_eq!(bidi_class('\u{0627}'), BidiClass::AL);
        assert_eq!(bidi_class('1'), BidiClass::EN);
        // ARABIC-INDIC DIGIT ONE.
        assert_eq!(bidi_class('\u{0661}'), BidiClass::AN);
        assert_eq!(bidi_class(' '), BidiClass::WS);
        assert_eq!(bidi_class('('), BidiClass::ON);
        assert_eq!(bidi_class('\u{2066}'), BidiClass::LRI);
        assert_eq!(bidi_class('\u{2069}'), BidiClass::PDI);
    }

    /// The `@missing` block defaults are applied, and this is the case that
    /// says so: U+05EB is unassigned, sits in the Hebrew block, and is `R`
    /// rather than the file-wide `L`.
    #[test]
    fn an_unassigned_code_point_in_a_right_to_left_block_is_not_left_to_right() {
        assert_eq!(bidi_class('\u{05EB}'), BidiClass::R);
        // And one in an Arabic block is AL rather than R.
        assert_eq!(bidi_class('\u{08B5}'), BidiClass::AL);
        // While an unassigned code point outside any such block stays L.
        assert_eq!(bidi_class('\u{0378}'), BidiClass::L);
    }

    #[test]
    fn brackets_pair_both_ways() {
        assert_eq!(bracket('('), Some((')', BracketKind::Open)));
        assert_eq!(bracket(')'), Some(('(', BracketKind::Close)));
        assert_eq!(bracket('a'), None);
    }

    #[test]
    fn mirroring_is_a_character_map() {
        assert_eq!(mirrored('('), Some(')'));
        assert_eq!(mirrored('<'), Some('>'));
        assert_eq!(mirrored('a'), None);
    }

    #[test]
    fn scripts_and_their_tags() {
        assert_eq!(script('a'), Script::Latin);
        assert_eq!(script('\u{1208}'), Script::Ethiopic);
        assert_eq!(script('\u{0627}'), Script::Arabic);
        assert_eq!(Script::Ethiopic.iso15924(), *b"Ethi");
        assert_eq!(Script::Ethiopic.opentype_tag(), crate::Tag::new(b"ethi"));
        assert_eq!(Script::Latin.opentype_tag(), crate::Tag::new(b"latn"));
        // The default rule still says `nkoo`, and the registry still says
        // `nko `. Milestone 3 asserted the first as the thing this crate did;
        // milestone 4 keeps that assertion and adds the second, so the two
        // stay visibly different rather than one quietly becoming the other.
        assert_eq!(Script::Nko.opentype_tag(), crate::Tag::new(b"nkoo"));
        assert_eq!(Script::Nko.opentype_tags(), vec![crate::Tag::new(b"nko ")]);
    }

    /// The registry's exceptions, each asserted against the rule it is an
    /// exception to, so that a list transcribed into the wrong column fails.
    #[test]
    fn the_registry_departs_from_the_default_rule_in_exactly_these_places() {
        use crate::Tag;
        // The ten Indic v2 tags: preferred first, v1 second, and the v1 is the
        // default rule's own answer.
        for (script, v2) in [
            (Script::Bengali, b"bng2"),
            (Script::Devanagari, b"dev2"),
            (Script::Gujarati, b"gjr2"),
            (Script::Gurmukhi, b"gur2"),
            (Script::Kannada, b"knd2"),
            (Script::Malayalam, b"mlm2"),
            (Script::Myanmar, b"mym2"),
            (Script::Oriya, b"ory2"),
            (Script::Tamil, b"tml2"),
            (Script::Telugu, b"tel2"),
        ] {
            let tags = script.opentype_tags();
            assert_eq!(tags.len(), 2, "{script:?}");
            assert_eq!(tags[0], Tag::new(v2), "{script:?}");
            assert_eq!(tags[1], script.opentype_tag(), "{script:?}");
        }
        // Sinhala is the Indic script the registry gave no v2 tag, and it is
        // absent from the list above rather than absent by accident.
        assert_eq!(Script::Sinhala.opentype_tags(), vec![Tag::new(b"sinh")]);
        // The space-padded three, none of which the default rule reaches.
        for (script, tag) in [
            (Script::Nko, b"nko "),
            (Script::Lao, b"lao "),
            (Script::Yi, b"yi  "),
        ] {
            assert_eq!(script.opentype_tags(), vec![Tag::new(tag)], "{script:?}");
            assert_ne!(script.opentype_tag(), Tag::new(tag), "{script:?}");
        }
        // Two scripts, one tag, and the registry has no `hira` at all.
        assert_eq!(Script::Hiragana.opentype_tags(), vec![Tag::new(b"kana")]);
        assert_eq!(Script::Katakana.opentype_tags(), vec![Tag::new(b"kana")]);
        assert_ne!(Script::Hiragana.opentype_tag(), Tag::new(b"kana"));
        // And the rule itself, for a script that is not an exception.
        assert_eq!(Script::Arabic.opentype_tags(), vec![Tag::new(b"arab")]);
    }

    /// A code point Unicode has not assigned to a script is `Unknown`, and a
    /// caller can tell that from a script it does know.
    #[test]
    fn an_unlisted_code_point_is_unknown() {
        assert_eq!(script('\u{E0080}'), Script::Unknown);
    }

    /// One character of each value UAX #50's table 1 gives an example of, and
    /// the two defaults: an unassigned code point the file lists in a CJK
    /// block is `U`, and one it does not list anywhere is the `@missing` `R`.
    #[test]
    fn each_vertical_orientation_and_its_default() {
        use super::{vertical_orientation, VerticalOrientation};
        for (c, expected) in [
            ('\u{6F22}', VerticalOrientation::U),   // 漢
            ('\u{304B}', VerticalOrientation::U),   // か
            ('\u{AC00}', VerticalOrientation::U),   // 가
            ('a', VerticalOrientation::R),          // Latin
            ('\u{1820}', VerticalOrientation::R),   // MONGOLIAN LETTER A
            ('\u{0627}', VerticalOrientation::R),   // ARABIC LETTER ALEF
            ('\u{3001}', VerticalOrientation::Tu),  // IDEOGRAPHIC COMMA
            ('\u{3041}', VerticalOrientation::Tu),  // HIRAGANA LETTER SMALL A
            ('\u{FF08}', VerticalOrientation::Tr),  // FULLWIDTH LEFT PARENTHESIS
            ('\u{30FC}', VerticalOrientation::Tr),  // PROLONGED SOUND MARK
            ('\u{E000}', VerticalOrientation::U),   // private use, listed
            ('\u{2FFFC}', VerticalOrientation::U),  // unassigned, plane 2
            ('\u{0378}', VerticalOrientation::R),   // unassigned, unlisted
            ('\u{10FFFD}', VerticalOrientation::U), // the last private use
            ('\u{10FFFF}', VerticalOrientation::R), // a noncharacter, unlisted
        ] {
            assert_eq!(vertical_orientation(c), expected, "{c:?}");
        }
        assert!(VerticalOrientation::U.is_upright());
        assert!(VerticalOrientation::Tu.is_upright());
        assert!(VerticalOrientation::Tr.is_upright());
        assert!(!VerticalOrientation::R.is_upright());
    }

    /// The three mark categories, and nothing that is not a mark.
    #[test]
    fn marks_are_mn_mc_and_me_and_nothing_else() {
        use super::{mark_category, MarkCategory};
        assert_eq!(mark_category('\u{0301}'), Some(MarkCategory::Mn));
        assert_eq!(mark_category('\u{3099}'), Some(MarkCategory::Mn));
        assert_eq!(mark_category('\u{FE00}'), Some(MarkCategory::Mn));
        assert_eq!(mark_category('\u{0903}'), Some(MarkCategory::Mc));
        assert_eq!(mark_category('\u{20DD}'), Some(MarkCategory::Me));
        assert_eq!(mark_category('\u{20E3}'), Some(MarkCategory::Me));
        for c in ['a', '\u{200D}', '\u{200C}', '\u{6F22}', '\u{309B}', ' '] {
            assert_eq!(mark_category(c), None, "{c:?}");
        }
    }

    /// The five `General_Category` values the USE classification reads, a
    /// range row's interior among them, and nothing else.
    #[test]
    fn the_general_classes_are_the_five_the_classification_reads() {
        use super::{general_class, GeneralClass};
        for (c, expected) in [
            ('\u{0E01}', GeneralClass::Lo), // THAI CHARACTER KO KAI
            ('\u{0E32}', GeneralClass::Lo), // THAI CHARACTER SARA AA
            ('\u{4E2D}', GeneralClass::Lo), // inside the CJK range row
            ('\u{AC01}', GeneralClass::Lo), // inside the Hangul range row
            ('!', GeneralClass::Po),
            ('\u{1AAD}', GeneralClass::Po), // TAI THAM SIGN CAANG
            ('\u{00A9}', GeneralClass::So),
            ('\u{1B66}', GeneralClass::So), // BALINESE MUSICAL SYMBOL DING
            ('$', GeneralClass::Sc),
            ('\u{09F2}', GeneralClass::Sc), // BENGALI RUPEE MARK
            (' ', GeneralClass::Zs),
            ('\u{00A0}', GeneralClass::Zs),
        ] {
            assert_eq!(general_class(c), Some(expected), "{c:?}");
        }
        for c in ['a', 'A', '1', '\u{0301}', '\u{0903}', '(', '\u{0378}'] {
            assert_eq!(general_class(c), None, "{c:?}");
        }
    }

    /// The cased letters' category is field 2 of the vendored
    /// `UnicodeData.txt`, every row of it: each `Ll`, `Lu` and `Lt` row reads
    /// back as its letter case, and every other code point as none.
    #[test]
    fn the_letter_cases_are_field_two_of_unicode_data() {
        use super::{letter_case, LetterCase};
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/ucd/UnicodeData.txt"),
        )
        .expect("the vendored UCD");
        let mut stated = std::collections::BTreeMap::new();
        for line in text.lines() {
            let fields: Vec<&str> = line.split(';').collect();
            let (Some(code), Some(category)) = (fields.first(), fields.get(2)) else {
                continue;
            };
            let case = match *category {
                "Ll" => LetterCase::Ll,
                "Lu" => LetterCase::Lu,
                "Lt" => LetterCase::Lt,
                _ => continue,
            };
            stated.insert(u32::from_str_radix(code, 16).expect("a code point"), case);
        }
        assert!(stated.len() > 2000, "{} cased letters", stated.len());
        for code in 0..=0x10_FFFFu32 {
            let Some(c) = char::from_u32(code) else {
                continue;
            };
            assert_eq!(letter_case(c), stated.get(&code).copied(), "{c:?}");
        }
        assert_eq!(letter_case('x'), Some(LetterCase::Ll));
        assert_eq!(letter_case('H'), Some(LetterCase::Lu));
        assert_eq!(letter_case('\u{01C5}'), Some(LetterCase::Lt));
        for c in ['1', '\u{00AA}', '\u{02B0}', '\u{4E2D}', ' '] {
            assert_eq!(letter_case(c), None, "{c:?}");
        }
    }

    /// A base and its marks compose to the one character canonically
    /// equivalent to them, whatever order marks of different classes were
    /// typed in; a sequence nothing is equivalent to, and one character
    /// alone, compose to nothing.
    #[test]
    fn a_base_and_its_marks_compose_to_their_canonical_equivalent() {
        use super::canonical_composite;
        assert_eq!(canonical_composite(&['e', '\u{301}']), Some('\u{E9}'));
        assert_eq!(canonical_composite(&['A', '\u{30A}']), Some('\u{C5}'));
        // Dot below (220) and circumflex (230), typed either way round.
        assert_eq!(
            canonical_composite(&['e', '\u{323}', '\u{302}']),
            Some('\u{1EC7}')
        );
        assert_eq!(
            canonical_composite(&['e', '\u{302}', '\u{323}']),
            Some('\u{1EC7}')
        );
        // A precomposed base and a further mark.
        assert_eq!(canonical_composite(&['\u{E9}', '\u{302}']), None);
        assert_eq!(
            canonical_composite(&['\u{EA}', '\u{301}']),
            Some('\u{1EBF}')
        );
        assert_eq!(canonical_composite(&['q', '\u{301}']), None);
        assert_eq!(canonical_composite(&['e']), None);
        // A syllable of Hangul, by its letters and by an open one and its last
        // consonant, and no syllable with a mark on it.
        for (letters, want) in [
            (&['\u{1112}', '\u{1161}'][..], Some('\u{D558}')),
            (&['\u{1112}', '\u{1161}', '\u{11AB}'], Some('\u{D55C}')),
            (&['\u{D558}', '\u{11AB}'], Some('\u{D55C}')),
            (&['\u{D558}', '\u{301}'], None),
            (&['\u{1112}', '\u{1161}', '\u{302E}'], None),
        ] {
            assert_eq!(canonical_composite(letters), want, "{letters:?}");
        }
    }

    /// Canonically equivalent texts have one Normalization Form D: a
    /// precomposed letter and its base with the mark, a singleton and what it
    /// stands for, marks of different classes typed either way round, and a
    /// Hangul syllable and its jamo. Marks of one class keep their order,
    /// a compatibility character is itself, and a text nothing changes comes
    /// back as it was.
    #[test]
    fn equivalent_texts_have_one_decomposed_form() {
        use super::decomposed;
        use std::borrow::Cow;
        assert_eq!(decomposed("caf\u{E9}"), "cafe\u{301}");
        assert_eq!(decomposed("\u{212B}"), decomposed("A\u{30A}"));
        assert_eq!(decomposed("\u{1EC7}"), "e\u{323}\u{302}");
        assert_eq!(decomposed("e\u{302}\u{323}"), "e\u{323}\u{302}");
        assert_eq!(decomposed("\u{D4DB}"), "\u{1111}\u{1171}\u{11B6}");
        assert_eq!(decomposed("\u{AC00}"), "\u{1100}\u{1161}");
        assert_ne!(decomposed("a\u{301}\u{302}"), decomposed("a\u{302}\u{301}"));
        for same in ["plain", "", "\u{FB01}", "cafe\u{301}", "\u{5E9}\u{5C1}"] {
            assert!(matches!(decomposed(same), Cow::Borrowed(text) if text == same));
        }
    }

    /// FT-08.15: a precomposed Hangul syllable's jamo, by the Unicode
    /// Standard's §3.12 arithmetic, its worked example held.
    #[test]
    fn a_hangul_syllable_decomposes_by_arithmetic() {
        use super::hangul_decomposition;
        // The Unicode Standard's §3.12 worked example: U+D4DB is U+1111
        // U+1171 U+11B6.
        assert_eq!(
            hangul_decomposition('\u{D4DB}'),
            Some(('\u{1111}', '\u{1171}', Some('\u{11B6}')))
        );
        // The first syllable has no trailing consonant, and the last has the
        // last of each.
        assert_eq!(
            hangul_decomposition('\u{AC00}'),
            Some(('\u{1100}', '\u{1161}', None))
        );
        assert_eq!(
            hangul_decomposition('\u{D7A3}'),
            Some(('\u{1112}', '\u{1175}', Some('\u{11C2}')))
        );
        // Every syllable has its two or three, in the jamo blocks, and nothing
        // either side of the range has any.
        for code in 0xAC00..=0xD7A3u32 {
            let syllable = char::from_u32(code).expect("a syllable is a character");
            let (lead, vowel, trail) =
                hangul_decomposition(syllable).expect("every syllable decomposes");
            assert!(('\u{1100}'..='\u{1112}').contains(&lead), "{syllable}");
            assert!(('\u{1161}'..='\u{1175}').contains(&vowel), "{syllable}");
            assert!(
                trail.is_none_or(|trail| ('\u{11A8}'..='\u{11C2}').contains(&trail)),
                "{syllable}"
            );
        }
        for c in ['\u{ABFF}', '\u{D7A4}', '\u{1100}', 'a'] {
            assert_eq!(hangul_decomposition(c), None, "{c:?}");
        }
        // And the canonical table holds none, which is why this is separate.
        assert_eq!(super::canonical_decomposition('\u{D4DB}'), None);
    }

    /// The syllables of Hangul by the arithmetic of the Unicode Standard's §3.12, the
    /// first and the last of it, and no other three characters.
    #[test]
    fn jamo_make_the_syllable_they_spell() {
        use super::{hangul_composition, hangul_decomposition};
        for (jamo, want) in [
            (&['\u{1100}', '\u{1161}'][..], Some('\u{AC00}')),
            (&['\u{1100}', '\u{1161}', '\u{11A8}'], Some('\u{AC01}')),
            (&['\u{1112}', '\u{1175}', '\u{11C2}'], Some('\u{D7A3}')),
            (&['\u{AC00}', '\u{11A8}'], Some('\u{AC01}')),
            (&['\u{AC01}', '\u{11A8}'], None),
            (&['\u{AC00}', '\u{1161}'], None),
            (&['\u{1100}'], None),
            (&['\u{1100}', '\u{11A8}'], None),
            (&['\u{1100}', '\u{1161}', '\u{11A7}'], None),
            (&['a', 'b'], None),
        ] {
            assert_eq!(hangul_composition(jamo), want, "{jamo:?}");
        }
        for syllable in '\u{AC00}'..='\u{D7A3}' {
            let (lead, vowel, trail) = hangul_decomposition(syllable).expect("it has its letters");
            let jamo: Vec<char> = [lead, vowel].into_iter().chain(trail).collect();
            assert_eq!(hangul_composition(&jamo), Some(syllable));
        }
    }

    /// `text`'s characters, each with its byte offset as its cluster: what
    /// `crate::shape` hands [`super::canonical_order`] for a run of text
    /// nothing in which decomposes.
    fn typed(text: &str) -> Vec<(char, u32)> {
        text.char_indices()
            .map(|(at, c)| (c, u32::try_from(at).expect("a short text")))
            .collect()
    }

    /// FT-08.16: canonical ordering, the Unicode Standard's §3.11, over the
    /// classes field 3 of `UnicodeData.txt` gives.
    ///
    /// The reorderable pair (D108) is exchanged — Tai Tham's class-230 marks
    /// typed before `SAKOT` (U+1A60, class 9), the shape of every corpus case
    /// typed out of canonical order (`docs/design/shaping.md`, *Canonical
    /// ordering*) — and nothing else moves: a starter is never crossed, marks
    /// of one class keep their typed order, and text in order keeps its
    /// clusters. A run the ordering changes takes its smallest cluster. And
    /// the comparisons it makes over 4 096 marks in descending class order
    /// are at most five times those over 1 024, where exchanging pairs one at
    /// a time would make sixteen times as many.
    #[test]
    fn marks_are_put_in_canonical_order() {
        use super::{canonical_order, combining_class, CANONICAL_COMBINING_CLASS};

        for (c, class) in [
            ('a', 0),
            ('\u{0301}', 230),
            ('\u{0323}', 220),
            ('\u{0328}', 202),
            ('\u{1A60}', 9),
            ('\u{1A75}', 230),
            ('\u{1A76}', 230),
            ('\u{1A7A}', 230),
            ('\u{1A7F}', 220),
            ('\u{0F71}', 129),
            ('\u{0CBC}', 7),
            ('\u{0CCD}', 9),
            ('\u{0CC2}', 0),
            ('\u{D4DB}', 0),
            ('\u{10FFFF}', 0),
        ] {
            assert_eq!(combining_class(c), class, "{c:?}");
        }

        // `SHLANA-7/4`, U+1A37 U+1A76 U+1A60 U+1A3E U+1A63: the class-230
        // mark and `SAKOT` exchanged, the two taking the first one's cluster.
        let mut run = typed("\u{1A37}\u{1A76}\u{1A60}\u{1A3E}\u{1A63}");
        canonical_order(&mut run);
        assert_eq!(
            run,
            [
                ('\u{1A37}', 0),
                ('\u{1A60}', 3),
                ('\u{1A76}', 3),
                ('\u{1A3E}', 9),
                ('\u{1A63}', 12)
            ]
        );
        // `SHLANA-2/14`: its first class-230 mark and `SAKOT` exchanged, and
        // its second `SAKOT` and class-230 mark, a consonant between them,
        // left where they are.
        let mut run =
            typed("\u{1A3E}\u{1A6F}\u{1A76}\u{1A60}\u{1A36}\u{1A60}\u{1A45}\u{1A75}\u{1A63}");
        canonical_order(&mut run);
        let order: String = run.iter().map(|(c, _)| *c).collect();
        assert_eq!(
            order,
            "\u{1A3E}\u{1A6F}\u{1A60}\u{1A76}\u{1A36}\u{1A60}\u{1A45}\u{1A75}\u{1A63}"
        );
        let clusters: Vec<u32> = run.iter().map(|(_, cluster)| *cluster).collect();
        assert_eq!(clusters, [0, 3, 6, 6, 12, 15, 18, 21, 24]);
        // `SHLANA-10/21` types U+1A75, another class-230 mark, before `SAKOT`.
        let mut run = typed("\u{1A3B}\u{1A66}\u{1A75}\u{1A60}\u{1A36}");
        canonical_order(&mut run);
        let order: String = run.iter().map(|(c, _)| *c).collect();
        assert_eq!(order, "\u{1A3B}\u{1A66}\u{1A60}\u{1A75}\u{1A36}");

        // Text in canonical order is left as it is, clusters and all.
        for text in [
            "\u{1A37}\u{1A60}\u{1A76}\u{1A3E}",
            "a\u{0323}\u{0301}",
            // Marks of one class keep their typed order.
            "a\u{0301}\u{0300}",
            "\u{1A20}\u{1A75}\u{1A76}",
            // A starter between two marks is never crossed.
            "\u{0301}a\u{0323}",
            "\u{1A76}\u{1A37}\u{1A60}",
        ] {
            let mut run = typed(text);
            canonical_order(&mut run);
            assert_eq!(run, typed(text), "{text:?}");
        }
        // Three marks out of order sort fully, the equal classes' order kept,
        // and the run takes its smallest cluster.
        let mut run = typed("a\u{0301}\u{0328}\u{0300}\u{0323}b");
        canonical_order(&mut run);
        assert_eq!(
            run,
            [
                ('a', 0),
                ('\u{0328}', 1),
                ('\u{0323}', 1),
                ('\u{0301}', 1),
                ('\u{0300}', 1),
                ('b', 9)
            ]
        );

        // The comparisons over runs of marks in descending class order: every
        // class the table holds, from the highest down, spread evenly over
        // the run.
        let mut classes: Vec<(u8, char)> = Vec::new();
        for (first, _, class) in CANONICAL_COMBINING_CLASS {
            if !classes.iter().any(|(seen, _)| seen == class) {
                let c = char::from_u32(*first).expect("a listed code point is a character");
                classes.push((*class, c));
            }
        }
        classes.sort_unstable_by_key(|(class, _)| std::cmp::Reverse(*class));
        assert!(classes.len() > 50, "{} classes", classes.len());
        let comparisons = |count: usize| {
            let mut run: Vec<(char, u32)> = (0..count)
                .map(|at| {
                    let (_, c) = classes[at * classes.len() / count];
                    (c, u32::try_from(at).expect("a short run"))
                })
                .collect();
            let before = COMPARISONS.with(Cell::get);
            canonical_order(&mut run);
            let made = COMPARISONS.with(Cell::get) - before;
            assert!(
                run.windows(2)
                    .all(|pair| combining_class(pair[0].0) <= combining_class(pair[1].0)),
                "{count} marks are in canonical order"
            );
            made
        };
        let (fewer, more) = (comparisons(1024), comparisons(4096));
        assert!(
            more <= fewer * 5,
            "{more} comparisons over 4 096 marks, {fewer} over 1 024"
        );
    }

    /// `Ps` and `Pi` from `UnicodeData.txt`: every opening bracket rule N0
    /// pairs, and the opening quotation marks it does not, and nothing that
    /// closes or that does both.
    #[test]
    fn what_opens_is_general_category_ps_and_pi() {
        use super::{opens, BRACKETS};
        for (code, _, kind) in BRACKETS {
            let c = char::from_u32(*code).expect("a bracket is a character");
            assert_eq!(opens(c), *kind == BracketKind::Open, "{c:?}");
        }
        // Ps: brackets and the low-9 quotation marks; Pi: the initial ones.
        for c in [
            '(', '[', '{', '\u{201A}', '\u{201E}', '\u{201C}', '\u{2018}', '\u{AB}', '\u{2039}',
        ] {
            assert!(opens(c), "{c:?}");
        }
        // Pe, Pf, the straight marks (Po), a dash (Pd), a comma, a bullet.
        for c in [
            ')', '\u{201D}', '\u{2019}', '\u{BB}', '"', '\'', '\u{2014}', '-', ',', '\u{2022}',
            '\u{60C}',
        ] {
            assert!(!opens(c), "{c:?}");
        }
    }
}

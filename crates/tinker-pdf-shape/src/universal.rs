//! The Universal Shaping Engine's cluster model: what a syllable is, and which
//! of its characters have to move.
//!
//! Milestone 5 of `docs/design/shaping.md`, which calls this the roadmap's
//! largest single item and USE correctness *"effectively unbounded"*. What is
//! here is the part the vendored fixtures adjudicate, and
//! `docs/features/fonts.md` says by name which scripts that leaves shaped but
//! unverified. Nothing here is claimed beyond what SHBALI, SHKNDA and SHLANA
//! check, and they check it whole but for the twenty-one Tai Tham cases the
//! vendored face cannot produce, which `tests/text_rendering.rs` keeps counted
//! (H-146).
//!
//! # The one thing a Brahmic shaper must do that a Latin one need not
//!
//! A dependent vowel is **typed after the consonant it belongs to and drawn on
//! whichever side the script puts it** — and for a good many of them that side
//! is the left. `Indic_Positional_Category` says which, and the value that
//! costs work is `Left`: those characters are stored after their base and have
//! to be moved before it before any lookup that positions them can match.
//!
//! Tai Tham's `U+1A6E TAI THAM VOWEL SIGN E` is the plain case, and
//! text-rendering-tests SHLANA-1/21 states it outright: two characters typed
//! consonant-then-vowel, and an expected rendering of vowel-then-consonant.
//! Balinese `SHBALI-2/1` is the case that says **how far** it moves: past a
//! whole conjunct, to the front of the syllable, and not merely past the
//! consonant it is attached to.
//!
//! `Visual_Order_Left` is the opposite value and the reason the property has
//! two: those characters are *already* stored where they are drawn, and moving
//! one would break a script that was fine.
//!
//! # What a syllable is here
//!
//! Two answers, chosen by the run's script ([`clusters`]).
//!
//! A run of a script the specification's table of registered tags lists, Tai
//! Tham excepted, is cut by **the published grammar** (*Cluster validation*):
//! its seven cluster types, recognised by a hand-written walk over the
//! classes, the longest type that matches taken at each start, `CGJ` and the
//! joiners where the specification puts them, a cluster that starts with a
//! mark broken, and a cut after 31 characters. `docs/design/shaping.md`, *The
//! cluster grammar*, transcribes the patterns.
//!
//! Tai Tham and every Brahmic script the table does not list keep
//! **milestone 5's cluster**: a base and everything that hangs off it, in any
//! order. A new one starts at a base unless a halant has come since the last
//! base with only dependents after it — a halant is precisely the statement
//! that the next consonant belongs to this cluster — and `CGJ` continues the
//! cluster it stands in. Anything that is not Brahmic at all ends the syllable
//! it interrupts and stands alone. The corpus is why: about half of Tai Tham's
//! cases are typed in orders the published grammar refuses, and every one of
//! their fixtures draws them as one cluster.
//!
//! # The three rules, reintroduced as defects and counted
//!
//! Each was put back and `cargo test -p tinker-pdf-shape --no-fail-fast` run
//! against it, so these are measured and not expected:
//!
//! | Defect reintroduced | Tests that caught it |
//! | --- | --- |
//! | The halant moves the reordering insertion point again | 3 |
//! | The reordering pause is skipped altogether | 2 |
//! | Canonical decomposition is switched off | 2 |
//! | The OpenType Indic model is switched off, Kannada shaped by this module's plan | 5 |
//!
//! The first is caught by this module's own unit test as well as by
//! `tests/text_rendering.rs` and `tests/fingerprints.rs`; the next two are
//! caught only by those, because both defects are in `crate::shape`'s *use* of
//! this module and [`reorder`] answers correctly for the categories it is
//! handed either way. That asymmetry is the reason the conformance suite is
//! the guard and the unit tests are the explanation. The fourth is caught by
//! `crate::shape`'s plan test, by `tests/fingerprints.rs`, and by three of
//! `tests/text_rendering.rs`'s: the cases reproduced, the triage, which then
//! holds `SHKNDA-2`'s six beside the twenty-one the vendored Tai Tham face
//! cannot produce, and the sections claimed whole, `SHKNDA-2` among them.
//!
//! # Why the syllable outlives this module
//!
//! Every USE feature is applied **per syllable**: a rule may not match across a
//! cluster boundary, because two adjacent syllables are two words as far as a
//! conjunct-forming lookup is concerned. That is carried on the buffer rather
//! than done here, so that the whole of `GSUB` obeys it; see
//! [`crate::buffer::Buffer::set_syllable`].

use crate::unicode::{
    general_class, indic_positional, indic_syllabic, joining_type, mark_category, script,
    GeneralClass, IndicPositional, IndicSyllabic, JoiningType, MarkCategory, Script,
};

/// What a character is to the Universal Shaping Engine: its class and, where
/// the class has them, its subclass.
///
/// The specification's own sigla, from *Character classification*
/// (`docs/design/shaping.md`, *Character categories*), with the subclass
/// spelled into the variant — `VPre` is a `VOWEL_PRE`, `CmAbv` a
/// `CONS_MOD_ABOVE` — so that one value says everything the grammar asks of a
/// character. [`Category::role`] is the part milestone 5's cluster model
/// reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Category {
    /// `B`, a base: a consonant, an independent vowel, a number, a letter a
    /// cursive script joins, or a dependent sign that is a letter of its own.
    B,
    /// `CGJ`, U+034F COMBINING GRAPHEME JOINER.
    Cgj,
    /// `CMAbv`, a consonant modifier above: a nukta, a gemination mark, a
    /// consonant killer or a symbol modifier, drawn above.
    CmAbv,
    /// `CMBlw`, the same drawn below.
    CmBlw,
    /// `CS`, a consonant with a stacker.
    Cs,
    /// `FAbv`, a final consonant above.
    FAbv,
    /// `FBlw`, a final consonant below.
    FBlw,
    /// `FPst`, a final consonant after.
    FPst,
    /// `FM`, a final modifier: what closes a syllable.
    Fm,
    /// `G`, a hieroglyph.
    G,
    /// `GB`, a generic base: a placeholder such as U+00A0, a bullet, a
    /// square.
    Gb,
    /// `H`, a halant: a virama, or an invisible stacker such as Tai Tham's
    /// `SAKOT`.
    H,
    /// `HM`, a hieroglyph modifier.
    Hm,
    /// `HN`, a number joiner.
    Hn,
    /// `HR`, a hieroglyph mirror.
    Hr,
    /// `IND`, an independent base: punctuation, a dead consonant, a
    /// modifying letter, a letter of no category at all. It takes nothing
    /// after it.
    Ind,
    /// `J`, a hieroglyph joiner.
    J,
    /// `MPre`, a medial consonant before the base.
    MPre,
    /// `MAbv`, a medial consonant above.
    MAbv,
    /// `MBlw`, a medial consonant below.
    MBlw,
    /// `MPst`, a medial consonant after.
    MPst,
    /// `N`, a number base that joins.
    N,
    /// `O`, other: a space, a common punctuation mark, a digit, anything of
    /// the `Common` or `Inherited` script that is not named elsewhere.
    #[default]
    O,
    /// `R`, a repha: a consonant that prefixes the base.
    R,
    /// `RK`, a reordering killer.
    Rk,
    /// `Rsv`, a code point no script holds.
    Rsv,
    /// `S`, a symbol.
    S,
    /// `SB`, what begins a hieroglyph segment.
    Sb,
    /// `SE`, what ends one.
    Se,
    /// `SUB`, a subjoined consonant.
    Sub,
    /// `VPre`, a vowel drawn before the base.
    VPre,
    /// `VAbv`, a vowel drawn above.
    VAbv,
    /// `VBlw`, a vowel drawn below.
    VBlw,
    /// `VPst`, a vowel drawn after.
    VPst,
    /// `VMPre`, a vowel modifier before the base.
    VmPre,
    /// `VMAbv`, a vowel modifier above: a bindu, a tone mark, a cantillation
    /// mark, a register shifter, a visarga.
    VmAbv,
    /// `VMBlw`, the same below.
    VmBlw,
    /// `VMPst`, the same after.
    VmPst,
    /// `VS`, a variation selector, U+FE00–U+FE0F.
    Vs,
    /// `WJ`, U+2060 WORD JOINER.
    Wj,
    /// `ZWJ`.
    Zwj,
    /// `ZWNJ`.
    Zwnj,
}

/// What milestone 5's cluster model reads of a [`Category`]: the one question
/// its syllable rule, its reordering pause and `rphf`'s offer each ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// The thing a syllable is built around.
    Base,
    /// Says the next base continues this syllable rather than starting one.
    Halant,
    /// A dependent drawn before its base, and so one the pause moves there.
    PreBase,
    /// Any other dependent.
    Mark,
    /// Outside every syllable: a space, Latin, punctuation, a symbol.
    Other,
}

impl Category {
    /// The role milestone 5's model gives this class.
    ///
    /// On every character the vendored corpora type this is the answer the
    /// five categories gave; `docs/design/shaping.md` names the classes whose
    /// role differs off them, each one the specification classifies
    /// differently from milestone 5.
    pub(crate) const fn role(self) -> Role {
        match self {
            Category::B | Category::Gb | Category::Cs | Category::N | Category::R | Category::G => {
                Role::Base
            }
            Category::H => Role::Halant,
            Category::MPre | Category::VPre | Category::VmPre => Role::PreBase,
            Category::CmAbv
            | Category::CmBlw
            | Category::FAbv
            | Category::FBlw
            | Category::FPst
            | Category::Fm
            | Category::Hm
            | Category::Hn
            | Category::Hr
            | Category::J
            | Category::MAbv
            | Category::MBlw
            | Category::MPst
            | Category::Rk
            | Category::Sub
            | Category::VAbv
            | Category::VBlw
            | Category::VPst
            | Category::VmAbv
            | Category::VmBlw
            | Category::VmPst
            | Category::Zwj
            | Category::Zwnj => Role::Mark,
            Category::Cgj
            | Category::Ind
            | Category::O
            | Category::Rsv
            | Category::S
            | Category::Sb
            | Category::Se
            | Category::Vs
            | Category::Wj => Role::Other,
        }
    }
}

/// A syllabic value the specification's override file assigns: one of
/// Unicode's, one of its own two, or a hieroglyph class of its
/// `Extended_Syllabic_Category`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syllabic {
    /// A value Unicode's `Indic_Syllabic_Category` has.
    Unicode(IndicSyllabic),
    /// `Symbol_Modifier`, a consonant modifier to the classification.
    SymbolModifier,
    /// `Consonant_Final_Modifier`, which the classification table predates and
    /// this crate reads as `FM`.
    ConsonantFinalModifier,
    /// `Hieroglyph`.
    Hieroglyph,
    /// `Hieroglyph_Joiner`.
    HieroglyphJoiner,
    /// `Hieroglyph_Mark_Begin` and `Hieroglyph_Segment_Begin`.
    HieroglyphBegin,
    /// `Hieroglyph_Mark_End` and `Hieroglyph_Segment_End`.
    HieroglyphEnd,
    /// `Hieroglyph_Mirror`.
    HieroglyphMirror,
    /// `Hieroglyph_Modifier`.
    HieroglyphModifier,
}

/// *Overrides to Unicode categories*: `IndicSyllabicCategory-Additional.txt`,
/// transcribed at its Unicode 18.0 revision, sorted, every range assigned at
/// the pinned 17.0.0 (`docs/design/shaping.md`, *Character categories*).
static SYLLABIC_OVERRIDES: &[(u32, u32, Syllabic)] = {
    use IndicSyllabic as I;
    use Syllabic::{
        ConsonantFinalModifier, Hieroglyph, HieroglyphBegin, HieroglyphEnd, HieroglyphJoiner,
        HieroglyphMirror, HieroglyphModifier, SymbolModifier, Unicode,
    };
    &[
        (0x005B, 0x005B, HieroglyphBegin),
        (0x005D, 0x005D, HieroglyphEnd),
        (0x007B, 0x007B, HieroglyphBegin),
        (0x007D, 0x007D, HieroglyphEnd),
        (0x07EB, 0x07F3, Unicode(I::ToneMark)),
        (0x07FD, 0x07FD, Unicode(I::ToneMark)),
        (0x0800, 0x0815, Unicode(I::Consonant)),
        (0x0840, 0x0858, Unicode(I::Consonant)),
        (0x0859, 0x085B, Unicode(I::Nukta)),
        (0x0B55, 0x0B55, Unicode(I::VowelDependent)),
        (0x0F00, 0x0F01, Unicode(I::Consonant)),
        (0x0F04, 0x0F06, Unicode(I::Consonant)),
        (0x0F39, 0x0F39, Unicode(I::Nukta)),
        (0x0F71, 0x0F71, Unicode(I::Nukta)),
        (0x0F7F, 0x0F7F, Unicode(I::ConsonantDead)),
        (0x0F86, 0x0F87, Unicode(I::ToneMark)),
        (0x17CF, 0x17CF, Unicode(I::ToneMark)),
        (0x1800, 0x1800, Unicode(I::Consonant)),
        (0x1807, 0x1807, Unicode(I::Consonant)),
        (0x180A, 0x180A, Unicode(I::Consonant)),
        (0x1820, 0x1878, Unicode(I::Consonant)),
        (0x1880, 0x1884, Unicode(I::ConsonantPlaceholder)),
        (0x1885, 0x1886, Unicode(I::Nukta)),
        (0x18A9, 0x18A9, Unicode(I::Nukta)),
        (0x193A, 0x193A, Unicode(I::Bindu)),
        (0x19C1, 0x19C7, Unicode(I::Consonant)),
        (0x1A7B, 0x1A7C, Unicode(I::ToneMark)),
        (0x1A7F, 0x1A7F, Unicode(I::ToneMark)),
        (0x1B6B, 0x1B73, SymbolModifier),
        (0x1C36, 0x1C36, ConsonantFinalModifier),
        (0x1CF8, 0x1CF9, Unicode(I::CantillationMark)),
        (0x25CC, 0x25CC, Unicode(I::Consonant)),
        (0x27E6, 0x27E6, HieroglyphBegin),
        (0x27E7, 0x27E7, HieroglyphEnd),
        (0x27E8, 0x27E8, HieroglyphBegin),
        (0x27E9, 0x27E9, HieroglyphEnd),
        (0x2D30, 0x2D67, Unicode(I::Consonant)),
        (0x2D6F, 0x2D6F, Unicode(I::Consonant)),
        (0x2D7F, 0x2D7F, Unicode(I::Virama)),
        (0x2E22, 0x2E22, HieroglyphBegin),
        (0x2E23, 0x2E23, HieroglyphEnd),
        (0x2E24, 0x2E24, HieroglyphBegin),
        (0x2E25, 0x2E25, HieroglyphEnd),
        (0xAA29, 0xAA29, Unicode(I::Bindu)),
        (0xAAB1, 0xAAB1, Unicode(I::VowelIndependent)),
        (0xAABA, 0xAABA, Unicode(I::VowelIndependent)),
        (0xAABD, 0xAABD, Unicode(I::VowelIndependent)),
        (0xFE00, 0xFE0F, Unicode(I::ModifyingLetter)),
        (0x1_0570, 0x1_057A, Unicode(I::Consonant)),
        (0x1_057C, 0x1_058A, Unicode(I::Consonant)),
        (0x1_058C, 0x1_0592, Unicode(I::Consonant)),
        (0x1_0594, 0x1_0595, Unicode(I::Consonant)),
        (0x1_0597, 0x1_05A1, Unicode(I::Consonant)),
        (0x1_05A3, 0x1_05B1, Unicode(I::Consonant)),
        (0x1_05B3, 0x1_05B9, Unicode(I::Consonant)),
        (0x1_05BB, 0x1_05BC, Unicode(I::Consonant)),
        (0x1_0A0D, 0x1_0A0D, Unicode(I::Bindu)),
        (0x1_0AC0, 0x1_0AC7, Unicode(I::Consonant)),
        (0x1_0AC9, 0x1_0AE4, Unicode(I::Consonant)),
        (0x1_0AE5, 0x1_0AE6, Unicode(I::Nukta)),
        (0x1_0D00, 0x1_0D23, Unicode(I::Consonant)),
        (0x1_0D24, 0x1_0D26, Unicode(I::ToneMark)),
        (0x1_0D27, 0x1_0D27, Unicode(I::GeminationMark)),
        (0x1_0D30, 0x1_0D39, Unicode(I::Number)),
        (0x1_0D4A, 0x1_0D65, Unicode(I::Consonant)),
        (0x1_0D69, 0x1_0D6D, Unicode(I::VowelDependent)),
        (0x1_0D6F, 0x1_0D6F, Unicode(I::Consonant)),
        (0x1_0D70, 0x1_0D85, Unicode(I::Consonant)),
        (0x1_0E80, 0x1_0EA9, Unicode(I::Consonant)),
        (0x1_0EAB, 0x1_0EAC, Unicode(I::VowelDependent)),
        (0x1_0EB0, 0x1_0EB1, Unicode(I::Consonant)),
        (0x1_0F30, 0x1_0F45, Unicode(I::Consonant)),
        (0x1_0F46, 0x1_0F50, Unicode(I::ToneMark)),
        (0x1_0F51, 0x1_0F54, Unicode(I::Number)),
        (0x1_0F70, 0x1_0F81, Unicode(I::Consonant)),
        (0x1_0F82, 0x1_0F85, Unicode(I::Nukta)),
        (0x1_1134, 0x1_1134, Unicode(I::GeminationMark)),
        (0x1_11DA, 0x1_11DA, Unicode(I::Consonant)),
        (0x1_13CE, 0x1_13CE, Unicode(I::Bindu)),
        (0x1_13CF, 0x1_13CF, Unicode(I::Nukta)),
        (0x1_1A3B, 0x1_1A3E, Unicode(I::ConsonantSubjoined)),
        (0x1_3000, 0x1_342F, Hieroglyph),
        (0x1_3430, 0x1_3436, HieroglyphJoiner),
        (0x1_3437, 0x1_3437, HieroglyphBegin),
        (0x1_3438, 0x1_3438, HieroglyphEnd),
        (0x1_3439, 0x1_343B, HieroglyphJoiner),
        (0x1_343C, 0x1_343F, Hieroglyph),
        (0x1_3440, 0x1_3440, HieroglyphMirror),
        (0x1_3441, 0x1_3446, Hieroglyph),
        (0x1_3447, 0x1_3455, HieroglyphModifier),
        (0x1_3460, 0x1_43FA, Hieroglyph),
        (0x1_6AC0, 0x1_6AC9, Unicode(I::Number)),
        (0x1_6B00, 0x1_6B2F, Unicode(I::Consonant)),
        (0x1_6B30, 0x1_6B36, Unicode(I::ToneMark)),
        (0x1_6F00, 0x1_6F4A, Unicode(I::Consonant)),
        (0x1_6F4F, 0x1_6F4F, Unicode(I::Nukta)),
        (0x1_6F50, 0x1_6F50, Unicode(I::ModifyingLetter)),
        (0x1_6F51, 0x1_6F87, Unicode(I::VowelDependent)),
        (0x1_6F8F, 0x1_6F92, Unicode(I::ToneMark)),
        (0x1_6FE4, 0x1_6FE4, Unicode(I::Consonant)),
        (0x1_8B00, 0x1_8CD5, Unicode(I::Consonant)),
        (0x1_8CFF, 0x1_8CFF, Unicode(I::Consonant)),
        (0x1_BC00, 0x1_BC6A, Unicode(I::Consonant)),
        (0x1_BC70, 0x1_BC7C, Unicode(I::Consonant)),
        (0x1_BC80, 0x1_BC88, Unicode(I::Consonant)),
        (0x1_BC90, 0x1_BC99, Unicode(I::Consonant)),
        (0x1_BC9D, 0x1_BC9E, Unicode(I::Nukta)),
        (0x1_E100, 0x1_E12C, Unicode(I::Consonant)),
        (0x1_E130, 0x1_E136, Unicode(I::ToneMark)),
        (0x1_E137, 0x1_E13D, Unicode(I::Consonant)),
        (0x1_E140, 0x1_E149, Unicode(I::Number)),
        (0x1_E14E, 0x1_E14F, Unicode(I::Consonant)),
        (0x1_E290, 0x1_E2AD, Unicode(I::Consonant)),
        (0x1_E2AE, 0x1_E2AE, Unicode(I::ToneMark)),
        (0x1_E2C0, 0x1_E2EB, Unicode(I::Consonant)),
        (0x1_E2EC, 0x1_E2EF, Unicode(I::ToneMark)),
        (0x1_E2F0, 0x1_E2F9, Unicode(I::Number)),
        (0x1_E4D0, 0x1_E4EB, Unicode(I::Consonant)),
        (0x1_E4EC, 0x1_E4EF, Unicode(I::VowelDependent)),
        (0x1_E4F0, 0x1_E4F9, Unicode(I::Number)),
        (0x1_E5D0, 0x1_E5ED, Unicode(I::Consonant)),
        (0x1_E5EE, 0x1_E5EF, Unicode(I::VowelDependent)),
        (0x1_E5F0, 0x1_E5F0, Unicode(I::Consonant)),
        (0x1_E5F1, 0x1_E5FA, Unicode(I::Number)),
        (0x1_E900, 0x1_E943, Unicode(I::Consonant)),
        (0x1_E944, 0x1_E94A, Unicode(I::Nukta)),
        (0x1_E94B, 0x1_E94B, Unicode(I::Consonant)),
        (0x1_E950, 0x1_E959, Unicode(I::Number)),
    ]
};

/// *Overrides to Unicode categories*: `IndicPositionalCategory-Additional.txt`,
/// transcribed at its Unicode 18.0 revision, sorted, every range assigned at
/// the pinned 17.0.0.
static POSITIONAL_OVERRIDES: &[(u32, u32, IndicPositional)] = {
    use IndicPositional as P;
    &[
        (0x07EB, 0x07F3, P::Top),
        (0x07FD, 0x07FD, P::Top),
        (0x0859, 0x085B, P::Bottom),
        (0x0E33, 0x0E33, P::TopAndRight),
        (0x0EB3, 0x0EB3, P::TopAndRight),
        (0x0F72, 0x0F72, P::Bottom),
        (0x0F74, 0x0F74, P::Top),
        (0x0F7A, 0x0F7D, P::Bottom),
        (0x0F80, 0x0F80, P::Bottom),
        (0x103C, 0x103C, P::Left),
        (0x180B, 0x180D, P::NotApplicable),
        (0x180F, 0x180F, P::NotApplicable),
        (0x1885, 0x1886, P::Top),
        (0x18A9, 0x18A9, P::Bottom),
        (0x1A18, 0x1A18, P::Top),
        (0x1B6C, 0x1B6C, P::Top),
        (0x1BF2, 0x1BF3, P::Bottom),
        (0x1C29, 0x1C29, P::Left),
        (0x1CF8, 0x1CF9, P::Top),
        (0x2D7F, 0x2D7F, P::NotApplicable),
        (0xA9BE, 0xA9BE, P::Right),
        (0xA9BF, 0xA9BF, P::Bottom),
        (0xAA35, 0xAA35, P::Top),
        (0xAAB0, 0xAAB0, P::Bottom),
        (0xAAB2, 0xAAB3, P::Bottom),
        (0xAAB4, 0xAAB4, P::Top),
        (0xAAB7, 0xAAB8, P::Bottom),
        (0xAABE, 0xAABE, P::Bottom),
        (0x1_0A0C, 0x1_0A0C, P::Right),
        (0x1_0A38, 0x1_0A38, P::Bottom),
        (0x1_0AE5, 0x1_0AE6, P::Bottom),
        (0x1_0D24, 0x1_0D27, P::Top),
        (0x1_0D69, 0x1_0D6D, P::Top),
        (0x1_0EAB, 0x1_0EAC, P::Top),
        (0x1_0F46, 0x1_0F50, P::Bottom),
        (0x1_0F82, 0x1_0F85, P::Bottom),
        (0x1_1127, 0x1_1129, P::Bottom),
        (0x1_112A, 0x1_112B, P::Top),
        (0x1_112D, 0x1_112D, P::Bottom),
        (0x1_1130, 0x1_1130, P::Bottom),
        (0x1_1131, 0x1_1132, P::Top),
        (0x1_13CF, 0x1_13CF, P::Bottom),
        (0x1_1942, 0x1_1942, P::Right),
        (0x1_6B30, 0x1_6B36, P::Top),
        (0x1_6F4F, 0x1_6F4F, P::Bottom),
        (0x1_6F51, 0x1_6F87, P::Bottom),
        (0x1_6F8F, 0x1_6F92, P::Bottom),
        (0x1_BC9D, 0x1_BC9E, P::Overstruck),
        (0x1_E130, 0x1_E136, P::Top),
        (0x1_E2AE, 0x1_E2AE, P::Top),
        (0x1_E2EC, 0x1_E2EF, P::Top),
        (0x1_E4EC, 0x1_E4EF, P::Top),
        (0x1_E5EE, 0x1_E5EF, P::Bottom),
        (0x1_E944, 0x1_E94A, P::Top),
    ]
};

/// A code point's value in a sorted `(first, last, value)` table.
fn overridden<T: Copy>(table: &[(u32, u32, T)], code: u32) -> Option<T> {
    let at = table.partition_point(|(_, last, _)| *last < code);
    table
        .get(at)
        .filter(|(first, _, _)| *first <= code)
        .map(|(_, _, value)| *value)
}

/// Where a dependent sits, reduced to the four cardinal positions the
/// subclasses name: a split position goes to its first part in the order
/// before, above, below, after, and `Overstruck` is below, as *Character
/// classification* has it for vowels and vowel modifiers. `None` is a
/// character with no position, or one already typed where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cardinal {
    Pre,
    Abv,
    Blw,
    Pst,
    None,
}

fn cardinal(position: IndicPositional) -> Cardinal {
    use IndicPositional as P;
    match position {
        P::Left
        | P::LeftAndRight
        | P::TopAndLeft
        | P::TopAndLeftAndRight
        | P::BottomAndLeft
        | P::TopAndBottomAndLeft => Cardinal::Pre,
        P::Top | P::TopAndBottom | P::TopAndRight | P::TopAndBottomAndRight => Cardinal::Abv,
        P::Bottom | P::BottomAndRight | P::Overstruck => Cardinal::Blw,
        P::Right => Cardinal::Pst,
        P::NotApplicable | P::VisualOrderLeft => Cardinal::None,
    }
}

/// A consonant modifier's subclass: above, or below for every other place,
/// the class having no other.
fn consonant_modifier(at: Cardinal) -> Category {
    match at {
        Cardinal::Abv => Category::CmAbv,
        Cardinal::Pre | Cardinal::Blw | Cardinal::Pst | Cardinal::None => Category::CmBlw,
    }
}

/// A final consonant's: above, below, or after for every other place.
fn final_consonant(at: Cardinal) -> Category {
    match at {
        Cardinal::Abv => Category::FAbv,
        Cardinal::Blw => Category::FBlw,
        Cardinal::Pre | Cardinal::Pst | Cardinal::None => Category::FPst,
    }
}

/// A medial consonant's, after where it has no place.
fn medial(at: Cardinal) -> Category {
    match at {
        Cardinal::Pre => Category::MPre,
        Cardinal::Abv => Category::MAbv,
        Cardinal::Blw => Category::MBlw,
        Cardinal::Pst | Cardinal::None => Category::MPst,
    }
}

/// A vowel's, after where it has no place.
fn vowel(at: Cardinal) -> Category {
    match at {
        Cardinal::Pre => Category::VPre,
        Cardinal::Abv => Category::VAbv,
        Cardinal::Blw => Category::VBlw,
        Cardinal::Pst | Cardinal::None => Category::VPst,
    }
}

/// A vowel modifier's, after where it has no place.
fn vowel_modifier(at: Cardinal) -> Category {
    match at {
        Cardinal::Pre => Category::VmPre,
        Cardinal::Abv => Category::VmAbv,
        Cardinal::Blw => Category::VmBlw,
        Cardinal::Pst | Cardinal::None => Category::VmPst,
    }
}

/// A character's [`Category`], by *Character classification* and its
/// overrides, read in the order `docs/design/shaping.md` gives: the fixed
/// code points, then the syllabic category with its `General_Category`
/// split, then, for a character it calls `Other`, `Joining_Type`,
/// `General_Category` and `Script`.
///
/// The syllabic mapping is stated exhaustively rather than with a catch-all
/// arm, so a value Unicode adds to `Indic_Syllabic_Category` or
/// `Indic_Positional_Category` fails to compile here instead of quietly
/// becoming an independent base and losing a script's clusters.
pub(crate) fn category(c: char) -> Category {
    let code = u32::from(c);
    match code {
        0x034F => return Category::Cgj,
        0xFE00..=0xFE0F => return Category::Vs,
        0x2060 => return Category::Wj,
        0x2015 | 0x2022 | 0x25FB..=0x25FE => return Category::Gb,
        _ => {}
    }
    let at =
        cardinal(overridden(POSITIONAL_OVERRIDES, code).unwrap_or_else(|| indic_positional(c)));
    let letter = general_class(c) == Some(GeneralClass::Lo);
    let syllabic = match overridden(SYLLABIC_OVERRIDES, code) {
        Some(Syllabic::Unicode(syllabic)) => syllabic,
        Some(Syllabic::SymbolModifier) => return consonant_modifier(at),
        Some(Syllabic::ConsonantFinalModifier) => return Category::Fm,
        Some(Syllabic::Hieroglyph) => return Category::G,
        Some(Syllabic::HieroglyphJoiner) => return Category::J,
        Some(Syllabic::HieroglyphBegin) => return Category::Sb,
        Some(Syllabic::HieroglyphEnd) => return Category::Se,
        Some(Syllabic::HieroglyphMirror) => return Category::Hr,
        Some(Syllabic::HieroglyphModifier) => return Category::Hm,
        None => indic_syllabic(c),
    };
    use IndicSyllabic as S;
    match syllabic {
        S::Number
        | S::Consonant
        | S::ConsonantHeadLetter
        | S::ToneLetter
        | S::VowelIndependent
        // A value the classification table predates; milestone 5 had it a
        // base, and `SHLANA-3/6` draws it on an advance of its own.
        | S::ConsonantInitialPostfixed => Category::B,
        S::Avagraha => {
            if letter {
                Category::B
            } else {
                unclassified(c)
            }
        }
        S::Bindu => {
            if letter {
                Category::B
            } else {
                vowel_modifier(at)
            }
        }
        S::ConsonantFinal => {
            if letter {
                Category::B
            } else {
                final_consonant(at)
            }
        }
        S::ConsonantMedial => {
            if letter {
                Category::B
            } else {
                medial(at)
            }
        }
        S::ConsonantSubjoined => {
            if letter {
                Category::B
            } else {
                Category::Sub
            }
        }
        S::Vowel | S::VowelDependent => {
            if letter {
                Category::B
            } else {
                vowel(at)
            }
        }
        S::PureKiller => vowel(at),
        S::CantillationMark | S::RegisterShifter | S::ToneMark | S::Visarga => vowel_modifier(at),
        S::ConsonantKiller | S::GeminationMark | S::Nukta => consonant_modifier(at),
        S::ConsonantSucceedingRepha => final_consonant(at),
        S::SyllableModifier => Category::Fm,
        S::ConsonantWithStacker => Category::Cs,
        S::ConsonantPlaceholder => Category::Gb,
        S::ConsonantPrecedingRepha | S::ConsonantPrefixed => Category::R,
        S::ReorderingKiller => Category::Rk,
        S::Virama | S::InvisibleStacker => Category::H,
        S::NumberJoiner => Category::Hn,
        S::BrahmiJoiningNumber => Category::N,
        S::ConsonantDead | S::ModifyingLetter => Category::Ind,
        S::Joiner => Category::Zwj,
        S::NonJoiner => Category::Zwnj,
        S::Other => unclassified(c),
    }
}

/// The class of a character no syllabic row takes: a letter a cursive script
/// joins is a base; punctuation is independent; a symbol is a symbol; a
/// space, and anything else of the `Common` or `Inherited` script, is other;
/// a code point no script holds is reserved; anything else is independent.
fn unclassified(c: char) -> Category {
    if matches!(
        joining_type(c),
        JoiningType::C | JoiningType::D | JoiningType::L | JoiningType::R
    ) {
        return Category::B;
    }
    match general_class(c) {
        // U+104E and U+2022 are the two exceptions the table names; U+2022
        // is a generic base above and U+104E a placeholder.
        Some(GeneralClass::Po) if c != '\u{104E}' => return Category::Ind,
        Some(GeneralClass::So | GeneralClass::Sc) => return Category::S,
        Some(GeneralClass::Zs) => return Category::O,
        Some(GeneralClass::Lo | GeneralClass::Po) | None => {}
    }
    match script(c) {
        Script::Common | Script::Inherited => Category::O,
        Script::Unknown => Category::Rsv,
        _ => Category::Ind,
    }
}

/// Whether a character puts its run in the Brahmic plan: Unicode's own
/// `Indic_Syllabic_Category` gives it a value, and it is of a script of its
/// own.
///
/// The property also has a value for characters every script writes — the
/// ASCII digits, the hyphen and the dashes, the no-break space, the
/// multiplication sign, the joiners — for what each is to a syllable it
/// stands in. None of them makes its run Brahmic: a Latin line with a number
/// in it is a Latin line, whose accented letters are glyphs of their own and
/// whose marks have no width.
pub(crate) fn is_brahmic(c: char) -> bool {
    indic_syllabic(c) != IndicSyllabic::Other
        && !matches!(script(c), Script::Common | Script::Inherited)
}

/// What kind of cluster a character's cluster is: the types *Cluster
/// validation* names, and the broken one *Defective clusters* names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClusterType {
    /// `< IND | O | Rsv | WJ > [VS]`, or a character no pattern takes that is
    /// not a mark: one character on its own, outside every syllable to the
    /// confinement.
    #[default]
    Independent,
    /// A base and what hangs off it.
    Standard,
    /// A standard cluster's base and halant chain, ended by a halant or a
    /// reordering killer.
    ViramaTerminated,
    /// Joining numbers ended by a number joiner.
    NumberJoinerTerminated,
    /// Joining numbers.
    Numeral,
    /// A symbol or generic base and its consonant modifiers.
    Symbol,
    /// Hieroglyphs and their joiners, segments and modifiers.
    Hieroglyph,
    /// A cluster that starts with a mark (`General_Category` `Mn` or `Mc`):
    /// one mark with no base, which stands on the face's dotted circle where
    /// the published grammar cut it (`crate::shape`'s
    /// `Shaper::insert_dotted_circles`).
    Broken,
}

/// The scripts *Registered tags for the Universal Shaping Engine* lists,
/// transcribed from its Unicode 18.0 revision as the values the pinned
/// 17.0.0 encodes. Jurchen, Proto-Cuneiform and Seal are listed there and not
/// encoded here, so no character can be in them.
const USE_SCRIPTS: &[Script] = &[
    Script::Adlam,
    Script::Ahom,
    Script::Balinese,
    Script::Batak,
    Script::BeriaErfe,
    Script::Bhaiksuki,
    Script::Brahmi,
    Script::Buginese,
    Script::Buhid,
    Script::Chakma,
    Script::Cham,
    Script::Chorasmian,
    Script::CyproMinoan,
    Script::DivesAkuru,
    Script::Dogra,
    Script::Duployan,
    Script::EgyptianHieroglyphs,
    Script::Elymaic,
    Script::Garay,
    Script::Grantha,
    Script::GunjalaGondi,
    Script::GurungKhema,
    Script::HanifiRohingya,
    Script::Hanunoo,
    Script::Javanese,
    Script::Kaithi,
    Script::Kawi,
    Script::KayahLi,
    Script::Kharoshthi,
    Script::KhitanSmallScript,
    Script::Khojki,
    Script::Khudawadi,
    Script::KiratRai,
    Script::Lepcha,
    Script::Limbu,
    Script::Mahajani,
    Script::Makasar,
    Script::Mandaic,
    Script::Manichaean,
    Script::Marchen,
    Script::MasaramGondi,
    Script::Medefaidrin,
    Script::MeeteiMayek,
    Script::Miao,
    Script::Modi,
    Script::Mongolian,
    Script::Multani,
    Script::NagMundari,
    Script::Nandinagari,
    Script::Newa,
    Script::Nko,
    Script::NyiakengPuachueHmong,
    Script::OldSogdian,
    Script::OldUyghur,
    Script::OlOnal,
    Script::PahawhHmong,
    Script::PhagsPa,
    Script::PsalterPahlavi,
    Script::Rejang,
    Script::Saurashtra,
    Script::Sharada,
    Script::Siddham,
    Script::Sidetic,
    Script::Sinhala,
    Script::Sogdian,
    Script::Soyombo,
    Script::Sunuwar,
    Script::Sundanese,
    Script::SylotiNagri,
    Script::Tagalog,
    Script::Tagbanwa,
    Script::TaiLe,
    Script::TaiTham,
    Script::TaiViet,
    Script::TaiYo,
    Script::Takri,
    Script::Tangsa,
    Script::Tibetan,
    Script::Tifinagh,
    Script::Tirhuta,
    Script::Todhri,
    Script::TolongSiki,
    Script::Toto,
    Script::TuluTigalari,
    Script::Vithkuqi,
    Script::Wancho,
    Script::Yezidi,
    Script::ZanabazarSquare,
];

/// Whether a Brahmic run of `script` is cut by the published grammar: the
/// specification lists its script, and it is not Tai Tham, whose corpus the
/// published grammar contradicts (`docs/design/shaping.md`, *The cluster
/// grammar*).
pub(crate) fn takes_published_grammar(script: Script) -> bool {
    script != Script::TaiTham && USE_SCRIPTS.contains(&script)
}

/// Each character's cluster, numbered from one, and the cluster's type, for a
/// Brahmic run of `script`: the published grammar's, or milestone 5's
/// cluster where [`takes_published_grammar`] says the run keeps it.
///
/// Zero is "in no syllable", and is what an independent character gets, so
/// a space, Latin or punctuation in a Brahmic run restricts nothing. The
/// numbering saturates at [`u16::MAX`]: a paragraph with sixty-five thousand
/// clusters in it would start sharing numbers between the last of them, which
/// merges two clusters rather than splitting one — the safe direction, and
/// unreachable in any text a reader would look at.
pub(crate) fn clusters(text: &[char], script: Script) -> Vec<(u16, ClusterType)> {
    if takes_published_grammar(script) {
        published(text)
    } else {
        permissive(text)
    }
}

/// *Cluster length*: a cluster is cut after this many characters, and the
/// next starts there.
const LONGEST_CLUSTER: usize = 31;

/// Whether a character is a mark to *Defective clusters* and to the `ZWNJ`
/// rule: `General_Category` `Mn` or `Mc`.
fn is_mark(c: char) -> bool {
    matches!(mark_category(c), Some(MarkCategory::Mn | MarkCategory::Mc))
}

/// The published grammar over a run.
fn published(text: &[char]) -> Vec<(u16, ClusterType)> {
    let categories: Vec<Category> = text.iter().map(|c| category(*c)).collect();
    let marks: Vec<bool> = text.iter().map(|c| is_mark(*c)).collect();
    let mut out = vec![(0u16, ClusterType::Independent); text.len()];
    let mut number = 0u16;
    let mut at = 0usize;
    while at < text.len() {
        let (end, kind) = recognise(&categories, &marks, at);
        // A match always takes the character it starts at, and no more than
        // the cluster length allows.
        let end = end
            .max(at.saturating_add(1))
            .min(at.saturating_add(LONGEST_CLUSTER))
            .min(text.len());
        let numbered = kind != ClusterType::Independent;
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

/// The cluster that starts at `at`: where it ends, and its type.
fn recognise(categories: &[Category], marks: &[bool], at: usize) -> (usize, ClusterType) {
    let first = categories.get(at).copied().unwrap_or_default();
    // *Defective clusters*: a cluster that starts with a mark is broken, one
    // mark to a cluster. A variation selector or `CGJ` on its own is not, since
    // neither has any effect of its own.
    if marks.get(at) == Some(&true) && !matches!(first, Category::Vs | Category::Cgj) {
        return (
            trailing(categories, at.saturating_add(1)),
            ClusterType::Broken,
        );
    }
    let (standard, virama) = base_led(categories, marks, at);
    let (numeral, number_joined) = numbers(categories, marks, at);
    let candidates = [
        (standard, ClusterType::Standard),
        (virama, ClusterType::ViramaTerminated),
        (number_joined, ClusterType::NumberJoinerTerminated),
        (numeral, ClusterType::Numeral),
        (symbol(categories, marks, at), ClusterType::Symbol),
        (hieroglyph(categories, marks, at), ClusterType::Hieroglyph),
        (independent(categories, marks, at), ClusterType::Independent),
    ];
    // The longest match, and the first listed of two that tie: a generic base
    // on its own is a standard cluster rather than a symbol one.
    let mut best: Option<(usize, ClusterType)> = None;
    for (end, kind) in candidates {
        if let Some(end) = end {
            if best.is_none_or(|(longest, _)| end > longest) {
                best = Some((end, kind));
            }
        }
    }
    best.unwrap_or((
        trailing(categories, at.saturating_add(1)),
        ClusterType::Independent,
    ))
}

/// Where a cluster ends once its last character is taken at `from`: `CGJ`,
/// `ZWNJ` and `ZWJ` after it continue it (*Combining Grapheme Joiner*,
/// *Zero-width non-joiner*, *Zero-width joiner*), and the cluster ends after a
/// `ZWNJ` and between two `ZWJ`s.
fn trailing(categories: &[Category], from: usize) -> usize {
    let mut at = from;
    while let Some(class) = categories.get(at).copied() {
        match class {
            Category::Cgj => at = at.saturating_add(1),
            Category::Zwnj => return at.saturating_add(1),
            Category::Zwj => {
                at = at.saturating_add(1);
                if categories.get(at) == Some(&Category::Zwj) {
                    return at;
                }
            }
            _ => return at,
        }
    }
    at
}

/// A walk over one cluster's characters, reading through the three that have
/// no effect inside one.
#[derive(Clone, Copy)]
struct Walk<'a> {
    categories: &'a [Category],
    marks: &'a [bool],
    /// The next character to read.
    at: usize,
    /// One past the last character taken.
    taken: usize,
}

impl<'a> Walk<'a> {
    const fn new(categories: &'a [Category], marks: &'a [bool], at: usize) -> Self {
        Self {
            categories,
            marks,
            at,
            taken: at,
        }
    }

    /// The next character the cluster can continue to, past `CGJ` always,
    /// past `ZWNJ` where a mark follows it and past `ZWJ` unless another
    /// follows; with its position.
    fn next(&self, from: usize) -> Option<(usize, Category)> {
        let mut at = from;
        loop {
            let class = self.categories.get(at).copied()?;
            match class {
                Category::Cgj => at = at.saturating_add(1),
                Category::Zwnj => {
                    if self.marks.get(at.saturating_add(1)) == Some(&true) {
                        at = at.saturating_add(1);
                    } else {
                        return None;
                    }
                }
                Category::Zwj => {
                    if self.categories.get(at.saturating_add(1)) == Some(&Category::Zwj) {
                        return None;
                    }
                    at = at.saturating_add(1);
                }
                other => return Some((at, other)),
            }
        }
    }

    /// The class of the next character, if the cluster can continue to it.
    fn peek(&self) -> Option<Category> {
        self.next(self.at).map(|(_, class)| class)
    }

    /// The class of the character after the next.
    fn peek_second(&self) -> Option<Category> {
        let (at, _) = self.next(self.at)?;
        self.next(at.saturating_add(1)).map(|(_, class)| class)
    }

    /// Takes the next character.
    fn take(&mut self) {
        if let Some((at, _)) = self.next(self.at) {
            self.at = at.saturating_add(1);
            self.taken = self.at;
        }
    }

    /// Takes the next character where it is `class`.
    fn optional(&mut self, class: Category) {
        if self.peek() == Some(class) {
            self.take();
        }
    }

    /// Takes every next character that is `class`.
    fn many(&mut self, class: Category) {
        while self.peek() == Some(class) {
            self.take();
        }
    }

    /// Where the cluster ends, its trailing joiners included.
    fn end(&self) -> usize {
        trailing(self.categories, self.taken)
    }
}

/// The standard and virama-terminated clusters, which share their base and
/// halant chain: where each ends, if it matches.
fn base_led(categories: &[Category], marks: &[bool], at: usize) -> (Option<usize>, Option<usize>) {
    use Category as C;
    let mut walk = Walk::new(categories, marks, at);
    if matches!(walk.peek(), Some(C::R | C::Cs)) {
        walk.take();
    }
    if !matches!(walk.peek(), Some(C::B | C::Gb)) {
        return (None, None);
    }
    walk.take();
    walk.optional(C::Vs);
    walk.many(C::CmAbv);
    walk.many(C::CmBlw);
    loop {
        match walk.peek() {
            Some(C::H) if walk.peek_second() == Some(C::B) => {
                walk.take();
                walk.take();
                walk.optional(C::Vs);
            }
            Some(C::Sub) => walk.take(),
            _ => break,
        }
        walk.many(C::CmAbv);
        walk.many(C::CmBlw);
    }
    let virama = matches!(walk.peek(), Some(C::H | C::Rk)).then(|| {
        let mut ended = walk;
        ended.take();
        ended.end()
    });
    for class in [C::MPre, C::MAbv, C::MBlw, C::MPst] {
        walk.optional(class);
    }
    for class in [
        C::VPre,
        C::VAbv,
        C::VBlw,
        C::VPst,
        C::VmPre,
        C::VmAbv,
        C::VmBlw,
        C::VmPst,
        C::FAbv,
        C::FBlw,
        C::FPst,
    ] {
        walk.many(class);
    }
    walk.optional(C::Fm);
    (Some(walk.end()), virama)
}

/// The numeral and number-joiner-terminated clusters: where each ends.
fn numbers(categories: &[Category], marks: &[bool], at: usize) -> (Option<usize>, Option<usize>) {
    use Category as C;
    let mut walk = Walk::new(categories, marks, at);
    if walk.peek() != Some(C::N) {
        return (None, None);
    }
    walk.take();
    walk.optional(C::Vs);
    while walk.peek() == Some(C::Hn) && walk.peek_second() == Some(C::N) {
        walk.take();
        walk.take();
        walk.optional(C::Vs);
    }
    let joined = (walk.peek() == Some(C::Hn)).then(|| {
        let mut ended = walk;
        ended.take();
        ended.end()
    });
    (Some(walk.end()), joined)
}

/// The symbol cluster: where it ends.
fn symbol(categories: &[Category], marks: &[bool], at: usize) -> Option<usize> {
    use Category as C;
    let mut walk = Walk::new(categories, marks, at);
    if !matches!(walk.peek(), Some(C::S | C::Gb)) {
        return None;
    }
    walk.take();
    walk.optional(C::Vs);
    walk.many(C::CmAbv);
    walk.many(C::CmBlw);
    Some(walk.end())
}

/// The hieroglyph cluster: where it ends. A cluster a joiner ends is one, as
/// the specification asks for text entered a character at a time.
fn hieroglyph(categories: &[Category], marks: &[bool], at: usize) -> Option<usize> {
    use Category as C;
    let mut walk = Walk::new(categories, marks, at);
    let mut matched = false;
    loop {
        let mut unit = walk;
        unit.many(C::Sb);
        if unit.peek() != Some(C::G) {
            break;
        }
        unit.take();
        for class in [C::Vs, C::Hr, C::Hm] {
            unit.optional(class);
        }
        unit.many(C::Se);
        walk = unit;
        matched = true;
        if walk.peek() != Some(C::J) {
            break;
        }
        walk.take();
    }
    matched.then(|| walk.end())
}

/// The independent cluster: where it ends.
fn independent(categories: &[Category], marks: &[bool], at: usize) -> Option<usize> {
    use Category as C;
    let mut walk = Walk::new(categories, marks, at);
    if !matches!(walk.peek(), Some(C::Ind | C::O | C::Rsv | C::Wj)) {
        return None;
    }
    walk.take();
    walk.optional(C::Vs);
    Some(walk.end())
}

/// Milestone 5's cluster over a run, with the two changes the corpus states:
/// a halant joins the next base across the dependents between them, and
/// `CGJ` continues the cluster it stands in.
fn permissive(text: &[char]) -> Vec<(u16, ClusterType)> {
    let mut out = Vec::with_capacity(text.len());
    let mut current = 0u16;
    let mut kind = ClusterType::Independent;
    let mut previous = Role::Other;
    // A halant has come since the last base, with only dependents after it.
    let mut halant_open = false;
    for c in text.iter().copied() {
        let class = category(c);
        if class == Category::Cgj {
            // It continues the cluster it stands in, and is no part of what
            // the rules below read.
            out.push(if previous == Role::Other {
                (0, ClusterType::Independent)
            } else {
                (current, kind)
            });
            continue;
        }
        let role = class.role();
        let starts = match role {
            // A base starts a syllable unless a halant said it does not.
            Role::Base => !halant_open,
            // A mark with no base before it is a syllable of its own, which is
            // the "broken cluster" USE names. It still gets a number, so the
            // features that would fix it are applied to it and to nothing
            // else.
            Role::Halant | Role::PreBase | Role::Mark => previous == Role::Other,
            Role::Other => false,
        };
        if starts {
            current = current.saturating_add(1);
            kind = if role == Role::Base {
                ClusterType::Standard
            } else {
                ClusterType::Broken
            };
        }
        out.push(if role == Role::Other {
            (0, ClusterType::Independent)
        } else {
            (current, kind)
        });
        halant_open = match role {
            Role::Halant => true,
            Role::Base | Role::Other => false,
            Role::PreBase | Role::Mark => halant_open,
        };
        previous = role;
    }
    out
}

/// Where each character of one syllable moves to, as a permutation.
///
/// Returns `None` when nothing moves, which is the overwhelmingly common case
/// and worth not allocating for.
///
/// # The rule
///
/// Every pre-base member of the syllable is moved to the **front of the
/// syllable**, and everything it passes shuffles up one. The insertion point
/// advances after each move, so two pre-base characters in one syllable keep
/// the order they were typed in.
///
/// # The halant used to move the insertion point, and the corpus said no
///
/// This walked the syllable keeping an insertion point just after the last
/// halant, on the reasoning that *"a pre-base vowel belongs in front of the
/// consonant it attaches to and not in front of the whole conjunct"*. That is
/// a plausible sentence and it is not what the fixtures say. Balinese
/// `SHBALI-2/1` is `KA ADEG-ADEG PA TALING` — a conjunct of two consonants
/// followed by a pre-base vowel — and the expected rendering puts the taling
/// **first**, in front of the whole conjunct rather than in front of the
/// second consonant. Dropping the halant rule moved thirty cases across six
/// sections and cost none, which is as close to adjudication as ruling 13
/// permits.
///
/// What survives of the old reasoning is a real question this corpus does not
/// answer: a `pref` consonant — one a face reorders to *before the base* — is
/// a different move from a pre-base vowel's, and USE has a separate step for
/// it. Nothing here implements that step, and no fixture reaches one.
///
/// # Two pre-base characters come out reversed, and that is adjudicated now
///
/// The insertion point does **not** advance after a move, so the second
/// pre-base member of a syllable ends up in front of the first. That stood
/// here as a guess, on the grounds that USE says where a pre-base character
/// goes and does not say what two of them do relative to each other, and that
/// no case in the vendored corpus had two.
///
/// The second half of that was wrong. Tai Tham `SHLANA-6/2` and `SHLANA-6/4`
/// each have a syllable holding both `U+1A55 CONSONANT SIGN MEDIAL RA` and a
/// pre-base vowel — two `Left` characters in one cluster — and both expect the
/// vowel first, which is the reverse of the order they are typed in. Advancing
/// the insertion point was tried and costs those two cases and one of
/// `SHLANA-10`'s; not advancing it is what the fixtures say.
///
/// # A second move was tried here and the corpus refused it, 6 to 69
///
/// The rule tried: **every dependent mark moved to immediately after the last
/// base of its syllable**, so that a matra separated from its base by a
/// subjoined consonant is next to it again when the presentation features run.
///
/// It is not a guess about Kannada. `ನ್ನಾ` — `NA VIRAMA NA AA`,
/// text-rendering-tests `SHKNDA-2/1` — shapes here to three glyphs the fixture
/// does not want; typing the same characters with the matra already next to
/// its base, `NA AA VIRAMA NA`, shapes through this crate *unchanged* to
/// gid150, gid57, gid116 at 0, 711 and 1160, which is that case's expected
/// rendering exactly. Two of the face's lookups need the adjacency and they
/// are different kinds: `NA` + `AA` rewrites the **base** (gid39 becomes
/// gid150, because a Kannada consonant gives up part of its own shape to the
/// matra beside it), and `NA` + `E` **ligates**, to gid256, which is what
/// `SHKNDA-2/8` and `SHKNDA-2/9` want.
///
/// Applied to every Brahmic run it gains **six** cases in `SHKNDA-2` and costs
/// **sixty-nine**, measured and not estimated:
///
/// | Section | Before | After |
/// | --- | --- | --- |
/// | `SHKNDA-2` | 8 | **14** |
/// | `SHKNDA-1`, `SHKNDA-3` | 34, 31 | 33, 30 |
/// | `SHBALI-1`, `SHBALI-2` | 20, 12 | 13, 7 |
/// | `SHLANA-1`, `SHLANA-2`, `SHLANA-3`, `SHLANA-4` | 51, 32, 12, 2 | 48, 16, 10, 1 |
/// | `SHLANA-5`, `SHLANA-6`, `SHLANA-7`, `SHLANA-8` | 13, 7, 16, 11 | 11, 5, 5, 6 |
/// | `SHLANA-10` | 35 | 22 |
///
/// `SHLANA-2/6` is the sentence the other side is making. `ᩉ᩠ᨶᩦ` is a
/// consonant, a sakot and a consonant with a vowel sign, and it expects
/// gid226, gid383, gid270 — **base, subjoined consonant, mark**, which is the
/// exact reverse of what `SHKNDA-2/1` expects for the same shape. The
/// Universal Shaping Engine's own published cluster order is Tai Tham's:
/// below-base forms, then post-base forms, then the vowels. Kannada's is the
/// Indic model's, and `SHKNDA-2`'s own description says so in as many words —
/// *"a correct implementation should call the Kannada Shaping Engine"*.
///
/// **No property this crate reads separates the two.** Both matras are
/// `Vowel_Dependent`; `Indic_Positional_Category` calls U+0CBE `Right` and
/// U+1A66 the same. What separates them is which shaping *engine* the script
/// belongs to, and that is how it is settled: a Kannada run whose face
/// declares `knd2` or `knda` is shaped by the second cluster model, the
/// OpenType Indic model (`crate::indic`), whose initial reordering puts each
/// matra where Kannada's `BeforeSubscript` class puts it, next to its base,
/// and this function, which the Universal Shaping Engine's runs keep, moves no
/// such matra. The six are bought there for none: `SHKNDA-2` is whole, and
/// every `SHBALI` and `SHLANA` row holds, `SHLANA-2/6` with them. The table
/// above is what the same move costs applied to every Brahmic run.
pub(crate) fn reorder(categories: &[Category]) -> Option<Vec<usize>> {
    if !categories
        .iter()
        .any(|category| category.role() == Role::PreBase)
    {
        return None;
    }
    let mut order: Vec<usize> = (0..categories.len()).collect();
    let mut moved = false;
    for (at, category) in categories.iter().enumerate() {
        // `at` indexes the *original* sequence, and `order` says where each
        // original character now sits, so the position to lift from is the
        // one holding `at`.
        let Some(from) = order.iter().position(|which| *which == at) else {
            continue;
        };
        // The insertion point is the front of the syllable and stays there,
        // which is what reverses a pair of pre-base characters.
        if category.role() == Role::PreBase && from > 0 {
            let lifted = order.remove(from);
            order.insert(0, lifted);
            moved = true;
        }
    }
    moved.then_some(order)
}

#[cfg(test)]
mod tests {
    use super::{
        category, clusters, is_brahmic, reorder, takes_published_grammar, Category, ClusterType,
        Role,
    };
    use crate::unicode::Script;

    /// Milestone 5's syllable numbers for `text`, as a Devanagari run keeps
    /// them.
    fn syllables(text: &[char]) -> Vec<u16> {
        clusters(text, Script::Devanagari)
            .into_iter()
            .map(|(number, _)| number)
            .collect()
    }

    /// Tai Tham, and the case text-rendering-tests SHLANA-1/21 states: a
    /// consonant and a vowel typed in that order and drawn in the other.
    #[test]
    fn a_pre_base_vowel_is_a_pre_base_vowel() {
        assert_eq!(category('\u{1A3D}'), Category::B, "TAI THAM LETTER BHA");
        assert_eq!(
            category('\u{1A6E}'),
            Category::VPre,
            "TAI THAM VOWEL SIGN E is Vowel_Dependent and Left"
        );
        assert_eq!(category('\u{1A6E}').role(), Role::PreBase);
        // And one that is drawn above rather than before, so the positional
        // property is doing the work rather than the syllabic one alone.
        assert_eq!(category('\u{1A65}'), Category::VAbv, "VOWEL SIGN I is Top");
        assert_eq!(category('\u{1A65}').role(), Role::Mark);
        assert_eq!(category('\u{1A60}'), Category::H, "SAKOT");
        assert_eq!(category('a').role(), Role::Other);
    }

    /// `Visual_Order_Left` is already where it is drawn. Thai's `SARA E` is
    /// the classic one, and moving it would break a script that was correct.
    #[test]
    fn a_visual_order_left_vowel_does_not_move() {
        // `U+0E40 THAI CHARACTER SARA E` is a dependent vowel drawn before its
        // consonant and **typed** there too, which is what `Visual_Order_Left`
        // means. It is a letter (`Lo`), so the classification makes it a base
        // of its own, and the one thing that must not happen to it is being
        // moved somewhere it already is.
        assert_eq!(category('\u{0E40}'), Category::B);
        assert_eq!(category('\u{0E01}'), Category::B, "THAI CHARACTER KO KAI");
        assert!(reorder(&[category('\u{0E40}'), category('\u{0E01}')]).is_none());
    }

    #[test]
    fn a_pre_base_vowel_moves_in_front_of_its_base() {
        let cats = [Category::B, Category::VPre];
        assert_eq!(reorder(&cats), Some(vec![1, 0]));
        // A pre-base medial and a pre-base vowel modifier move the same way.
        assert_eq!(reorder(&[Category::B, Category::MPre]), Some(vec![1, 0]));
        assert_eq!(reorder(&[Category::B, Category::VmPre]), Some(vec![1, 0]));
    }

    /// A halant does **not** move the insertion point: the vowel goes in front
    /// of the whole conjunct.
    ///
    /// text-rendering-tests `SHBALI-2/1` is this shape — `KA ADEG-ADEG PA
    /// TALING` — and its expected rendering draws the taling first. The
    /// opposite rule stood here until the fixtures were run against it, and
    /// dropping it moved thirty cases across six sections.
    #[test]
    fn a_halant_does_not_move_the_insertion_point() {
        let cats = [Category::B, Category::H, Category::B, Category::VPre];
        assert_eq!(reorder(&cats), Some(vec![3, 0, 1, 2]));
    }

    /// Two pre-base characters in one syllable come out in the **reverse** of
    /// the order they were typed in.
    ///
    /// Tai Tham `SHLANA-6/2` and `SHLANA-6/4` are where that is adjudicated:
    /// each holds `U+1A55 CONSONANT SIGN MEDIAL RA` and a pre-base vowel in
    /// one syllable, and each expects the vowel drawn first. The opposite rule
    /// was tried and costs three cases across two sections.
    #[test]
    fn two_pre_base_characters_come_out_reversed() {
        let cats = [Category::B, Category::MPre, Category::VPre];
        assert_eq!(reorder(&cats), Some(vec![2, 1, 0]));
        assert_eq!(category('\u{1A55}'), Category::MPre);
    }

    #[test]
    fn a_syllable_with_nothing_to_move_moves_nothing() {
        assert!(reorder(&[Category::B, Category::VAbv]).is_none());
        assert!(reorder(&[]).is_none());
        // A pre-base character already at the front is already right.
        assert!(reorder(&[Category::VPre, Category::B]).is_none());
    }

    #[test]
    fn a_halant_keeps_two_consonants_in_one_syllable() {
        // Devanagari ka, virama, ka: one syllable, not two.
        assert_eq!(
            syllables(&"\u{915}\u{94D}\u{915}".chars().collect::<Vec<char>>()),
            vec![1, 1, 1]
        );
        // Without the virama they are two.
        assert_eq!(
            syllables(&"\u{915}\u{915}".chars().collect::<Vec<char>>()),
            vec![1, 2]
        );
    }

    #[test]
    fn what_is_not_brahmic_is_in_no_syllable() {
        assert_eq!(
            syllables(&"a\u{915}b".chars().collect::<Vec<char>>()),
            vec![0, 1, 0]
        );
        assert!(syllables(&"hello".chars().collect::<Vec<char>>())
            .iter()
            .all(|id| *id == 0));
        assert!(syllables(&"".chars().collect::<Vec<char>>()).is_empty());
    }

    /// A mark with no base in front of it is USE's "broken cluster". It is
    /// still numbered, so the features that would repair it reach it and
    /// nothing else.
    #[test]
    fn a_mark_with_no_base_is_still_a_syllable() {
        assert_eq!(
            syllables(&"\u{94D}\u{915}".chars().collect::<Vec<char>>()),
            vec![1, 1]
        );
        assert_eq!(
            syllables(&"a\u{94D}".chars().collect::<Vec<char>>()),
            vec![0, 1]
        );
    }

    /// FT-08.4: a character of every class and subclass *Character
    /// classification* derives, as `docs/design/shaping.md`'s *Character
    /// categories* transcribes it — each row of its table, the subclasses by
    /// position, the overrides, and the four cases the table leaves open and
    /// this crate reads.
    #[test]
    fn every_use_category_is_the_published_tables() {
        let cases: &[(char, Category, &str)] = &[
            // B: a consonant, an independent vowel, a number, a tone letter,
            // a dependent sign that is a letter (Lo), a joining letter.
            (
                '\u{1A20}',
                Category::B,
                "TAI THAM LETTER HIGH KA, Consonant",
            ),
            (
                '\u{0C86}',
                Category::B,
                "KANNADA LETTER AA, Vowel_Independent",
            ),
            ('\u{1A80}', Category::B, "TAI THAM HORA DIGIT ZERO, Number"),
            // UISC before Script: the ASCII digits are Number, and Common.
            ('1', Category::B, "DIGIT ONE, Number though Common"),
            (
                '\u{0E32}',
                Category::B,
                "THAI SARA AA, Vowel_Dependent and Lo",
            ),
            ('\u{07CA}', Category::B, "NKO LETTER A, Joining_Type D"),
            (
                '\u{AA29}',
                Category::VmAbv,
                "CHAM VOWEL SIGN AA, Bindu by override, Mn",
            ),
            // The fixed code points.
            ('\u{034F}', Category::Cgj, "COMBINING GRAPHEME JOINER"),
            (
                '\u{FE00}',
                Category::Vs,
                "VARIATION SELECTOR-1, over its override",
            ),
            ('\u{2060}', Category::Wj, "WORD JOINER"),
            ('\u{2022}', Category::Gb, "BULLET"),
            ('\u{25FB}', Category::Gb, "WHITE MEDIUM SQUARE"),
            (
                '\u{00A0}',
                Category::Gb,
                "NO-BREAK SPACE, Consonant_Placeholder",
            ),
            // The consonant modifiers, above and below.
            (
                '\u{0A71}',
                Category::CmAbv,
                "GURMUKHI ADDAK, Gemination_Mark, Top",
            ),
            ('\u{093C}', Category::CmBlw, "DEVANAGARI SIGN NUKTA, Bottom"),
            ('\u{0CBC}', Category::CmBlw, "KANNADA SIGN NUKTA, Bottom"),
            // A consonant with a stacker.
            ('\u{0CF1}', Category::Cs, "KANNADA SIGN JIHVAMULIYA"),
            // The finals.
            (
                '\u{1A58}',
                Category::FAbv,
                "TAI THAM SIGN MAI KANG LAI, Top",
            ),
            ('\u{1939}', Category::FBlw, "LIMBU SIGN MUKPHRENG, Bottom"),
            ('\u{1930}', Category::FPst, "LIMBU SMALL LETTER KA, Right"),
            (
                '\u{17CC}',
                Category::FAbv,
                "KHMER SIGN ROBAT, Consonant_Succeeding_Repha",
            ),
            (
                '\u{09FE}',
                Category::Fm,
                "BENGALI SANDHI MARK, Syllable_Modifier",
            ),
            // The halants.
            ('\u{094D}', Category::H, "DEVANAGARI SIGN VIRAMA"),
            (
                '\u{1A60}',
                Category::H,
                "TAI THAM SIGN SAKOT, Invisible_Stacker",
            ),
            ('\u{1107F}', Category::Hn, "BRAHMI NUMBER JOINER"),
            // Independent bases.
            ('\u{1AAD}', Category::Ind, "TAI THAM SIGN CAANG, Po"),
            (
                'a',
                Category::Ind,
                "a letter of no syllabic value and not Common",
            ),
            // The medials, by position.
            (
                '\u{1A55}',
                Category::MPre,
                "TAI THAM CONSONANT SIGN MEDIAL RA, Left",
            ),
            (
                '\u{1171F}',
                Category::MAbv,
                "AHOM CONSONANT SIGN MEDIAL LIGATING RA, Top",
            ),
            (
                '\u{1A56}',
                Category::MBlw,
                "TAI THAM CONSONANT SIGN MEDIAL LA, Bottom",
            ),
            (
                '\u{103B}',
                Category::MPst,
                "MYANMAR CONSONANT SIGN MEDIAL YA, Right",
            ),
            // A number base that joins.
            (
                '\u{11052}',
                Category::N,
                "BRAHMI NUMBER ONE, Brahmi_Joining_Number",
            ),
            // Others.
            (' ', Category::O, "SPACE, Zs"),
            (
                '+',
                Category::O,
                "PLUS SIGN, Sm, a Common character no other row takes",
            ),
            ('\u{0300}', Category::O, "COMBINING GRAVE ACCENT, Inherited"),
            // The rephas.
            (
                '\u{0D4E}',
                Category::R,
                "MALAYALAM LETTER DOT REPH, Consonant_Preceding_Repha",
            ),
            (
                '\u{111C2}',
                Category::R,
                "SHARADA SIGN JIHVAMULIYA, Consonant_Prefixed",
            ),
            // A reordering killer.
            ('\u{1BF2}', Category::Rk, "BATAK PANGOLAT"),
            // A reserved code point.
            ('\u{0378}', Category::Rsv, "unassigned"),
            // The symbols.
            ('\u{09F2}', Category::S, "BENGALI RUPEE MARK, Sc"),
            ('\u{1B66}', Category::S, "BALINESE MUSICAL SYMBOL, So"),
            // A subjoined consonant.
            (
                '\u{1A5B}',
                Category::Sub,
                "TAI THAM CONSONANT SIGN HIGH RATHA OR LOW PA",
            ),
            // The vowels, by position.
            ('\u{1A6E}', Category::VPre, "TAI THAM VOWEL SIGN E, Left"),
            ('\u{1A65}', Category::VAbv, "TAI THAM VOWEL SIGN I, Top"),
            ('\u{1A69}', Category::VBlw, "TAI THAM VOWEL SIGN U, Bottom"),
            ('\u{1A63}', Category::VPst, "TAI THAM VOWEL SIGN AA, Right"),
            (
                '\u{1A7A}',
                Category::VAbv,
                "TAI THAM SIGN RA HAAM, Pure_Killer",
            ),
            ('\u{093F}', Category::VPre, "DEVANAGARI VOWEL SIGN I, Left"),
            // The vowel modifiers, by position.
            (
                '\u{1C34}',
                Category::VmPre,
                "LEPCHA CONSONANT SIGN NYIN-DO, Left",
            ),
            (
                '\u{1A75}',
                Category::VmAbv,
                "TAI THAM SIGN TONE-1, Tone_Mark",
            ),
            (
                '\u{0952}',
                Category::VmBlw,
                "DEVANAGARI STRESS SIGN ANUDATTA, Bottom",
            ),
            (
                '\u{0C82}',
                Category::VmPst,
                "KANNADA SIGN ANUSVARA, Bindu, Right",
            ),
            // The joiners.
            ('\u{200D}', Category::Zwj, "ZERO WIDTH JOINER"),
            ('\u{200C}', Category::Zwnj, "ZERO WIDTH NON-JOINER"),
            // The hieroglyph classes, from the override file's
            // Extended_Syllabic_Category.
            ('\u{13000}', Category::G, "EGYPTIAN HIEROGLYPH A001"),
            (
                '\u{13430}',
                Category::J,
                "EGYPTIAN HIEROGLYPH VERTICAL JOINER",
            ),
            (
                '\u{13437}',
                Category::Sb,
                "EGYPTIAN HIEROGLYPH BEGIN SEGMENT",
            ),
            (
                '[',
                Category::Sb,
                "LEFT SQUARE BRACKET, Hieroglyph_Mark_Begin",
            ),
            ('\u{13438}', Category::Se, "EGYPTIAN HIEROGLYPH END SEGMENT"),
            (
                ']',
                Category::Se,
                "RIGHT SQUARE BRACKET, Hieroglyph_Mark_End",
            ),
            (
                '\u{13440}',
                Category::Hr,
                "EGYPTIAN HIEROGLYPH MIRROR HORIZONTALLY",
            ),
            (
                '\u{13447}',
                Category::Hm,
                "EGYPTIAN HIEROGLYPH MODIFIER DAMAGED AT TOP START",
            ),
            // The syllabic overrides the corpus reaches.
            (
                '\u{1A7B}',
                Category::VmAbv,
                "TAI THAM SIGN MAI SAM, Tone_Mark by override",
            ),
            (
                '\u{25CC}',
                Category::B,
                "DOTTED CIRCLE, Consonant by override",
            ),
            (
                '\u{1B6B}',
                Category::CmAbv,
                "BALINESE COMBINING TEGEH, Symbol_Modifier by override",
            ),
            (
                '\u{1820}',
                Category::B,
                "MONGOLIAN LETTER A, Consonant by override",
            ),
            (
                '\u{0F7F}',
                Category::Ind,
                "TIBETAN SIGN RNAM BCAD, Consonant_Dead by override",
            ),
            // The positional overrides.
            (
                '\u{103C}',
                Category::MPre,
                "MYANMAR MEDIAL RA, Left by override",
            ),
            (
                '\u{0E33}',
                Category::B,
                "THAI SARA AM, a letter whatever its position",
            ),
            (
                '\u{1A18}',
                Category::VAbv,
                "BUGINESE VOWEL SIGN U, Top by override",
            ),
            // The four this crate reads where the table is silent.
            (
                '\u{1A5A}',
                Category::B,
                "TAI THAM CONSONANT SIGN LOW PA, Consonant_Initial_Postfixed",
            ),
            (
                '\u{1C36}',
                Category::Fm,
                "LEPCHA SIGN RAN, Consonant_Final_Modifier",
            ),
            (
                '\u{1171E}',
                Category::MPre,
                "AHOM MEDIAL RA, Top_And_Bottom_And_Left",
            ),
            (
                '\u{1BC9D}',
                Category::CmBlw,
                "DUPLOYAN THICK LETTER SELECTOR, Overstruck",
            ),
        ];
        for (c, wanted, what) in cases {
            assert_eq!(category(*c), *wanted, "U+{:04X} {what}", u32::from(*c));
        }
        // Every class and subclass is reached by one of the cases above.
        let reached = |class: Category| cases.iter().any(|(_, got, _)| *got == class);
        for class in [
            Category::B,
            Category::Cgj,
            Category::CmAbv,
            Category::CmBlw,
            Category::Cs,
            Category::FAbv,
            Category::FBlw,
            Category::FPst,
            Category::Fm,
            Category::G,
            Category::Gb,
            Category::H,
            Category::Hm,
            Category::Hn,
            Category::Hr,
            Category::Ind,
            Category::J,
            Category::MPre,
            Category::MAbv,
            Category::MBlw,
            Category::MPst,
            Category::N,
            Category::O,
            Category::R,
            Category::Rk,
            Category::Rsv,
            Category::S,
            Category::Sb,
            Category::Se,
            Category::Sub,
            Category::VPre,
            Category::VAbv,
            Category::VBlw,
            Category::VPst,
            Category::VmPre,
            Category::VmAbv,
            Category::VmBlw,
            Category::VmPst,
            Category::Vs,
            Category::Wj,
            Category::Zwj,
            Category::Zwnj,
        ] {
            assert!(reached(class), "no case reaches {class:?}");
        }
    }

    /// The roles milestone 5's model reads keep its answers on every class
    /// the corpus types, and the plan's test is still Unicode's syllabic
    /// category, untouched by the overrides.
    #[test]
    fn the_roles_are_milestone_fives_categories() {
        for (class, role) in [
            (Category::B, Role::Base),
            (Category::Gb, Role::Base),
            (Category::H, Role::Halant),
            (Category::VPre, Role::PreBase),
            (Category::MPre, Role::PreBase),
            (Category::VAbv, Role::Mark),
            (Category::VmAbv, Role::Mark),
            (Category::FAbv, Role::Mark),
            (Category::Sub, Role::Mark),
            (Category::Zwnj, Role::Mark),
            (Category::Cgj, Role::Other),
            (Category::Ind, Role::Other),
            (Category::S, Role::Other),
            (Category::O, Role::Other),
        ] {
            assert_eq!(class.role(), role, "{class:?}");
        }
        assert!(is_brahmic('\u{1A20}'));
        assert!(is_brahmic('\u{1A7B}'));
        assert!(!is_brahmic('a'));
        // A Tifinagh letter is a base by the override file and takes no
        // Brahmic plan by it.
        assert_eq!(category('\u{2D30}'), Category::B);
        assert!(!is_brahmic('\u{2D30}'));
        // Nor does a character every script writes, whatever class it has in
        // a syllable.
        for (c, class) in [
            ('5', Category::B),
            ('-', Category::Gb),
            ('\u{A0}', Category::Gb),
            ('\u{D7}', Category::Gb),
            ('\u{2013}', Category::Gb),
            ('\u{25CC}', Category::B),
            ('\u{200D}', Category::Zwj),
        ] {
            assert_eq!(category(c), class, "{c:?}");
            assert!(!is_brahmic(c), "{c:?}");
        }
    }

    /// The clusters `text` cuts into under `script`, as `(number, type)`.
    fn cut(text: &str, script: Script) -> Vec<(u16, ClusterType)> {
        clusters(&text.chars().collect::<Vec<char>>(), script)
    }

    /// Which runs take the published grammar: the scripts the
    /// specification's table lists, Tai Tham excepted, and no other.
    #[test]
    fn the_published_grammar_is_the_listed_scripts_but_tai_tham() {
        for script in [
            Script::Balinese,
            Script::Javanese,
            Script::Sundanese,
            Script::Sinhala,
            Script::Tibetan,
            Script::EgyptianHieroglyphs,
        ] {
            assert!(takes_published_grammar(script), "{script:?}");
        }
        for script in [
            Script::TaiTham,
            Script::Kannada,
            Script::Devanagari,
            Script::Thai,
            Script::Khmer,
            Script::Myanmar,
            Script::Latin,
        ] {
            assert!(!takes_published_grammar(script), "{script:?}");
        }
    }

    /// `< IND | O | Rsv | WJ > [VS]`: a Balinese punctuation mark and the
    /// selector after it stand alone, and alone is outside every syllable.
    #[test]
    fn an_independent_cluster_is_one_character_and_its_selector() {
        use ClusterType::Independent;
        assert_eq!(
            cut("\u{1B5A}\u{FE00}", Script::Balinese),
            [(0, Independent), (0, Independent)]
        );
        // A space between two words is one too.
        assert_eq!(
            cut("\u{1B13} \u{1B13}", Script::Balinese),
            [
                (1, ClusterType::Standard),
                (0, Independent),
                (2, ClusterType::Standard)
            ]
        );
    }

    /// The standard cluster, with the halant chain `SHBALI-2/1` types: `KA
    /// ADEG-ADEG PA TALING` is one cluster, the pre-base vowel in it.
    #[test]
    fn a_standard_cluster_takes_its_halant_chain_and_its_vowels() {
        use ClusterType::Standard;
        assert_eq!(
            cut("\u{1B13}\u{1B36}", Script::Balinese),
            [(1, Standard); 2]
        );
        assert_eq!(
            cut("\u{1B13}\u{1B44}\u{1B27}\u{1B3E}", Script::Balinese),
            [(1, Standard); 4]
        );
        // Two bases with no halant between them are two clusters.
        assert_eq!(
            cut("\u{1B13}\u{1B27}", Script::Balinese),
            [(1, Standard), (2, Standard)]
        );
    }

    /// A base and a halant with no base after it end a virama-terminated
    /// cluster, at the run's end and before a space alike.
    #[test]
    fn a_trailing_halant_ends_a_virama_terminated_cluster() {
        use ClusterType::ViramaTerminated;
        assert_eq!(
            cut("\u{1B13}\u{1B44}", Script::Balinese),
            [(1, ViramaTerminated); 2]
        );
        assert_eq!(
            cut("\u{1B13}\u{1B44} ", Script::Balinese),
            [
                (1, ViramaTerminated),
                (1, ViramaTerminated),
                (0, ClusterType::Independent)
            ]
        );
    }

    /// `N [VS] (HN N [VS])* HN` and `N [VS] (HN N [VS])*`: Brahmi's joining
    /// numbers.
    #[test]
    fn joining_numbers_make_numeral_clusters() {
        assert_eq!(
            cut("\u{11052}\u{1107F}\u{11053}", Script::Brahmi),
            [(1, ClusterType::Numeral); 3]
        );
        assert_eq!(
            cut("\u{11052}\u{1107F}", Script::Brahmi),
            [(1, ClusterType::NumberJoinerTerminated); 2]
        );
    }

    /// `< S | GB > [VS] (CMAbv)* (CMBlw)*`: `SHBALI-3/1`, a musical symbol and
    /// the combining mark the override file makes a consonant modifier.
    #[test]
    fn a_symbol_takes_its_consonant_modifiers() {
        assert_eq!(
            cut("\u{1B66}\u{1B6B}", Script::Balinese),
            [(1, ClusterType::Symbol); 2]
        );
    }

    /// The hieroglyph cluster, joined and ended by a joiner alike.
    #[test]
    fn hieroglyphs_join_into_one_cluster() {
        assert_eq!(
            cut("\u{13000}\u{13430}\u{13001}", Script::EgyptianHieroglyphs),
            [(1, ClusterType::Hieroglyph); 3]
        );
        assert_eq!(
            cut("\u{13000}\u{13430}", Script::EgyptianHieroglyphs),
            [(1, ClusterType::Hieroglyph); 2]
        );
        assert_eq!(
            cut(
                "\u{13437}\u{13000}\u{13440}\u{13438}",
                Script::EgyptianHieroglyphs
            ),
            [(1, ClusterType::Hieroglyph); 4]
        );
    }

    /// *Defective clusters*: `SHBALI-1/14` and `/15` type a pre-base vowel
    /// after an above and a below vowel, which the standard pattern does not
    /// take there, so it starts a cluster of its own, broken; a mark at the
    /// start of a run is one too, one mark to a cluster.
    #[test]
    fn a_mark_that_starts_a_cluster_is_broken() {
        use ClusterType::{Broken, Standard};
        assert_eq!(
            cut("\u{1B13}\u{1B36}\u{1B3E}", Script::Balinese),
            [(1, Standard), (1, Standard), (2, Broken)]
        );
        assert_eq!(
            cut("\u{1B13}\u{1B38}\u{1B3E}", Script::Balinese),
            [(1, Standard), (1, Standard), (2, Broken)]
        );
        assert_eq!(
            cut("\u{1B36}\u{1B38}", Script::Balinese),
            [(1, Broken), (2, Broken)]
        );
        // A variation selector on its own is not broken, nor is `CGJ`.
        assert_eq!(
            cut("\u{FE00}", Script::Balinese),
            [(0, ClusterType::Independent)]
        );
    }

    /// `CGJ` stands anywhere inside a cluster and changes nothing; `ZWNJ`
    /// ends the cluster after itself unless a mark follows; `ZWJ` joins what
    /// follows unless that is another `ZWJ`.
    #[test]
    fn the_joiners_sit_where_the_grammar_puts_them() {
        use ClusterType::{Independent, Standard};
        assert_eq!(
            cut("\u{1B13}\u{034F}\u{1B36}", Script::Balinese),
            [(1, Standard); 3]
        );
        assert_eq!(
            cut("\u{1B13}\u{200C}\u{1B13}", Script::Balinese),
            [(1, Standard), (1, Standard), (2, Standard)]
        );
        assert_eq!(
            cut("\u{1B13}\u{200C}\u{1B36}", Script::Balinese),
            [(1, Standard); 3]
        );
        assert_eq!(
            cut("\u{1B13}\u{1B44}\u{200D}\u{1B27}", Script::Balinese),
            [(1, Standard); 4]
        );
        assert_eq!(
            cut("\u{1B13}\u{200D}\u{200D}", Script::Balinese),
            [(1, Standard), (1, Standard), (0, Independent)]
        );
    }

    /// *Cluster length*: a cluster is cut after 31 characters, and a mark
    /// that then starts one is broken.
    #[test]
    fn a_cluster_is_cut_after_thirty_one_characters() {
        let text: String = core::iter::once('\u{1B13}')
            .chain(core::iter::repeat_n('\u{1B36}', 33))
            .collect();
        let cut = cut(&text, Script::Balinese);
        assert_eq!(cut.len(), 34);
        assert!(cut
            .get(..31)
            .is_some_and(|first| first.iter().all(|slot| *slot == (1, ClusterType::Standard))));
        assert_eq!(cut.get(31), Some(&(2, ClusterType::Broken)));
        assert_eq!(cut.get(32), Some(&(3, ClusterType::Broken)));
        assert_eq!(cut.get(33), Some(&(4, ClusterType::Broken)));
    }

    /// Milestone 5's cluster, which Tai Tham keeps, with the two changes the
    /// corpus states: `SHLANA-7/5`'s halant joins its base across a tone mark
    /// and `SHLANA-3/3`'s across `RA HAAM`, and `SHLANA-10/28`'s `CGJ` stays
    /// inside its cluster, so the pre-base vowel after it is the cluster's.
    #[test]
    fn tai_tham_keeps_milestone_fives_cluster_with_its_two_changes() {
        let numbers = |text: &str| -> Vec<u16> {
            cut(text, Script::TaiTham)
                .into_iter()
                .map(|(number, _)| number)
                .collect()
        };
        assert_eq!(
            numbers("\u{1A37}\u{1A60}\u{1A76}\u{1A3E}\u{1A63}"),
            [1, 1, 1, 1, 1]
        );
        assert_eq!(
            numbers("\u{1A20}\u{1A6C}\u{1A62}\u{1A43}\u{1A60}\u{1A7A}\u{1A3C}"),
            [1, 1, 1, 2, 2, 2, 2]
        );
        assert_eq!(
            numbers("\u{1A32}\u{1A6C}\u{1A74}\u{1A75}\u{034F}\u{1A6F}\u{1A60}\u{1A36}"),
            [1, 1, 1, 1, 1, 1, 1, 1]
        );
        // Out of the published order, and one cluster still: `SHLANA-2/2`'s
        // tone mark before its vowel, with `SAKOT` and a consonant after.
        assert_eq!(
            numbers("\u{1A32}\u{1A75}\u{1A63}\u{1A60}\u{1A26}\u{1A7B}"),
            [1, 1, 1, 1, 1, 1]
        );
        // A halant's join ends at the next base: the base after it starts a
        // cluster of its own.
        assert_eq!(numbers("\u{1A37}\u{1A60}\u{1A3E}\u{1A20}"), [1, 1, 1, 2]);
        // A dependent with no base is a cluster of its own, and `CGJ` outside
        // any cluster is in none.
        assert_eq!(cut("\u{1A63}", Script::TaiTham), [(1, ClusterType::Broken)]);
        assert_eq!(numbers("\u{034F}"), [0]);
    }
}

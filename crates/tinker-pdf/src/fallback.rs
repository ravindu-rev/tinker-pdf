//! The fallback lookup (`docs/design/fallback-faces.md`, "Every script,
//! emoji, mathematics, music and symbols"): for a character of a run, and
//! the language tag or character collection its caller has, the face the
//! build carries to draw it with, or none.
//!
//! The first of these that names a face whose `cmap` covers the character
//! answers:
//!
//! 1. **Emoji presentation** — `Emoji_Presentation`, or
//!    `Extended_Pictographic` followed by U+FE0F, and not followed by
//!    U+FE0E — the emoji face.
//! 2. **The CJK scripts** — Han, Hiragana, Katakana, Hangul and Bopomofo —
//!    FT-01's four region faces, narrowed by the language tag, else the
//!    character collection, else in the order of how many Han characters
//!    each covers.
//! 3. **Its script** — `Scripts.txt`'s, or, where that is `Common` or
//!    `Inherited`, its run's — the script's face.
//! 4. **Mathematics** — `Math` — the mathematics face.
//! 5. **Symbols** — `Sm`, `So`, and `No` of the `Common` script — the symbol
//!    faces in their fixed order.
//! 6. **The Latin face, then the symbol faces** in their order, for a
//!    `Common` or `Inherited` character no face before it covers.
//! 7. **None.**
//!
//! The answer is a function of the run, the character's place in it, the
//! caller's language or collection and the faces the build carries
//! ([`FaceTable`]), so a build draws a page the same way every time
//! (ruling 4).
//!
//! # The faces the build carries
//!
//! [`carried`] is the one table both paths ask: every face of the fallback
//! groups the build's features turn on, in the font crate's order
//! (`tinker_pdf_font::bundled::fallback_faces`), then FT-01's four region
//! faces by [`HanFace::family`] where `cjk-fonts` is on. A face is made
//! ready, and its `cmap` read into ranges of the scalar values it maps to a
//! glyph other than glyph 0, once a process, on the first question about it
//! ([`CarriedFace`]); a question after is a search of those ranges. A face
//! the build does not carry covers nothing, so a build with none of the
//! features answers every character with none.
//!
//! The paths ask it in a build that carries a face to give ([`asked`]): a
//! fallback group, or FT-01's region faces, so a `bundled-fonts` build, which
//! carries those and no group, draws the CJK scripts from them.

use std::sync::{Arc, OnceLock};

use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::unicode::{script, Script};
use tinker_pdf_unicode::unicode::{
    is_emoji_presentation, is_extended_pictographic, is_math, is_math_or_other_symbol,
    is_other_number,
};

/// The faces a build carries, as the lookup asks them.
pub(crate) trait FaceTable {
    /// Whether the build carries the face of `family` and its `cmap` maps
    /// `c`.
    fn covers(&self, family: &str, c: char) -> bool;
}

/// One face the build carries, made ready: its program, shared with the font
/// crate that made it, and the characters its `cmap` maps.
pub(crate) struct CarriedFace {
    /// The family, as the design's tables and the lookup name it.
    #[cfg(feature = "html")]
    family: &'static str,
    /// The program, as `tinker_pdf_font::bundled` made it ready.
    program: Arc<Vec<u8>>,
    /// The scalar values the face's `cmap` maps to a glyph other than glyph
    /// 0 (`Sfnt::char_map`), as inclusive ranges, ascending and apart.
    coverage: Vec<(u32, u32)>,
}

impl CarriedFace {
    /// The family, as the lookup names it.
    #[cfg(feature = "html")]
    pub(crate) fn family(&self) -> &'static str {
        self.family
    }

    /// The program.
    pub(crate) fn program(&self) -> &Arc<Vec<u8>> {
        &self.program
    }

    /// Whether the face's `cmap` maps `c` to a glyph other than glyph 0: a
    /// search of its ranges.
    pub(crate) fn covers(&self, c: char) -> bool {
        let code = u32::from(c);
        let at = self.coverage.partition_point(|&(_, end)| end < code);
        self.coverage
            .get(at)
            .is_some_and(|&(start, _)| start <= code)
    }

    /// The face of `family`, made ready, its `cmap` read: `None` where the
    /// build carries no face of the family or its file would not become one.
    fn made_ready(family: &'static str) -> Option<CarriedFace> {
        let program = program_of(family)?;
        let mut coverage: Vec<(u32, u32)> = Vec::new();
        for (c, _) in Sfnt::parse(&program)?.char_map() {
            let code = u32::from(c);
            match coverage.last_mut() {
                Some((_, end)) if end.checked_add(1) == Some(code) => *end = code,
                _ => coverage.push((code, code)),
            }
        }
        Some(CarriedFace {
            #[cfg(feature = "html")]
            family,
            program,
            coverage,
        })
    }
}

/// The program of the face of `family` the build carries, as the font crate
/// makes it ready once a process: one of FT-01's region faces by
/// [`HanFace::family`], or a fallback group's face by its family.
fn program_of(family: &str) -> Option<Arc<Vec<u8>>> {
    #[cfg(feature = "cjk-fonts")]
    if let Some(face) = HAN_ORDER.into_iter().find(|face| face.family() == family) {
        return tinker_pdf_font::bundled::cjk_face(face.region());
    }
    group_program(family)
}

/// The fallback groups' faces' families, in the font crate's order.
#[cfg(any(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
))]
fn group_families() -> impl Iterator<Item = &'static str> {
    tinker_pdf_font::bundled::fallback_faces().map(|face| face.family)
}

/// None, in a build that carries no fallback group.
#[cfg(not(any(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
)))]
fn group_families() -> impl Iterator<Item = &'static str> {
    core::iter::empty()
}

/// The program of a fallback group's face of `family`, made ready once a
/// process.
#[cfg(any(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
))]
fn group_program(family: &str) -> Option<Arc<Vec<u8>>> {
    tinker_pdf_font::bundled::fallback_face(family)
}

/// None, in a build that carries no fallback group.
#[cfg(not(any(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
)))]
fn group_program(_family: &str) -> Option<Arc<Vec<u8>>> {
    None
}

/// FT-01's region faces' families, in [`HAN_ORDER`].
#[cfg(feature = "cjk-fonts")]
fn region_families() -> impl Iterator<Item = &'static str> {
    HAN_ORDER.into_iter().map(HanFace::family)
}

/// None, in a build without `cjk-fonts`.
#[cfg(not(feature = "cjk-fonts"))]
fn region_families() -> impl Iterator<Item = &'static str> {
    core::iter::empty()
}

/// The faces the build carries, each by a slot: the table [`carried`] gives.
pub(crate) struct Carried {
    /// Each slot's family: the fallback groups' faces in the font crate's
    /// order, then the region faces in [`HAN_ORDER`].
    families: Vec<&'static str>,
    /// Each family's slot, by the family, ascending: what a family is found
    /// by.
    slots: Vec<(&'static str, usize)>,
    /// Each slot's face, made ready on the first question about it.
    faces: Vec<OnceLock<Option<CarriedFace>>>,
}

/// Whether the producing and the reading paths ask the lookup: in a build
/// that carries one of the seven fallback groups or FT-01's region faces
/// (`cjk-fonts`, which `bundled-fonts` turns on); a build with neither has no
/// face to give.
pub(crate) const fn asked() -> bool {
    cfg!(any(
        feature = "cjk-fonts",
        feature = "fallback-scripts",
        feature = "fallback-scripts-limited",
        feature = "fallback-scripts-historic",
        feature = "fallback-emoji",
        feature = "fallback-math",
        feature = "fallback-music",
        feature = "fallback-symbols",
    ))
}

/// The faces this build carries: one table a process, which the producing
/// and the reading paths both ask.
pub(crate) fn carried() -> &'static Carried {
    static CARRIED: OnceLock<Carried> = OnceLock::new();
    CARRIED.get_or_init(Carried::of_build)
}

impl Carried {
    /// The table of this build's faces, none of them made ready yet.
    fn of_build() -> Carried {
        let families: Vec<&'static str> = group_families().chain(region_families()).collect();
        let mut slots: Vec<(&'static str, usize)> = Vec::with_capacity(families.len());
        for (slot, family) in families.iter().enumerate() {
            if !slots.iter().any(|(seen, _)| seen == family) {
                slots.push((family, slot));
            }
        }
        crate::sort::ascending(&mut slots);
        let faces = families.iter().map(|_| OnceLock::new()).collect();
        Carried {
            families,
            slots,
            faces,
        }
    }

    /// How many faces the build carries.
    #[cfg(feature = "html")]
    pub(crate) fn len(&self) -> usize {
        self.families.len()
    }

    /// The slot of the face of `family`, where the build carries one.
    pub(crate) fn slot(&self, family: &str) -> Option<usize> {
        let at = self
            .slots
            .binary_search_by(|(seen, _)| (*seen).cmp(family))
            .ok()?;
        self.slots.get(at).map(|&(_, slot)| slot)
    }

    /// The face in `slot`, made ready the first time any caller asks for it
    /// in the process; `None` past the slots, and where its file would not
    /// become a face, which the font crate's own tests rule out.
    pub(crate) fn face(&self, slot: usize) -> Option<&CarriedFace> {
        let family = *self.families.get(slot)?;
        self.faces
            .get(slot)?
            .get_or_init(|| CarriedFace::made_ready(family))
            .as_ref()
    }
}

impl FaceTable for Carried {
    fn covers(&self, family: &str, c: char) -> bool {
        self.slot(family)
            .and_then(|slot| self.face(slot))
            .is_some_and(|face| face.covers(c))
    }
}

/// The scripts the reading path reports by name rather than draws, by their
/// ISO 15924 codes, as the design's three tables give them
/// (`docs/design/fallback-faces.md`, "The reading path, drawn and
/// reported"): each a script one of whose characters joins its neighbours,
/// forms a conjunct or is drawn before the character it follows, and
/// Duployan, SignWriting and Egyptian Hieroglyphs, whose faces combine their
/// characters by layout tables of their own. Ascending.
const REPORTED: [[u8; 4]; 64] = [
    *b"Adlm", *b"Ahom", *b"Arab", *b"Bali", *b"Beng", *b"Bhks", *b"Brah", *b"Bugi", *b"Cakm",
    *b"Cham", *b"Chrs", *b"Deva", *b"Diak", *b"Dogr", *b"Dupl", *b"Egyp", *b"Gong", *b"Gonm",
    *b"Gran", *b"Gujr", *b"Guru", *b"Java", *b"Kawi", *b"Khar", *b"Khmr", *b"Khoj", *b"Knda",
    *b"Kthi", *b"Lana", *b"Lepc", *b"Maka", *b"Mand", *b"Mani", *b"Marc", *b"Mlym", *b"Modi",
    *b"Mong", *b"Mtei", *b"Mymr", *b"Nand", *b"Newa", *b"Nkoo", *b"Orya", *b"Ougr", *b"Phag",
    *b"Phlp", *b"Rohg", *b"Saur", *b"Sgnw", *b"Shrd", *b"Sidd", *b"Sind", *b"Sinh", *b"Sogd",
    *b"Soyo", *b"Sund", *b"Sylo", *b"Syrc", *b"Takr", *b"Taml", *b"Telu", *b"Tibt", *b"Tirh",
    *b"Zanb",
];

/// What the reading path does with a character of an unembedded font no
/// font-level substitute draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// Draws it in the face of this family the build carries.
    Drawn(&'static str),
    /// Reports it by its script, which a glyph a character at a time would
    /// draw unjoined or out of order, where a face the build carries covers
    /// it: the glyph is the font's `.notdef`.
    Reported(Script),
    /// No face the build carries covers it.
    Uncovered,
}

/// What the reading path does with `c`, a character of an unembedded font
/// no font-level substitute draws, asked with `collection`, the composite
/// font's character collection where it has one (`docs/design/fallback-faces.md`,
/// "The two paths"). The reading path draws a glyph at a time, so `c` is
/// its own run: a `Common` or `Inherited` character asks the Latin face, and
/// then the symbol faces.
pub(crate) fn reading(c: char, collection: Option<(&str, &str)>) -> Reading {
    let asked = Asked {
        language: None,
        collection,
    };
    let Some(face) = fallback_face(&[c], 0, asked, carried()) else {
        return Reading::Uncovered;
    };
    let asking = run_script(&[c], 0);
    if REPORTED.binary_search(&asking.iso15924()).is_ok() {
        Reading::Reported(asking)
    } else {
        Reading::Drawn(face)
    }
}

/// The feature a face's group is (`docs/design/fallback-faces.md`, "The
/// candidates" and "The class groups").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Group {
    /// `fallback-scripts`: UAX #31's Recommended Scripts but `Common`,
    /// `Inherited` and the CJK scripts.
    Scripts,
    /// `fallback-scripts-limited`: its Limited Use Scripts but Bopomofo.
    Limited,
    /// `fallback-scripts-historic`: its Excluded Scripts that have a face.
    Historic,
}

/// Each script's face and its group, by the script's ISO 15924 code, as the
/// design's three tables give them.
pub(crate) const SCRIPT_FACES: &[([u8; 4], &str, Group)] = &[
    (*b"Arab", "Noto Sans Arabic", Group::Scripts),
    (*b"Armn", "Noto Sans Armenian", Group::Scripts),
    (*b"Beng", "Noto Sans Bengali", Group::Scripts),
    (*b"Cyrl", "Noto Sans", Group::Scripts),
    (*b"Grek", "Noto Sans", Group::Scripts),
    (*b"Latn", "Noto Sans", Group::Scripts),
    (*b"Deva", "Noto Sans Devanagari", Group::Scripts),
    (*b"Ethi", "Noto Sans Ethiopic", Group::Scripts),
    (*b"Geor", "Noto Sans Georgian", Group::Scripts),
    (*b"Gujr", "Noto Sans Gujarati", Group::Scripts),
    (*b"Guru", "Noto Sans Gurmukhi", Group::Scripts),
    (*b"Hebr", "Noto Sans Hebrew", Group::Scripts),
    (*b"Knda", "Noto Sans Kannada", Group::Scripts),
    (*b"Khmr", "Noto Sans Khmer", Group::Scripts),
    (*b"Laoo", "Noto Sans Lao", Group::Scripts),
    (*b"Mlym", "Noto Sans Malayalam", Group::Scripts),
    (*b"Mymr", "Noto Sans Myanmar", Group::Scripts),
    (*b"Orya", "Noto Sans Oriya", Group::Scripts),
    (*b"Sinh", "Noto Sans Sinhala", Group::Scripts),
    (*b"Taml", "Noto Sans Tamil", Group::Scripts),
    (*b"Telu", "Noto Sans Telugu", Group::Scripts),
    (*b"Thaa", "Noto Sans Thaana", Group::Scripts),
    (*b"Thai", "Noto Sans Thai", Group::Scripts),
    (*b"Tibt", "Noto Serif Tibetan", Group::Scripts),
    (*b"Adlm", "Noto Sans Adlam", Group::Limited),
    (*b"Bali", "Noto Sans Balinese", Group::Limited),
    (*b"Bamu", "Noto Sans Bamum", Group::Limited),
    (*b"Batk", "Noto Sans Batak", Group::Limited),
    (*b"Cakm", "Noto Sans Chakma", Group::Limited),
    (*b"Cans", "Noto Sans Canadian Aboriginal", Group::Limited),
    (*b"Cham", "Noto Sans Cham", Group::Limited),
    (*b"Cher", "Noto Sans Cherokee", Group::Limited),
    (*b"Hmnp", "Noto Serif NP Hmong", Group::Limited),
    (*b"Java", "Noto Sans Javanese", Group::Limited),
    (*b"Kali", "Noto Sans Kayah Li", Group::Limited),
    (*b"Lana", "Noto Sans Tai Tham", Group::Limited),
    (*b"Lepc", "Noto Sans Lepcha", Group::Limited),
    (*b"Limb", "Noto Sans Limbu", Group::Limited),
    (*b"Lisu", "Noto Sans Lisu", Group::Limited),
    (*b"Mand", "Noto Sans Mandaic", Group::Limited),
    (*b"Mtei", "Noto Sans Meetei Mayek", Group::Limited),
    (*b"Newa", "Noto Sans Newa", Group::Limited),
    (*b"Nkoo", "Noto Sans NKo", Group::Limited),
    (*b"Olck", "Noto Sans Ol Chiki", Group::Limited),
    (*b"Osge", "Noto Sans Osage", Group::Limited),
    (*b"Plrd", "Noto Sans Miao", Group::Limited),
    (*b"Rohg", "Noto Sans Hanifi Rohingya", Group::Limited),
    (*b"Saur", "Noto Sans Saurashtra", Group::Limited),
    (*b"Sund", "Noto Sans Sundanese", Group::Limited),
    (*b"Sylo", "Noto Sans Syloti Nagri", Group::Limited),
    (*b"Syrc", "Noto Sans Syriac", Group::Limited),
    (*b"Tale", "Noto Sans Tai Le", Group::Limited),
    (*b"Talu", "Noto Sans New Tai Lue", Group::Limited),
    (*b"Tavt", "Noto Sans Tai Viet", Group::Limited),
    (*b"Tfng", "Noto Sans Tifinagh", Group::Limited),
    (*b"Vaii", "Noto Sans Vai", Group::Limited),
    (*b"Wcho", "Noto Sans Wancho", Group::Limited),
    (*b"Yiii", "Noto Sans Yi", Group::Limited),
    (*b"Aghb", "Noto Sans Caucasian Albanian", Group::Historic),
    (*b"Ahom", "Noto Serif Ahom", Group::Historic),
    (*b"Armi", "Noto Sans Imperial Aramaic", Group::Historic),
    (*b"Avst", "Noto Sans Avestan", Group::Historic),
    (*b"Bass", "Noto Sans Bassa Vah", Group::Historic),
    (*b"Bhks", "Noto Sans Bhaiksuki", Group::Historic),
    (*b"Brah", "Noto Sans Brahmi", Group::Historic),
    (*b"Bugi", "Noto Sans Buginese", Group::Historic),
    (*b"Buhd", "Noto Sans Buhid", Group::Historic),
    (*b"Cari", "Noto Sans Carian", Group::Historic),
    (*b"Chrs", "Noto Sans Chorasmian", Group::Historic),
    (*b"Copt", "Noto Sans Coptic", Group::Historic),
    (*b"Cpmn", "Noto Sans Cypro Minoan", Group::Historic),
    (*b"Cprt", "Noto Sans Cypriot", Group::Historic),
    (*b"Diak", "Noto Serif Dives Akuru", Group::Historic),
    (*b"Dogr", "Noto Serif Dogra", Group::Historic),
    (*b"Dsrt", "Noto Sans Deseret", Group::Historic),
    (*b"Dupl", "Noto Sans Duployan", Group::Historic),
    (*b"Egyp", "Noto Sans Egyptian Hieroglyphs", Group::Historic),
    (*b"Elba", "Noto Sans Elbasan", Group::Historic),
    (*b"Elym", "Noto Sans Elymaic", Group::Historic),
    (*b"Glag", "Noto Sans Glagolitic", Group::Historic),
    (*b"Gong", "Noto Sans Gunjala Gondi", Group::Historic),
    (*b"Gonm", "Noto Sans Masaram Gondi", Group::Historic),
    (*b"Goth", "Noto Sans Gothic", Group::Historic),
    (*b"Gran", "Noto Sans Grantha", Group::Historic),
    (*b"Hano", "Noto Sans Hanunoo", Group::Historic),
    (*b"Hatr", "Noto Sans Hatran", Group::Historic),
    (*b"Hluw", "Noto Sans Anatolian Hieroglyphs", Group::Historic),
    (*b"Hmng", "Noto Sans Pahawh Hmong", Group::Historic),
    (*b"Hung", "Noto Sans Old Hungarian", Group::Historic),
    (*b"Ital", "Noto Sans Old Italic", Group::Historic),
    (*b"Kawi", "Noto Sans Kawi", Group::Historic),
    (*b"Khar", "Noto Sans Kharoshthi", Group::Historic),
    (*b"Khoj", "Noto Sans Khojki", Group::Historic),
    (*b"Kits", "Noto Serif Khitan Small Script", Group::Historic),
    (*b"Kthi", "Noto Sans Kaithi", Group::Historic),
    (*b"Lina", "Noto Sans Linear A", Group::Historic),
    (*b"Linb", "Noto Sans Linear B", Group::Historic),
    (*b"Lyci", "Noto Sans Lycian", Group::Historic),
    (*b"Lydi", "Noto Sans Lydian", Group::Historic),
    (*b"Maka", "Noto Serif Makasar", Group::Historic),
    (*b"Mahj", "Noto Sans Mahajani", Group::Historic),
    (*b"Mani", "Noto Sans Manichaean", Group::Historic),
    (*b"Marc", "Noto Sans Marchen", Group::Historic),
    (*b"Medf", "Noto Sans Medefaidrin", Group::Historic),
    (*b"Mend", "Noto Sans Mende Kikakui", Group::Historic),
    (*b"Merc", "Noto Sans Meroitic", Group::Historic),
    (*b"Mero", "Noto Sans Meroitic", Group::Historic),
    (*b"Modi", "Noto Sans Modi", Group::Historic),
    (*b"Mong", "Noto Sans Mongolian", Group::Historic),
    (*b"Mroo", "Noto Sans Mro", Group::Historic),
    (*b"Mult", "Noto Sans Multani", Group::Historic),
    (*b"Nagm", "Noto Sans Nag Mundari", Group::Historic),
    (*b"Narb", "Noto Sans Old North Arabian", Group::Historic),
    (*b"Nand", "Noto Sans Nandinagari", Group::Historic),
    (*b"Nbat", "Noto Sans Nabataean", Group::Historic),
    (*b"Nshu", "Noto Sans Nushu", Group::Historic),
    (*b"Ogam", "Noto Sans Ogham", Group::Historic),
    (*b"Orkh", "Noto Sans Old Turkic", Group::Historic),
    (*b"Osma", "Noto Sans Osmanya", Group::Historic),
    (*b"Ougr", "Noto Serif Old Uyghur", Group::Historic),
    (*b"Palm", "Noto Sans Palmyrene", Group::Historic),
    (*b"Pauc", "Noto Sans Pau Cin Hau", Group::Historic),
    (*b"Perm", "Noto Sans Old Permic", Group::Historic),
    (*b"Phag", "Noto Sans Phags Pa", Group::Historic),
    (*b"Phli", "Noto Sans Inscriptional Pahlavi", Group::Historic),
    (*b"Phlp", "Noto Sans Psalter Pahlavi", Group::Historic),
    (*b"Phnx", "Noto Sans Phoenician", Group::Historic),
    (
        *b"Prti",
        "Noto Sans Inscriptional Parthian",
        Group::Historic,
    ),
    (*b"Rjng", "Noto Sans Rejang", Group::Historic),
    (*b"Runr", "Noto Sans Runic", Group::Historic),
    (*b"Samr", "Noto Sans Samaritan", Group::Historic),
    (*b"Sarb", "Noto Sans Old South Arabian", Group::Historic),
    (*b"Sgnw", "Noto Sans Sign Writing", Group::Historic),
    (*b"Shaw", "Noto Sans Shavian", Group::Historic),
    (*b"Shrd", "Noto Sans Sharada", Group::Historic),
    (*b"Sidd", "Noto Sans Siddham", Group::Historic),
    (*b"Sind", "Noto Sans Khudawadi", Group::Historic),
    (*b"Sora", "Noto Sans Sora Sompeng", Group::Historic),
    (*b"Sogd", "Noto Sans Sogdian", Group::Historic),
    (*b"Sogo", "Noto Sans Old Sogdian", Group::Historic),
    (*b"Soyo", "Noto Sans Soyombo", Group::Historic),
    (*b"Sunu", "Noto Sans Sunuwar", Group::Historic),
    (*b"Tagb", "Noto Sans Tagbanwa", Group::Historic),
    (*b"Takr", "Noto Sans Takri", Group::Historic),
    (*b"Tang", "Noto Serif Tangut", Group::Historic),
    (*b"Tglg", "Noto Sans Tagalog", Group::Historic),
    (*b"Tirh", "Noto Sans Tirhuta", Group::Historic),
    (*b"Tnsa", "Noto Sans Tangsa", Group::Historic),
    (*b"Todr", "Noto Serif Todhri", Group::Historic),
    (*b"Toto", "Noto Serif Toto", Group::Historic),
    (*b"Ugar", "Noto Sans Ugaritic", Group::Historic),
    (*b"Vith", "Noto Sans Vithkuqi", Group::Historic),
    (*b"Wara", "Noto Sans Warang Citi", Group::Historic),
    (*b"Xpeo", "Noto Sans Old Persian", Group::Historic),
    (*b"Xsux", "Noto Sans Cuneiform", Group::Historic),
    (*b"Yezi", "Noto Serif Yezidi", Group::Historic),
    (*b"Zanb", "Noto Sans Zanabazar Square", Group::Historic),
];

/// The emoji face: `fallback-emoji`'s Noto Emoji.
pub(crate) const EMOJI_FACE: &str = "Noto Emoji";
/// The mathematics face: the one `fallback-math` carries by FT-02.2's census.
pub(crate) const MATH_FACE: &str = "Noto Sans Math";
/// The Latin face, which draws `Common`'s punctuation and spaces.
pub(crate) const LATIN_FACE: &str = "Noto Sans";
/// The symbol faces, in the order a symbol is asked of them.
pub(crate) const SYMBOL_ORDER: [&str; 9] = [
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Music",
    "Noto Znamenny Musical Notation",
    "Noto Sans Mayan Numerals",
    "Noto Sans Indic Siyaq Numbers",
    "Noto Serif Ottoman Siyaq",
    MATH_FACE,
    EMOJI_FACE,
];

/// FT-01's four region faces, which draw Han, the kana, Hangul and Bopomofo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HanFace {
    /// Source Han Sans JP.
    Japanese,
    /// Source Han Sans CN.
    SimplifiedChinese,
    /// Source Han Sans TW.
    TraditionalChinese,
    /// Source Han Sans KR.
    Korean,
}

/// The region faces in the order of how many Han characters each covers,
/// most first, by FT-02.2's census (`fallback_coverage.tsv`).
pub(crate) const HAN_ORDER: [HanFace; 4] = [
    HanFace::SimplifiedChinese,
    HanFace::TraditionalChinese,
    HanFace::Japanese,
    HanFace::Korean,
];

impl HanFace {
    /// FT-01's region whose face this is.
    #[cfg(feature = "cjk-fonts")]
    pub(crate) const fn region(self) -> tinker_pdf_font::bundled::Region {
        use tinker_pdf_font::bundled::Region;
        match self {
            HanFace::Japanese => Region::Japan,
            HanFace::SimplifiedChinese => Region::SimplifiedChinese,
            HanFace::TraditionalChinese => Region::TraditionalChinese,
            HanFace::Korean => Region::Korea,
        }
    }

    /// The face's family.
    pub(crate) const fn family(self) -> &'static str {
        match self {
            HanFace::Japanese => "Source Han Sans JP",
            HanFace::SimplifiedChinese => "Source Han Sans CN",
            HanFace::TraditionalChinese => "Source Han Sans TW",
            HanFace::Korean => "Source Han Sans KR",
        }
    }

    /// The face a BCP 47 language tag selects for Han: `ja` the Japanese,
    /// `ko` the Korean, `zh` with the `Hant` script subtag the Traditional
    /// Chinese and with `Hans` the Simplified, and otherwise `zh` with the
    /// region `TW`, `HK` or `MO` the Traditional Chinese and any other `zh`
    /// the Simplified. `None` for any other language. Subtags are read
    /// without regard to case, `-` or `_` between them.
    pub(crate) fn of_language(tag: &str) -> Option<HanFace> {
        let mut subtags = tag.split(['-', '_']).filter(|subtag| !subtag.is_empty());
        let language = subtags.next()?;
        if language.eq_ignore_ascii_case("ja") {
            return Some(HanFace::Japanese);
        }
        if language.eq_ignore_ascii_case("ko") {
            return Some(HanFace::Korean);
        }
        if !language.eq_ignore_ascii_case("zh") {
            return None;
        }
        let mut traditional_region = false;
        for subtag in subtags {
            if subtag.eq_ignore_ascii_case("hant") {
                return Some(HanFace::TraditionalChinese);
            }
            if subtag.eq_ignore_ascii_case("hans") {
                return Some(HanFace::SimplifiedChinese);
            }
            if ["tw", "hk", "mo"]
                .iter()
                .any(|region| subtag.eq_ignore_ascii_case(region))
            {
                traditional_region = true;
            }
        }
        Some(if traditional_region {
            HanFace::TraditionalChinese
        } else {
            HanFace::SimplifiedChinese
        })
    }

    /// The face a character collection selects, by its registry and ordering
    /// as a CIDFont's `/CIDSystemInfo` writes them, read as FT-01's
    /// `tinker_pdf_font::bundled::Region::of` reads them: Adobe's Japan1,
    /// GB1, CNS1, Korea1 and KR.
    pub(crate) fn of_collection(registry: &str, ordering: &str) -> Option<HanFace> {
        if registry != "Adobe" {
            return None;
        }
        match ordering {
            "Japan1" => Some(HanFace::Japanese),
            "GB1" => Some(HanFace::SimplifiedChinese),
            "CNS1" => Some(HanFace::TraditionalChinese),
            "Korea1" | "KR" => Some(HanFace::Korean),
            _ => None,
        }
    }
}

/// What the caller knows of a run's language.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Asked<'a> {
    /// A BCP 47 language tag: the producing path's element language.
    pub(crate) language: Option<&'a str>,
    /// A character collection's registry and ordering: the reading path's
    /// composite font.
    pub(crate) collection: Option<(&'a str, &'a str)>,
}

/// Whether `script` is one FT-01's region faces draw.
fn is_cjk(script: Script) -> bool {
    matches!(
        script,
        Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul | Script::Bopomofo
    )
}

/// The script a character of `run` at `at` is asked by: its own, or, where
/// that is `Common` or `Inherited`, its run's — that of the nearest character
/// before it that is neither, else of the nearest after it, else Latin.
pub(crate) fn run_script(run: &[char], at: usize) -> Script {
    let neither = |c: &char| !matches!(script(*c), Script::Common | Script::Inherited);
    let Some(&c) = run.get(at) else {
        return Script::Latin;
    };
    if neither(&c) {
        return script(c);
    }
    let before = run
        .get(..at)
        .and_then(|head| head.iter().rev().find(|c| neither(c)));
    let after = run
        .get(at + 1..)
        .and_then(|tail| tail.iter().find(|c| neither(c)));
    before.or(after).map_or(Script::Latin, |c| script(*c))
}

/// The region faces in the order a character of `script` asks them: the
/// kana's, Hangul's and Bopomofo's own face first, Han's the face the
/// language tag, else the collection, selects, and then the rest in Han's
/// order.
fn han_faces(script: Script, asked: Asked<'_>) -> impl Iterator<Item = HanFace> {
    let first = match script {
        Script::Hiragana | Script::Katakana => Some(HanFace::Japanese),
        Script::Hangul => Some(HanFace::Korean),
        Script::Bopomofo => Some(HanFace::TraditionalChinese),
        _ => asked.language.and_then(HanFace::of_language).or_else(|| {
            asked
                .collection
                .and_then(|(registry, ordering)| HanFace::of_collection(registry, ordering))
        }),
    };
    first.into_iter().chain(
        HAN_ORDER
            .into_iter()
            .filter(move |face| Some(*face) != first),
    )
}

/// The face the build carries to draw the character of `run` at `at` with,
/// or `None` where none covers it (`docs/design/fallback-faces.md`, "The
/// lookup").
pub(crate) fn fallback_face(
    run: &[char],
    at: usize,
    asked: Asked<'_>,
    faces: &dyn FaceTable,
) -> Option<&'static str> {
    fallback_face_drawing(run, at, &[], asked, faces)
}

/// [`fallback_face`] for the character of `run` at `at` and `marks`, the
/// marks after it: the first face of the lookup's order for the character
/// that covers it and every one of them (`docs/design/fallback-faces.md`,
/// "A base and its marks"), or `None` where none does.
pub(crate) fn fallback_face_drawing(
    run: &[char],
    at: usize,
    marks: &[char],
    asked: Asked<'_>,
    faces: &dyn FaceTable,
) -> Option<&'static str> {
    let c = *run.get(at)?;
    let covered = |family: &'static str| {
        (faces.covers(family, c) && marks.iter().all(|mark| faces.covers(family, *mark)))
            .then_some(family)
    };
    let next = run.get(at + 1).copied();

    // 1. Emoji presentation, which U+FE0E turns off and U+FE0F asks of a
    //    pictograph.
    let emoji = next != Some('\u{FE0E}')
        && (is_emoji_presentation(c) || (is_extended_pictographic(c) && next == Some('\u{FE0F}')));
    if emoji {
        if let Some(face) = covered(EMOJI_FACE) {
            return Some(face);
        }
    }

    // 2 and 3. The CJK scripts, and every other script's face; a `Common` or
    //    `Inherited` character asks its run's.
    let own = script(c);
    let asking = if matches!(own, Script::Common | Script::Inherited) {
        run_script(run, at)
    } else {
        own
    };
    if is_cjk(asking) {
        if let Some(face) = han_faces(asking, asked).find_map(|face| covered(face.family())) {
            return Some(face);
        }
    } else {
        let code = asking.iso15924();
        let face = SCRIPT_FACES
            .iter()
            .find(|(script, _, _)| *script == code)
            .and_then(|(_, family, _)| covered(family));
        if face.is_some() {
            return face;
        }
    }

    // 4. Mathematics.
    if is_math(c) {
        if let Some(face) = covered(MATH_FACE) {
            return Some(face);
        }
    }

    // 5. Symbols, in their fixed order.
    if is_math_or_other_symbol(c) || (is_other_number(c) && own == Script::Common) {
        if let Some(face) = SYMBOL_ORDER.into_iter().find_map(covered) {
            return Some(face);
        }
    }

    // 6. The Latin face, then the symbol faces in their order, for a
    //    `Common` or `Inherited` character no face before covers: punctuation,
    //    spaces and combining marks whose shapes no script's face owns — the
    //    musical notations' combining marks, `Common` and `Inherited` and no
    //    symbol, among them.
    if matches!(own, Script::Common | Script::Inherited) {
        return covered(LATIN_FACE).or_else(|| SYMBOL_ORDER.into_iter().find_map(covered));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tinker_pdf_unicode::unicode::is_letter_or_number;

    /// **The reading path reports the scripts the design reports**: the
    /// codes of [`REPORTED`] are, ascending, those of the design's three
    /// tables' rows whose reading path is `reported`.
    #[test]
    fn the_reading_path_reports_the_scripts_the_design_reports() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/design/fallback-faces.md");
        let design = std::fs::read_to_string(&path).expect("the design reads");
        let mut reported: Vec<[u8; 4]> = Vec::new();
        for line in design.lines() {
            let cells: Vec<&str> = line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if let [_, scripts, "reported"] = cells.as_slice() {
                for code in scripts.split('`').skip(1).step_by(2) {
                    reported.push(code.as_bytes().try_into().expect("a script code"));
                }
            }
        }
        crate::sort::ascending(&mut reported);
        assert_eq!(
            reported, REPORTED,
            "the reported scripts are not the design's"
        );
    }

    /// A face table given here: each family's coverage a predicate.
    #[derive(Default)]
    struct Faces(HashMap<&'static str, Box<dyn Fn(char) -> bool>>);

    impl Faces {
        fn with(mut self, family: &'static str, covers: impl Fn(char) -> bool + 'static) -> Self {
            self.0.insert(family, Box::new(covers));
            self
        }

        /// Every script face of `groups`, each covering its scripts'
        /// characters and the `Common` and `Inherited` ones.
        fn of_groups(groups: &[Group]) -> Self {
            let mut faces = Faces::default();
            for &(_, family, group) in SCRIPT_FACES {
                if !groups.contains(&group) {
                    continue;
                }
                let codes: Vec<[u8; 4]> = SCRIPT_FACES
                    .iter()
                    .filter(|(_, other, _)| *other == family)
                    .map(|(code, _, _)| *code)
                    .collect();
                faces = faces.with(family, move |c| {
                    let own = script(c);
                    matches!(own, Script::Common | Script::Inherited)
                        || codes.contains(&own.iso15924())
                });
            }
            faces
        }
    }

    impl FaceTable for Faces {
        fn covers(&self, family: &str, c: char) -> bool {
            self.0.get(family).is_some_and(|covers| covers(c))
        }
    }

    fn face(text: &str, at: usize, asked: Asked<'_>, faces: &Faces) -> Option<&'static str> {
        let run: Vec<char> = text.chars().collect();
        fallback_face(&run, at, asked, faces)
    }

    /// The first letter or number of each script, by ISO 15924 code, in one
    /// pass over every code point — or, for a script with neither, such as
    /// SignWriting's symbols and marks, its first assigned character.
    fn first_of_each_script() -> HashMap<[u8; 4], char> {
        let mut letters = HashMap::new();
        let mut any = HashMap::new();
        for code in 0..=0x10_FFFFu32 {
            let Some(c) = char::from_u32(code) else {
                continue;
            };
            let own = script(c).iso15924();
            if is_letter_or_number(c) {
                letters.entry(own).or_insert(c);
            }
            if script(c) != Script::Unknown {
                any.entry(own).or_insert(c);
            }
        }
        for (own, c) in any {
            letters.entry(own).or_insert(c);
        }
        letters
    }

    /// **Every script resolves to its group's face**: a letter of each script
    /// the design's three tables give a face resolves to that face, where
    /// the build carries the face's group, and to none where it carries
    /// only another group.
    #[test]
    fn every_script_resolves_to_its_groups_face() {
        let first = first_of_each_script();
        let all = Faces::of_groups(&[Group::Scripts, Group::Limited, Group::Historic]);
        let mut checked = 0;
        for &(code, family, group) in SCRIPT_FACES {
            let c = *first.get(&code).unwrap_or_else(|| {
                panic!(
                    "{}: no letter has the script",
                    String::from_utf8_lossy(&code)
                )
            });
            let run = [c];
            let what = String::from_utf8_lossy(&code).into_owned();
            assert_eq!(
                fallback_face(&run, 0, Asked::default(), &all),
                Some(family),
                "{what}: {c:?}"
            );
            let others: Vec<Group> = [Group::Scripts, Group::Limited, Group::Historic]
                .into_iter()
                .filter(|other| *other != group)
                .collect();
            let without = Faces::of_groups(&others);
            assert_eq!(
                fallback_face(&run, 0, Asked::default(), &without),
                None,
                "{what}: its group is not carried"
            );
            checked += 1;
        }
        assert_eq!(checked, SCRIPT_FACES.len());
        assert_eq!(checked, 157, "the design's three tables");
    }

    /// **`Common` and `Inherited` take their run's script**: the nearest
    /// character before that is neither, else the nearest after, else Latin.
    #[test]
    fn common_and_inherited_take_their_runs_script() {
        let faces = Faces::of_groups(&[Group::Scripts, Group::Limited, Group::Historic]);
        let asked = Asked::default();
        // An Arabic comma, `Common`, after Arabic letters.
        assert_eq!(
            face("\u{0633}\u{0644}\u{060C}", 2, asked, &faces),
            Some("Noto Sans Arabic")
        );
        // A combining fathatan, `Inherited`, on an Arabic letter.
        assert_eq!(
            face("\u{0628}\u{064B}", 1, asked, &faces),
            Some("Noto Sans Arabic")
        );
        // The acute accent on a Cyrillic letter, Noto Sans's.
        assert_eq!(
            face("\u{0430}\u{0301}", 1, asked, &faces),
            Some("Noto Sans")
        );
        // An opening bracket at a run's start takes the script after it.
        assert_eq!(
            face("(\u{10D0}", 0, asked, &faces),
            Some("Noto Sans Georgian")
        );
        // The nearest before wins over the nearest after.
        assert_eq!(
            face("\u{0E01}.\u{0E81}", 1, asked, &faces),
            Some("Noto Sans Thai")
        );
        // A run of nothing but `Common` is Latin's.
        assert_eq!(face("(1)", 1, asked, &faces), Some("Noto Sans"));
        assert_eq!(run_script(&['(', '1', ')'], 1), Script::Latin);
    }

    /// **Emoji, mathematics, music and symbols resolve by class**: an emoji
    /// presentation character to the emoji face, a pictograph to it only
    /// with U+FE0F and to a symbol face otherwise or with U+FE0E, `Math` to
    /// the mathematics face, and the musical, Braille and Mayan numeral
    /// characters to the symbol faces in their order.
    #[test]
    fn emoji_mathematics_music_and_symbols_resolve_by_class() {
        let faces = Faces::default()
            .with(LATIN_FACE, |c| c.is_ascii())
            .with(EMOJI_FACE, is_extended_pictographic)
            .with(MATH_FACE, is_math)
            .with("Noto Sans Symbols", |c| c == '\u{2603}')
            .with("Noto Sans Symbols 2", |c| {
                ('\u{2800}'..='\u{28FF}').contains(&c) || c == '\u{2600}'
            })
            .with("Noto Music", |c| ('\u{1D100}'..='\u{1D1FF}').contains(&c))
            .with("Noto Znamenny Musical Notation", |c| {
                ('\u{1CF00}'..='\u{1CFCF}').contains(&c)
            })
            .with("Noto Sans Mayan Numerals", |c| {
                ('\u{1D2E0}'..='\u{1D2FF}').contains(&c)
            });
        let asked = Asked::default();
        assert_eq!(face("\u{1F600}", 0, asked, &faces), Some(EMOJI_FACE));
        assert_eq!(
            face("\u{1F600}\u{FE0E}", 0, asked, &faces),
            Some(EMOJI_FACE),
            "text presentation asks the symbol faces, the emoji face last"
        );
        assert_eq!(
            face("\u{2600}", 0, asked, &faces),
            Some("Noto Sans Symbols 2")
        );
        assert_eq!(face("\u{2600}\u{FE0F}", 0, asked, &faces), Some(EMOJI_FACE));
        assert_eq!(
            face("\u{2600}\u{FE0E}", 0, asked, &faces),
            Some("Noto Sans Symbols 2")
        );
        assert_eq!(
            face("\u{2603}", 0, asked, &faces),
            Some("Noto Sans Symbols")
        );
        assert_eq!(face("\u{2211}", 0, asked, &faces), Some(MATH_FACE));
        assert_eq!(face("\u{1D11E}", 0, asked, &faces), Some("Noto Music"));
        assert_eq!(
            face("\u{1CF50}", 0, asked, &faces),
            Some("Noto Znamenny Musical Notation")
        );
        assert_eq!(
            face("\u{2800}", 0, asked, &faces),
            Some("Noto Sans Symbols 2")
        );
        assert_eq!(
            face("\u{1D2E0}", 0, asked, &faces),
            Some("Noto Sans Mayan Numerals")
        );
        // A `Common` punctuation no face before covers is the Latin face's.
        assert_eq!(face("!", 0, asked, &faces), Some(LATIN_FACE));
    }

    /// **Han resolves by language and collection**: the language tag's face,
    /// else the collection's, else Han's order; the kana, Hangul and
    /// Bopomofo their own face first whatever the tag; and a face that lacks
    /// the character passed for the next in order.
    #[test]
    fn han_resolves_by_language_and_collection() {
        let all = Faces::default()
            .with(HanFace::Japanese.family(), |_| true)
            .with(HanFace::SimplifiedChinese.family(), |c| c != '\u{4E21}')
            .with(HanFace::TraditionalChinese.family(), |_| true)
            .with(HanFace::Korean.family(), |_| true);
        let tagged = |tag: &'static str| Asked {
            language: Some(tag),
            collection: None,
        };
        let han = "\u{6F22}";
        for (tag, want) in [
            ("ja", HanFace::Japanese),
            ("ja-JP", HanFace::Japanese),
            ("ko", HanFace::Korean),
            ("zh-Hant", HanFace::TraditionalChinese),
            ("zh-TW", HanFace::TraditionalChinese),
            ("zh-HK", HanFace::TraditionalChinese),
            ("zh_MO", HanFace::TraditionalChinese),
            ("ZH-hant-cn", HanFace::TraditionalChinese),
            ("zh-Hans-HK", HanFace::SimplifiedChinese),
            ("zh", HanFace::SimplifiedChinese),
            ("zh-CN", HanFace::SimplifiedChinese),
        ] {
            assert_eq!(
                face(han, 0, tagged(tag), &all),
                Some(want.family()),
                "{tag}"
            );
        }
        for (ordering, want) in [
            ("Japan1", HanFace::Japanese),
            ("GB1", HanFace::SimplifiedChinese),
            ("CNS1", HanFace::TraditionalChinese),
            ("Korea1", HanFace::Korean),
            ("KR", HanFace::Korean),
        ] {
            let asked = Asked {
                language: None,
                collection: Some(("Adobe", ordering)),
            };
            assert_eq!(face(han, 0, asked, &all), Some(want.family()), "{ordering}");
        }
        // The tag before the collection; neither, Han's order.
        let both = Asked {
            language: Some("ko"),
            collection: Some(("Adobe", "Japan1")),
        };
        assert_eq!(face(han, 0, both, &all), Some(HanFace::Korean.family()));
        assert_eq!(
            face(han, 0, tagged("en"), &all),
            Some(HanFace::SimplifiedChinese.family())
        );
        assert_eq!(
            face(han, 0, Asked::default(), &all),
            Some(HanFace::SimplifiedChinese.family())
        );
        // A character the Simplified face lacks goes to the next in order.
        assert_eq!(
            face("\u{4E21}", 0, Asked::default(), &all),
            Some(HanFace::TraditionalChinese.family())
        );
        // The kana, Hangul and Bopomofo their own face first, whatever the
        // tag.
        for (text, want) in [
            ("\u{3042}", HanFace::Japanese),
            ("\u{30A2}", HanFace::Japanese),
            ("\u{D55C}", HanFace::Korean),
            ("\u{3105}", HanFace::TraditionalChinese),
        ] {
            assert_eq!(
                face(text, 0, tagged("zh"), &all),
                Some(want.family()),
                "{text}"
            );
        }
        // CJK punctuation, `Common`, asks its run's region faces.
        assert_eq!(
            face("\u{3042}\u{3001}", 1, Asked::default(), &all),
            Some(HanFace::Japanese.family())
        );
    }

    /// **A `Common` or `Inherited` character no face before covers takes the
    /// Latin face, then the symbol faces**: a combining acute on an Arabic
    /// letter the Arabic face lacks is the Latin face's, and the musical
    /// notations' combining marks — `Common` and `Inherited`, and no symbol,
    /// in a run with no script of its own — are the first symbol face's that
    /// has them: Western notation's combining stem and tremolo Noto Music's,
    /// and a Znamenny combining mark, after its neume or a space, Noto
    /// Znamenny Musical Notation's.
    #[test]
    fn a_mark_no_face_before_covers_takes_the_latin_face_then_the_symbol_faces() {
        let faces = Faces::default()
            .with("Noto Sans Arabic", |c| {
                ('\u{0600}'..='\u{06FF}').contains(&c)
            })
            .with(LATIN_FACE, |c| {
                c.is_ascii() || ('\u{0300}'..='\u{036F}').contains(&c)
            })
            .with("Noto Music", |c| ('\u{1D100}'..='\u{1D1FF}').contains(&c))
            .with("Noto Znamenny Musical Notation", |c| {
                ('\u{1CF00}'..='\u{1CFCF}').contains(&c)
            });
        let asked = Asked::default();
        assert_eq!(face("\u{0628}\u{0301}", 1, asked, &faces), Some(LATIN_FACE));
        for (text, want) in [
            ("\u{1D158}\u{1D165}", "Noto Music"),
            ("\u{1D158}\u{1D167}", "Noto Music"),
            ("\u{1CF50}\u{1CF00}", "Noto Znamenny Musical Notation"),
            (" \u{1CF00}", "Noto Znamenny Musical Notation"),
        ] {
            assert_eq!(face(text, 1, asked, &faces), Some(want), "{text:?}");
        }
        // And none where no face has it.
        assert_eq!(face("\u{1CF50}\u{2E2E}", 1, asked, &faces), None);
    }

    /// **A character no face covers resolves to none**: a script the tables
    /// give no face, a character of a script whose face the build does not
    /// carry, and an unassigned code point.
    #[test]
    fn a_character_no_face_covers_resolves_to_none() {
        let all = Faces::of_groups(&[Group::Scripts, Group::Limited, Group::Historic])
            .with(EMOJI_FACE, is_extended_pictographic)
            .with(MATH_FACE, is_math);
        let asked = Asked::default();
        // Garay, new in Unicode 16.0, which no admitted face covers.
        let garay = (0x10D40..=0x10D8F)
            .filter_map(char::from_u32)
            .find(|c| script(*c) == Script::Garay && is_letter_or_number(*c))
            .expect("a Garay letter");
        assert_eq!(face(&garay.to_string(), 0, asked, &all), None);
        assert_eq!(face("\u{0905}", 0, asked, &Faces::default()), None);
        assert_eq!(face("\u{0378}", 0, asked, &all), None, "unassigned");
        assert_eq!(face("", 0, asked, &all), None, "an empty run");
    }

    /// The collection is read as FT-01's region table reads it.
    #[cfg(feature = "cjk-fonts")]
    #[test]
    fn a_collection_selects_the_face_ft_01_s_region_names() {
        use tinker_pdf_font::bundled::Region;
        for registry in ["Adobe", "adobe", "Acme"] {
            for ordering in [
                "Japan1", "GB1", "CNS1", "Korea1", "KR", "Identity", "Japan2",
            ] {
                let region = Region::of(registry, ordering).map(|region| match region {
                    Region::Japan => HanFace::Japanese,
                    Region::SimplifiedChinese => HanFace::SimplifiedChinese,
                    Region::TraditionalChinese => HanFace::TraditionalChinese,
                    Region::Korea => HanFace::Korean,
                });
                assert_eq!(
                    HanFace::of_collection(registry, ordering),
                    region,
                    "{registry}-{ordering}"
                );
            }
        }
    }
}

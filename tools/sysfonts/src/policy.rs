//! The mapping policy (`docs/design/system-fonts.md`, "The policy"): which
//! one of a host's described faces a font a document does not embed is drawn
//! with, or none.
//!
//! **Pure.** It reads no file, clock or environment — only the [`Query`] and
//! the [`FaceDescription`]s it is handed — so its table
//! (`tests/policy_table.rs`) answers alike on every target `cargo test` runs
//! on.
//!
//! **The order of evidence**, decided once: the first step that yields a
//! face answers, and a step yields only faces that draw the characters the
//! query names, where it names any ([`Query::characters`]). No step yields a
//! face that draws no character at all — a colour emoji face whose glyphs
//! have no outlines, or one whose tables do not read — since it would draw
//! nothing whatever it was asked for, and answering it would keep the page
//! from reporting the font as undrawn.
//!
//! 1. **The family the name names** ([`normalise`]), then the style within
//!    it: the face whose weight and slope are the query's, else the nearest
//!    weight of its slope, else the family's regular face.
//! 2. **A composite font's collection**: the registry collection's default
//!    families for the query's serif flag, in their order, and then any face
//!    whose `OS/2` code-page range names the collection's region.
//! 3. **The script chains**: for each script the query's text covers, that
//!    script's families in their order, and for emoji the emoji chain; then
//!    any face that draws every character the query names, a face that is
//!    not ornamental, script or symbol before one that is. The chains of
//!    the Latin, Greek and Cyrillic alphabets are walked only for a query
//!    that states no style — no serif or fixed-pitch flag and no PANOSE that
//!    classifies: every text face is made for those alphabets, so their
//!    chains are a default order rather than a face made for the script, and
//!    a stated style chooses among the faces that draw the text better, by
//!    likeness.
//! 4. **Likeness**: every face but ornamental, script and symbol ones,
//!    ranked by the PANOSE distance where the query has a PANOSE and
//!    otherwise by `sFamilyClass` against the serif flag; then by fixed
//!    pitch, weight and slope. A PANOSE whose family kind, its first digit,
//!    is 0 or 1 (*any*, *no fit*) classifies nothing, since the other nine
//!    digits mean what the kind says they mean: a query's is ranked as no
//!    PANOSE, and a face's is past every face whose PANOSE classifies it.
//! 5. **None.**
//!
//! A symbolic simple font is answered by step 1 alone, since a text face
//! drawn by a symbol font's codes shows the wrong glyphs. A composite font in
//! one of the registry's five collections — `Adobe-Japan1`, `-GB1`, `-CNS1`,
//! `-Korea1` and `-KR` — is answered only with a face of the collection's
//! region, by step 1 and step 2, since a face for another region draws the
//! wrong forms of a shared character; one in any other collection, or one
//! whose descendant names no collection ([`Query::composite`]), is answered
//! only where the query names its characters, by steps 1, 3 and 4, since its
//! `/ToUnicode` is then the engine's one route to a substitute's glyphs —
//! never the CID as a glyph index (ruling 23, FT-01.3) — and otherwise is
//! declined.
//!
//! A tie between faces goes to the face whose family name, read as
//! [`normalise`] reads one, sorts first, and then to the one first in the
//! slice: the provider hands its faces over ordered by family, path and
//! member, so a tie breaks the same way on every run and every machine.

use tinker_pdf::{CharacterCollection, FaceDescription, FontRequest};

/// What a request for a face says about the font it is to draw, and nothing
/// the provider guesses (`docs/design/system-fonts.md`, "Its inputs").
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Query {
    /// The base font's name as the document gives it; [`normalise`] reads
    /// its family and style off it.
    pub name: String,
    /// The descriptor's bold flag, or the name's.
    pub bold: bool,
    /// The descriptor's italic flag, or the name's.
    pub italic: bool,
    /// The descriptor's serif flag.
    pub serif: bool,
    /// The descriptor's fixed-pitch flag.
    pub fixed_pitch: bool,
    /// The descriptor's symbolic flag.
    pub symbolic: bool,
    /// A composite font's character collection (9.7.3, `/CIDSystemInfo`).
    pub collection: Option<CharacterCollection>,
    /// The descriptor's PANOSE classification, the `OS/2` table's ten
    /// digits.
    pub panose: Option<[u8; 10]>,
    /// The descriptor's family class, as `OS/2`'s `sFamilyClass`.
    pub family_class: Option<u16>,
    /// Whether the font is composite: one whose descendant names no
    /// collection readably is read only through its `/ToUnicode`, as one in
    /// a collection the registry does not hold is.
    pub composite: bool,
    /// The Unicode scripts the font's mapped text covers, by ISO 15924 code
    /// (`Arab`, `Deva`), in the order the script chains are walked.
    pub scripts: Vec<[u8; 4]>,
    /// Whether that text holds emoji.
    pub emoji: bool,
    /// The characters that text names: where there are any, a step yields
    /// only faces that draw every one.
    pub characters: Vec<char>,
}

impl Query {
    /// What a [`FontRequest`] says: its name, its flags, its collection, its
    /// PANOSE and family class, whether it is composite, and the scripts,
    /// emoji and characters of its mapped text.
    #[must_use]
    pub fn of(request: &FontRequest) -> Query {
        Query {
            name: request.base_font.clone(),
            bold: request.bold,
            italic: request.italic,
            serif: request.serif,
            fixed_pitch: request.fixed_pitch,
            symbolic: request.symbolic,
            collection: request.character_collection.clone(),
            panose: request.panose,
            family_class: request.family_class,
            composite: request.composite,
            scripts: request.scripts.clone(),
            emoji: request.emoji,
            characters: request.characters.clone(),
        }
    }

    /// Whether the query states a style the chains of the Latin, Greek and
    /// Cyrillic alphabets do not choose by: a serif or fixed-pitch flag, or
    /// a PANOSE that classifies ([`classifying`]).
    fn states_style(&self) -> bool {
        self.serif || self.fixed_pitch || classifying(self.panose.as_ref()).is_some()
    }
}

/// A requested name read for the family it names and the style it states
/// ([`normalise`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Normalised {
    /// The family, as names are compared: spaces, hyphens and underscores
    /// removed and ASCII case folded, so `TimesNewRoman` is `Times New
    /// Roman`.
    pub family: String,
    /// The weight the name states, 100 to 900, or `None` where it states
    /// none.
    pub weight: Option<u16>,
    /// Whether the name states an italic or oblique (`Some(true)`), an
    /// upright regular (`Some(false)`), or no slope (`None`).
    pub italic: Option<bool>,
}

/// The weights a name's style states, by the word it states them in.
const WEIGHTS: [(&str, u16); 18] = [
    ("thin", 100),
    ("hairline", 100),
    ("extralight", 200),
    ("ultralight", 200),
    ("light", 300),
    ("regular", 400),
    ("normal", 400),
    ("book", 400),
    ("roman", 400),
    ("medium", 500),
    ("semibold", 600),
    ("demibold", 600),
    ("demi", 600),
    ("bold", 700),
    ("extrabold", 800),
    ("ultrabold", 800),
    ("black", 900),
    ("heavy", 900),
];

/// The vendor suffixes a name may carry, longest first.
const VENDOR_SUFFIXES: [&str; 3] = ["PSMT", "MT", "PS"];

/// The weight and slope `word` states, if it is a style: a weight word, a
/// slope word (`Italic`, `Oblique`), or a weight word and then a slope word,
/// in any case. `Regular` and `Roman` state an upright regular; any other
/// weight alone states no slope.
fn style_of(word: &str) -> Option<(Option<u16>, Option<bool>)> {
    let lower = word.to_ascii_lowercase();
    let (rest, sloped) = match ["italic", "oblique"]
        .iter()
        .find_map(|slope| lower.strip_suffix(slope))
    {
        Some(rest) => (rest, true),
        None => (lower.as_str(), false),
    };
    if rest.is_empty() {
        return sloped.then_some((None, Some(true)));
    }
    let weight = WEIGHTS.iter().find(|(name, _)| *name == rest)?.1;
    let italic = if sloped {
        Some(true)
    } else if matches!(rest, "regular" | "roman") {
        Some(false)
    } else {
        None
    };
    Some((Some(weight), italic))
}

/// `part` with a vendor suffix — `PSMT`, `MT` or `PS` — dropped from its end,
/// where something is left before it.
fn without_vendor(part: &str) -> &str {
    VENDOR_SUFFIXES
        .iter()
        .find_map(|suffix| part.strip_suffix(suffix).filter(|rest| !rest.is_empty()))
        .unwrap_or(part)
}

/// A name as names are compared: spaces, hyphens and underscores removed and
/// ASCII case folded.
fn key(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// A requested name read for its family and style
/// (`docs/design/system-fonts.md`, "Name normalisation"):
///
/// 1. A subset prefix, six capital letters and `+` (9.6.4), is dropped.
/// 2. A style after a comma — `,Bold`, `,Italic`, `,BoldItalic`, `,Regular`
///    — sets the style and is dropped, as Windows producers write
///    `Arial,Bold`.
/// 3. A vendor suffix — `MT`, `PS`, `PSMT` — is dropped where it ends the
///    name or the part before a hyphen: `ArialMT`, `Arial-BoldMT`,
///    `TimesNewRomanPSMT`.
/// 4. A style after the last hyphen — `-Bold`, `-Italic`, `-BoldItalic`,
///    `-Oblique`, `-BoldOblique`, `-Roman`, `-Regular`, and the weights
///    `-Thin` to `-Black`, alone or before `Italic` or `Oblique` — sets the
///    style and is dropped. A part after a hyphen that is no style stays in
///    the name.
/// 5. What remains is the family, as names are compared.
#[must_use]
pub fn normalise(name: &str) -> Normalised {
    let mut name = match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => rest,
        _ => name,
    };
    let mut weight = None;
    let mut italic = None;
    if let Some((family, style)) = name.split_once(',') {
        if let Some((stated_weight, stated_italic)) = style_of(style) {
            weight = stated_weight;
            italic = stated_italic;
            name = family;
        }
    }
    let family = match name.rsplit_once('-') {
        Some((before, after)) => {
            let (before, after) = (without_vendor(before), without_vendor(after));
            match style_of(after) {
                Some((stated_weight, stated_italic)) => {
                    weight = weight.or(stated_weight);
                    italic = italic.or(stated_italic);
                    key(before)
                }
                None => key(&format!("{before}-{after}")),
            }
        }
        None => key(without_vendor(name)),
    };
    Normalised {
        family,
        weight,
        italic,
    }
}

/// A region of the registry's CJK collections: what a face drawing the
/// collection's characters has to have been made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    /// `Adobe-Japan1`.
    Japan,
    /// `Adobe-GB1`.
    SimplifiedChinese,
    /// `Adobe-CNS1`.
    TraditionalChinese,
    /// `Adobe-Korea1` and `Adobe-KR`.
    Korea,
}

impl Region {
    /// The region of `collection`, where it is one of the registry's five.
    fn of(collection: &CharacterCollection) -> Option<Region> {
        if collection.registry != "Adobe" {
            return None;
        }
        match collection.ordering.as_str() {
            "Japan1" => Some(Region::Japan),
            "GB1" => Some(Region::SimplifiedChinese),
            "CNS1" => Some(Region::TraditionalChinese),
            "Korea1" | "KR" => Some(Region::Korea),
            _ => None,
        }
    }

    /// `ulCodePageRange1`'s bits that name the region: 17 Japan, 18
    /// Simplified Chinese, 20 Traditional Chinese, 19 and 21 Korea.
    fn code_pages(self) -> u32 {
        match self {
            Region::Japan => 1 << 17,
            Region::SimplifiedChinese => 1 << 18,
            Region::TraditionalChinese => 1 << 20,
            Region::Korea => (1 << 19) | (1 << 21),
        }
    }

    /// The region's default families (`docs/design/system-fonts.md`, "The
    /// CJK defaults"), sans serif or serif, each taken where a machine has
    /// it, in order.
    fn defaults(self, serif: bool) -> &'static [&'static str] {
        match (self, serif) {
            (Region::Japan, false) => &[
                "Noto Sans CJK JP",
                "Source Han Sans",
                "Yu Gothic",
                "Hiragino Sans",
                "Hiragino Kaku Gothic ProN",
                "MS Gothic",
                "IPAexGothic",
                "IPAGothic",
            ],
            (Region::Japan, true) => &[
                "Noto Serif CJK JP",
                "Source Han Serif",
                "Yu Mincho",
                "Hiragino Mincho ProN",
                "MS Mincho",
                "IPAexMincho",
                "IPAMincho",
            ],
            (Region::SimplifiedChinese, false) => &[
                "Noto Sans CJK SC",
                "Source Han Sans SC",
                "Microsoft YaHei",
                "PingFang SC",
                "SimHei",
                "WenQuanYi Zen Hei",
            ],
            (Region::SimplifiedChinese, true) => &[
                "Noto Serif CJK SC",
                "Source Han Serif SC",
                "SimSun",
                "Songti SC",
                "AR PL UMing CN",
            ],
            (Region::TraditionalChinese, false) => &[
                "Noto Sans CJK TC",
                "Source Han Sans TC",
                "Microsoft JhengHei",
                "PingFang TC",
            ],
            (Region::TraditionalChinese, true) => &[
                "Noto Serif CJK TC",
                "Source Han Serif TC",
                "PMingLiU",
                "Songti TC",
                "AR PL UMing TW",
            ],
            (Region::Korea, false) => &[
                "Noto Sans CJK KR",
                "Source Han Sans K",
                "Malgun Gothic",
                "Apple SD Gothic Neo",
                "NanumGothic",
            ],
            (Region::Korea, true) => &[
                "Noto Serif CJK KR",
                "Source Han Serif K",
                "Batang",
                "AppleMyungjo",
                "NanumMyeongjo",
            ],
        }
    }

    /// Whether `face` was made for the region: its code-page range names
    /// the region, or it is of one of the region's default families.
    fn holds(self, face: &FaceDescription) -> bool {
        let pages = face.code_page_ranges.map_or(0, |ranges| ranges[0]);
        pages & self.code_pages() != 0
            || [false, true]
                .iter()
                .flat_map(|&serif| self.defaults(serif))
                .any(|family| is_of(face, &key(family)))
    }
}

/// The script chains (`docs/design/system-fonts.md`, "The script chains"):
/// for each script by its ISO 15924 code, the families that cover it on the
/// systems the provider reads, `Noto Sans` and `Noto Serif` of the script
/// first and then each system's own, in order.
const SCRIPT_CHAINS: &[([u8; 4], &[&str])] = &[
    (
        *b"Latn",
        &[
            "Noto Sans",
            "Noto Serif",
            "Segoe UI",
            "Arial",
            "Helvetica",
            "Liberation Sans",
            "DejaVu Sans",
        ],
    ),
    (
        *b"Grek",
        &[
            "Noto Sans",
            "Noto Serif",
            "Segoe UI",
            "Arial",
            "Helvetica",
            "DejaVu Sans",
        ],
    ),
    (
        *b"Cyrl",
        &[
            "Noto Sans",
            "Noto Serif",
            "Segoe UI",
            "Arial",
            "Helvetica",
            "DejaVu Sans",
        ],
    ),
    (
        *b"Armn",
        &[
            "Noto Sans Armenian",
            "Noto Serif Armenian",
            "Sylfaen",
            "Mshtakan",
            "DejaVu Sans",
        ],
    ),
    (
        *b"Geor",
        &[
            "Noto Sans Georgian",
            "Noto Serif Georgian",
            "Sylfaen",
            "Helvetica",
            "DejaVu Sans",
        ],
    ),
    (
        *b"Hebr",
        &[
            "Noto Sans Hebrew",
            "Noto Serif Hebrew",
            "Segoe UI",
            "Arial Hebrew",
            "DejaVu Sans",
        ],
    ),
    (
        *b"Arab",
        &[
            "Noto Naskh Arabic",
            "Noto Sans Arabic",
            "Segoe UI",
            "Geeza Pro",
        ],
    ),
    (*b"Thaa", &["Noto Sans Thaana", "MV Boli"]),
    (
        *b"Deva",
        &[
            "Noto Sans Devanagari",
            "Noto Serif Devanagari",
            "Nirmala UI",
            "Kohinoor Devanagari",
            "Lohit Devanagari",
        ],
    ),
    (
        *b"Beng",
        &[
            "Noto Sans Bengali",
            "Noto Serif Bengali",
            "Nirmala UI",
            "Kohinoor Bangla",
            "Lohit Bengali",
        ],
    ),
    (
        *b"Guru",
        &[
            "Noto Sans Gurmukhi",
            "Noto Serif Gurmukhi",
            "Nirmala UI",
            "Gurmukhi Sangam MN",
            "Lohit Gurmukhi",
        ],
    ),
    (
        *b"Gujr",
        &[
            "Noto Sans Gujarati",
            "Noto Serif Gujarati",
            "Nirmala UI",
            "Gujarati Sangam MN",
            "Lohit Gujarati",
        ],
    ),
    (
        *b"Orya",
        &[
            "Noto Sans Oriya",
            "Noto Serif Oriya",
            "Nirmala UI",
            "Oriya Sangam MN",
            "Lohit Odia",
        ],
    ),
    (
        *b"Taml",
        &[
            "Noto Sans Tamil",
            "Noto Serif Tamil",
            "Nirmala UI",
            "Tamil Sangam MN",
            "Lohit Tamil",
        ],
    ),
    (
        *b"Telu",
        &[
            "Noto Sans Telugu",
            "Noto Serif Telugu",
            "Nirmala UI",
            "Telugu Sangam MN",
            "Lohit Telugu",
        ],
    ),
    (
        *b"Knda",
        &[
            "Noto Sans Kannada",
            "Noto Serif Kannada",
            "Nirmala UI",
            "Kannada Sangam MN",
            "Lohit Kannada",
        ],
    ),
    (
        *b"Mlym",
        &[
            "Noto Sans Malayalam",
            "Noto Serif Malayalam",
            "Nirmala UI",
            "Malayalam Sangam MN",
            "Lohit Malayalam",
        ],
    ),
    (
        *b"Sinh",
        &[
            "Noto Sans Sinhala",
            "Noto Serif Sinhala",
            "Nirmala UI",
            "Sinhala Sangam MN",
        ],
    ),
    (
        *b"Thai",
        &[
            "Noto Sans Thai",
            "Noto Serif Thai",
            "Leelawadee UI",
            "Thonburi",
            "Garuda",
        ],
    ),
    (
        *b"Laoo",
        &[
            "Noto Sans Lao",
            "Noto Serif Lao",
            "Leelawadee UI",
            "Lao Sangam MN",
            "Phetsarath OT",
        ],
    ),
    (
        *b"Tibt",
        &[
            "Noto Serif Tibetan",
            "Microsoft Himalaya",
            "Kokonor",
            "Jomolhari",
        ],
    ),
    (
        *b"Mymr",
        &[
            "Noto Sans Myanmar",
            "Noto Serif Myanmar",
            "Myanmar Text",
            "Myanmar Sangam MN",
            "Padauk",
        ],
    ),
    (
        *b"Khmr",
        &[
            "Noto Sans Khmer",
            "Noto Serif Khmer",
            "Leelawadee UI",
            "Khmer Sangam MN",
            "Khmer OS",
        ],
    ),
    (
        *b"Ethi",
        &[
            "Noto Sans Ethiopic",
            "Noto Serif Ethiopic",
            "Ebrima",
            "Kefa",
            "Abyssinica SIL",
        ],
    ),
    (
        *b"Cher",
        &["Noto Sans Cherokee", "Gadugi", "Plantagenet Cherokee"],
    ),
    (
        *b"Hang",
        &[
            "Noto Sans CJK KR",
            "Noto Serif CJK KR",
            "Malgun Gothic",
            "Apple SD Gothic Neo",
            "NanumGothic",
        ],
    ),
    (
        *b"Hira",
        &[
            "Noto Sans CJK JP",
            "Noto Serif CJK JP",
            "Yu Gothic",
            "Hiragino Sans",
            "IPAexGothic",
        ],
    ),
    (
        *b"Kana",
        &[
            "Noto Sans CJK JP",
            "Noto Serif CJK JP",
            "Yu Gothic",
            "Hiragino Sans",
            "IPAexGothic",
        ],
    ),
    (
        *b"Hani",
        &[
            "Noto Sans CJK SC",
            "Noto Serif CJK SC",
            "Microsoft YaHei",
            "PingFang SC",
            "WenQuanYi Zen Hei",
        ],
    ),
];

/// The emoji chain: faces that draw emoji as outlines, each taken only
/// where it draws the characters asked, since a colour emoji face with no
/// outlines draws nothing here.
const EMOJI_CHAIN: [&str; 4] = [
    "Noto Emoji",
    "Segoe UI Emoji",
    "Segoe UI Symbol",
    "DejaVu Sans",
];

/// The scripts of the alphabets every text face is made for, whose chains
/// step 3 walks only for a query that states no style
/// ([`Query::states_style`]).
const ALPHABETS: [[u8; 4]; 3] = [*b"Latn", *b"Grek", *b"Cyrl"];

/// The families the script chain of `script` walks, by its ISO 15924 code;
/// none for a script the table does not name.
fn chain(script: [u8; 4]) -> &'static [&'static str] {
    SCRIPT_CHAINS
        .iter()
        .find(|(code, _)| *code == script)
        .map_or(&[], |(_, families)| families)
}

/// The face's family as names are compared: its family name, or its full or
/// PostScript name where it states none. The provider orders its faces by
/// it before their paths.
pub(crate) fn family_key(face: &FaceDescription) -> String {
    key(face
        .family
        .as_deref()
        .or(face.full_name.as_deref())
        .or(face.postscript_name.as_deref())
        .unwrap_or_default())
}

/// Whether `face`'s family, full name or PostScript name is `family`, as
/// names are compared.
fn is_of(face: &FaceDescription, family: &str) -> bool {
    !family.is_empty()
        && [&face.family, &face.full_name, &face.postscript_name]
            .iter()
            .any(|name| name.as_deref().is_some_and(|name| key(name) == family))
}

/// The face's weight and slope: `OS/2`'s `usWeightClass` and italic bit,
/// and where the face states either not, what its subfamily name says, a
/// regular upright where that says nothing.
fn style(face: &FaceDescription) -> (u16, bool) {
    let named = face
        .subfamily
        .as_deref()
        .map(|subfamily| {
            let words = key(subfamily);
            let italic = words.contains("italic") || words.contains("oblique");
            let weight = WEIGHTS
                .iter()
                .filter(|(word, _)| words.contains(word))
                .map(|(word, weight)| (word.len(), *weight))
                .max()
                .map(|(_, weight)| weight);
            (weight, italic)
        })
        .unwrap_or((None, false));
    (
        face.weight_class.or(named.0).unwrap_or(400),
        face.italic.unwrap_or(named.1),
    )
}

/// The `sFamilyClass` classes step 4 passes over: ornamental (9), scripts
/// (10) and symbolic (12), which only a name that names them takes.
fn is_decorative(face: &FaceDescription) -> bool {
    matches!(face.family_class.map(|class| class >> 8), Some(9 | 10 | 12))
}

/// What step 4 ranks a face by, the smaller the nearer: the PANOSE distance
/// where the query has a PANOSE that classifies, `sFamilyClass` against the
/// serif flag otherwise; then a fixed pitch that differs, the weight's
/// distance and a slope that differs.
fn likeness(query: &Query, target: (u16, bool), face: &FaceDescription) -> (u32, u32, u32, u32) {
    let primary = match classifying(query.panose.as_ref()) {
        Some(want) => panose_distance(want, classifying(face.panose.as_ref())),
        None => class_distance(query.serif, face.family_class),
    };
    let (weight, italic) = style(face);
    (
        primary,
        u32::from(face.fixed_pitch.unwrap_or(false) != query.fixed_pitch),
        u32::from(weight.abs_diff(target.0)),
        u32::from(italic != target.1),
    )
}

/// A PANOSE that classifies a face: one whose family kind is a kind, 2 or
/// more. The other nine digits mean what the kind says they mean, so under
/// a kind of 0 (*any*) or 1 (*no fit*) — the zeros of a face that classifies
/// nothing, whose `OS/2` holds the ten bytes all the same — they say nothing.
fn classifying(panose: Option<&[u8; 10]>) -> Option<&[u8; 10]> {
    panose.filter(|digits| digits[0] >= 2)
}

/// The PANOSE distance between the query's digits `want` and a face's
/// `have`: each digit that differs counts one, the family kind, serif
/// style, weight and proportion two, and a digit of 0 or 1 (*any*, *no fit*)
/// differs from none. A face whose PANOSE classifies nothing
/// ([`classifying`]) is past every face whose PANOSE classifies it.
fn panose_distance(want: &[u8; 10], have: Option<&[u8; 10]>) -> u32 {
    let Some(have) = have else {
        return 15;
    };
    want.iter()
        .zip(have)
        .enumerate()
        .map(|(digit, (&a, &b))| {
            if a <= 1 || b <= 1 || a == b {
                0
            } else if digit < 4 {
                2
            } else {
                1
            }
        })
        .sum()
}

/// How far a face's `sFamilyClass` is from the serif flag: classes 1 to 5
/// and 7 are serif and 8 sans serif, so a face of the flag's kind is 0, one
/// of the other kind 2, and one of no such class 1.
fn class_distance(serif: bool, class: Option<u16>) -> u32 {
    match class.map(|class| class >> 8) {
        Some(1..=5 | 7) => {
            if serif {
                0
            } else {
                2
            }
        }
        Some(8) => {
            if serif {
                2
            } else {
                0
            }
        }
        _ => 1,
    }
}

/// The faces in the order a tie between them breaks: by family as names are
/// compared, then by their place in the slice.
fn ordered(faces: &[FaceDescription]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by_cached_key(|&at| (family_key(&faces[at]), at));
    order
}

/// What the steps search: the query, the faces and their tie order, and
/// the weight and slope the query asks for.
struct Search<'a> {
    query: &'a Query,
    faces: &'a [FaceDescription],
    order: Vec<usize>,
    target: (u16, bool),
}

impl Search<'_> {
    /// Whether `face` draws a character, and every character the query
    /// names.
    fn draws(&self, face: &FaceDescription) -> bool {
        !face.drawn.is_empty() && self.query.characters.iter().all(|&c| face.draws(c))
    }

    /// The faces, in tie order, of which `keep` holds and which draw the
    /// query's characters.
    fn candidates(&self, keep: impl Fn(&FaceDescription) -> bool) -> Vec<usize> {
        self.order
            .iter()
            .copied()
            .filter(|&at| keep(&self.faces[at]) && self.draws(&self.faces[at]))
            .collect()
    }

    /// Of one family's faces, the one whose weight and slope are the
    /// query's, else the nearest weight of its slope, else the family's
    /// regular face: the upright nearest 400, or, where every face slopes,
    /// the nearest 400 of them. A tie goes to the face first in order.
    fn styled(&self, family: &[usize]) -> Option<usize> {
        let (weight, italic) = self.target;
        let nearest = |slope: Option<bool>, to: u16| {
            family
                .iter()
                .copied()
                .filter(|&at| slope.is_none_or(|slope| style(&self.faces[at]).1 == slope))
                .min_by_key(|&at| style(&self.faces[at]).0.abs_diff(to))
        };
        family
            .iter()
            .copied()
            .find(|&at| style(&self.faces[at]) == (weight, italic))
            .or_else(|| nearest(Some(italic), weight))
            .or_else(|| nearest(Some(false), 400))
            .or_else(|| nearest(None, 400))
    }

    /// The face of the family named `family` ([`key`]) that step 1 takes, of
    /// those `keep` holds.
    fn family(&self, family: &str, keep: impl Fn(&FaceDescription) -> bool) -> Option<usize> {
        let faces = self.candidates(|face| keep(face) && is_of(face, family));
        self.styled(&faces)
    }

    /// The face of each family `families` names, in their order, that step 1
    /// would take: the first family a face of which `keep` holds answers.
    fn first_family(
        &self,
        families: &[&str],
        keep: impl Fn(&FaceDescription) -> bool,
    ) -> Option<usize> {
        families
            .iter()
            .find_map(|family| self.family(&key(family), &keep))
    }

    /// The face nearest the query by [`likeness`], of those `keep` holds.
    fn likest(&self, keep: impl Fn(&FaceDescription) -> bool) -> Option<usize> {
        self.candidates(keep)
            .into_iter()
            .min_by_key(|&at| likeness(self.query, self.target, &self.faces[at]))
    }

    /// Step 3: each script's chain — an alphabet's only for a query that
    /// states no style — then the emoji chain, then any face that draws
    /// every character the query names, one that is not ornamental, script
    /// or symbol first.
    fn chains(&self) -> Option<usize> {
        let styled = self.query.states_style();
        self.query
            .scripts
            .iter()
            .filter(|script| !(styled && ALPHABETS.contains(script)))
            .find_map(|&script| self.first_family(chain(script), |_| true))
            .or_else(|| {
                self.query
                    .emoji
                    .then(|| self.first_family(&EMOJI_CHAIN, |_| true))
                    .flatten()
            })
            .or_else(|| {
                (!self.query.characters.is_empty())
                    .then(|| {
                        self.likest(|face| !is_decorative(face))
                            .or_else(|| self.likest(|_| true))
                    })
                    .flatten()
            })
    }
}

/// The face of `faces` the query is drawn with — an index into `faces` — or
/// `None` for a query no step answers, which leaves the page reporting the
/// font as it would with no provider (`docs/design/system-fonts.md`, "The
/// order of evidence"; the module's documentation).
#[must_use]
pub fn resolve(query: &Query, faces: &[FaceDescription]) -> Option<usize> {
    let name = normalise(&query.name);
    let target = (
        name.weight.unwrap_or(if query.bold { 700 } else { 400 }),
        name.italic.unwrap_or(query.italic),
    );
    let search = Search {
        query,
        faces,
        order: ordered(faces),
        target,
    };
    let named = |keep: &dyn Fn(&FaceDescription) -> bool| search.family(&name.family, keep);
    match query.collection.as_ref().and_then(Region::of) {
        // A registry collection: a face of its region, by step 1, then its
        // defaults for the serif flag, then its code pages.
        Some(region) => named(&|face| region.holds(face))
            .or_else(|| search.first_family(region.defaults(query.serif), |_| true))
            .or_else(|| search.likest(|face| region.holds(face))),
        // Any other collection, or a composite font that names none: only
        // where the text names its characters, which its `/ToUnicode`
        // reaches.
        None if (query.collection.is_some() || query.composite) && query.characters.is_empty() => {
            None
        }
        None if query.symbolic && query.collection.is_none() && !query.composite => {
            named(&|_| true)
        }
        None => named(&|_| true)
            .or_else(|| search.chains())
            .or_else(|| search.likest(|face| !is_decorative(face))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A name is read for its family and its style** by the five rules:
    /// a subset prefix of six capitals, a comma's style, a vendor suffix at
    /// the end or before a hyphen, a hyphen's style — a weight, a slope, or
    /// a weight then a slope — and what remains, as names are compared. A
    /// part after a hyphen that is no style, and a prefix that is not six
    /// capitals, stay in the name.
    #[test]
    fn a_name_is_read_for_its_family_and_its_style() {
        for (name, family, weight, italic) in [
            ("ABCDEF+Arial-BoldMT", "arial", Some(700), None),
            ("ABCDE+Arial", "abcde+arial", None, None),
            ("Arial,BoldItalic", "arial", Some(700), Some(true)),
            ("Arial,Regular", "arial", Some(400), Some(false)),
            ("Arial,Wide", "arial,wide", None, None),
            ("ArialMT", "arial", None, None),
            ("TimesNewRomanPSMT", "timesnewroman", None, None),
            (
                "TimesNewRomanPS-BoldItalicMT",
                "timesnewroman",
                Some(700),
                Some(true),
            ),
            ("Helvetica-Oblique", "helvetica", None, Some(true)),
            ("Helvetica-BoldOblique", "helvetica", Some(700), Some(true)),
            ("Times-Roman", "times", Some(400), Some(false)),
            ("Arial-Black", "arial", Some(900), None),
            ("Garamond-LightItalic", "garamond", Some(300), Some(true)),
            ("Futura-ExtraBold", "futura", Some(800), None),
            ("Gill_Sans-Thin", "gillsans", Some(100), None),
            ("MS-Mincho", "msmincho", None, None),
            ("Source Han Sans", "sourcehansans", None, None),
            ("MT", "mt", None, None),
            ("", "", None, None),
        ] {
            assert_eq!(
                normalise(name),
                Normalised {
                    family: family.to_string(),
                    weight,
                    italic,
                },
                "{name}"
            );
        }
    }
}

//! **The producing path draws in the fallback faces** (ROADMAP FT-02.5,
//! `docs/design/fallback-faces.md`, "The page-per-script proof, and what "no
//! `.notdef`" is measured by").
//!
//! A character no face of a book's own and no Liberation stand-in covers is
//! drawn in the face the fallback lookup gives it and its element's language,
//! embedded as a composite font and measured in it. For every script the
//! design's three tables give a face, for FT-01's scripts where the build
//! carries their faces, and for each class group, a Markdown page is generated
//! and opened with `Document::open_markdown`: the first 64 of the script's
//! letters — `General_Category` `L`, in code point order — that its face covers
//! (of its characters, for SignWriting, which has no letter), or the first 64
//! of the class's characters its group's faces cover, each past
//! `WinAnsiEncoding`, which the producing path draws in the standard 14 before
//! it asks any other face, and in a `bundled-fonts` build past what the
//! Liberation stand-in for Times covers, which it draws the page's text in
//! before it asks the lookup. "No `.notdef`" is three facts of that document:
//! no font it embeds is shown glyph 0, read from each page's text-showing
//! operators through the font's encoding; `Fonts::uncovered` counts no
//! character (`ArchiveWarning::UncoveredCharacters`); and each page renders
//! reporting nothing.
//!
//! The faces are FT-02.4's, so the pages need the seven groups
//! (`--features fallback-fonts`), and FT-01's scripts' pages FT-01's faces
//! too (`--features fallback-fonts,cjk-fonts`).
//! [`han_is_drawn_in_the_face_its_language_selects`] needs FT-01's faces
//! alone, and runs in any build carrying them, `bundled-fonts` among them.

#![cfg(any(
    feature = "cjk-fonts",
    all(
        feature = "fallback-scripts",
        feature = "fallback-scripts-limited",
        feature = "fallback-scripts-historic",
        feature = "fallback-emoji",
        feature = "fallback-math",
        feature = "fallback-music",
        feature = "fallback-symbols",
    ),
))]

mod written_support;

use std::collections::BTreeMap;

use tinker_pdf::{ArchiveWarning, Document, RenderOptions};
use tinker_pdf_content::{Token, Tokenizer};
use tinker_pdf_cos::{CosDocument, Dict, ObjRef};
use tinker_pdf_font::{Cff, Sfnt};

/// `CFF `, as a big-endian table tag.
const CFF_TABLE: u32 = u32::from_be_bytes(*b"CFF ");

// ---- what "no `.notdef`" is measured by ----------------------------------------

/// How one embedded composite font turns a shown code into a glyph.
enum Glyphs {
    /// A TrueType descendant: the code is the CID, `/CIDToGIDMap` the glyph,
    /// and the program holds `count` glyphs.
    TrueType {
        /// `/CIDToGIDMap`'s stream, two bytes a CID, or `None` for
        /// `/Identity`.
        map: Option<Vec<u8>>,
        count: u16,
    },
    /// A CFF descendant: the code is the CID, and the program's charset
    /// gives its glyph — or, in a CFF that is not CID-keyed, the code is the
    /// glyph.
    Cff(Vec<u8>),
}

impl Glyphs {
    /// The glyph `code` shows, where the font has one: `None` for a code the
    /// program has no glyph for, which a reader draws as `.notdef`.
    fn of(&self, code: u16) -> Option<u16> {
        match self {
            Glyphs::TrueType { map, count } => {
                let glyph = match map {
                    None => code,
                    Some(map) => {
                        let at = usize::from(code) * 2;
                        u16::from_be_bytes([*map.get(at)?, *map.get(at + 1)?])
                    }
                };
                (glyph < *count).then_some(glyph)
            }
            Glyphs::Cff(program) => {
                let cff = Cff::parse(program)?;
                if cff.is_cid() {
                    cff.gid_for_cid(u32::from(code))
                } else {
                    (usize::from(code) < cff.glyph_count()).then_some(code)
                }
            }
        }
    }
}

/// The embedded composite font `font` is, by its `/DescendantFonts` and its
/// descriptor's program; `None` for a font that embeds no program. A simple
/// font that embeds one is outside what the producing path writes, and
/// fails the test rather than pass it unread.
fn embedded(cos: &CosDocument, name: &str, font: &Dict) -> Option<Glyphs> {
    let key = |text: &[u8]| cos.intern(text);
    let subtype = font
        .get_name(key(b"Subtype"))
        .and_then(|value| cos.name_bytes(value));
    let composite = subtype.as_deref() == Some(b"Type0".as_slice());
    let descendant = if composite {
        let descendants = cos.resolve_key(font, key(b"DescendantFonts"));
        let first = descendants
            .as_array()
            .and_then(|list| list.first())
            .unwrap_or_else(|| panic!("{name}: a composite font with no descendant"));
        cos.resolve(first)
    } else {
        std::sync::Arc::new(tinker_pdf_cos::Object::Dict(font.clone()))
    };
    let descendant = descendant
        .as_dict()
        .unwrap_or_else(|| panic!("{name}: a descendant that is no dictionary"));
    let descriptor = cos.resolve_key(descendant, key(b"FontDescriptor"));
    let descriptor = descriptor.as_dict()?;
    let file = |which: &[u8]| -> Option<(ObjRef, Vec<u8>)> {
        let file = descriptor.get_ref(key(which))?;
        Some((file, cos.stream_decoded(file).expect("the program decodes")))
    };
    let (two, three) = (file(b"FontFile2"), file(b"FontFile3"));
    if two.is_none() && three.is_none() && file(b"FontFile").is_none() {
        return None;
    }
    assert!(
        composite,
        "{name}: an embedded simple font, which the producing path does not write"
    );
    let encoding = font
        .get_name(key(b"Encoding"))
        .and_then(|value| cos.name_bytes(value));
    assert_eq!(
        encoding.as_deref(),
        Some(b"Identity-H".as_slice()),
        "{name}: a composite font not under /Identity-H"
    );
    if let Some((_, program)) = two {
        let count = Sfnt::parse(&program)
            .and_then(|face| face.glyph_count())
            .unwrap_or_else(|| panic!("{name}: a TrueType program that does not read"));
        let map = cos.resolve_key(descendant, key(b"CIDToGIDMap"));
        let map = match descendant.get_ref(key(b"CIDToGIDMap")) {
            Some(stream) => Some(cos.stream_decoded(stream).expect("the map decodes")),
            None => {
                let identity = map
                    .as_name()
                    .and_then(|value| cos.name_bytes(value))
                    .is_none_or(|value| &*value == b"Identity");
                assert!(identity, "{name}: a /CIDToGIDMap that is neither");
                None
            }
        };
        return Some(Glyphs::TrueType { map, count });
    }
    let (_, program) = three.unwrap_or_else(|| panic!("{name}: a Type 1 descendant"));
    let cff = match Sfnt::parse(&program) {
        Some(face) => face
            .table(CFF_TABLE)
            .unwrap_or_else(|| panic!("{name}: an OpenType program with no CFF"))
            .to_vec(),
        None => program,
    };
    Some(Glyphs::Cff(cff))
}

/// Every embedded font a page's resources name, by its resource name.
fn page_fonts(cos: &CosDocument, page: &tinker_pdf_cos::pages::Page) -> BTreeMap<Vec<u8>, Glyphs> {
    let mut out = BTreeMap::new();
    let Some(resources) = page.resources.as_ref() else {
        return out;
    };
    let fonts = cos.resolve_key(resources, cos.intern(b"Font"));
    let Some(fonts) = fonts.as_dict() else {
        return out;
    };
    for (name, font) in fonts.iter() {
        let name = cos
            .name_bytes(*name)
            .map(|bytes| bytes.to_vec())
            .unwrap_or_default();
        let font = cos.resolve(font);
        let Some(font) = font.as_dict() else {
            continue;
        };
        if let Some(glyphs) = embedded(cos, &String::from_utf8_lossy(&name), font) {
            out.insert(name, glyphs);
        }
    }
    out
}

/// What the document's pages show in the fonts they embed: how many codes,
/// and each place a code shows glyph 0 — the page, the font's resource name
/// and the code.
fn shown_in_embedded_fonts(doc: &Document) -> (usize, Vec<(u32, String, u16)>) {
    let cos = doc.cos();
    let mut shown = 0usize;
    let mut notdefs = Vec::new();
    for page in tinker_pdf_cos::pages::collect(cos) {
        let fonts = page_fonts(cos, &page);
        let content = tinker_pdf_cos::pages::content_bytes(cos, &page);
        let mut tokens = Tokenizer::new(&content);
        let mut operands: Vec<Token> = Vec::new();
        let mut font: Option<Vec<u8>> = None;
        while let Some(token) = tokens.next_token() {
            let Token::Operator(operator) = token else {
                operands.push(token);
                continue;
            };
            match operator.as_slice() {
                b"Tf" => {
                    font = operands.iter().find_map(|operand| match operand {
                        Token::Name(name) => Some(name.clone()),
                        _ => None,
                    });
                }
                b"Tj" | b"TJ" | b"'" | b"\"" => {
                    if let Some(glyphs) = font.as_ref().and_then(|font| fonts.get(font)) {
                        for operand in &operands {
                            let Token::String(bytes) = operand else {
                                continue;
                            };
                            for pair in bytes.chunks(2) {
                                let code = u16::from_be_bytes([
                                    pair[0],
                                    pair.get(1).copied().unwrap_or(0),
                                ]);
                                shown += 1;
                                if glyphs.of(code).is_none_or(|glyph| glyph == 0) {
                                    notdefs.push((
                                        page.index,
                                        String::from_utf8_lossy(font.as_deref().unwrap_or(b""))
                                            .into_owned(),
                                        code,
                                    ));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            operands.clear();
        }
    }
    (shown, notdefs)
}

/// The names the document's fonts are written under, subset tags removed.
fn font_names(doc: &Document) -> Vec<String> {
    doc.fonts().into_iter().map(|font| font.name).collect()
}

/// **Han is drawn in the face its language selects**: an HTML document's
/// `lang`, inherited or its own, chooses among FT-01's four region faces by
/// the design's rule — `ja` the Japanese, `ko` the Korean, `zh` with `Hant`
/// or a `TW`, `HK` or `MO` region the Traditional Chinese, any other `zh`
/// the Simplified — and a language that chooses none, or none at all, takes
/// the first in the census's order, the Simplified Chinese; the kana take
/// the Japanese face whatever the tag. Each document embeds that one face
/// and no other, and draws no `.notdef`.
#[cfg(all(feature = "cjk-fonts", feature = "html"))]
#[test]
fn han_is_drawn_in_the_face_its_language_selects() {
    use tinker_pdf::{DocumentBuilder, FromHtml, PageBox};

    let document = |html_lang: &str, body: &str| {
        format!(
            concat!(
                r#"<?xml version="1.0" encoding="utf-8"?>"#,
                r#"<html xmlns="http://www.w3.org/1999/xhtml"{}><head>"#,
                r#"<title>t</title></head><body>{}</body></html>"#
            ),
            html_lang, body
        )
    };
    let han = "\u{6F22}\u{5B57}\u{9AA8}\u{76F4}";
    let cases: Vec<(String, &str)> = vec![
        (
            document("", &format!(r#"<p lang="ja">{han}</p>"#)),
            "SourceHanSansJP",
        ),
        (
            document(r#" lang="ja""#, &format!("<p>{han}</p>")),
            "SourceHanSansJP",
        ),
        (
            document("", &format!(r#"<div xml:lang="ja"><p>{han}</p></div>"#)),
            "SourceHanSansJP",
        ),
        (
            document("", &format!(r#"<p lang="ko">{han}</p>"#)),
            "SourceHanSansKR",
        ),
        (
            document("", &format!(r#"<p lang="zh-Hant">{han}</p>"#)),
            "SourceHanSansTW",
        ),
        (
            document("", &format!(r#"<p lang="zh-TW">{han}</p>"#)),
            "SourceHanSansTW",
        ),
        (
            document("", &format!(r#"<p lang="zh-HK">{han}</p>"#)),
            "SourceHanSansTW",
        ),
        (
            document("", &format!(r#"<p lang="zh-CN">{han}</p>"#)),
            "SourceHanSansCN",
        ),
        (
            document("", &format!(r#"<p lang="zh-Hans-HK">{han}</p>"#)),
            "SourceHanSansCN",
        ),
        (
            document("", &format!(r#"<p lang="en">{han}</p>"#)),
            "SourceHanSansCN",
        ),
        (document("", &format!("<p>{han}</p>")), "SourceHanSansCN"),
        (
            document("", "<p lang=\"zh\">\u{3072}\u{3089}\u{304C}\u{306A}</p>"),
            "SourceHanSansJP",
        ),
    ];
    let mut failed = Vec::new();
    for (markup, wanted) in &cases {
        let (builder, report) =
            DocumentBuilder::from_html(markup.as_str(), "", PageBox::new(300.0, 300.0))
                .expect("the markup lays out");
        let counted: Vec<&ArchiveWarning> = report
            .warnings()
            .iter()
            .filter(|warning| {
                matches!(
                    warning,
                    ArchiveWarning::UncoveredCharacters { .. }
                        | ArchiveWarning::UnrepresentedCharacters { .. }
                )
            })
            .collect();
        if !counted.is_empty() {
            failed.push(format!("{markup}: {counted:?}"));
        }
        let doc = written_support::authored(
            "han is drawn in the face its language selects",
            builder.finish(),
        );
        let drawn: Vec<String> = font_names(&doc)
            .into_iter()
            .filter(|name| name.starts_with("SourceHanSans"))
            .collect();
        if drawn != [*wanted] {
            failed.push(format!("{markup}: drawn in {drawn:?}, not {wanted}"));
        }
        let (shown, zero) = shown_in_embedded_fonts(&doc);
        if shown == 0 || !zero.is_empty() {
            failed.push(format!("{markup}: glyph 0 shown {zero:?} of {shown}"));
        }
        let bitmap = doc
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        if !bitmap.warnings.is_empty() {
            failed.push(format!("{markup}: renders {:?}", bitmap.warnings));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The pages: what they are made from, and the tests that open them.
#[cfg(all(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
))]
mod every_script {
    use std::path::Path;

    use tinker_pdf::OpenOptions;
    use tinker_pdf_shape::unicode::{script, Script};

    use super::*;

    /// How many characters a page holds.
    const PER_PAGE: usize = 64;

    // ---- the data the pages are made from ------------------------------------------

    /// One of the unicode crate's vendored UCD files.
    fn ucd(file: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tinker-pdf-unicode/data/ucd")
            .join(file);
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    /// The code points a UCD property file gives any of `values`, ascending:
    /// each line `XXXX` or `XXXX..YYYY`, `;`, the value, the rest a comment.
    fn points_of(text: &str, values: &[&str]) -> Vec<u32> {
        let mut out = Vec::new();
        for line in text.lines() {
            let data = line.split('#').next().unwrap_or("");
            let mut fields = data.split(';');
            let (Some(points), Some(found)) = (fields.next(), fields.next()) else {
                continue;
            };
            if !values.contains(&found.trim()) {
                continue;
            }
            let points = points.trim();
            let (first, last) = points.split_once("..").unwrap_or((points, points));
            if let (Ok(first), Ok(last)) = (
                u32::from_str_radix(first.trim(), 16),
                u32::from_str_radix(last.trim(), 16),
            ) {
                out.extend(first..=last);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The characters of `points` that `Scripts.txt` assigns a script, in order.
    fn assigned(points: Vec<u32>) -> Vec<char> {
        points
            .into_iter()
            .filter_map(char::from_u32)
            .filter(|c| script(*c) != Script::Unknown)
            .collect()
    }

    /// Every letter, `General_Category` `L`, in code point order.
    fn letters() -> Vec<char> {
        assigned(points_of(
            &ucd("DerivedGeneralCategory.txt"),
            &["Lu", "Ll", "Lt", "Lm", "Lo"],
        ))
    }

    /// The design's three tables of scripts: each script's ISO 15924 code and
    /// the face the table gives it, and whether the reading path draws it.
    fn script_faces() -> Vec<([u8; 4], String, bool)> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/fallback-faces.md");
        let design = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut out = Vec::new();
        for line in design.lines() {
            let cells: Vec<&str> = line
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            let [face, scripts, side] = cells.as_slice() else {
                continue;
            };
            let drawn = match *side {
                "drawn" => true,
                "reported" => false,
                _ => continue,
            };
            for code in scripts.split('`').skip(1).step_by(2) {
                let code: [u8; 4] = code
                    .as_bytes()
                    .try_into()
                    .unwrap_or_else(|_| panic!("{code:?} is no ISO 15924 code"));
                out.push((code, (*face).to_string(), drawn));
            }
        }
        assert_eq!(out.len(), 157, "the design's three tables of scripts");
        out
    }

    /// The program of a face the build carries, by the family the lookup names.
    fn program(family: &str) -> std::sync::Arc<Vec<u8>> {
        tinker_pdf_font::bundled::fallback_face(family)
            .unwrap_or_else(|| panic!("the build carries {family}"))
    }

    /// Whether `face`'s `cmap` maps `c` to a glyph other than glyph 0, and the
    /// standard 14's `WinAnsiEncoding`, which the producing path draws in a
    /// standard face before any other, has no code for it, nor the Liberation
    /// stand-in a page's text is set in ([`stand_in_covers`]): a character the
    /// producing path draws in a face the build carries.
    fn drawn_by(face: &Sfnt<'_>, c: char) -> bool {
        tinker_pdf::epub::paint::winansi_code(c).is_none()
            && !stand_in_covers(c)
            && face.glyph_for_char(c).is_some_and(|glyph| glyph != 0)
    }

    /// Whether the Liberation stand-in for Times, which a Markdown page's
    /// text is set in, maps `c` to a glyph other than glyph 0: in a
    /// `bundled-fonts` build the producing path draws such a character in the
    /// stand-in before it asks the lookup (`docs/design/fallback-faces.md`,
    /// "The two paths"). A build without the stand-ins has none to cover it.
    fn stand_in_covers(c: char) -> bool {
        #[cfg(feature = "bundled-fonts")]
        {
            use tinker_pdf_font::bundled::{face, Family};
            Sfnt::parse(face(Family::Serif, false, false))
                .and_then(|serif| serif.glyph_for_char(c))
                .is_some_and(|glyph| glyph != 0)
        }
        #[cfg(not(feature = "bundled-fonts"))]
        {
            let _ = c;
            false
        }
    }

    /// The names `UnicodeData.txt` begins the four musical blocks' characters
    /// with, as the design's census reads them.
    const MUSIC_NAMES: [&str; 5] = [
        "MUSICAL SYMBOL ",
        "BYZANTINE MUSICAL SYMBOL ",
        "GREEK VOCAL NOTATION SYMBOL",
        "GREEK INSTRUMENTAL NOTATION SYMBOL",
        "ZNAMENNY ",
    ];

    /// Each class group's feature and its class's characters, in code point
    /// order: emoji presentation, `Math`, the four musical blocks by name, and
    /// `So`, `Sm` and `Common`'s `No`.
    fn classes() -> Vec<(&'static str, Vec<char>)> {
        let categories = ucd("DerivedGeneralCategory.txt");
        let music: Vec<u32> = ucd("UnicodeData.txt")
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(';');
                let point = u32::from_str_radix(fields.next()?, 16).ok()?;
                let name = fields.next()?;
                MUSIC_NAMES
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
                    .then_some(point)
            })
            .collect();
        let mut symbols = points_of(&categories, &["So", "Sm"]);
        symbols.extend(
            points_of(&categories, &["No"]).into_iter().filter(|point| {
                char::from_u32(*point).is_some_and(|c| script(c) == Script::Common)
            }),
        );
        symbols.sort_unstable();
        symbols.dedup();
        vec![
            (
                "fallback-emoji",
                assigned(points_of(&ucd("emoji-data.txt"), &["Emoji_Presentation"])),
            ),
            (
                "fallback-math",
                assigned(points_of(&ucd("DerivedCoreProperties.txt"), &["Math"])),
            ),
            ("fallback-music", assigned(music)),
            ("fallback-symbols", assigned(symbols)),
        ]
    }

    /// A Markdown page of `characters`, a space apart, every ASCII punctuation
    /// mark escaped so that it is text and not syntax.
    fn markdown(characters: &[char]) -> String {
        let mut out = String::new();
        for (at, c) in characters.iter().enumerate() {
            if at > 0 {
                out.push(' ');
            }
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(*c);
        }
        out.push('\n');
        out
    }

    /// A family as the producing path writes it into a `/BaseFont`: its letters,
    /// digits and hyphens.
    fn base_font(family: &str) -> String {
        family
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect()
    }

    /// The characters the producing path counted as drawn in a face that has no
    /// glyph for them, and those it could give no code at all.
    fn uncounted(doc: &Document) -> (usize, usize) {
        let warnings = doc.archive().expect("a synthesised document").warnings();
        let sum = |wanted: fn(&ArchiveWarning) -> Option<usize>| -> usize {
            warnings.iter().filter_map(wanted).sum()
        };
        (
            sum(|warning| match warning {
                ArchiveWarning::UncoveredCharacters { characters } => Some(*characters),
                _ => None,
            }),
            sum(|warning| match warning {
                ArchiveWarning::UnrepresentedCharacters { characters } => Some(*characters),
                _ => None,
            }),
        )
    }

    /// Holds `doc`, `what`'s page, to "no `.notdef`": no glyph 0 shown in a font
    /// it embeds, nothing counted uncovered or unrepresented, and every page
    /// rendering with no warning. Returns what failed, or nothing.
    fn notdefs(what: &str, doc: &Document) -> Vec<String> {
        let mut failed = Vec::new();
        let (shown, zero) = shown_in_embedded_fonts(doc);
        if shown == 0 {
            failed.push(format!("{what}: no code shown in a font it embeds"));
        }
        if !zero.is_empty() {
            failed.push(format!(
                "{what}: glyph 0 shown {} times of {shown}: {zero:?}",
                zero.len()
            ));
        }
        let (uncovered, unrepresented) = uncounted(doc);
        if uncovered + unrepresented > 0 {
            failed.push(format!(
                "{what}: {uncovered} characters uncovered, {unrepresented} unrepresented"
            ));
        }
        for at in 0..doc.page_count() {
            let bitmap = doc
                .page(at)
                .expect("a page")
                .render(&RenderOptions::default());
            if !bitmap.warnings.is_empty() {
                failed.push(format!("{what}: page {at} renders {:?}", bitmap.warnings));
            }
        }
        failed
    }

    /// **The measure finds glyph 0 where a page shows it**: a page that shows
    /// an embedded face's glyph 0 beside one of its letters, through the code
    /// the writer gives each, is read as showing two codes, one of them glyph 0.
    #[test]
    fn the_measure_finds_glyph_0_where_a_page_shows_it() {
        use tinker_pdf::DocumentBuilder;
        use tinker_pdf_cos::build::{Glyph, PlacedGlyph};

        let bytes = program("Noto Sans");
        let face = Sfnt::parse(&bytes).expect("the face reads");
        let letter = face
            .glyph_for_char('\u{100}')
            .expect("Noto Sans has A-macron");
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"F1", b"NotoSans", &bytes));
        let glyphs = [
            PlacedGlyph {
                glyph: Glyph { id: 0, text: "" },
                x: 0.0,
                rise: 0.0,
            },
            PlacedGlyph {
                glyph: Glyph {
                    id: letter,
                    text: "\u{100}",
                },
                x: 12.0,
                rise: 0.0,
            },
        ];
        let mut shown = Vec::new();
        assert!(builder.glyph_run(
            &mut shown,
            b"F1",
            12.0,
            [1.0, 0.0, 0.0, 1.0, 50.0, 50.0],
            &glyphs
        ));
        builder.add_page(200.0, 200.0, |page| page.raw(&shown));
        let doc = written_support::authored(
            "the measure finds glyph 0 where a page shows it",
            builder.finish(),
        );
        let (codes, zero) = shown_in_embedded_fonts(&doc);
        assert_eq!(codes, 2, "two codes shown");
        assert_eq!(zero.len(), 1, "one of them glyph 0: {zero:?}");
    }

    /// A page of `characters`, opened as Markdown.
    fn opened(characters: &[char]) -> Document {
        Document::open_markdown(markdown(characters).into_bytes(), &OpenOptions::default())
            .expect("the page opens")
    }

    /// **A page per script, and per class group, draws no `.notdef` and reports
    /// nothing**: each script the design's tables give a face, each of FT-01's
    /// scripts where the build carries its faces, and each class group, as the
    /// module says — and each page embeds the face its characters were chosen
    /// for.
    #[test]
    fn a_page_per_script_draws_no_notdef_and_reports_nothing() {
        let letters = letters();
        let everything = assigned((0..=0x10_FFFF).collect());
        // The first of a script's letters its face covers — or, for a script
        // with no letter, SignWriting's symbols and marks, of its characters.
        let first_of = |code: [u8; 4], face: &Sfnt<'_>| -> Vec<char> {
            let of = |from: &[char]| -> Vec<char> {
                from.iter()
                    .copied()
                    .filter(|c| script(*c).iso15924() == code && drawn_by(face, *c))
                    .take(PER_PAGE)
                    .collect()
            };
            let chosen = of(&letters);
            if chosen.is_empty() {
                of(&everything)
            } else {
                chosen
            }
        };
        let mut pages: Vec<(String, Vec<String>, Vec<char>)> = Vec::new();
        for (code, family, _) in script_faces() {
            let bytes = program(&family);
            let face = Sfnt::parse(&bytes).expect("the face reads");
            let chosen = first_of(code, &face);
            let what = format!("script {}", String::from_utf8_lossy(&code));
            assert!(
                !chosen.is_empty(),
                "{what}: its face covers no letter of it"
            );
            pages.push((what, vec![base_font(&family)], chosen));
        }
        #[cfg(feature = "cjk-fonts")]
        {
            use tinker_pdf_font::bundled::{cjk_face, Region};
            // With no language, as a Markdown page asks: the kana the Japanese
            // face, Hangul the Korean, Bopomofo the Traditional Chinese, and Han
            // the first in the census's order, the Simplified Chinese.
            for (code, region, family) in [
                (*b"Hira", Region::Japan, "Source Han Sans JP"),
                (*b"Kana", Region::Japan, "Source Han Sans JP"),
                (*b"Hang", Region::Korea, "Source Han Sans KR"),
                (*b"Bopo", Region::TraditionalChinese, "Source Han Sans TW"),
                (*b"Hani", Region::SimplifiedChinese, "Source Han Sans CN"),
            ] {
                let bytes = cjk_face(region).expect("the region's face");
                let face = Sfnt::parse(&bytes).expect("the face reads");
                let chosen = first_of(code, &face);
                let what = format!("script {}", String::from_utf8_lossy(&code));
                assert!(
                    !chosen.is_empty(),
                    "{what}: its face covers no letter of it"
                );
                pages.push((what, vec![base_font(family)], chosen));
            }
        }
        let carried: Vec<tinker_pdf_font::bundled::FallbackFace> =
            tinker_pdf_font::bundled::fallback_faces().collect();
        for (group, class) in classes() {
            let faces: Vec<(&str, std::sync::Arc<Vec<u8>>)> = carried
                .iter()
                .filter(|face| face.group == group)
                .map(|face| (face.family, program(face.family)))
                .collect();
            let parsed: Vec<Sfnt<'_>> = faces
                .iter()
                .map(|(_, bytes)| Sfnt::parse(bytes).expect("the face reads"))
                .collect();
            let chosen: Vec<char> = class
                .iter()
                .copied()
                .filter(|c| parsed.iter().any(|face| drawn_by(face, *c)))
                .take(PER_PAGE)
                .collect();
            let what = format!("class group {group}");
            assert!(!chosen.is_empty(), "{what}: its faces cover none of it");
            pages.push((
                what,
                faces.iter().map(|(family, _)| base_font(family)).collect(),
                chosen,
            ));
        }

        let mut failed = Vec::new();
        for (what, faces, chosen) in &pages {
            let doc = opened(chosen);
            failed.extend(notdefs(what, &doc));
            let names = font_names(&doc);
            if !faces.iter().any(|face| names.contains(face)) {
                failed.push(format!(
                    "{what}: drawn in none of {faces:?}, but in {names:?}"
                ));
            }
        }
        assert!(
            failed.is_empty(),
            "{} of {} pages fail:\n{}",
            failed.len(),
            pages.len(),
            failed.join("\n")
        );
    }
}

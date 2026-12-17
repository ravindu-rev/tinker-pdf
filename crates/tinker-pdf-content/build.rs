//! Compiles the vendored UCD into static range tables.
//!
//! THIRDPARTY.md's promise about vendored data is that *"the raw files never
//! reach a released binary"*, and this is the half of it that keeps the
//! promise for this crate: text files in, one `.rs` out, and nothing under
//! `data/` is opened at run time. It is in the register of
//! `tinker-pdf-layout/build.rs`, which does the same for UAX #14 one crate
//! over — a **third** copy of the UCD rather than a share of either existing
//! one, because this crate may not depend on `tinker-pdf-layout` or
//! `tinker-pdf-shape` (`cargo xtask dag`) and a build script cannot read
//! across a crate boundary. The cost is version skew, and
//! `crates/tinker-pdf-shape/tests/ucd_version.rs` asserts it away for all
//! three trees.
//!
//! # What each file is for
//!
//! - `WordBreakProperty.txt` is UAX #29's `Word_Break` property, which is the
//!   word-boundary algorithm.
//! - `SentenceBreakProperty.txt` is UAX #29's `Sentence_Break` property, which
//!   is the sentence-boundary algorithm.
//! - `emoji-data.txt` is `Extended_Pictographic`, which rule WB3c is written
//!   in: a zero-width joiner followed by a pictograph is not a boundary.
//! - `UnicodeData.txt` supplies two fields for the search options' diacritic
//!   folding: field 5, `Decomposition_Mapping`, whose untagged values are the
//!   canonical decompositions — the UCD publishes them nowhere else — and
//!   field 2, `General_Category`, for `Mn`. And field 4, `Bidi_Class`, for
//!   the characters the text device takes to read right to left when it
//!   decides whether spacing carries the pen: `R` and `AL`, and the ARABIC
//!   COMMA, the one `CS` in the right-to-left scripts' blocks.
//! - `PropList.txt` supplies `Diacritic`, the property Unicode defines for
//!   "linguistically modifies the meaning of another character". A nonspacing
//!   mark that is also `Diacritic` is what diacritic-insensitive search
//!   removes; `Mn` alone would remove a Devanagari vowel sign, which is a
//!   letter's vowel and not an accent on it.
//! - `UnicodeData.txt`'s field 5 again, for the ligature presentation forms
//!   the text device splits into their letters where a caller asks
//!   (`docs/design/extraction-options.md`, option 1): the tagged
//!   decompositions of the presentation forms' blocks.
//! - `EastAsianWidth.txt` is UAX #11's `East_Asian_Width`, and with
//!   `UnicodeData.txt`'s field 2 (`Mn` and `Me`) it says how many columns of
//!   layout text's grid a character takes (`docs/design/layout-text.md`):
//!   two for `W` and `F`, none for a mark that rides on the character before
//!   it, one for the rest. Byte for byte the copy
//!   `crates/tinker-pdf-unicode/data/ucd` carries, which
//!   `crates/tinker-pdf-shape/tests/ucd_version.rs` asserts.
//! - `UnicodeData.txt`'s field 2 and `PropList.txt` once more, for the three
//!   classes a search pattern's shorthands match
//!   (`docs/design/regex-search.md`, "The classes"): `Nd` for `\d`,
//!   `White_Space` for `\s`, and for `\w` UTS #18 Annex C's word class,
//!   whose `Alphabetic` is derived here as UAX #44 derives it, since the tree
//!   holds no `DerivedCoreProperties.txt`.
//!
//! - `UnicodeData.txt`'s field 5 a last time, canonical and compatibility
//!   mappings alike, and `data/cldr/Latin-ASCII.xml`, CLDR's `Latin-ASCII`
//!   transform, for the two tables layout text transliterates a character an
//!   encoding lacks by (`docs/design/layout-text.md`, *Transliteration*):
//!   each character's full decomposition, and the transform's rules whose
//!   source is one code point and which carry no context. The `cldr` tree is
//!   CLDR's, under the same Unicode Licence v3 as the UCD.
//!
//! One list is read from no file: every character `char::to_lowercase`
//! changes, with what it gives, which a search pattern is lower-cased by so
//! that it meets a page lower-cased by `str::to_lowercase`
//! (`docs/design/regex-search.md`, "Folding a pattern"). It is this build's
//! own lower-casing, written out, since that is what the page's text gets.
//!
//! `WordBreakTest.txt` and `SentenceBreakTest.txt` are not read here. They
//! are the conformance oracles and they are read by a test, because a table
//! compiled from its own test data would prove nothing.
//!
//! # The properties are emitted as enum variants, not as indices
//!
//! Every row names `WordBreak::ALetter` or `SentenceBreak::ATerm` rather than
//! a number, so **a `Word_Break` or `Sentence_Break` value this crate does not
//! know fails to build** — the same choice, for the same reason, as the
//! line-break table's.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let data = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"))
        .join("data")
        .join("ucd");
    for file in [
        "WordBreakProperty.txt",
        "SentenceBreakProperty.txt",
        "emoji-data.txt",
        "UnicodeData.txt",
        "PropList.txt",
        "EastAsianWidth.txt",
    ] {
        println!("cargo:rerun-if-changed=data/ucd/{file}");
    }
    println!("cargo:rerun-if-changed=data/cldr/Latin-ASCII.xml");
    println!("cargo:rerun-if-changed=build.rs");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets this"));

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD. Do not edit.\n");
    word_break(&data, &mut out);
    sentence_break(&data, &mut out);
    binary_property(
        &data.join("emoji-data.txt"),
        "Extended_Pictographic",
        "EXTENDED_PICTOGRAPHIC",
        &mut out,
    );
    right_to_left(&data, &mut out);
    std::fs::write(out_dir.join("ucd.rs"), out).expect("the generated table could not be written");

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD. Do not edit.\n");
    diacritic_folding(&data, &mut out);
    std::fs::write(out_dir.join("fold.rs"), out).expect("the generated table could not be written");

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD. Do not edit.\n");
    ligature_forms(&data, &mut out);
    std::fs::write(out_dir.join("ligatures.rs"), out)
        .expect("the generated table could not be written");

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD. Do not edit.\n");
    grid_widths(&data, &mut out);
    std::fs::write(out_dir.join("width.rs"), out)
        .expect("the generated table could not be written");

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD and CLDR. Do not edit.\n");
    transliteration(&data, &data.with_file_name("cldr"), &mut out);
    std::fs::write(out_dir.join("transliterate.rs"), out)
        .expect("the generated table could not be written");

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD. Do not edit.\n");
    pattern_classes(&data, &mut out);
    lower_casing(&mut out);
    std::fs::write(out_dir.join("classes.rs"), out)
        .expect("the generated table could not be written");
}

/// Every character `char::to_lowercase` changes, with what it gives, as
/// `PATTERN_LOWER`: the list a search pattern's literals, ranges and classes
/// are lower-cased by (`docs/design/regex-search.md`, "Folding a pattern").
///
/// Written from this build's own `char::to_lowercase`, never from a table of
/// the tree: one toolchain compiles this script and the crate, so the list is
/// the lower-casing a page's text gets from `str::to_lowercase`, a glyph at a
/// time, whatever Unicode version that toolchain carries.
fn lower_casing(out: &mut String) {
    let mut body = String::new();
    let mut count = 0usize;
    for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
        let lowered: Vec<char> = c.to_lowercase().collect();
        if lowered.as_slice() == [c] {
            continue;
        }
        let _ = write!(body, "    ('\\u{{{:04X}}}', &[", u32::from(c));
        for part in &lowered {
            let _ = write!(body, "'\\u{{{:04X}}}', ", u32::from(*part));
        }
        body.push_str("]),\n");
        count += 1;
    }
    assert!(
        count > 1_000,
        "char::to_lowercase changed only {count} characters"
    );
    let _ = writeln!(
        out,
        "/// The {count} characters `char::to_lowercase` changes, in order, with \
         what each gives.\n\
         pub(crate) static PATTERN_LOWER: &[(char, &[char])] = &[\n{body}];"
    );
}

/// The two tables a character's width on layout text's grid is read from
/// (`docs/design/layout-text.md`, *Width*):
///
/// - `WIDE`: every code point `EastAsianWidth.txt` gives `W` or `F`, which
///   takes two columns. The file lists the unassigned code points of the
///   ideographic blocks and planes that UAX #11 defaults to `W` row by row,
///   so its rows are the whole property, and its one `@missing` line, `N`,
///   is narrow;
/// - `RIDING_MARKS`: every code point whose `General_Category`, field 2 of
///   `UnicodeData.txt`, is `Mn` or `Me`, which rides on the character before
///   it and takes no column. A `<…, First>` and `<…, Last>` pair is the range
///   between.
fn grid_widths(data: &Path, out: &mut String) {
    let mut wide: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, value) in rows(&data.join("EastAsianWidth.txt")) {
        if value == "W" || value == "F" {
            for code in first..=last {
                wide.insert(code, String::new());
            }
        }
    }
    assert!(
        wide.contains_key(&0x4E00)
            && wide.contains_key(&0x3400)
            && wide.contains_key(&0x3_0000)
            && wide.contains_key(&0xFF21)
            && wide.contains_key(&0x1_F600)
            && wide.contains_key(&0x3000)
            && !wide.contains_key(&0x0041)
            && !wide.contains_key(&0x03B1)
            && !wide.contains_key(&0xFF71)
            && !wide.contains_key(&0x00A0),
        "the wide characters are not the set this crate documents"
    );

    let text = std::fs::read_to_string(data.join("UnicodeData.txt"))
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: UnicodeData.txt ({e})"));
    let mut marks: BTreeMap<u32, String> = BTreeMap::new();
    let mut first: Option<u32> = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(';').collect();
        let (Some(code), Some(name), Some(category)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        let code = hex(code);
        let from = if name.ends_with(", Last>") {
            first.take().unwrap_or(code)
        } else {
            if name.ends_with(", First>") {
                first = Some(code);
            }
            code
        };
        if matches!(*category, "Mn" | "Me") {
            for code in from..=code {
                marks.insert(code, String::new());
            }
        }
    }
    assert!(
        marks.contains_key(&0x0301)
            && marks.contains_key(&0x05B8)
            && marks.contains_key(&0x20DD)
            && marks.contains_key(&0x3099)
            && !marks.contains_key(&0x093E)
            && !marks.contains_key(&0x00AD)
            && !marks.contains_key(&0x0041),
        "the marks are not the set this crate documents"
    );

    let mut body = String::new();
    for (first, last, _) in ranges(&wide) {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}),");
    }
    let mut riding = String::new();
    for (first, last, _) in ranges(&marks) {
        let _ = writeln!(riding, "    ({first:#x}, {last:#x}),");
    }
    let _ = writeln!(
        out,
        "/// `East_Asian_Width` `W` and `F`, from the vendored UCD.\n\
         pub(crate) static WIDE: &[(u32, u32)] = &[\n{body}];\n\
         /// `General_Category` `Mn` and `Me`, from the vendored UCD.\n\
         pub(crate) static RIDING_MARKS: &[(u32, u32)] = &[\n{riding}];"
    );
}

/// The presentation forms the text device splits into their letters where a
/// caller asks (`docs/design/extraction-options.md`, option 1): every
/// character of the Alphabetic Presentation Forms block (U+FB00 to U+FB4F)
/// and of the Arabic Presentation Forms-A and -B blocks (U+FB50 to U+FDFF,
/// U+FE70 to U+FEFF) whose `Decomposition_Mapping` is tagged `<compat>`,
/// `<isolated>`, `<initial>`, `<medial>` or `<final>` and names two
/// characters or more, with the characters it names.
///
/// The mapping as written, one level: its characters are the ligature's
/// letters as the UCD spells them — `ﬅ` is `ſ` and `t`, not `s` and `t` —
/// and whether they are two letters or one with its marks is the device's
/// question, asked of the `Word_Break` table it reads its pieces by. A
/// canonical mapping (a letter with its point) and a `<font>` one (a wide
/// letter) is no ligature, and is not here.
fn ligature_forms(data: &Path, out: &mut String) {
    const TAGS: [&str; 5] = ["<compat>", "<isolated>", "<initial>", "<medial>", "<final>"];
    let text = std::fs::read_to_string(data.join("UnicodeData.txt"))
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: UnicodeData.txt ({e})"));
    let blocks = [(0xFB00, 0xFB4F), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF)];
    let mut forms: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(';').collect();
        let (Some(code), Some(mapping)) = (fields.first(), fields.get(5)) else {
            continue;
        };
        let code = hex(code);
        if !blocks
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&code))
        {
            continue;
        }
        let mapping = mapping.trim();
        let Some(rest) = TAGS.iter().find_map(|tag| mapping.strip_prefix(tag)) else {
            continue;
        };
        let parts: Vec<u32> = rest.split_whitespace().map(hex).collect();
        if parts.len() >= 2 {
            forms.insert(code, parts);
        }
    }
    assert!(
        forms.get(&0xFB01) == Some(&vec![0x66, 0x69])
            && forms.get(&0xFB03) == Some(&vec![0x66, 0x66, 0x69])
            && forms.get(&0xFEFB) == Some(&vec![0x644, 0x627])
            && !forms.contains_key(&0xFB2A)
            && !forms.contains_key(&0xFB21),
        "the ligature forms are not the set this crate documents"
    );
    let mut body = String::new();
    for (code, parts) in &forms {
        let _ = write!(body, "    ('\\u{{{code:04X}}}', &[");
        for part in parts {
            let _ = write!(body, "'\\u{{{part:04X}}}', ");
        }
        body.push_str("]),\n");
    }
    let _ = writeln!(
        out,
        "/// {} ligature presentation forms, each with the letters its tagged\n\
         /// decomposition names, from the vendored UCD, in code point order.\n\
         pub(crate) static LIGATURE_FORMS: &[(char, &[char])] = &[\n{body}];",
        forms.len()
    );
}

/// The two tables layout text transliterates a character an encoding lacks
/// by (`docs/design/layout-text.md`, *Transliteration*):
///
/// - `TRANSLIT_DECOMPOSED`: every character field 5 of `UnicodeData.txt`
///   maps — canonical and compatibility mappings alike, the tag dropped —
///   with its full decomposition, each mapping applied until none applies:
///   `ﬁ` to `f` and `i`, `²` to `2`, `…` to three full stops, `é` to `e` and
///   U+0301. Hangul syllables, whose decomposition is arithmetic rather than
///   tabulated, are not in the file and not here.
/// - `LATIN_ASCII`: the rules of CLDR's `Latin-ASCII` transform whose source
///   is one code point and which carry no context, each with what it gives.
///   A rule with a context — something before `{` or after `}` — or whose
///   source is a set, a variable or several characters is no rule here, so a
///   character such a rule names is read by its context-free twin where the
///   file states one and not at all where it does not; where the file gives
///   one code point two rules, the first is the rule, as a transform applies
///   the first that matches. `::` lines name other transforms and filters.
///   A rule of a shape this reader does not know fails the build, so a new
///   release that writes one is read again rather than half-read.
fn transliteration(ucd: &Path, cldr: &Path, out: &mut String) {
    let text = std::fs::read_to_string(ucd.join("UnicodeData.txt"))
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: UnicodeData.txt ({e})"));
    let mut mapped: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(';').collect();
        let (Some(code), Some(mapping)) = (fields.first(), fields.get(5)) else {
            continue;
        };
        let mapping = mapping.trim();
        let parts = match mapping.strip_prefix('<') {
            Some(tagged) => match tagged.split_once('>') {
                Some((_, rest)) => rest,
                None => panic!("{code}: the decomposition {mapping:?} has no closing tag"),
            },
            None => mapping,
        };
        let parts: Vec<u32> = parts.split_whitespace().map(hex).collect();
        if !parts.is_empty() {
            mapped.insert(hex(code), parts);
        }
    }
    let mut decomposed: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for code in mapped.keys() {
        let mut full = Vec::new();
        expand(*code, &mapped, 0, &mut full);
        decomposed.insert(*code, full);
    }
    let decomposes = |c: char, to: &str| {
        decomposed.get(&u32::from(c)).cloned()
            == Some(to.chars().map(u32::from).collect::<Vec<u32>>())
    };
    assert!(
        decomposed.len() > 5_000
            && decomposes('\u{FB01}', "fi")
            && decomposes('\u{B2}', "2")
            && decomposes('\u{2026}', "...")
            && decomposes('\u{E9}', "e\u{301}")
            && decomposes('\u{1C4}', "DZ\u{30C}")
            && decomposes('\u{212B}', "A\u{30A}")
            && !decomposed.contains_key(&0xAC00),
        "the decompositions are not the table this crate documents"
    );

    let path = cldr.join("Latin-ASCII.xml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("the vendored CLDR is missing: {} ({e})", path.display()));
    assert!(
        text.contains("<transform source=\"Latin\" target=\"ASCII\""),
        "{} is not the Latin-ASCII transform",
        path.display()
    );
    let mut rules: BTreeMap<u32, String> = BTreeMap::new();
    for rule in transform_rules(&text) {
        if rule.starts_with("::") {
            continue;
        }
        let Some(arrow) = unquoted(&rule).find(|&(_, c)| c == '→').map(|(at, _)| at) else {
            panic!(
                "{}: `{rule}` is a rule this build does not read",
                path.display()
            );
        };
        let (source, target) = (rule[..arrow].trim(), rule[arrow + '→'.len_utf8()..].trim());
        if unquoted(source).any(|(_, c)| matches!(c, '{' | '}' | '[' | '$' | '|' | '^')) {
            continue;
        }
        assert!(
            !unquoted(target).any(|(_, c)| matches!(c, '{' | '}' | '[' | '$' | '|' | '&' | '@')),
            "{}: `{rule}` gives what this build does not read",
            path.display()
        );
        let source: Vec<char> = literal(source).chars().collect();
        let [one] = source.as_slice() else {
            continue;
        };
        rules
            .entry(u32::from(*one))
            .or_insert_with(|| literal(target));
    }
    let gives = |c: char, to: &str| rules.get(&u32::from(c)).map(String::as_str) == Some(to);
    assert!(
        rules.len() > 800
            && rules.values().all(|to| to.is_ascii())
            && gives('\u{141}', "L")
            && gives('\u{DF}', "ss")
            && gives('\u{201C}', "\"")
            && gives('\u{2019}', "'")
            && gives('\u{FE68}', "\\")
            && gives('\u{2192}', "->")
            && gives('\u{A0}', " ")
            && gives('\u{BD}', " 1/2"),
        "the Latin-ASCII rules are not the table this crate documents"
    );

    let mut body = String::new();
    for (code, parts) in &decomposed {
        let _ = write!(body, "    ('\\u{{{code:04X}}}', &[");
        for part in parts {
            let _ = write!(body, "'\\u{{{part:04X}}}', ");
        }
        body.push_str("]),\n");
    }
    let mut ascii = String::new();
    for (code, to) in &rules {
        let _ = writeln!(ascii, "    ('\\u{{{code:04X}}}', {to:?}),");
    }
    let _ = writeln!(
        out,
        "/// {} full decompositions, canonical and compatibility mappings alike,\n\
         /// from the vendored UCD's field 5, in code point order.\n\
         pub(crate) static TRANSLIT_DECOMPOSED: &[(char, &[char])] = &[\n{body}];\n\
         /// {} rules of CLDR's `Latin-ASCII` transform, one code point each and no\n\
         /// context, in code point order.\n\
         pub(crate) static LATIN_ASCII: &[(char, &str)] = &[\n{ascii}];",
        decomposed.len(),
        rules.len()
    );
}

/// The rules of a CLDR transform file: the body of its `tRule`'s CDATA
/// section, cut at each `;` outside a quoted string and an escape, each rule
/// with its comments — `#` to the end of its line, outside both — taken out
/// and its white space trimmed.
fn transform_rules(text: &str) -> Vec<String> {
    let start = text
        .find("<![CDATA[")
        .map(|at| at + "<![CDATA[".len())
        .expect("a transform's rules are a CDATA section");
    let end = text[start..]
        .find("]]>")
        .map(|at| start + at)
        .expect("a CDATA section ends");
    let mut rules = Vec::new();
    let mut rule = String::new();
    let mut quoted = false;
    let mut chars = text[start..end].chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            rule.push(c);
            if c == '\'' {
                match chars.peek() {
                    // `''` inside a quoted string is one apostrophe.
                    Some('\'') => rule.extend(chars.next()),
                    _ => quoted = false,
                }
            }
            continue;
        }
        match c {
            '\'' => {
                quoted = true;
                rule.push(c);
            }
            '\\' => {
                rule.push(c);
                rule.extend(chars.next());
            }
            '#' => while chars.next_if(|&next| next != '\n').is_some() {},
            ';' => {
                rules.push(rule.trim().to_string());
                rule.clear();
            }
            c => rule.push(c),
        }
    }
    assert!(
        !quoted && rule.trim().is_empty(),
        "the transform's last rule is not ended: {rule:?}"
    );
    rules
}

/// The characters of a rule's text that stand outside a quoted string and are
/// not escaped, with their byte offsets: where its syntax is.
fn unquoted(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut quoted = false;
    let mut escaped = false;
    text.char_indices().filter(move |&(_, c)| {
        if escaped {
            escaped = false;
            return false;
        }
        if c == '\'' {
            quoted = !quoted;
            return false;
        }
        if quoted {
            return false;
        }
        if c == '\\' {
            escaped = true;
            return false;
        }
        true
    })
}

/// A rule's source or target as the characters it stands for: white space
/// outside a quoted string dropped; a quoted string's characters as they
/// stand, `''` inside it one apostrophe, and `''` outside one too; `\uXXXX`,
/// `\UXXXXXXXX` and `\x{…}` the code point their hexadecimal names; and a
/// backslash before any other character that character.
fn literal(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let code = |digits: String| {
        u32::from_str_radix(&digits, 16)
            .ok()
            .and_then(char::from_u32)
            .unwrap_or_else(|| panic!("`{text}` escapes {digits:?}, which is no character"))
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' if chars.peek() == Some(&'\'') => {
                chars.next();
                out.push('\'');
            }
            '\'' => loop {
                match chars.next() {
                    Some('\'') if chars.peek() == Some(&'\'') => {
                        chars.next();
                        out.push('\'');
                    }
                    Some('\'') => break,
                    Some(inside) => out.push(inside),
                    None => panic!("`{text}` opens a quoted string it does not close"),
                }
            },
            '\\' => match chars.next() {
                Some('u') => out.push(code(chars.by_ref().take(4).collect())),
                Some('U') => out.push(code(chars.by_ref().take(8).collect())),
                Some('x') if chars.peek() == Some(&'{') => {
                    chars.next();
                    out.push(code(chars.by_ref().take_while(|&d| d != '}').collect()));
                }
                Some(next) => out.push(next),
                None => panic!("`{text}` ends in a backslash"),
            },
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

/// The tables diacritic-insensitive search folds with.
///
/// Three, so that the common case is one lookup:
///
/// - `DIACRITIC_MARKS`: every code point that is both `General_Category` `Mn`
///   and `Diacritic` — the characters folding removes;
/// - `FOLD_ONE`: every character whose canonical decomposition, fully
///   expanded and with those marks removed, is **one** character — `é` to `e`,
///   `ǖ` to `u`, `Ω` OHM SIGN to `Ω` — which is almost all of them;
/// - `FOLD_MANY`: the rest, whose folding is empty or several characters —
///   Devanagari `क़` to `क`, an Oriya two-part vowel to its two parts.
///
/// **Canonical only.** A field-5 value beginning `<` is a compatibility
/// mapping (`<font>`, `<circle>`, `<compat>`), and folding `ﬁ` or `①` is a
/// question about compatibility equivalence rather than about accents.
/// Hangul syllables, whose decomposition is arithmetic rather than tabulated,
/// are left composed: none of their jamo is a mark, so decomposing them would
/// change no match between two precomposed strings.
fn diacritic_folding(data: &Path, out: &mut String) {
    let text = std::fs::read_to_string(data.join("UnicodeData.txt"))
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: UnicodeData.txt ({e})"));
    let mut nonspacing: Vec<u32> = Vec::new();
    let mut direct: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(';').collect();
        let (Some(code), Some(category), Some(mapping)) =
            (fields.first(), fields.get(2), fields.get(5))
        else {
            continue;
        };
        let code = hex(code);
        if *category == "Mn" {
            nonspacing.push(code);
        }
        let mapping = mapping.trim();
        if mapping.is_empty() || mapping.starts_with('<') {
            continue;
        }
        direct.insert(code, mapping.split_whitespace().map(hex).collect());
    }
    assert!(
        direct.len() > 2_000,
        "UnicodeData.txt yielded only {} canonical decompositions",
        direct.len()
    );

    let mut diacritic: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, value) in rows(&data.join("PropList.txt")) {
        if value == "Diacritic" {
            for code in first..=last {
                diacritic.insert(code, String::new());
            }
        }
    }
    let marks: BTreeMap<u32, String> = nonspacing
        .into_iter()
        .filter(|code| diacritic.contains_key(code))
        .map(|code| (code, String::new()))
        .collect();
    assert!(
        marks.contains_key(&0x0301) && !marks.contains_key(&0x0941),
        "the diacritic marks are not the set this crate documents"
    );

    let mut one = String::new();
    let mut many = String::new();
    let (mut ones, mut manys) = (0usize, 0usize);
    for (code, parts) in &direct {
        let mut full = Vec::new();
        for part in parts {
            expand(*part, &direct, 0, &mut full);
        }
        let folded: Vec<u32> = full
            .into_iter()
            .filter(|c| !marks.contains_key(c))
            .collect();
        if let [single] = folded.as_slice() {
            let _ = writeln!(one, "    ('\\u{{{code:04X}}}', '\\u{{{single:04X}}}'),");
            ones += 1;
        } else {
            let _ = write!(many, "    ('\\u{{{code:04X}}}', &[");
            for part in &folded {
                let _ = write!(many, "'\\u{{{part:04X}}}', ");
            }
            many.push_str("]),\n");
            manys += 1;
        }
    }

    let mut body = String::new();
    for (first, last, _) in ranges(&marks) {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}),");
    }
    let _ = writeln!(
        out,
        "/// Nonspacing marks (`Mn`) that are also `Diacritic`, from the vendored UCD.\n\
         pub(crate) static DIACRITIC_MARKS: &[(u32, u32)] = &[\n{body}];\n\
         /// {ones} canonical decompositions that fold to one character.\n\
         pub(crate) static FOLD_ONE: &[(char, char)] = &[\n{one}];\n\
         /// {manys} canonical decompositions that fold to none or several.\n\
         pub(crate) static FOLD_MANY: &[(char, &[char])] = &[\n{many}];"
    );
}

/// One character's canonical decomposition, appended to `out`, fully
/// expanded: a mapping may name a character with a decomposition of its own.
///
/// The depth cap is a bound rather than a guess: the UCD states that
/// canonical decomposition terminates, and a file that made it cycle should
/// fail the build rather than exhaust the stack.
fn expand(code: u32, direct: &BTreeMap<u32, Vec<u32>>, depth: usize, out: &mut Vec<u32>) {
    match direct.get(&code) {
        Some(parts) if depth < 32 => {
            for part in parts {
                expand(*part, direct, depth + 1, out);
            }
        }
        _ => out.push(code),
    }
}

/// One `code..code ; value # comment` file, as `(first, last, value)`.
///
/// The UCD's own format. The value may be followed by a `#` comment with no
/// space before it — `emoji-data.txt` writes `; Extended_Pictographic# E0.6`
/// — so the comment is cut before the fields are split.
fn rows(path: &Path) -> Vec<(u32, u32, String)> {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: {} ({e})", path.display()));
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let body = match line.find('#') {
            Some(0) => continue,
            Some(at) => &line[..at],
            None => line,
        };
        let mut fields = body.split(';');
        let (Some(codes), Some(value)) = (fields.next(), fields.next()) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let codes = codes.trim();
        let (first, last) = match codes.split_once("..") {
            Some((a, b)) => (hex(a), hex(b)),
            None => (hex(codes), hex(codes)),
        };
        out.push((first, last, value.to_string()));
    }
    assert!(!out.is_empty(), "no rows in {}", path.display());
    out
}

fn hex(text: &str) -> u32 {
    u32::from_str_radix(text.trim(), 16)
        .unwrap_or_else(|e| panic!("{text:?} is not a code point ({e})"))
}

/// Merges a code-point map into the fewest sorted ranges that describe it.
fn ranges(map: &BTreeMap<u32, String>) -> Vec<(u32, u32, String)> {
    let mut out: Vec<(u32, u32, String)> = Vec::new();
    for (code, value) in map {
        match out.last_mut() {
            Some((_, last, previous)) if *last + 1 == *code && previous == value => *last = *code,
            _ => out.push((*code, *code, value.clone())),
        }
    }
    out
}

/// The `Word_Break` property, exactly as the file states it.
///
/// Its one `@missing` line gives every unlisted code point `Other`, which is
/// also what a lookup that finds no range answers — so the default needs no
/// row, and a table that carried one would only be larger.
fn word_break(data: &Path, out: &mut String) {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, value) in rows(&data.join("WordBreakProperty.txt")) {
        for code in first..=last {
            map.insert(code, value.clone());
        }
    }
    let merged = ranges(&map);
    let mut body = String::new();
    for (first, last, value) in &merged {
        let variant = value.replace('_', "");
        let _ = writeln!(body, "    ({first:#x}, {last:#x}, WordBreak::{variant}),");
    }
    let _ = writeln!(
        out,
        "/// {} ranges, from the vendored UCD. The value is an enum variant \
         rather than an index, so a value this crate does not know **does not \
         build**.\npub(crate) static WORD_BREAK: &[(u32, u32, WordBreak)] = &[\n{body}];",
        merged.len()
    );
}

/// The `Sentence_Break` property, exactly as the file states it.
///
/// Its one `@missing` line gives every unlisted code point `Other`, which is
/// what a lookup that finds no range answers, as for `Word_Break`.
fn sentence_break(data: &Path, out: &mut String) {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, value) in rows(&data.join("SentenceBreakProperty.txt")) {
        for code in first..=last {
            map.insert(code, value.clone());
        }
    }
    let value = |code: u32| map.get(&code).map(String::as_str);
    assert!(
        value(0x2E) == Some("ATerm")
            && value(0x21) == Some("STerm")
            && value(0x2C) == Some("SContinue")
            && value(0x61) == Some("Lower")
            && value(0x41) == Some("Upper")
            && value(0x0D) == Some("CR")
            && value(0x2029) == Some("Sep")
            && value(0x0301) == Some("Extend")
            && value(0x4E00) == Some("OLetter")
            && value(0x20) == Some("Sp")
            && value(0x29) == Some("Close"),
        "the sentence-break property is not the file this crate documents"
    );
    let merged = ranges(&map);
    let mut body = String::new();
    for (first, last, value) in &merged {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}, SentenceBreak::{value}),");
    }
    let _ = writeln!(
        out,
        "/// {} ranges, from the vendored UCD. The value is an enum variant \
         rather than an index, so a value this crate does not know **does not \
         build**.\npub(crate) static SENTENCE_BREAK: &[(u32, u32, SentenceBreak)] = &[\n{body}];",
        merged.len()
    );
}

/// The right-to-left scripts' blocks: Hebrew to Arabic Extended-A, the
/// Hebrew and Arabic presentation forms, and the supplementary planes'
/// right-to-left blocks — the ranges `DerivedBidiClass.txt` gives `R` or `AL`
/// by default, where a common separator is one of those scripts'.
const RIGHT_TO_LEFT_BLOCKS: [(u32, u32); 5] = [
    (0x0590, 0x08FF),
    (0xFB1D, 0xFDFF),
    (0xFE70, 0xFEFF),
    (0x1_0800, 0x1_0FFF),
    (0x1_E800, 0x1_EFFF),
];

/// Every assigned code point that reads right to left to the text device —
/// `Bidi_Class` `R` or `AL`, field 4 of `UnicodeData.txt`, and the common
/// separators (`CS`) of the right-to-left scripts' blocks, which is the
/// ARABIC COMMA alone: the glyph a right-to-left word that ends in one is
/// drawn from — as bare ranges. A `<…, First>` and `<…, Last>` pair is the
/// range between.
///
/// Nothing else of those blocks: not the digits (`AN`, `EN`), the ARABIC
/// DECIMAL and THOUSANDS SEPARATORS (`AN`), the per-mille, per-ten-thousand
/// and percent signs (`ET`), the ORNATE PARENTHESES and N'Ko's and the
/// supplementary planes' punctuation (`ON`), the marks (`NSM`) or the
/// symbols. Taken in as every `General_Category` `P*` of the blocks, as the
/// third review's fix had it, those 20 read right to left by their block and
/// not their class: a `﴿` cut from its line carried the pen into the Arabic
/// word after it, `﴿عوامل عدّة﴾` letter-spaced reading `﴾عوامل عدّة﴿`, and an
/// ARABIC PERCENT SIGN joined a justified line whole that then read its sign
/// at the far end (review of that fix: 22 books in a default build and 24
/// with `bundled-fonts` that conserved at 9297d2d).
fn right_to_left(data: &Path, out: &mut String) {
    let text = std::fs::read_to_string(data.join("UnicodeData.txt"))
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: UnicodeData.txt ({e})"));
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    let mut first: Option<u32> = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(';').collect();
        let (Some(code), Some(name), Some(class)) = (fields.first(), fields.get(1), fields.get(4))
        else {
            continue;
        };
        let code = hex(code);
        let from = if name.ends_with(", Last>") {
            first.take().unwrap_or(code)
        } else {
            if name.ends_with(", First>") {
                first = Some(code);
            }
            code
        };
        let separator = *class == "CS"
            && RIGHT_TO_LEFT_BLOCKS
                .iter()
                .any(|(lo, hi)| (*lo..=*hi).contains(&code));
        if matches!(*class, "R" | "AL") || separator {
            for code in from..=code {
                map.insert(code, String::new());
            }
        }
    }
    let merged = ranges(&map);
    assert!(
        map.contains_key(&0x05D0)
            && map.contains_key(&0x0627)
            && map.contains_key(&0x060C)
            && map.contains_key(&0x200F)
            && !map.contains_key(&0x0660)
            && !map.contains_key(&0x06F0)
            && !map.contains_key(&0x064B)
            && !map.contains_key(&0x066A)
            && !map.contains_key(&0x066B)
            && !map.contains_key(&0xFD3E)
            && !map.contains_key(&0xFD3F),
        "the right-to-left characters are not the set this crate documents"
    );
    let mut body = String::new();
    for (first, last, _) in &merged {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}),");
    }
    let _ = writeln!(
        out,
        "/// {} ranges of `Bidi_Class` `R` and `AL` and the ARABIC COMMA, from \
         the vendored UCD.\n\
         pub(crate) static RIGHT_TO_LEFT: &[(u32, u32)] = &[\n{body}];",
        merged.len()
    );
}

/// A file's rows whose value is one particular name, as bare ranges.
fn binary_property(path: &Path, wanted: &str, name: &str, out: &mut String) {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, value) in rows(path) {
        if value != wanted {
            continue;
        }
        for code in first..=last {
            map.insert(code, String::new());
        }
    }
    let merged = ranges(&map);
    assert!(
        !merged.is_empty(),
        "{} has no {wanted} rows",
        path.display()
    );
    let mut body = String::new();
    for (first, last, _) in &merged {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}),");
    }
    let _ = writeln!(
        out,
        "/// {} ranges of {wanted}, from the vendored UCD.\n\
         pub(crate) static {name}: &[(u32, u32)] = &[\n{body}];",
        merged.len()
    );
}

/// The three classes a search pattern's shorthands match
/// (`docs/design/regex-search.md`, "The classes"), as sorted, merged ranges:
///
/// - `PATTERN_DIGIT`, `\d`: `General_Category` `Nd`, field 2 of
///   `UnicodeData.txt`;
/// - `PATTERN_SPACE`, `\s`: `White_Space`, from `PropList.txt`;
/// - `PATTERN_WORD`, `\w`: UTS #18 Annex C's word class — `Alphabetic`,
///   `General_Category` `Mn`, `Mc`, `Me`, `Nd` and `Pc`, and `Join_Control`.
///
/// `Alphabetic` is derived as UAX #44 derives it, since the tree holds no
/// `DerivedCoreProperties.txt`: `General_Category` `Lu`, `Ll`, `Lt`, `Lm`,
/// `Lo` or `Nl`, or `Other_Uppercase`, `Other_Lowercase` or
/// `Other_Alphabetic`. A `<…, First>` and `<…, Last>` pair of
/// `UnicodeData.txt` is the range between, as [`right_to_left`] reads it.
fn pattern_classes(data: &Path, out: &mut String) {
    const ALPHABETIC: [&str; 6] = ["Lu", "Ll", "Lt", "Lm", "Lo", "Nl"];
    const MARKS_AND_CONNECTORS: [&str; 5] = ["Mn", "Mc", "Me", "Nd", "Pc"];
    const WORD_PROPERTIES: [&str; 4] = [
        "Other_Uppercase",
        "Other_Lowercase",
        "Other_Alphabetic",
        "Join_Control",
    ];
    let text = std::fs::read_to_string(data.join("UnicodeData.txt"))
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: UnicodeData.txt ({e})"));
    let mut digit: Vec<(u32, u32)> = Vec::new();
    let mut word: Vec<(u32, u32)> = Vec::new();
    let mut first: Option<u32> = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split(';').collect();
        let (Some(code), Some(name), Some(category)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        let code = hex(code);
        let from = if name.ends_with(", Last>") {
            first.take().unwrap_or(code)
        } else {
            if name.ends_with(", First>") {
                first = Some(code);
            }
            code
        };
        if *category == "Nd" {
            digit.push((from, code));
        }
        if ALPHABETIC.contains(category) || MARKS_AND_CONNECTORS.contains(category) {
            word.push((from, code));
        }
    }
    let mut space: Vec<(u32, u32)> = Vec::new();
    for (first, last, value) in rows(&data.join("PropList.txt")) {
        if value == "White_Space" {
            space.push((first, last));
        }
        if WORD_PROPERTIES.contains(&value.as_str()) {
            word.push((first, last));
        }
    }
    let digit = merged(digit);
    let space = merged(space);
    let word = merged(word);
    let holds = |table: &[(u32, u32)], code: u32| {
        table
            .iter()
            .any(|&(first, last)| (first..=last).contains(&code))
    };
    assert!(
        holds(&digit, 0x30)
            && holds(&digit, 0x663)
            && !holds(&digit, 0xB2)
            && !holds(&digit, 0x2160)
            && holds(&space, 0x20)
            && holds(&space, 0x0D)
            && holds(&space, 0x85)
            && holds(&space, 0x3000)
            && !holds(&space, 0x200B)
            && holds(&word, 0x61)
            && holds(&word, 0x5F)
            && holds(&word, 0x301)
            && holds(&word, 0x200D)
            && holds(&word, 0x2160)
            && holds(&word, 0x24B6)
            && holds(&word, 0x9FA5)
            && !holds(&word, 0x2D)
            && !holds(&word, 0x20),
        "the pattern classes are not the sets this crate documents"
    );
    for (name, what, table) in [
        ("PATTERN_DIGIT", "`General_Category` `Nd`: `\\d`", &digit),
        ("PATTERN_SPACE", "`White_Space`: `\\s`", &space),
        ("PATTERN_WORD", "UTS #18 Annex C's word class: `\\w`", &word),
    ] {
        let mut body = String::new();
        for (first, last) in table.iter() {
            let _ = writeln!(body, "    ({first:#x}, {last:#x}),");
        }
        let _ = writeln!(
            out,
            "/// {} ranges of {what}, from the vendored UCD.\n\
             pub(crate) static {name}: &[(u32, u32)] = &[\n{body}];",
            table.len()
        );
    }
}

/// Ranges sorted and merged: overlapping and adjacent ones joined, so a
/// bisection finds a code point in one range or none.
fn merged(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (first, last) in ranges {
        match out.last_mut() {
            Some((_, end)) if first <= end.saturating_add(1) => *end = (*end).max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

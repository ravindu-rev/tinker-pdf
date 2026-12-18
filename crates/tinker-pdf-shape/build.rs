//! Compiles the vendored UCD into static range tables.
//!
//! `crates/tinker-pdf-layout/build.rs` does the same job for UAX #14 and this
//! file is deliberately in its register: text files in, one `.rs` out, and
//! nothing under `data/ucd` is opened at run time. THIRDPARTY.md's promise
//! about vendored data — *"the raw files never reach a released binary"* — is
//! kept the same way here.
//!
//! # The classes are emitted as enum variants, not as indices
//!
//! Every row of the generated table names `BidiClass::AL` rather than the
//! number `2`, and every script row names `Script::Ethiopic`. That costs a few
//! bytes of generated source and buys the thing an index cannot: **a
//! Bidi_Class or a Script this crate does not know about fails to build.**
//!
//! It is not a hypothetical. Unicode 6.3 added the four isolate classes —
//! `LRI`, `RLI`, `FSI`, `PDI` — and an implementation that mapped an unknown
//! class name onto a default would have resolved every isolate as `ON`, which
//! is a paragraph that reorders plausibly and wrongly. Unicode 17.0 added
//! scripts to `Scripts.txt`; a shaper that silently gave a new script the
//! default shaper would set it as though the addition had never happened. In
//! both cases the correct outcome of re-vendoring a later UCD is a build that
//! stops until somebody reads the new value.
//!
//! # What each file is for
//!
//! - `DerivedBidiClass.txt` is the `Bidi_Class` property, which **is** UAX #9.
//! - `BidiBrackets.txt` is `Bidi_Paired_Bracket` and
//!   `Bidi_Paired_Bracket_Type`, which rule N0 is written in terms of.
//! - `BidiMirroring.txt` is `Bidi_Mirroring_Glyph`, rule L4.
//! - `Scripts.txt` is UAX #24's `Script` property, which is what itemization
//!   splits a paragraph on.
//! - `UnicodeData.txt` is `Canonical_Decomposition_Mapping` (field 5),
//!   `Canonical_Combining_Class` (field 3), which puts a decomposed run's
//!   marks in canonical order, and `General_Category` (field 2), of which
//!   `Ps` and `Pi` are kept — which marks open something — `Mn`, `Mc` and
//!   `Me`: which characters are marks, so a grapheme cluster's orientation
//!   can be read — and `Lo`, `Po`, `So`, `Sc` and `Zs`, the five the
//!   Universal Shaping Engine's character classification reads besides the
//!   marks.
//! - `PropertyValueAliases.txt` supplies each script's ISO 15924 code, which
//!   is where an OpenType script tag comes from. See
//!   [`crate::unicode::Script::opentype_tag`] for what that derivation does
//!   and does not cover.
//! - `VerticalOrientation.txt` is UAX #50's `Vertical_Orientation`, which a
//!   vertical paragraph's runs are cut into upright and sideways by.
//! - `ArabicShaping.txt` is `Joining_Group`, its fourth field, of which the
//!   fifteen groups kashida's ranking reads are kept.
//!
//! `BidiTest.txt` and `BidiCharacterTest.txt` are **not** read here. They are
//! the conformance oracle and they are read by a test, because a table
//! compiled from its own test data would prove nothing.
//!
//! # `@missing` lines are applied here and were not in the layout crate
//!
//! The two files disagree about their own defaults and both are right about
//! themselves. `LineBreak.txt` writes its block defaults out as explicit rows,
//! so `tinker-pdf-layout/build.rs` records — at length — that applying them a
//! second time breaks ten conformance cases. `DerivedBidiClass.txt` does the
//! opposite: its header says in as many words that *"unassigned code points in
//! blocks reserved for right-to-left scripts are given either values R or
//! AL"*, and those code points are **not** in the file. Skipping the `@missing`
//! lines here would give every unassigned code point in the Hebrew block the
//! class `L`, and a Hebrew paragraph containing one would reorder around it.
//!
//! So the rule is not "always apply defaults" or "never" — it is *read the
//! file's own header*, which is why both build scripts say which they do.
//! `VerticalOrientation.txt` is the second file here whose header asks for
//! it: *"all other code points, assigned and unassigned, that are not listed
//! explicitly in the data section of this file are given the value R"*, and
//! its one `@missing` line says the same.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let data = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"))
        .join("data")
        .join("ucd");
    for file in [
        "DerivedBidiClass.txt",
        "BidiBrackets.txt",
        "BidiMirroring.txt",
        "Scripts.txt",
        "PropertyValueAliases.txt",
        "DerivedJoiningType.txt",
        "IndicSyllabicCategory.txt",
        "IndicPositionalCategory.txt",
        "UnicodeData.txt",
        "VerticalOrientation.txt",
        "DerivedCoreProperties.txt",
        "ArabicShaping.txt",
    ] {
        println!("cargo:rerun-if-changed=data/ucd/{file}");
    }
    println!("cargo:rerun-if-changed=build.rs");

    let mut out = String::new();
    out.push_str("// Generated by build.rs from the vendored UCD. Do not edit.\n");

    bidi_class(&data, &mut out);
    brackets(&data, &mut out);
    mirroring(&data, &mut out);
    scripts(&data, &mut out);
    joining(&data, &mut out);
    joining_groups(&data, &mut out);
    indic(&data, &mut out);
    decomposition(&data, &mut out);
    combining_classes(&data, &mut out);
    opening_punctuation(&data, &mut out);
    marks(&data, &mut out);
    general_classes(&data, &mut out);
    letter_cases(&data, &mut out);
    vertical_orientation(&data, &mut out);
    default_ignorable(&data, &mut out);

    let target = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets this")).join("ucd.rs");
    std::fs::write(&target, out).expect("the generated table could not be written");
}

/// One `code..code ; value # comment` file, as `(first, last, value)`.
///
/// The UCD's own format. Two things are worth being careful about and both
/// occur in these files: the published files are CRLF, and a `#` may either
/// start a comment line or end a value.
fn rows(path: &Path) -> Vec<(u32, u32, Vec<String>)> {
    let text = read(path);
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let body = match line.find('#') {
            Some(0) => continue,
            Some(at) => &line[..at],
            None => line,
        };
        let mut fields = body.split(';');
        let Some(codes) = fields.next() else {
            continue;
        };
        let values: Vec<String> = fields.map(|f| f.trim().to_string()).collect();
        if values.is_empty() || values[0].is_empty() {
            continue;
        }
        let codes = codes.trim();
        if codes.is_empty() {
            continue;
        }
        let (first, last) = match codes.split_once("..") {
            Some((a, b)) => (hex(a), hex(b)),
            None => (hex(codes), hex(codes)),
        };
        out.push((first, last, values));
    }
    assert!(!out.is_empty(), "no rows in {}", path.display());
    out
}

/// The `# @missing: 0590..05FF; Right_To_Left` lines, in file order.
///
/// They are comments, so [`rows`] skips them, and they are load-bearing: see
/// this file's header for why this one property needs them and the layout
/// crate's does not.
fn missing(path: &Path) -> Vec<(u32, u32, String)> {
    let text = read(path);
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let Some(body) = line
            .trim_start_matches('#')
            .trim()
            .strip_prefix("@missing:")
        else {
            continue;
        };
        let Some((codes, value)) = body.split_once(';') else {
            continue;
        };
        let (first, last) = match codes.trim().split_once("..") {
            Some((a, b)) => (hex(a), hex(b)),
            None => (hex(codes.trim()), hex(codes.trim())),
        };
        out.push((first, last, value.trim().to_string()));
    }
    assert!(!out.is_empty(), "no @missing lines in {}", path.display());
    out
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("the vendored UCD is missing: {} ({e})", path.display()))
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

/// `Bidi_Class`, with the header's own block defaults applied first.
///
/// The full 0..=0x10FFFF space is filled rather than only the assigned part,
/// because the defaults are the whole point: an unassigned code point in
/// `0590..05FF` is `R`, and a table that answered `L` for it would put a
/// reserved Hebrew code point on the wrong side of the line.
fn bidi_class(data: &Path, out: &mut String) {
    let path = data.join("DerivedBidiClass.txt");
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    // In file order: `0000..10FFFF; Left_To_Right` comes first and the block
    // defaults that follow narrow it. `abbreviate` reads the alias file on
    // every call, so each line's name is resolved once, before the loop over
    // its code points: resolved inside it, the first line alone would read
    // the file 1 114 112 times.
    let defaults = missing(&path);
    let before = ABBREVIATE_CALLS.load(Ordering::Relaxed);
    for (first, last, value) in &defaults {
        let class = abbreviate(value);
        for code in *first..=*last {
            map.insert(code, class.clone());
        }
    }
    let calls = ABBREVIATE_CALLS.load(Ordering::Relaxed) - before;
    assert_eq!(
        calls,
        defaults.len(),
        "abbreviate ran {calls} times for {} @missing lines; it reads \
         PropertyValueAliases.txt on every call, so it runs once per line",
        defaults.len()
    );
    for (first, last, values) in rows(&path) {
        for code in first..=last {
            map.insert(code, values[0].clone());
        }
    }
    let merged = ranges(&map);
    assert_eq!(
        merged.first().map(|r| r.0),
        Some(0),
        "the Bidi_Class table does not start at U+0000"
    );
    assert_eq!(
        merged.last().map(|r| r.1),
        Some(0x0010_FFFF),
        "the Bidi_Class table does not reach U+10FFFF"
    );
    emit(out, "BIDI_CLASS", "BidiClass", &merged);
}

/// How many times [`abbreviate`] has run, which [`bidi_class`] holds to once
/// per `@missing` line.
static ABBREVIATE_CALLS: AtomicUsize = AtomicUsize::new(0);

/// The long `Bidi_Class` names the `@missing` lines use, as the abbreviations
/// the data rows use.
///
/// `PropertyValueAliases.txt` states this correspondence, and it is read from
/// there rather than written out, so a name this build script has never seen
/// stops the build in the same way an unknown class does.
fn abbreviate(long: &str) -> String {
    // The alias file is read once per call rather than threaded through, and
    // there is one call per `@missing` line, 24 for the vendored 17.0.0
    // `DerivedBidiClass.txt`, which `bidi_class` asserts.
    ABBREVIATE_CALLS.fetch_add(1, Ordering::Relaxed);
    let path = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"))
        .join("data")
        .join("ucd")
        .join("PropertyValueAliases.txt");
    for line in read(&path).lines() {
        let line = line.trim_end_matches('\r');
        let body = match line.find('#') {
            Some(0) => continue,
            Some(at) => &line[..at],
            None => line,
        };
        let fields: Vec<&str> = body.split(';').map(str::trim).collect();
        if fields.len() >= 3 && fields[0] == "bc" && fields[2] == long {
            return fields[1].to_string();
        }
    }
    panic!("PropertyValueAliases.txt has no bc alias for {long:?}");
}

/// `Bidi_Paired_Bracket` and `Bidi_Paired_Bracket_Type`, as
/// `(code, paired, kind)`.
///
/// Sorted by code so the crate can binary-search it, and the pair is carried
/// beside the kind because rule N0 needs both at once: it asks whether the
/// character it is looking at opens a pair and, if so, which character closes
/// it.
fn brackets(data: &Path, out: &mut String) {
    let mut body = String::new();
    let mut count = 0usize;
    let mut previous = 0u32;
    for (first, last, values) in rows(&data.join("BidiBrackets.txt")) {
        assert_eq!(first, last, "BidiBrackets.txt gained a range");
        assert!(
            count == 0 || first > previous,
            "BidiBrackets.txt is not sorted at {first:#x}"
        );
        previous = first;
        let paired = hex(&values[0]);
        let kind = match values.get(1).map(String::as_str) {
            Some("o") => "BracketKind::Open",
            Some("c") => "BracketKind::Close",
            // `n` is in the property's value set and no character carries it;
            // anything else is a value this crate has never seen, and both
            // stop the build rather than being mapped onto a default.
            other => panic!("BidiBrackets.txt has bracket type {other:?}"),
        };
        let _ = writeln!(body, "    ({first:#x}, {paired:#x}, {kind}),");
        count += 1;
    }
    let _ = writeln!(
        out,
        "/// {count} bracket pairs, from the vendored UCD: `(code, paired, kind)`.\n\
         pub static BRACKETS: &[(u32, u32, BracketKind)] = &[\n{body}];",
    );
}

/// `Bidi_Mirroring_Glyph`, as `(code, mirrored)`.
fn mirroring(data: &Path, out: &mut String) {
    let mut body = String::new();
    let mut count = 0usize;
    let mut previous = 0u32;
    for (first, last, values) in rows(&data.join("BidiMirroring.txt")) {
        assert_eq!(first, last, "BidiMirroring.txt gained a range");
        assert!(
            count == 0 || first > previous,
            "BidiMirroring.txt is not sorted at {first:#x}"
        );
        previous = first;
        let mirrored = hex(&values[0]);
        let _ = writeln!(body, "    ({first:#x}, {mirrored:#x}),");
        count += 1;
    }
    let _ = writeln!(
        out,
        "/// {count} mirrored characters, from the vendored UCD.\n\
         pub static MIRRORING: &[(u32, u32)] = &[\n{body}];",
    );
}

/// UAX #24's `Script`, and each script's ISO 15924 code.
///
/// `Scripts.txt` states no default of its own beyond `Unknown`, so a code
/// point the file does not list is `Script::Unknown` and the table is sparse
/// rather than complete.
fn scripts(data: &Path, out: &mut String) {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, values) in rows(&data.join("Scripts.txt")) {
        for code in first..=last {
            map.insert(code, values[0].clone());
        }
    }
    emit(out, "SCRIPT", "Script", &ranges(&map));

    // The ISO 15924 code, as a match rather than a table, so the two
    // directions both stop the build: a script in the alias file that the
    // enum does not have names an unknown variant, and a variant the alias
    // file does not cover leaves the match non-exhaustive.
    let path = data.join("PropertyValueAliases.txt");
    let mut arms = String::new();
    let mut count = 0usize;
    for line in read(&path).lines() {
        let line = line.trim_end_matches('\r');
        let body = match line.find('#') {
            Some(0) => continue,
            Some(at) => &line[..at],
            None => line,
        };
        let fields: Vec<&str> = body.split(';').map(str::trim).collect();
        if fields.len() < 3 || fields[0] != "sc" {
            continue;
        }
        let (code, long) = (fields[1], fields[2]);
        assert_eq!(code.len(), 4, "{code} is not an ISO 15924 code");
        // `Katakana_Or_Hiragana` (`Hrkt`) is a *union* value that no character
        // carries; it exists for the `Script_Extensions` property and
        // `Scripts.txt` never uses it. Carrying it would need an enum variant
        // that could not be produced, so it is dropped by name.
        if long == "Katakana_Or_Hiragana" {
            continue;
        }
        let _ = writeln!(arms, "        Script::{} => *b\"{code}\",", variant(long));
        count += 1;
    }
    let _ = writeln!(
        out,
        "/// The ISO 15924 code of each of the {count} scripts, from the \
         vendored UCD.\n\
         #[must_use]\n\
         pub const fn iso15924(script: Script) -> [u8; 4] {{\n    \
         match script {{\n{arms}    }}\n}}",
    );
}

/// The `Joining_Type` property, which Arabic cursive joining is written in.
///
/// # Why the derived file and not `ArabicShaping.txt`
///
/// The two carry the same property and state it differently.
/// `ArabicShaping.txt` lists the joining letters and leaves `Transparent`
/// implicit — *"those not explicitly listed and of General Category Mn, Me or
/// Cf have joining type T"* — so reading it means having `General_Category`,
/// which this crate does not vendor and does not otherwise need.
/// `extracted/DerivedJoiningType.txt` has already done that derivation and
/// lists all 386 `T` ranges outright, so the whole property is a table lookup
/// and there is no second rule for a transcription error to live in.
///
/// The `@missing` line is `Non_Joining`, unconditionally, so a code point the
/// file does not list is `U` and the table is sparse. That is unlike
/// `DerivedBidiClass.txt` one function up, whose `@missing` lines are
/// per-block and *are* applied; the difference is in the files and is why
/// both are read by hand rather than by one shared rule.
///
/// `Joining_Group` is not read here: [`joining_groups`] reads it from
/// `ArabicShaping.txt` for kashida, and nothing reads it for Syriac's Alaph,
/// which selects the `fin2`, `fin3` and `med2` features rather than `fina` —
/// no fixture in either vendored corpus contains a Syriac face, so
/// implementing it would be adding unadjudicated behavior.
/// `docs/features/fonts.md` lists Syriac by name for that reason.
fn joining(data: &Path, out: &mut String) {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, values) in rows(&data.join("DerivedJoiningType.txt")) {
        for code in first..=last {
            map.insert(code, values[0].clone());
        }
    }
    assert!(
        !map.is_empty(),
        "DerivedJoiningType.txt yielded no rows; the joining table would be \
         empty and every Arabic letter would shape as isolated"
    );
    emit(out, "JOINING", "JoiningType", &ranges(&map));
}

/// The `Joining_Group` values kashida's ranking reads
/// (`docs/design/shaping.md`, *Kashida: opportunities and their ranking*),
/// from field 3 of `ArabicShaping.txt`, as merged ranges.
///
/// Only the fifteen the ranking names — Beh's skeleton (`BEH`, `NOON`,
/// `YEH`), the letters a join after it is approved or authorised before
/// (`TAH`, `ALEF`, `HAH`, `DAL`, `REH`, `LAM`), and those it is prohibited
/// before (`AIN`, `SEEN`, `SAD`, `FEH`, `QAF`, `KAF`) — as `GeneralClass`
/// keeps only the five values its reader asks; every other group is the
/// absence of a row. Each of the fifteen must have a row, so a file that
/// renamed one stops the build rather than leaving its letters ungrouped.
fn joining_groups(data: &Path, out: &mut String) {
    const KEPT: [(&str, &str); 15] = [
        ("AIN", "Ain"),
        ("ALEF", "Alef"),
        ("BEH", "Beh"),
        ("DAL", "Dal"),
        ("FEH", "Feh"),
        ("HAH", "Hah"),
        ("KAF", "Kaf"),
        ("LAM", "Lam"),
        ("NOON", "Noon"),
        ("QAF", "Qaf"),
        ("REH", "Reh"),
        ("SAD", "Sad"),
        ("SEEN", "Seen"),
        ("TAH", "Tah"),
        ("YEH", "Yeh"),
    ];
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, values) in rows(&data.join("ArabicShaping.txt")) {
        let group = values.get(2).map(String::as_str).unwrap_or("");
        let Some((_, variant)) = KEPT.iter().find(|(name, _)| *name == group) else {
            continue;
        };
        for code in first..=last {
            map.insert(code, (*variant).to_string());
        }
    }
    for (name, variant) in KEPT {
        assert!(
            map.values().any(|value| value == variant),
            "ArabicShaping.txt yielded no letter of Joining_Group {name}"
        );
    }
    emit(out, "JOINING_GROUP", "JoiningGroup", &ranges(&map));
}

/// `Indic_Syllabic_Category` and `Indic_Positional_Category`, which the
/// Universal Shaping Engine's cluster model is written in terms of.
///
/// Two properties rather than one because that is how Unicode publishes them
/// and because they answer different questions: the syllabic category says
/// *what a character is* — a consonant, a virama, a dependent vowel — and the
/// positional category says *where it is drawn* relative to the consonant it
/// hangs off. The pair is what tells a pre-base vowel, which has to be moved
/// before the base, from an above-base one, which does not.
///
/// Both are sparse: their `@missing` lines are `Other` and `Not_Applicable`
/// respectively, unconditionally, so a code point outside the Indic and
/// Southeast Asian blocks has neither and the tables stop there.
///
/// The USE categories themselves are **not** generated here. They are derived
/// from these two, `General_Category`, `Joining_Type` and `Script` in
/// `crate::universal`, with the specification's overrides, because a category
/// is the Universal Shaping Engine's reading of the properties rather than a
/// property Unicode publishes — the same split `unicode.rs` draws everywhere
/// else between somebody else's facts and the algorithm that reads them.
fn indic(data: &Path, out: &mut String) {
    for (file, name, kind) in [
        (
            "IndicSyllabicCategory.txt",
            "INDIC_SYLLABIC",
            "IndicSyllabic",
        ),
        (
            "IndicPositionalCategory.txt",
            "INDIC_POSITIONAL",
            "IndicPositional",
        ),
    ] {
        let mut map: BTreeMap<u32, String> = BTreeMap::new();
        for (first, last, values) in rows(&data.join(file)) {
            for code in first..=last {
                map.insert(code, values[0].clone());
            }
        }
        assert!(!map.is_empty(), "{file} yielded no rows");
        emit(out, name, kind, &ranges(&map));
    }
}

/// A UCD long name as a Rust variant name: `Caucasian_Albanian` becomes
/// `CaucasianAlbanian`.
fn variant(long: &str) -> String {
    long.split('_').collect::<String>()
}

fn emit(out: &mut String, name: &str, kind: &str, merged: &[(u32, u32, String)]) {
    let mut body = String::new();
    for (first, last, value) in merged {
        // `variant` is the identity on a name with no underscores in it, which
        // every `Bidi_Class` and `Joining_Type` abbreviation is, so one rule
        // serves all four tables and none of them needs an exception.
        let _ = writeln!(
            body,
            "    ({first:#x}, {last:#x}, {kind}::{}),",
            variant(value)
        );
    }
    let _ = writeln!(
        out,
        "/// {} ranges, from the vendored UCD. The value is an enum variant \
         rather than an index, so a value this crate does not know **does not \
         build**.\npub static {name}: &[(u32, u32, {kind})] = &[\n{body}];",
        merged.len()
    );
}

/// `Canonical_Decomposition_Mapping`, fully expanded, from `UnicodeData.txt`.
///
/// # Why this file and not a derived one
///
/// The UCD publishes no extracted file for canonical decompositions: field 5
/// of `UnicodeData.txt` is where the mappings live and the only place they
/// do. It is also the one file in the UCD that carries **no version header**
/// — its first line is data — which is why `tests/ucd_version.rs` pins it by
/// a repertoire cross-check against `Scripts.txt` instead of by its header.
///
/// # Canonical only, and fully expanded
///
/// A field-5 value beginning `<` is a *compatibility* mapping — `<circle>`,
/// `<noBreak>`, `<font>` — and those are not canonical equivalences:
/// replacing a character with one changes what the text says. Only the
/// untagged mappings are kept.
///
/// The kept ones are expanded until nothing in them decomposes further,
/// because a canonical mapping may name a character that has one of its own:
/// Kannada `U+0CCB` maps to `U+0CCA U+0CD5` and `U+0CCA` maps to
/// `U+0CC6 U+0CC2`, so `U+0CCB` is three characters and not two. Expanding
/// here rather than at run time keeps `crate::shape` a single lookup.
///
/// Hangul is **absent**, because its decomposition is arithmetic rather than
/// tabulated (UAX #15 §3.12) and `UnicodeData.txt` lists none. The crate
/// records that rather than silently standing in for it.
fn decomposition(data: &Path, out: &mut String) {
    let text = read(&data.join("UnicodeData.txt"));
    let mut direct: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split(';').collect();
        if fields.len() < 6 {
            continue;
        }
        let mapping = fields[5].trim();
        if mapping.is_empty() || mapping.starts_with('<') {
            continue;
        }
        let code = hex(fields[0]);
        let parts: Vec<u32> = mapping.split_whitespace().map(hex).collect();
        assert!(
            !parts.is_empty(),
            "UnicodeData.txt has an empty decomposition for {code:#x}"
        );
        direct.insert(code, parts);
    }
    assert!(
        !direct.is_empty(),
        "UnicodeData.txt yielded no canonical decompositions"
    );

    let mut expanded: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (code, parts) in &direct {
        let mut full = Vec::new();
        for part in parts {
            expand(*part, &direct, 0, &mut full);
        }
        assert!(
            full.len() > 1 || full.first() != Some(code),
            "{code:#x} decomposes to itself"
        );
        expanded.insert(*code, full);
    }

    out.push_str("/// Every canonical decomposition the vendored UCD states, fully expanded.\n");
    out.push_str("pub(crate) const CANONICAL_DECOMPOSITION: &[(char, &[char])] = &[\n");
    for (code, parts) in &expanded {
        let _ = write!(out, "    ('\\u{{{code:04X}}}', &[");
        for part in parts {
            let _ = write!(out, "'\\u{{{part:04X}}}', ");
        }
        out.push_str("]),\n");
    }
    out.push_str("];\n");
}

/// `Canonical_Combining_Class` where it is not 0, from field 3 of
/// `UnicodeData.txt`, as merged ranges of one class.
///
/// The Unicode Standard's §3.11 orders a decomposed run's marks by it: D108's
/// reorderable pair is two adjacent characters whose first class is greater
/// than the second and the second not 0, and the Canonical Ordering Algorithm
/// exchanges such pairs until none is left. A class of 0 — every starter, and
/// every code point the file does not list — is never moved, so only the
/// others are compiled. A range row of the file (`<..., First>` and its
/// `Last>`) carries class 0, and one that took another class stops the build
/// rather than being read as its two ends.
fn combining_classes(data: &Path, out: &mut String) {
    let text = read(&data.join("UnicodeData.txt"));
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split(';').collect();
        let (Some(code), Some(name), Some(class)) = (fields.first(), fields.get(1), fields.get(3))
        else {
            continue;
        };
        let class: u8 = class
            .trim()
            .parse()
            .unwrap_or_else(|e| panic!("{class:?} at {code} is not a combining class ({e})"));
        if class == 0 {
            continue;
        }
        assert!(
            !name.ends_with(", First>") && !name.ends_with(", Last>"),
            "UnicodeData.txt has a range of combining class {class} at {code}"
        );
        map.insert(hex(code), class.to_string());
    }
    assert!(
        map.get(&0x0301).map(String::as_str) == Some("230")
            && map.get(&0x1A60).map(String::as_str) == Some("9"),
        "UnicodeData.txt yielded no combining classes for U+0301 and U+1A60"
    );
    let merged = ranges(&map);
    let mut body = String::new();
    for (first, last, class) in &merged {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}, {class}),");
    }
    let _ = writeln!(
        out,
        "/// The {} ranges of one non-zero `Canonical_Combining_Class`, {} code \
         points, from field 3 of the vendored `UnicodeData.txt`, sorted.\n\
         pub(crate) static CANONICAL_COMBINING_CLASS: &[(u32, u32, u8)] = &[\n{body}];",
        merged.len(),
        map.len()
    );
}

/// The characters whose `General_Category` is `Ps` (an opening bracket, or a
/// low-9 quotation mark) or `Pi` (an initial quotation mark), from field 2 of
/// `UnicodeData.txt`, sorted.
///
/// `bidi::drawn_direction`'s comma tie-break needs the one fact
/// `Bidi_Class` does not carry: whether a mark *opens* something. Every one of
/// these is `ON`, as `)` and `?` are, and only a mark that closes can trail a
/// left-to-right reading. `BidiBrackets.txt`'s opening brackets are all here
/// (a test in `unicode.rs` asserts it), and so are the quotation marks, which
/// that file does not list.
///
/// No range row of the file (`<..., First>`, `<..., Last>`) is punctuation,
/// and one that became punctuation stops the build rather than being read as
/// its two end points.
fn opening_punctuation(data: &Path, out: &mut String) {
    let text = read(&data.join("UnicodeData.txt"));
    let mut codes = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split(';').collect();
        let (Some(code), Some(name), Some(category)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        if !matches!(*category, "Ps" | "Pi") {
            continue;
        }
        assert!(
            !name.ends_with(", First>") && !name.ends_with(", Last>"),
            "UnicodeData.txt has a range of {category} at {code}"
        );
        codes.push(hex(code));
    }
    assert!(
        codes.windows(2).all(|pair| pair[0] < pair[1]),
        "UnicodeData.txt is not sorted"
    );
    assert!(
        !codes.is_empty(),
        "UnicodeData.txt yielded no opening punctuation"
    );
    let mut body = String::new();
    for code in &codes {
        let _ = writeln!(body, "    {code:#x},");
    }
    let _ = writeln!(
        out,
        "/// The {} characters whose `General_Category` is `Ps` or `Pi`, from the \
         vendored UCD, sorted.\n\
         pub(crate) static OPENING_PUNCTUATION: &[u32] = &[\n{body}];",
        codes.len()
    );
}

/// The characters whose `General_Category` is a mark — `Mn`, `Mc` or `Me` —
/// from field 2 of `UnicodeData.txt`, as merged ranges.
///
/// UAX #50 §3.2.1 orients a grapheme cluster as a whole, and a mark is what
/// continues one: the cluster takes its first character's orientation, or
/// `U` where it holds an enclosing mark, which is why `Me` is kept apart from
/// the other two. As with [`opening_punctuation`], a range row of the file
/// that became a mark stops the build rather than being read as its two
/// ends.
fn marks(data: &Path, out: &mut String) {
    let text = read(&data.join("UnicodeData.txt"));
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split(';').collect();
        let (Some(code), Some(name), Some(category)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        if !matches!(*category, "Mn" | "Mc" | "Me") {
            continue;
        }
        assert!(
            !name.ends_with(", First>") && !name.ends_with(", Last>"),
            "UnicodeData.txt has a range of {category} at {code}"
        );
        map.insert(hex(code), (*category).to_string());
    }
    assert!(
        map.values().any(|category| category == "Me"),
        "UnicodeData.txt yielded no enclosing mark"
    );
    emit(out, "MARKS", "MarkCategory", &ranges(&map));
}

/// The five `General_Category` values the Universal Shaping Engine's
/// *Character classification* reads — `Lo`, `Po`, `So`, `Sc` and `Zs` — from
/// field 2 of `UnicodeData.txt`, as merged ranges.
///
/// Only those five, because they are the only ones the classification table
/// names besides the marks, which [`marks`] already compiles: `Lo` splits a
/// dependent sign that is a letter of its own from one that is a mark, `Po`
/// makes a standalone base, `So` and `Sc` a symbol and `Zs` an other. A range
/// row of the file (`<CJK Ideograph, First>` and its `Last>`) is a run of `Lo`
/// and is expanded, which is why this reads the rows in pairs rather than
/// refusing them as [`marks`] does.
fn general_classes(data: &Path, out: &mut String) {
    let text = read(&data.join("UnicodeData.txt"));
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    let mut opened: Option<(u32, String)> = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split(';').collect();
        let (Some(code), Some(name), Some(category)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        let code = hex(code);
        if name.ends_with(", First>") {
            opened = Some((code, (*category).to_string()));
            continue;
        }
        let first = if name.ends_with(", Last>") {
            let (first, opening) = opened.take().unwrap_or_else(|| {
                panic!("UnicodeData.txt closes a range it never opened at {code:#x}")
            });
            assert_eq!(
                &opening, category,
                "UnicodeData.txt's range ending at {code:#x} changes category"
            );
            first
        } else {
            code
        };
        if !matches!(*category, "Lo" | "Po" | "So" | "Sc" | "Zs") {
            continue;
        }
        for code in first..=code {
            map.insert(code, (*category).to_string());
        }
    }
    for wanted in ["Lo", "Po", "So", "Sc", "Zs"] {
        assert!(
            map.values().any(|category| category == wanted),
            "UnicodeData.txt yielded no {wanted}"
        );
    }
    emit(out, "GENERAL_CLASSES", "GeneralClass", &ranges(&map));
}

/// The cased letters' `General_Category` — `Ll`, `Lu` and `Lt` — from field
/// 2 of `UnicodeData.txt`, as merged ranges: what metric-matched substitution
/// scales a glyph's height by (`docs/design/metric-substitution.md`).
///
/// As with [`marks`], a range row of the file that became a cased letter
/// stops the build rather than being read as its two end points: no range
/// row is one today.
fn letter_cases(data: &Path, out: &mut String) {
    let text = read(&data.join("UnicodeData.txt"));
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<&str> = line.split(';').collect();
        let (Some(code), Some(name), Some(category)) =
            (fields.first(), fields.get(1), fields.get(2))
        else {
            continue;
        };
        if !matches!(*category, "Ll" | "Lu" | "Lt") {
            continue;
        }
        assert!(
            !name.ends_with(", First>") && !name.ends_with(", Last>"),
            "UnicodeData.txt has a range of {category} at {code}"
        );
        map.insert(hex(code), (*category).to_string());
    }
    for wanted in ["Ll", "Lu", "Lt"] {
        assert!(
            map.values().any(|category| category == wanted),
            "UnicodeData.txt yielded no {wanted}"
        );
    }
    emit(out, "LETTER_CASES", "LetterCase", &ranges(&map));
}

/// UAX #50's `Vertical_Orientation`, with the file's `@missing` default
/// applied first, so every code point has a value.
///
/// The header states the default in prose as well as in its one `@missing`
/// line — every code point the data section does not list is `R` — and the
/// unassigned code points that default to `U` (the CJK blocks, the private
/// use areas and the rest the header names) are listed as data rows of their
/// own, so applying the line and then the rows is the whole property.
fn vertical_orientation(data: &Path, out: &mut String) {
    let path = data.join("VerticalOrientation.txt");
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    let defaults = missing(&path);
    assert_eq!(
        defaults,
        vec![(0, 0x0010_FFFF, "R".to_string())],
        "VerticalOrientation.txt's @missing line is not the one UAX #50 states"
    );
    for (first, last, value) in &defaults {
        for code in *first..=*last {
            map.insert(code, value.clone());
        }
    }
    for (first, last, values) in rows(&path) {
        for code in first..=last {
            map.insert(code, values[0].clone());
        }
    }
    let merged = ranges(&map);
    assert_eq!(
        merged.first().map(|r| r.0),
        Some(0),
        "the Vertical_Orientation table does not start at U+0000"
    );
    assert_eq!(
        merged.last().map(|r| r.1),
        Some(0x0010_FFFF),
        "the Vertical_Orientation table does not reach U+10FFFF"
    );
    emit(out, "VERTICAL_ORIENTATION", "VerticalOrientation", &merged);
}

/// `Default_Ignorable_Code_Point`, from `DerivedCoreProperties.txt`, as
/// merged ranges.
///
/// UAX #44's derived property: the characters a renderer draws nothing for
/// unless it has a particular use for them — the joiners, the variation
/// selectors, the soft hyphen, the bidirectional formatting characters, the
/// grapheme joiner, and the unassigned code points reserved for more of them.
/// The file lists the property outright, its reservations included, so it is
/// read as written and nothing is derived again here from
/// `Other_Default_Ignorable_Code_Point`, `General_Category` or `White_Space`.
/// The file's other properties, and its three-field `InCB` rows, are not this
/// one and are passed over; a file that yields none of it stops the build
/// rather than compiling an empty table.
fn default_ignorable(data: &Path, out: &mut String) {
    let mut map: BTreeMap<u32, String> = BTreeMap::new();
    for (first, last, values) in rows(&data.join("DerivedCoreProperties.txt")) {
        if values.len() == 1 && values[0] == "Default_Ignorable_Code_Point" {
            for code in first..=last {
                map.insert(code, String::new());
            }
        }
    }
    assert!(
        map.contains_key(&0x200C) && map.contains_key(&0x200D),
        "DerivedCoreProperties.txt yielded no Default_Ignorable_Code_Point rows \
         holding the two joiners"
    );
    let merged = ranges(&map);
    let mut body = String::new();
    for (first, last, _) in &merged {
        let _ = writeln!(body, "    ({first:#x}, {last:#x}),");
    }
    let _ = writeln!(
        out,
        "/// The {} ranges of `Default_Ignorable_Code_Point`, {} code points, \
         from the vendored `DerivedCoreProperties.txt`, sorted.\n\
         pub(crate) static DEFAULT_IGNORABLE: &[(u32, u32)] = &[\n{body}];",
        merged.len(),
        map.len()
    );
}

/// One character's canonical decomposition, appended to `out`.
///
/// The depth cap is a bound rather than a guess: the UCD states that
/// canonical decomposition terminates, and a file that made it cycle should
/// fail the build rather than exhaust the stack (ruling 1's posture, applied
/// to a build script).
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

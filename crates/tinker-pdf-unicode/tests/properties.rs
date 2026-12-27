//! Every property this crate answers from a table, at every code point, held
//! to the vendored file it was compiled from — read here, by this file's own
//! parser, not by `build.rs`'s.
//!
//! `build.rs` writes each table as runs and `unicode.rs` decodes them at first
//! use, the smallest form after gzip, which is what a wasm build ships. A form
//! is a place for an off-by-one to hide — a run one code point short, a value
//! index one along, the last run of a set dropped — and the conformance files
//! reach only the code points their cases name. So each property is asked of
//! all 1 114 112 code points here, the surrogates included, and compared with
//! what its file says.

use tinker_pdf_unicode::unicode::{
    combining_class, east_asian_width, grapheme_break, indic_conjunct_break, is_case_ignorable,
    is_cased, is_combining, is_emoji_presentation, is_extended_pictographic, is_final_punctuation,
    is_initial_punctuation, is_letter_or_number, is_lowercase, is_mark, is_math,
    is_math_or_other_symbol, is_other_number, is_punctuation_or_symbol, is_soft_dotted,
    is_unassigned, line_break_class, to_full_width, CaseContext, LanguageCase, LANGUAGE_CASES,
};

const CODE_POINTS: usize = 0x11_0000;

/// One vendored file's rows, `(first, last, fields after the code points)`.
fn rows(name: &str) -> Vec<(usize, usize, Vec<String>)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data/ucd")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut out = Vec::new();
    for line in text.lines() {
        let data = line.split('#').next().unwrap_or("");
        let fields: Vec<&str> = data.split(';').map(str::trim).collect();
        if fields.len() < 2 || fields[0].is_empty() {
            continue;
        }
        let (first, last) = match fields[0].split_once("..") {
            Some((a, b)) => (a, b),
            None => (fields[0], fields[0]),
        };
        let code = |hex: &str| usize::from_str_radix(hex, 16).expect("a code point");
        out.push((
            code(first),
            code(last),
            fields[1..].iter().map(|f| (*f).to_owned()).collect(),
        ));
    }
    assert!(!out.is_empty(), "{name} has no rows");
    out
}

/// Each code point's value of an enumerated property, `default` where no row
/// names one; `pick` reads a row's value, `None` for a row of another
/// property.
fn values(name: &str, default: &str, pick: impl Fn(&[String]) -> Option<String>) -> Vec<String> {
    let mut out = vec![default.to_owned(); CODE_POINTS];
    for (first, last, fields) in rows(name) {
        if let Some(value) = pick(&fields) {
            for slot in &mut out[first..=last] {
                slot.clone_from(&value);
            }
        }
    }
    out
}

/// Each code point's membership of a binary property.
fn members(name: &str, wanted: impl Fn(&[String]) -> bool) -> Vec<bool> {
    let mut out = vec![false; CODE_POINTS];
    for (first, last, fields) in rows(name) {
        if wanted(&fields) {
            for slot in &mut out[first..=last] {
                *slot = true;
            }
        }
    }
    out
}

/// Every code point that is a `char`, with its index.
fn characters() -> impl Iterator<Item = (usize, char)> {
    (0..CODE_POINTS).filter_map(|code| char::from_u32(code as u32).map(|c| (code, c)))
}

/// The first code points where `ours` and `file` disagree, at most ten.
fn disagreements<T: PartialEq + std::fmt::Debug>(
    what: &str,
    ours: impl Fn(char) -> T,
    file: impl Fn(usize) -> T,
) -> Vec<String> {
    characters()
        .filter(|&(code, c)| ours(c) != file(code))
        .take(10)
        .map(|(code, c)| {
            format!(
                "{what} U+{code:04X}: ours {:?}, the file's {:?}",
                ours(c),
                file(code)
            )
        })
        .collect()
}

/// **The enumerated properties are their files'**, every code point:
/// `Line_Break` (unlisted `XX`), `East_Asian_Width` (unlisted `N`),
/// `Grapheme_Cluster_Break` (unlisted `Other`, `Regional_Indicator` as `RI`)
/// and `Indic_Conjunct_Break` (unlisted none), each variant named as its file
/// names the value.
#[test]
fn every_enumerated_property_is_its_files() {
    let first = |fields: &[String]| fields.first().cloned();
    let line_break = values("LineBreak.txt", "XX", first);
    let east_asian = values("EastAsianWidth.txt", "N", first);
    let grapheme = values("GraphemeBreakProperty.txt", "Other", |fields| {
        fields.first().map(|value| {
            if value == "Regional_Indicator" {
                "RI".to_owned()
            } else {
                value.clone()
            }
        })
    });
    let conjunct = values("DerivedCoreProperties.txt", "None", |fields| {
        (fields.first().map(String::as_str) == Some("InCB"))
            .then(|| fields.get(1).cloned())
            .flatten()
    });
    let mut wrong = Vec::new();
    wrong.extend(disagreements(
        "Line_Break",
        |c| format!("{:?}", line_break_class(c)),
        |code| line_break[code].clone(),
    ));
    wrong.extend(disagreements(
        "East_Asian_Width",
        |c| format!("{:?}", east_asian_width(c)),
        |code| east_asian[code].clone(),
    ));
    wrong.extend(disagreements(
        "Grapheme_Cluster_Break",
        |c| format!("{:?}", grapheme_break(c)),
        |code| grapheme[code].clone(),
    ));
    wrong.extend(disagreements(
        "Indic_Conjunct_Break",
        |c| indic_conjunct_break(c).map_or_else(|| "None".to_owned(), |v| format!("{v:?}")),
        |code| conjunct[code].clone(),
    ));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// **The fallback lookup's classes are their files'**, every code point
/// (`docs/design/fallback-faces.md`): `Emoji_Presentation` from
/// `emoji-data.txt`, `Math` from `DerivedCoreProperties.txt`, and the
/// categories `Sm` or `So` and `No` from `DerivedGeneralCategory.txt`, each
/// read here from the vendored file the build reads.
#[test]
fn every_fallback_class_is_its_files() {
    let category = values("DerivedGeneralCategory.txt", "Cn", |fields| {
        fields.first().cloned()
    });
    let presentation = members("emoji-data.txt", |fields| {
        fields.first().map(String::as_str) == Some("Emoji_Presentation")
    });
    let math = members("DerivedCoreProperties.txt", |fields| {
        fields.first().map(String::as_str) == Some("Math") && fields.len() == 1
    });
    let is = |code: usize, wanted: &[&str]| wanted.contains(&category[code].as_str());
    let mut wrong = Vec::new();
    wrong.extend(disagreements(
        "Emoji_Presentation",
        is_emoji_presentation,
        |code| presentation[code],
    ));
    wrong.extend(disagreements("Math", is_math, |code| math[code]));
    wrong.extend(disagreements("Sm or So", is_math_or_other_symbol, |code| {
        is(code, &["Sm", "So"])
    }));
    wrong.extend(disagreements("No", is_other_number, |code| {
        is(code, &["No"])
    }));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Each class holds something, so the test could not pass by reading
    // nothing.
    for (name, holds) in [
        ("Emoji_Presentation", is_emoji_presentation('\u{1F600}')),
        ("Math", is_math('\u{2211}')),
        ("Sm or So", is_math_or_other_symbol('\u{1D11E}')),
        ("No", is_other_number('\u{00B2}')),
    ] {
        assert!(holds, "{name} holds its known member");
    }
}

/// **The binary properties are their files'**, every code point: the general
/// categories the tables are cut from (`Cn`, `Mn`/`Mc`, `Mn`/`Mc`/`Me`, `Pi`,
/// `Pf`, `P*`/`S*`, `L*`/`N*`), `Extended_Pictographic`, and `Cased`,
/// `Case_Ignorable` and `Lowercase`.
#[test]
fn every_binary_property_is_its_files() {
    let category = values("DerivedGeneralCategory.txt", "Cn", |fields| {
        fields.first().cloned()
    });
    let core = |property: &'static str| {
        members("DerivedCoreProperties.txt", move |fields| {
            fields.first().map(String::as_str) == Some(property) && fields.len() == 1
        })
    };
    let pictographic = members("emoji-data.txt", |fields| {
        fields.first().map(String::as_str) == Some("Extended_Pictographic")
    });
    let (cased, ignorable, lowercase) = (core("Cased"), core("Case_Ignorable"), core("Lowercase"));
    let is = |code: usize, wanted: &[&str]| wanted.contains(&category[code].as_str());
    let starts = |code: usize, letters: &str| category[code].starts_with(|c| letters.contains(c));
    let mut wrong = Vec::new();
    wrong.extend(disagreements("Cn", is_unassigned, |code| is(code, &["Cn"])));
    wrong.extend(disagreements("Mn or Mc", is_combining, |code| {
        is(code, &["Mn", "Mc"])
    }));
    wrong.extend(disagreements("M", is_mark, |code| {
        is(code, &["Mn", "Mc", "Me"])
    }));
    wrong.extend(disagreements("Pi", is_initial_punctuation, |code| {
        is(code, &["Pi"])
    }));
    wrong.extend(disagreements("Pf", is_final_punctuation, |code| {
        is(code, &["Pf"])
    }));
    wrong.extend(disagreements("P or S", is_punctuation_or_symbol, |code| {
        starts(code, "PS")
    }));
    wrong.extend(disagreements("L or N", is_letter_or_number, |code| {
        starts(code, "LN")
    }));
    wrong.extend(disagreements(
        "Extended_Pictographic",
        is_extended_pictographic,
        |code| pictographic[code],
    ));
    wrong.extend(disagreements("Cased", is_cased, |code| cased[code]));
    wrong.extend(disagreements("Case_Ignorable", is_case_ignorable, |code| {
        ignorable[code]
    }));
    wrong.extend(disagreements("Lowercase", is_lowercase, |code| {
        lowercase[code]
    }));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// **What a casing's contexts and a full-width form are read from is the files'**, every code
/// point: `Soft_Dotted` in `PropList.txt`, and in `UnicodeData.txt` whether a character's
/// combining class is 0, 230 or another, and the forms that its `<wide>` and `<narrow>`
/// decompositions make a pair (`css-text-3` §2.1.1).
#[test]
fn every_property_that_a_text_is_transformed_by_is_its_files() {
    let soft_dotted = members("PropList.txt", |fields| fields[0] == "Soft_Dotted");
    let mut classes = vec!["Starter"; CODE_POINTS];
    let mut wide: Vec<Option<usize>> = vec![None; CODE_POINTS];
    let mut pairs = 0;
    for (code, _, fields) in rows("UnicodeData.txt") {
        classes[code] = match fields[2].as_str() {
            "0" => "Starter",
            "230" => "Above",
            _ => "Other",
        };
        let (tag, other) = fields[4].split_once(' ').unwrap_or_default();
        let other = || usize::from_str_radix(other, 16).expect("one code point");
        match tag {
            "<wide>" => wide[other()] = Some(code),
            "<narrow>" => wide[code] = Some(other()),
            _ => continue,
        }
        pairs += 1;
    }
    assert!(pairs > 200, "{pairs} pairs");
    let mut wrong = Vec::new();
    wrong.extend(disagreements("Soft_Dotted", is_soft_dotted, |code| {
        soft_dotted[code]
    }));
    wrong.extend(disagreements(
        "Canonical_Combining_Class",
        |c| format!("{:?}", combining_class(c)),
        |code| classes[code].to_owned(),
    ));
    wrong.extend(disagreements(
        "the full-width form",
        |c| to_full_width(c).map(|wide| wide as usize),
        |code| wide[code],
    ));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// **The rows of a language are the file's**, each with its own context.
#[test]
fn every_language_row_is_the_files() {
    let codes = |field: &str| -> String {
        let code = |hex| u32::from_str_radix(hex, 16).expect("a code point");
        let character = |hex| char::from_u32(code(hex)).expect("a character");
        field.split_whitespace().map(character).collect()
    };
    let when = |context: Option<&str>| match context {
        None => CaseContext::Always,
        Some("After_Soft_Dotted") => CaseContext::AfterSoftDotted,
        Some("More_Above") => CaseContext::MoreAbove,
        Some("After_I") => CaseContext::AfterI,
        Some("Not_Before_Dot") => CaseContext::NotBeforeDot,
        Some(other) => panic!("{other}"),
    };
    let mut ours = LANGUAGE_CASES.iter();
    for (code, _, fields) in rows("SpecialCasing.txt") {
        let mut condition = fields.get(3).map_or("", String::as_str).split_whitespace();
        let Some(language) = condition.next().filter(|word| word.len() == 2) else {
            continue;
        };
        let LanguageCase {
            language: named,
            code: of,
            when: context,
            lower,
            title,
            upper,
        } = ours.next().expect("as many rows");
        assert_eq!((*named, *of as usize), (language, code));
        assert_eq!(*context, when(condition.next()), "{code:x} {language}");
        let file = [0, 1, 2].map(|field| codes(&fields[field]));
        assert_eq!([lower, title, upper].map(|own| (*own).to_owned()), file);
    }
    assert_eq!(ours.next(), None);
    assert_eq!(LANGUAGE_CASES.len(), 15);
}

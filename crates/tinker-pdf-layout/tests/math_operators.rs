//! The operator dictionary against MathML Core's Appendix B.1: the compact
//! tables the specification prints and its algorithms over them, transcribed
//! here, and every character they could be asked about, asked of both.

use tinker_pdf_layout::math::operators::{lookup, Entry, Form, DEFAULT};

/// A category of figure 26, by its letter, or one of its two defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Default,
    ForceDefault,
    Of(char),
}

/// Figure 26: a category's spaces in eighteenths of an em, which its
/// decimals are, and its properties.
fn values(category: Category) -> Entry {
    let entry = |lspace: u8, rspace: u8, properties: &str| Entry {
        lspace,
        rspace,
        stretchy: properties.contains("stretchy"),
        symmetric: properties.contains("symmetric"),
        largeop: properties.contains("largeop"),
        movablelimits: properties.contains("movablelimits"),
        ..DEFAULT
    };
    match category {
        Category::Default | Category::ForceDefault => entry(5, 5, ""),
        Category::Of('A') => entry(5, 5, "stretchy"),
        Category::Of('B') => entry(4, 4, ""),
        Category::Of('C') => entry(3, 3, ""),
        Category::Of('D' | 'E' | 'K') => entry(0, 0, ""),
        Category::Of('F' | 'G') => entry(0, 0, "stretchy symmetric"),
        Category::Of('H') => entry(3, 3, "symmetric largeop"),
        Category::Of('I') => entry(0, 0, "stretchy"),
        Category::Of('J') => entry(3, 3, "symmetric largeop movablelimits"),
        Category::Of('L') => entry(3, 0, ""),
        Category::Of('M') => entry(0, 3, ""),
        Category::Of(other) => panic!("figure 26 has no {other}"),
    }
}

/// Figure 24's `Operators_2_ascii_chars`.
const PAIRS: [&str; 18] = [
    "!!", "!=", "&&", "**", "*=", "++", "+=", "--", "-=", "->", "//", "/=", ":=", "<=", "<>", "==",
    ">=", "||",
];

/// Some characters, as runs from the first to the last.
type Ranges = &'static [(u32, u32)];

/// Figure 25: each category's form and characters, a pair of characters at
/// U+0320 and its place in [`PAIRS`].
#[rustfmt::skip]
const FIGURE_25: [(char, Form, Ranges); 13] = [
    (
        'A',
        Form::Infix,
        &[
            (0x2190, 0x2195), (0x219A, 0x21AE), (0x21B0, 0x21B5), (0x21B9, 0x21B9),
            (0x21BC, 0x21D5), (0x21DA, 0x21F0), (0x21F3, 0x21FF), (0x2794, 0x2794),
            (0x2799, 0x2799), (0x279B, 0x27A1), (0x27A5, 0x27A6), (0x27A8, 0x27AF),
            (0x27B1, 0x27B1), (0x27B3, 0x27B3), (0x27B5, 0x27B5), (0x27B8, 0x27B8),
            (0x27BA, 0x27BE), (0x27F0, 0x27F1), (0x27F4, 0x27FF), (0x2900, 0x2920),
            (0x2934, 0x2937), (0x2942, 0x2975), (0x297C, 0x297F), (0x2B04, 0x2B07),
            (0x2B0C, 0x2B11), (0x2B30, 0x2B3E), (0x2B40, 0x2B4C), (0x2B60, 0x2B65),
            (0x2B6A, 0x2B6D), (0x2B70, 0x2B73), (0x2B7A, 0x2B7D), (0x2B80, 0x2B87),
            (0x2B95, 0x2B95), (0x2BA0, 0x2BAF), (0x2BB8, 0x2BB8),
        ],
    ),
    (
        'B',
        Form::Infix,
        &[
            (0x002B, 0x002B), (0x002D, 0x002D), (0x00B1, 0x00B1), (0x00F7, 0x00F7),
            (0x0322, 0x0322), (0x2044, 0x2044), (0x2212, 0x2216), (0x2227, 0x222A),
            (0x2236, 0x2236), (0x2238, 0x2238), (0x228C, 0x228E), (0x2293, 0x2296),
            (0x2298, 0x2298), (0x229D, 0x229F), (0x22BB, 0x22BD), (0x22CE, 0x22CF),
            (0x22D2, 0x22D3), (0x2795, 0x2797), (0x29B8, 0x29B8), (0x29BC, 0x29BC),
            (0x29C4, 0x29C5), (0x29F5, 0x29FB), (0x2A1F, 0x2A2E), (0x2A38, 0x2A3A),
            (0x2A3E, 0x2A3E), (0x2A40, 0x2A4F), (0x2A51, 0x2A63), (0x2ADB, 0x2ADB),
            (0x2AF6, 0x2AF6), (0x2AFB, 0x2AFB), (0x2AFD, 0x2AFD),
        ],
    ),
    (
        'C',
        Form::Infix,
        &[
            (0x0025, 0x0025), (0x002A, 0x002A), (0x002E, 0x002E), (0x003F, 0x0040),
            (0x005E, 0x005E), (0x00B7, 0x00B7), (0x00D7, 0x00D7), (0x0323, 0x0323),
            (0x032E, 0x032E), (0x2022, 0x2022), (0x2043, 0x2043), (0x2217, 0x2219),
            (0x2240, 0x2240), (0x2297, 0x2297), (0x2299, 0x229B), (0x22A0, 0x22A1),
            (0x22BA, 0x22BA), (0x22C4, 0x22C7), (0x22C9, 0x22CC), (0x2305, 0x2306),
            (0x27CB, 0x27CB), (0x27CD, 0x27CD), (0x29C6, 0x29C8), (0x29D4, 0x29D7),
            (0x29E2, 0x29E2), (0x2A1D, 0x2A1E), (0x2A2F, 0x2A37), (0x2A3B, 0x2A3D),
            (0x2A3F, 0x2A3F), (0x2A50, 0x2A50), (0x2A64, 0x2A65), (0x2ADC, 0x2ADD),
            (0x2AFE, 0x2AFE),
        ],
    ),
    (
        'D',
        Form::Prefix,
        &[
            (0x0021, 0x0021), (0x002B, 0x002B), (0x002D, 0x002D), (0x00AC, 0x00AC),
            (0x00B1, 0x00B1), (0x0331, 0x0331), (0x2018, 0x2018), (0x201C, 0x201C),
            (0x2200, 0x2201), (0x2203, 0x2204), (0x2207, 0x2207), (0x2212, 0x2213),
            (0x221F, 0x2222), (0x2234, 0x2235), (0x223C, 0x223C), (0x22BE, 0x22BF),
            (0x2310, 0x2310), (0x2319, 0x2319), (0x2795, 0x2796), (0x27C0, 0x27C0),
            (0x299B, 0x29AF), (0x2AEC, 0x2AED),
        ],
    ),
    (
        'E',
        Form::Postfix,
        &[
            (0x0021, 0x0022), (0x0025, 0x0027), (0x0060, 0x0060), (0x00A8, 0x00A8),
            (0x00B0, 0x00B0), (0x00B2, 0x00B4), (0x00B8, 0x00B9), (0x02CA, 0x02CB),
            (0x02D8, 0x02DA), (0x02DD, 0x02DD), (0x0311, 0x0311), (0x0320, 0x0320),
            (0x0325, 0x0325), (0x0327, 0x0327), (0x0331, 0x0331), (0x2019, 0x201B),
            (0x201D, 0x201F), (0x2032, 0x2037), (0x2057, 0x2057), (0x20DB, 0x20DC),
            (0x23CD, 0x23CD),
        ],
    ),
    (
        'F',
        Form::Prefix,
        &[
            (0x0028, 0x0028), (0x005B, 0x005B), (0x007B, 0x007B), (0x007C, 0x007C),
            (0x2016, 0x2016), (0x2308, 0x2308), (0x230A, 0x230A), (0x2329, 0x2329),
            (0x2772, 0x2772), (0x27E6, 0x27E6), (0x27E8, 0x27E8), (0x27EA, 0x27EA),
            (0x27EC, 0x27EC), (0x27EE, 0x27EE), (0x2980, 0x2980), (0x2983, 0x2983),
            (0x2985, 0x2985), (0x2987, 0x2987), (0x2989, 0x2989), (0x298B, 0x298B),
            (0x298D, 0x298D), (0x298F, 0x298F), (0x2991, 0x2991), (0x2993, 0x2993),
            (0x2995, 0x2995), (0x2997, 0x2997), (0x2999, 0x2999), (0x29D8, 0x29D8),
            (0x29DA, 0x29DA), (0x29FC, 0x29FC),
        ],
    ),
    (
        'G',
        Form::Postfix,
        &[
            (0x0029, 0x0029), (0x005D, 0x005D), (0x007C, 0x007C), (0x007D, 0x007D),
            (0x2016, 0x2016), (0x2309, 0x2309), (0x230B, 0x230B), (0x232A, 0x232A),
            (0x2773, 0x2773), (0x27E7, 0x27E7), (0x27E9, 0x27E9), (0x27EB, 0x27EB),
            (0x27ED, 0x27ED), (0x27EF, 0x27EF), (0x2980, 0x2980), (0x2984, 0x2984),
            (0x2986, 0x2986), (0x2988, 0x2988), (0x298A, 0x298A), (0x298C, 0x298C),
            (0x298E, 0x298E), (0x2990, 0x2990), (0x2992, 0x2992), (0x2994, 0x2994),
            (0x2996, 0x2996), (0x2998, 0x2998), (0x2999, 0x2999), (0x29D9, 0x29D9),
            (0x29DB, 0x29DB), (0x29FD, 0x29FD),
        ],
    ),
    (
        'H',
        Form::Prefix,
        &[
            (0x222B, 0x2233), (0x2A0B, 0x2A1C),
        ],
    ),
    (
        'I',
        Form::Postfix,
        &[
            (0x005E, 0x005F), (0x007E, 0x007E), (0x00AF, 0x00AF), (0x02C6, 0x02C7),
            (0x02C9, 0x02C9), (0x02CD, 0x02CD), (0x02DC, 0x02DC), (0x02F7, 0x02F7),
            (0x0302, 0x0302), (0x203E, 0x203E), (0x2322, 0x2323), (0x23B4, 0x23B5),
            (0x23DC, 0x23E1),
        ],
    ),
    (
        'J',
        Form::Prefix,
        &[
            (0x220F, 0x2211), (0x22C0, 0x22C3), (0x2A00, 0x2A0A), (0x2A1D, 0x2A1E),
            (0x2AFC, 0x2AFC), (0x2AFF, 0x2AFF),
        ],
    ),
    (
        'K',
        Form::Infix,
        &[
            (0x002F, 0x002F), (0x005C, 0x005C), (0x005F, 0x005F), (0x2061, 0x2064),
            (0x2206, 0x2206),
        ],
    ),
    (
        'L',
        Form::Prefix,
        &[
            (0x2145, 0x2146), (0x2202, 0x2202), (0x221A, 0x221C),
        ],
    ),
    (
        'M',
        Form::Infix,
        &[
            (0x002C, 0x002C), (0x003A, 0x003A), (0x003B, 0x003B),
        ],
    ),
];

/// The algorithm to determine the category of an operator.
fn category(content: &str, form: Form) -> Category {
    // *"does not have length or 1 or 2"*, in UTF-16.
    let units = content.encode_utf16().count();
    if units != 1 && units != 2 {
        return Category::Default;
    }
    let chars: Vec<char> = content.chars().collect();
    let content = match *chars.as_slice() {
        [only] if units == 1 => {
            if matches!(u32::from(only), 0x0320..=0x03FF) {
                return Category::Default;
            }
            u32::from(only)
        }
        ['\u{1EEF0}' | '\u{1EEF1}'] if form == Form::Postfix => return Category::Of('I'),
        [first, '\u{0338}' | '\u{20D2}'] => u32::from(first),
        _ => match PAIRS.iter().position(|pair| *pair == content) {
            Some(at) => 0x0320 + at as u32,
            None => return Category::Default,
        },
    };
    if form == Form::Infix && matches!(content, 0x007C | 0x223C) {
        return Category::ForceDefault;
    }
    FIGURE_25
        .iter()
        .find(|(_, of, spans)| {
            *of == form
                && spans
                    .iter()
                    .any(|(first, last)| (*first..=*last).contains(&content))
        })
        .map_or(Category::Default, |(letter, ..)| Category::Of(*letter))
}

/// The algorithm for determining the properties of an embellished operator
/// (3.2.4.2), from the step that asks for its category.
fn properties(content: &str, form: Form, stated: bool) -> Entry {
    let mut found = category(content, form);
    if !stated {
        for form in [Form::Infix, Form::Postfix, Form::Prefix] {
            if found == Category::Default {
                found = category(content, form);
            }
        }
    }
    values(found)
}

fn without_fence(entry: Entry) -> Entry {
    Entry {
        fence: false,
        separator: false,
        ..entry
    }
}

/// Every character the figures' ranges could reach and some that they could
/// not, alone, struck out and barred, and every pair of ASCII characters that
/// are no letters: in each form, whether the form was the author's or its
/// place's.
#[test]
fn the_dictionary_answers_as_appendix_b_does() {
    let entries: u32 = FIGURE_25
        .iter()
        .flat_map(|(_, _, spans)| spans.iter())
        .map(|(first, last)| last - first + 1)
        .sum();
    assert_eq!(entries, 725, "figure 25 as printed");

    let singles = (0..=0x2FFF)
        .chain(0xFE30..=0xFE3F)
        .chain(0x1_EEE0..=0x1_EEFF)
        .filter_map(char::from_u32);
    let mut asked: Vec<String> = Vec::new();
    for c in singles {
        asked.push(c.to_string());
        // Not the characters whose places the compact encoding gives the pairs:
        // the algorithm passes over them alone and not struck out, where it
        // reads U+0320 as `!!`.
        if u32::from(c) <= 0xFFFF && !(0x0320..=0x03FF).contains(&u32::from(c)) {
            asked.push(format!("{c}\u{0338}"));
            asked.push(format!("{c}\u{20D2}"));
        }
    }
    let marks: Vec<char> = ('!'..='~').filter(char::is_ascii_punctuation).collect();
    for a in &marks {
        asked.extend(marks.iter().map(|b| format!("{a}{b}")));
    }
    asked.extend(["", "lim", "sin", "...", "dx"].map(str::to_owned));

    for text in &asked {
        for form in [Form::Infix, Form::Prefix, Form::Postfix] {
            for stated in [false, true] {
                assert_eq!(
                    without_fence(lookup(text, form, stated)),
                    properties(text, form, stated),
                    "{text:?} {form:?} stated {stated}"
                );
            }
        }
    }
}

/// Figure 24's `Operators_fence` and `Operators_separator`.
#[test]
fn fences_and_separators_are_the_ones_listed() {
    const FENCES: [(u32, u32); 16] = [
        (0x0028, 0x0029),
        (0x005B, 0x005B),
        (0x005D, 0x005D),
        (0x007B, 0x007D),
        // `||`, by its place in the pairs.
        (0x0331, 0x0331),
        (0x2016, 0x2016),
        (0x2018, 0x2019),
        (0x201C, 0x201D),
        (0x2308, 0x230B),
        (0x2329, 0x232A),
        (0x2772, 0x2773),
        (0x27E6, 0x27EF),
        (0x2980, 0x2980),
        (0x2983, 0x2999),
        (0x29D8, 0x29DB),
        (0x29FC, 0x29FD),
    ];
    let holds = |at: u32| {
        FENCES
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&at))
    };
    let any_form = |text: &str, of: fn(&Entry) -> bool| {
        [Form::Infix, Form::Prefix, Form::Postfix]
            .into_iter()
            .any(|form| of(&lookup(text, form, true)))
    };
    for c in (0..=0x2FFFu32).filter_map(char::from_u32) {
        let at = u32::from(c);
        let text = c.to_string();
        if !(0x0320..=0x03FF).contains(&at) {
            assert_eq!(any_form(&text, |entry| entry.fence), holds(at), "{text:?}");
        }
        assert_eq!(
            any_form(&text, |entry| entry.separator),
            matches!(at, 0x002C | 0x003B | 0x2063),
            "{text:?}"
        );
    }
    for (at, pair) in PAIRS.iter().enumerate() {
        assert_eq!(
            any_form(pair, |entry| entry.fence),
            holds(0x0320 + at as u32),
            "{pair}"
        );
    }
}

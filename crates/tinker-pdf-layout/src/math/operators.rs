//! What an operator is by default: MathML's operator dictionary, which way
//! each character stretches, and the characters a tall or wide one is built
//! from in a face that does not say.
//!
//! The dictionary is data: `data/mathml-operators/operator-dictionary.xml`,
//! the W3C's entity definitions' own (`THIRDPARTY.md`), compiled by `build.rs`
//! into runs of neighbouring characters that say the same. MathML Core's
//! Appendix B is generated from the same source, and [`lookup`] is its
//! algorithm (3.2.4.2, B.1). Two entries of the source are not B.1's, and
//! [`entry`] answers as B.1 does: U+002F SOLIDUS infix, which the source spaces
//! by four eighteenths of an em and Core by none, and `||` infix, which B.1's
//! tables leave out, so that one between two operands is looked up again as a
//! postfix.
//!
//! The two lists the appendix has no data file for, the characters that
//! stretch along the line (figure 28) and the assemblies of B.4, are written
//! out here from its tables.

use crate::metrics::StretchAxis;

/// Where an operator stands among its neighbours (3.2.4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Form {
    /// Between two operands.
    Infix,
    /// Before one.
    Prefix,
    /// After one.
    Postfix,
}

impl Form {
    /// The value of a `form` attribute, ASCII case-insensitively.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Form> {
        let name = name.trim();
        [
            ("infix", Form::Infix),
            ("prefix", Form::Prefix),
            ("postfix", Form::Postfix),
        ]
        .into_iter()
        .find(|(known, _)| name.eq_ignore_ascii_case(known))
        .map(|(_, form)| form)
    }
}

/// What the dictionary says of an operator in one form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The space before it, in eighteenths of an em.
    pub lspace: u8,
    /// The space after it, likewise.
    pub rspace: u8,
    /// Whether it grows to the size of what it stands beside.
    pub stretchy: bool,
    /// Whether it grows evenly about the mathematical axis.
    pub symmetric: bool,
    /// Whether it is drawn larger where the formula is displayed.
    pub largeop: bool,
    /// Whether its limits are set as scripts where the formula is not.
    pub movablelimits: bool,
    /// Whether it is a fence, such as a bracket.
    pub fence: bool,
    /// Whether it separates what it stands between, such as a comma.
    pub separator: bool,
}

/// What an operator the dictionary has no entry for is: five eighteenths of an
/// em either side and nothing else (B.1's category Default).
pub const DEFAULT: Entry = Entry {
    lspace: 5,
    rspace: 5,
    stretchy: false,
    symmetric: false,
    largeop: false,
    movablelimits: false,
    fence: false,
    separator: false,
};

/// The compiled dictionary: `CLASSES`, `RUNS` and `STRINGS`.
mod table {
    include!(concat!(env!("OUT_DIR"), "/math_operators.rs"));
}

/// The dictionary's entry for the operator `text` in `form`, if it has one.
///
/// A character followed by U+0338 COMBINING LONG SOLIDUS OVERLAY or U+20D2
/// COMBINING LONG VERTICAL LINE OVERLAY is what the character is (B.1).
#[must_use]
pub fn entry(text: &str, form: Form) -> Option<Entry> {
    let mut chars = text.chars();
    let class = match (chars.next()?, chars.next(), chars.next()) {
        (only, None | Some('\u{0338}' | '\u{20D2}'), None) => {
            if (only, form) == ('/', Form::Infix) {
                return Some(Entry {
                    lspace: 0,
                    rspace: 0,
                    ..DEFAULT
                });
            }
            let key = (form as u8, u32::from(only));
            // The last run that starts at or before the character.
            let at = table::RUNS.partition_point(|run| (run.2, run.0) <= key);
            let run = table::RUNS.get(at.checked_sub(1)?)?;
            (run.2 == key.0 && key.1 - run.0 < u32::from(run.1)).then_some(run.3)?
        }
        (_, Some(_), None) if (text, form) != ("||", Form::Infix) => {
            table::STRINGS
                .iter()
                .find(|(known, known_form, _)| *known == text && *known_form == form as u8)?
                .2
        }
        _ => return None,
    };
    let (lspace, rspace, properties) = *table::CLASSES.get(usize::from(class))?;
    let has = |bit: u8| properties & bit != 0;
    Some(Entry {
        lspace,
        rspace,
        stretchy: has(1),
        symmetric: has(2),
        largeop: has(4),
        movablelimits: has(8),
        fence: has(16),
        separator: has(32),
    })
}

/// What an operator in `form` is (3.2.4.2): the entry for the form, or, unless
/// the author named the form, for the first of infix, postfix and prefix the
/// dictionary has.
#[must_use]
pub fn lookup(text: &str, form: Form, stated: bool) -> Entry {
    let others: &[Form] = if stated {
        &[]
    } else {
        &[Form::Infix, Form::Postfix, Form::Prefix]
    };
    entry(text, form)
        .or_else(|| others.iter().find_map(|form| entry(text, *form)))
        .unwrap_or(DEFAULT)
}

/// Which way a character stretches (B.1's intrinsic stretch axis).
#[must_use]
pub fn axis(c: char) -> StretchAxis {
    let at = INLINE.partition_point(|(first, _)| *first <= c);
    match at.checked_sub(1).and_then(|at| INLINE.get(at)) {
        Some((_, last)) if c <= *last => StretchAxis::Inline,
        _ => StretchAxis::Block,
    }
}

/// The characters of figure 28, as runs from the first to the last.
#[rustfmt::skip]
static INLINE: [(char, char); 92] = [
    ('\u{003D}', '\u{003D}'), ('\u{005E}', '\u{005F}'), ('\u{007E}', '\u{007E}'),
    ('\u{00AF}', '\u{00AF}'), ('\u{02C6}', '\u{02C7}'), ('\u{02C9}', '\u{02C9}'),
    ('\u{02CD}', '\u{02CD}'), ('\u{02DC}', '\u{02DC}'), ('\u{02F7}', '\u{02F7}'),
    ('\u{0302}', '\u{0302}'), ('\u{0332}', '\u{0332}'), ('\u{203E}', '\u{203E}'),
    ('\u{20D0}', '\u{20D1}'), ('\u{20D6}', '\u{20D7}'), ('\u{20E1}', '\u{20E1}'),
    ('\u{2190}', '\u{2190}'), ('\u{2192}', '\u{2192}'), ('\u{2194}', '\u{2194}'),
    ('\u{2198}', '\u{219E}'), ('\u{21A0}', '\u{21A0}'), ('\u{21A2}', '\u{21A4}'),
    ('\u{21A6}', '\u{21A6}'), ('\u{21A9}', '\u{21AE}'), ('\u{21B4}', '\u{21B4}'),
    ('\u{21B9}', '\u{21B9}'), ('\u{21BC}', '\u{21BD}'), ('\u{21C0}', '\u{21C1}'),
    ('\u{21C4}', '\u{21C4}'), ('\u{21C6}', '\u{21C7}'), ('\u{21C9}', '\u{21C9}'),
    ('\u{21CB}', '\u{21D0}'), ('\u{21D2}', '\u{21D2}'), ('\u{21D4}', '\u{21D4}'),
    ('\u{21DA}', '\u{21DD}'), ('\u{21E0}', '\u{21E0}'), ('\u{21E2}', '\u{21E2}'),
    ('\u{21E4}', '\u{21E6}'), ('\u{21E8}', '\u{21E8}'), ('\u{21F0}', '\u{21F0}'),
    ('\u{21F4}', '\u{21F4}'), ('\u{21F6}', '\u{21FF}'), ('\u{2322}', '\u{2323}'),
    ('\u{23B4}', '\u{23B5}'), ('\u{23DC}', '\u{23E1}'), ('\u{2500}', '\u{2500}'),
    ('\u{2794}', '\u{2794}'), ('\u{2799}', '\u{2799}'), ('\u{279B}', '\u{27A1}'),
    ('\u{27A5}', '\u{27A6}'), ('\u{27A8}', '\u{27AF}'), ('\u{27B1}', '\u{27B1}'),
    ('\u{27B3}', '\u{27B3}'), ('\u{27B5}', '\u{27B5}'), ('\u{27B8}', '\u{27B8}'),
    ('\u{27BA}', '\u{27BE}'), ('\u{27F4}', '\u{27FF}'), ('\u{2900}', '\u{2907}'),
    ('\u{290C}', '\u{2911}'), ('\u{2914}', '\u{2920}'), ('\u{2942}', '\u{2948}'),
    ('\u{294A}', '\u{294B}'), ('\u{294E}', '\u{294E}'), ('\u{2950}', '\u{2950}'),
    ('\u{2952}', '\u{2953}'), ('\u{2956}', '\u{2957}'), ('\u{295A}', '\u{295B}'),
    ('\u{295E}', '\u{295F}'), ('\u{2962}', '\u{2962}'), ('\u{2964}', '\u{2964}'),
    ('\u{2966}', '\u{296D}'), ('\u{2970}', '\u{2975}'), ('\u{297C}', '\u{297D}'),
    ('\u{2B04}', '\u{2B05}'), ('\u{2B0C}', '\u{2B0C}'), ('\u{2B30}', '\u{2B3E}'),
    ('\u{2B40}', '\u{2B4C}'), ('\u{2B60}', '\u{2B60}'), ('\u{2B62}', '\u{2B62}'),
    ('\u{2B64}', '\u{2B64}'), ('\u{2B6A}', '\u{2B6A}'), ('\u{2B6C}', '\u{2B6C}'),
    ('\u{2B70}', '\u{2B70}'), ('\u{2B72}', '\u{2B72}'), ('\u{2B7A}', '\u{2B7A}'),
    ('\u{2B7C}', '\u{2B7C}'), ('\u{2B80}', '\u{2B80}'), ('\u{2B82}', '\u{2B82}'),
    ('\u{2B84}', '\u{2B84}'), ('\u{2B86}', '\u{2B86}'), ('\u{2B95}', '\u{2B95}'),
    ('\u{FE35}', '\u{FE38}'), ('\u{1EEF0}', '\u{1EEF1}'),
];

/// The characters one is built from where the face does not say how it grows
/// (B.4): the axis, the part that repeats, and the ends it repeats between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pieces {
    /// Which way what they build grows.
    pub axis: StretchAxis,
    /// The part that repeats.
    pub extender: char,
    /// The left or the bottom end.
    pub start: char,
    /// What stands in the middle, for a brace.
    pub middle: Option<char>,
    /// The right or the top end.
    pub end: Option<char>,
}

/// B.4's row for a character, if it has one.
#[must_use]
pub fn pieces(c: char) -> Option<Pieces> {
    let at = PIECES.partition_point(|row| row.0 < c);
    let &(_, axis, extender, start, middle, end) = PIECES.get(at).filter(|row| row.0 == c)?;
    Some(Pieces {
        axis,
        extender,
        start,
        middle,
        end,
    })
}

type PiecesRow = (char, StretchAxis, char, char, Option<char>, Option<char>);

/// B.4's table: base character, axis, extender, bottom or left, middle, top or
/// right.
#[rustfmt::skip]
static PIECES: [PiecesRow; 41] = [
    ('\u{0028}', StretchAxis::Block, '\u{239C}', '\u{239D}', None, Some('\u{239B}')),
    ('\u{0029}', StretchAxis::Block, '\u{239F}', '\u{23A0}', None, Some('\u{239E}')),
    ('\u{003D}', StretchAxis::Inline, '\u{003D}', '\u{003D}', None, None),
    ('\u{005B}', StretchAxis::Block, '\u{23A2}', '\u{23A3}', None, Some('\u{23A1}')),
    ('\u{005D}', StretchAxis::Block, '\u{23A5}', '\u{23A6}', None, Some('\u{23A4}')),
    ('\u{005F}', StretchAxis::Inline, '\u{005F}', '\u{005F}', None, None),
    ('\u{007B}', StretchAxis::Block, '\u{23AA}', '\u{23A9}', Some('\u{23A8}'), Some('\u{23A7}')),
    ('\u{007C}', StretchAxis::Block, '\u{007C}', '\u{007C}', None, None),
    ('\u{007D}', StretchAxis::Block, '\u{23AA}', '\u{23AD}', Some('\u{23AC}'), Some('\u{23AB}')),
    ('\u{00AF}', StretchAxis::Inline, '\u{00AF}', '\u{00AF}', None, None),
    ('\u{2016}', StretchAxis::Block, '\u{2016}', '\u{2016}', None, None),
    ('\u{203E}', StretchAxis::Inline, '\u{203E}', '\u{203E}', None, None),
    ('\u{2190}', StretchAxis::Inline, '\u{23AF}', '\u{2190}', None, Some('\u{23AF}')),
    ('\u{2191}', StretchAxis::Block, '\u{23D0}', '\u{23D0}', None, Some('\u{2191}')),
    ('\u{2192}', StretchAxis::Inline, '\u{23AF}', '\u{23AF}', None, Some('\u{2192}')),
    ('\u{2193}', StretchAxis::Block, '\u{23D0}', '\u{2193}', None, Some('\u{23D0}')),
    ('\u{2194}', StretchAxis::Inline, '\u{23AF}', '\u{2190}', None, Some('\u{2192}')),
    ('\u{2195}', StretchAxis::Block, '\u{23D0}', '\u{2193}', None, Some('\u{2191}')),
    ('\u{21A4}', StretchAxis::Inline, '\u{23AF}', '\u{2190}', None, Some('\u{22A3}')),
    ('\u{21A6}', StretchAxis::Inline, '\u{23AF}', '\u{22A2}', None, Some('\u{2192}')),
    ('\u{21BC}', StretchAxis::Inline, '\u{23AF}', '\u{21BC}', None, Some('\u{23AF}')),
    ('\u{21BD}', StretchAxis::Inline, '\u{23AF}', '\u{21BD}', None, Some('\u{23AF}')),
    ('\u{21C0}', StretchAxis::Inline, '\u{23AF}', '\u{23AF}', None, Some('\u{21C0}')),
    ('\u{21C1}', StretchAxis::Inline, '\u{23AF}', '\u{23AF}', None, Some('\u{21C1}')),
    ('\u{2223}', StretchAxis::Block, '\u{2223}', '\u{2223}', None, None),
    ('\u{2225}', StretchAxis::Block, '\u{2225}', '\u{2225}', None, None),
    ('\u{2308}', StretchAxis::Block, '\u{23A2}', '\u{23A2}', None, Some('\u{23A1}')),
    ('\u{2309}', StretchAxis::Block, '\u{23A5}', '\u{23A5}', None, Some('\u{23A4}')),
    ('\u{230A}', StretchAxis::Block, '\u{23A2}', '\u{23A3}', None, None),
    ('\u{230B}', StretchAxis::Block, '\u{23A5}', '\u{23A6}', None, None),
    ('\u{23B0}', StretchAxis::Block, '\u{23AA}', '\u{23AD}', None, Some('\u{23A7}')),
    ('\u{23B1}', StretchAxis::Block, '\u{23AA}', '\u{23A9}', None, Some('\u{23AB}')),
    ('\u{27F5}', StretchAxis::Inline, '\u{23AF}', '\u{2190}', None, Some('\u{23AF}')),
    ('\u{27F6}', StretchAxis::Inline, '\u{23AF}', '\u{23AF}', None, Some('\u{2192}')),
    ('\u{27F7}', StretchAxis::Inline, '\u{23AF}', '\u{2190}', None, Some('\u{2192}')),
    ('\u{294E}', StretchAxis::Inline, '\u{23AF}', '\u{21BC}', None, Some('\u{21C0}')),
    ('\u{2950}', StretchAxis::Inline, '\u{23AF}', '\u{21BD}', None, Some('\u{21C1}')),
    ('\u{295A}', StretchAxis::Inline, '\u{23AF}', '\u{21BC}', None, Some('\u{22A3}')),
    ('\u{295B}', StretchAxis::Inline, '\u{23AF}', '\u{22A2}', None, Some('\u{21C0}')),
    ('\u{295E}', StretchAxis::Inline, '\u{23AF}', '\u{21BD}', None, Some('\u{22A3}')),
    ('\u{295F}', StretchAxis::Inline, '\u{23AF}', '\u{22A2}', None, Some('\u{21C1}')),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The three forms' entries of a few characters, read off the appendix's
    /// table, and the fallbacks an operator with none takes.
    #[test]
    fn an_operator_is_what_the_dictionary_says_in_its_form() {
        let plus = entry("+", Form::Infix).expect("infix plus");
        assert_eq!((plus.lspace, plus.rspace), (4, 4));
        assert_eq!(entry("+", Form::Prefix).expect("a sign").rspace, 0);
        assert_eq!(entry("+", Form::Postfix), None);
        let open = lookup("(", Form::Infix, false);
        assert!(open.stretchy && open.symmetric && open.fence);
        assert_eq!((open.lspace, open.rspace), (0, 0), "found as a prefix");
        assert_eq!(lookup("(", Form::Infix, true), DEFAULT, "but not when told");
        let sum = lookup("\u{2211}", Form::Prefix, false);
        assert!(sum.largeop && sum.movablelimits && sum.symmetric && !sum.stretchy);
        assert!(lookup(",", Form::Infix, false).separator);
        assert_eq!(lookup("x", Form::Infix, false), DEFAULT);
        assert_eq!(lookup("", Form::Infix, false), DEFAULT);
        assert_eq!(lookup("lim", Form::Prefix, false), DEFAULT);
        // Two characters: a string of its own, and a struck-out character.
        assert_eq!(entry("&&", Form::Infix).map(|e| e.lspace), Some(4));
        assert_eq!(
            entry("=\u{0338}", Form::Infix),
            entry("=", Form::Infix),
            "not equal is spaced as equal"
        );
        assert_eq!(entry("/", Form::Infix).map(|e| e.lspace), Some(0));
    }

    #[test]
    fn arrows_stretch_along_the_line_and_fences_across_it() {
        for c in "=\u{2192}\u{21D2}\u{23DE}\u{203E}^\u{1EEF1}".chars() {
            assert_eq!(axis(c), StretchAxis::Inline, "{c}");
        }
        for c in "(|\u{2191}\u{221A}\u{2211}\u{2193}x\u{2195}\u{1EEF2}".chars() {
            assert_eq!(axis(c), StretchAxis::Block, "{c}");
        }
        assert!(INLINE.windows(2).all(|pair| pair[0].1 < pair[1].0));
    }

    #[test]
    fn a_brace_has_a_middle_and_a_ceiling_no_foot() {
        let brace = pieces('{').expect("a brace is built");
        assert_eq!(brace.axis, StretchAxis::Block);
        assert_eq!(brace.middle, Some('\u{23A8}'));
        let ceiling = pieces('\u{2308}').expect("a ceiling is built");
        assert_eq!((ceiling.start, ceiling.extender), ('\u{23A2}', '\u{23A2}'));
        assert_eq!(pieces('\u{221A}'), None);
        assert!(PIECES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (c, axis_of, ..) in PIECES {
            assert_eq!(axis(c), axis_of, "{c} stretches the way it is built");
        }
    }
}

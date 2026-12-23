//! What a block or a line of a page is, by how it is set and what it opens
//! with: the rules `docs/design/markdown-export.md` states once, for the
//! export and for whatever else classifies the same blocks.

use tinker_pdf_cos::ListNumbering;

/// How the items of a list are numbered, in letters of either case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Numbering {
    /// `1`, `2`, `3`.
    Decimal,
    /// `a`, `b`, `c`, and after `z`, `aa`.
    Alphabetic,
    /// `i`, `ii`, `iii`.
    Roman,
}

impl Numbering {
    /// The numbering a list's `/ListNumbering` states (14.8.5.5), or `None`
    /// where it says no more than that there is one.
    pub(crate) fn stated(numbering: ListNumbering) -> Option<Numbering> {
        match numbering {
            ListNumbering::Decimal => Some(Numbering::Decimal),
            ListNumbering::UpperAlpha | ListNumbering::LowerAlpha => Some(Numbering::Alphabetic),
            ListNumbering::UpperRoman | ListNumbering::LowerRoman => Some(Numbering::Roman),
            _ => None,
        }
    }

    const ALL: [Numbering; 3] = [Numbering::Decimal, Numbering::Roman, Numbering::Alphabetic];

    /// The number `body` writes, a label with nothing about it.
    fn read(self, body: &str) -> Option<i32> {
        match self {
            Numbering::Decimal => {
                let digits = body.len() <= MAX_DIGITS && body.bytes().all(|b| b.is_ascii_digit());
                body.parse().ok().filter(|_| digits)
            }
            Numbering::Alphabetic => {
                let mut letters = body.bytes();
                let first = letters.next().filter(u8::is_ascii_alphabetic)?;
                let alike = letters.clone().all(|b| b == first) && body.len() <= MAX_ALPHABETIC;
                let place = i32::from(first.to_ascii_lowercase() - b'a') + 1;
                let times = i32::try_from(letters.len()).ok()?;
                // `aa` after `z`, as a word processor numbers on.
                alike.then(|| times * 26 + place)
            }
            Numbering::Roman => roman(body),
        }
    }
}

/// The most digits a list's number has: CommonMark's (5.2).
pub(crate) const MAX_DIGITS: usize = 9;

/// The most letters of an alphabetic number: `zz` is the fifty-second.
const MAX_ALPHABETIC: usize = 2;

/// The most letters of a roman number: `lxxxiii`, and every number under it.
const MAX_ROMAN: usize = 7;

/// The number `body` writes in roman numerals, of one case and in their one
/// form.
fn roman(body: &str) -> Option<i32> {
    const PARTS: [(&str, i32); 13] = [
        ("m", 1000),
        ("cm", 900),
        ("d", 500),
        ("cd", 400),
        ("c", 100),
        ("xc", 90),
        ("l", 50),
        ("xl", 40),
        ("x", 10),
        ("ix", 9),
        ("v", 5),
        ("iv", 4),
        ("i", 1),
    ];
    let one_case = body.bytes().all(|b| b.is_ascii_lowercase())
        || body.bytes().all(|b| b.is_ascii_uppercase());
    if body.is_empty() || body.len() > MAX_ROMAN || !one_case {
        return None;
    }
    let body = body.to_ascii_lowercase();
    let mut rest = body.as_str();
    let mut value = 0;
    for (part, worth) in PARTS {
        while let Some(after) = rest.strip_prefix(part) {
            (rest, value) = (after, value + worth);
        }
    }
    let mut written = String::new();
    let mut left = value;
    for (part, worth) in PARTS {
        while left >= worth {
            written.push_str(part);
            left -= worth;
        }
    }
    (rest.is_empty() && written == body).then_some(value)
}

/// What a label says with the marks about it taken off: `1` of `1.`, `(1)`,
/// `1)` and `1`, and the last of the numbers of `2.1.`.
fn body(label: &str) -> &str {
    let label = label.trim();
    let inner = label
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .or_else(|| label.strip_suffix(['.', ')']))
        .unwrap_or(label);
    match inner.rsplit_once('.') {
        Some((before, last))
            if before.bytes().all(|b| b.is_ascii_digit() || b == b'.') && !before.is_empty() =>
        {
            last
        }
        _ => inner,
    }
}

/// The number each of `labels` has, as the labels of one list: read as
/// `stated` says they are, or else as the first two of them follow one
/// another, or as the first reads by itself: one letter as that letter, but
/// `i`, which a list begins at, as the numeral. All `None` where the first is
/// no number.
pub(crate) fn numbered(labels: &[Option<&str>], stated: Option<Numbering>) -> Vec<Option<i32>> {
    let label = |at: usize| labels.get(at).copied().flatten().map(body);
    let reads = |numbering: &Numbering| label(0).and_then(|body| numbering.read(body));
    let goes_on = |numbering: &Numbering| {
        let second = label(1).and_then(|body| numbering.read(body));
        reads(numbering)
            .zip(second)
            .is_some_and(|(a, b)| a.checked_add(1) == Some(b))
    };
    let of = stated
        .or_else(|| Numbering::ALL.into_iter().find(goes_on))
        .or_else(|| {
            let mut others = Numbering::ALL;
            if label(0).is_some_and(|body| body.len() == 1 && !body.eq_ignore_ascii_case("i")) {
                others.reverse();
            }
            others
                .into_iter()
                .find(|numbering| reads(numbering).is_some())
        });
    (0..labels.len())
        .map(|at| of.and_then(|numbering| numbering.read(label(at)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(labels: &[&str]) -> Vec<Option<i32>> {
        let labels: Vec<Option<&str>> = labels.iter().map(|label| Some(*label)).collect();
        numbered(&labels, None)
    }

    #[test]
    fn a_label_reads_as_the_number_its_list_goes_on_from() {
        assert_eq!(read(&["1.", "2.", "3."]), [Some(1), Some(2), Some(3)]);
        assert_eq!(read(&["(7)", "(9)"]), [Some(7), Some(9)]);
        assert_eq!(read(&["a)", "b)"]), [Some(1), Some(2)]);
        assert_eq!(read(&["z.", "aa."]), [Some(26), Some(27)]);
        assert_eq!(read(&["2.1", "2.2."]), [Some(1), Some(2)]);
        // One letter is that letter or a numeral, as the list goes on.
        assert_eq!(read(&["i.", "ii."]), [Some(1), Some(2)]);
        assert_eq!(read(&["i.", "j."]), [Some(9), Some(10)]);
        assert_eq!(read(&["i."]), [Some(1)]);
        assert_eq!(read(&["v."]), [Some(22)]);
        assert_eq!(read(&["iv."]), [Some(4)]);
        assert_eq!(read(&["C.", "D."]), [Some(3), Some(4)]);
        // No numbers: a bullet, a word, a numeral in no form, too many digits.
        for label in ["\u{2022}", "Note", "iiii.", "1234567890.", "", "Iv."] {
            assert_eq!(read(&[label, "2."])[0], None, "{label}");
        }
    }

    #[test]
    fn a_stated_numbering_says_what_a_letter_is() {
        let labels = [Some("c."), Some("d.")];
        let roman = numbered(&labels, Some(Numbering::Roman));
        assert_eq!(roman, [Some(100), Some(500)]);
        assert_eq!(numbered(&labels, Some(Numbering::Decimal)), [None, None]);
        assert_eq!(numbered(&[], None), []);
    }
}

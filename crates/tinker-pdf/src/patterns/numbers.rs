//! The numbers of payment cards and of bank accounts, and the check digits that others have too.

use std::ops::Range;

use super::forms::Groups;
use super::text::Text;
use super::{Found, PatternKind};

/// The digits of `number`, or nothing where it has anything else.
pub(super) fn digits(number: &str) -> Vec<u32> {
    number.chars().filter_map(|own| own.to_digit(10)).collect()
}

/// Whether the last of `digits` is their check digit by the formula of Luhn (ISO/IEC 7812-1,
/// annex B): with every second one from the last but one doubled, and the two digits of what
/// that makes added, they come to a multiple of ten.
pub(super) fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = (digits.iter().rev().enumerate())
        .map(|(at, digit)| match at % 2 {
            0 => *digit,
            _ => digit * 2 / 10 + digit * 2 % 10,
        })
        .sum();
    sum % 10 == 0
}

/// The sum of `digits`, each times the weight that is at its place.
pub(super) fn weighed(digits: &[u32], weights: &[u32]) -> u32 {
    let pairs = digits.iter().zip(weights);
    pairs.map(|(digit, weight)| digit * weight).sum()
}

// ---- Cards ---------------------------------------------------------------------------------

/// The numbers that the card schemes have by what each begins with, from one to another, with
/// the lengths they are given in: the shortest, the longest.
const SCHEMES: [(&str, &str, usize, usize); 17] = [
    // Mir, and the second range of Mastercard.
    ("2200", "2204", 16, 19),
    ("2221", "2720", 16, 16),
    // Diners Club International.
    ("300", "305", 14, 19),
    ("3095", "3095", 14, 19),
    ("36", "36", 14, 19),
    ("38", "39", 14, 19),
    // American Express.
    ("34", "34", 15, 15),
    ("37", "37", 15, 15),
    // JCB.
    ("3528", "3589", 16, 19),
    // Visa, whose numbers had thirteen digits once.
    ("4", "4", 13, 13),
    ("4", "4", 16, 16),
    ("4", "4", 19, 19),
    // Maestro and the national schemes beside it, and Mastercard.
    ("50", "50", 16, 19),
    ("51", "55", 16, 16),
    ("56", "59", 16, 19),
    // Discover, UnionPay, RuPay and Maestro.
    ("60", "69", 16, 19),
    // UnionPay and RuPay.
    ("81", "82", 16, 19),
];

/// The fewest and the most digits that a card's number has here.
const SHORTEST_CARD: usize = 13;
const LONGEST_CARD: usize = 19;

/// The numbers of payment cards in `text`.
pub(super) fn cards(text: &Text, out: &mut Vec<Found>) {
    let mut from = 0;
    while from < text.chars.len() {
        let is_a_start = text.at(from).is_ascii_digit() && !text.before(from).is_ascii_digit();
        let found = is_a_start.then(|| card(text, from)).flatten();
        from = found.as_ref().map_or(from + 1, |found| found.at.end);
        out.extend(found);
    }
}

fn card(text: &Text, from: usize) -> Option<Found> {
    let groups = Groups::at(text, from, LONGEST_CARD + 1);
    (1..=groups.at.len()).rev().find_map(|count| {
        let lengths = groups.lengths(count);
        let signs = groups.signs.get(..count - 1).unwrap_or_default();
        let at = from..groups.at.get(count - 1)?.end;
        let is_even = signs.windows(2).all(|two| two[0] == two[1]);
        let is_whole = !is_in_a_row_of_fours(text, &at);
        if !is_a_cards(&lengths) || !is_even || !is_whole || !text.is_alone(&at) {
            return None;
        }
        let number: String = text
            .written(&at)
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        let is_of_a_scheme = SCHEMES.iter().any(|(first, last, shortest, longest)| {
            let start = number.get(..first.len());
            (*shortest..=*longest).contains(&number.len())
                && start.is_some_and(|start| *first <= start && start <= *last)
        });
        (is_of_a_scheme && luhn(&digits(&number))).then_some(Found {
            kind: PatternKind::CardNumber,
            at,
            value: number,
        })
    })
}

/// Whether one more group of four digits, and no part of a day or of a longer number, stands
/// beside `at`: a row of them that is longer than a card's number is a table's.
fn is_in_a_row_of_fours(text: &Text, at: &Range<usize>) -> bool {
    let is_digit = |at: usize| text.at(at).is_ascii_digit();
    let is_a_four = |four: Range<usize>| {
        four.len() == 4 && four.clone().all(is_digit) && text.is_alone(&four) && {
            let ends = [text.before(four.start), text.at(four.end)];
            ends.iter().all(|sign| !matches!(sign, '-' | '.' | '/'))
        }
    };
    let before = at.start.checked_sub(5).map(|start| start..start + 4);
    let before = before.filter(|_| text.before(at.start) == ' ');
    let after = (text.at(at.end) == ' ').then(|| at.end + 1..at.end + 5);
    before.into_iter().chain(after).any(is_a_four)
}

/// Whether a card's number is written in groups of these lengths: in one piece; in fours, with
/// what is left at the end; or as those of 14 and of 15 digits are printed, and those that have
/// what names the issuer first.
fn is_a_cards(lengths: &[usize]) -> bool {
    let total: usize = lengths.iter().sum();
    let is_in_fours = match lengths {
        [fours @ .., last] => fours.iter().all(|length| *length == 4) && (1..=4).contains(last),
        [] => false,
    };
    let is_printed = matches!(lengths, [_] | [4, 6, 4 | 5] | [6, 7..=13] | [8, 8..=11]);
    (SHORTEST_CARD..=LONGEST_CARD).contains(&total) && (is_in_fours || is_printed)
}

// ---- Bank accounts -------------------------------------------------------------------------

/// The countries that have an international bank account number, each with what follows its two
/// letters and the two check digits (the IBAN registry, ISO 13616-2): how many digits (`n`),
/// upper-case letters (`a`) and letters or digits (`c`), in their order.
pub(super) const ACCOUNTS: [(&str, &str); 89] = [
    ("AD", "8n12c"),
    ("AE", "19n"),
    ("AL", "8n16c"),
    ("AT", "16n"),
    ("AZ", "4a20c"),
    ("BA", "16n"),
    ("BE", "12n"),
    ("BG", "4a6n8c"),
    ("BH", "4a14c"),
    ("BI", "23n"),
    ("BR", "23n1a1c"),
    ("BY", "4c4n16c"),
    ("CH", "5n12c"),
    ("CR", "18n"),
    ("CY", "8n16c"),
    ("CZ", "20n"),
    ("DE", "18n"),
    ("DJ", "23n"),
    ("DK", "14n"),
    ("DO", "4c20n"),
    ("EE", "16n"),
    ("EG", "25n"),
    ("ES", "20n"),
    ("FI", "14n"),
    ("FK", "2a12n"),
    ("FO", "14n"),
    ("FR", "10n11c2n"),
    ("GB", "4a14n"),
    ("GE", "2a16n"),
    ("GI", "4a15c"),
    ("GL", "14n"),
    ("GR", "7n16c"),
    ("GT", "4c20c"),
    ("HN", "4a20n"),
    ("HR", "17n"),
    ("HU", "24n"),
    ("IE", "4a14n"),
    ("IL", "19n"),
    ("IQ", "4a15n"),
    ("IS", "22n"),
    ("IT", "1a10n12c"),
    ("JO", "4a4n18c"),
    ("KW", "4a22c"),
    ("KZ", "3n13c"),
    ("LB", "4n20c"),
    ("LC", "4a24c"),
    ("LI", "5n12c"),
    ("LT", "16n"),
    ("LU", "3n13c"),
    ("LV", "4a13c"),
    ("LY", "21n"),
    ("MC", "10n11c2n"),
    ("MD", "20c"),
    ("ME", "18n"),
    ("MK", "3n10c2n"),
    ("MN", "16n"),
    ("MR", "23n"),
    ("MT", "4a5n18c"),
    ("MU", "4a19n3a"),
    ("NI", "4a20n"),
    ("NL", "4a10n"),
    ("NO", "11n"),
    ("OM", "3n16c"),
    ("PK", "4a16c"),
    ("PL", "24n"),
    ("PS", "4a21c"),
    ("PT", "21n"),
    ("QA", "4a21c"),
    ("RO", "4a16c"),
    ("RS", "18n"),
    ("RU", "14n15c"),
    ("SA", "2n18c"),
    ("SC", "4a20n3a"),
    ("SD", "14n"),
    ("SE", "20n"),
    ("SI", "15n"),
    ("SK", "20n"),
    ("SM", "1a10n12c"),
    ("SO", "19n"),
    ("ST", "21n"),
    ("SV", "4a20n"),
    ("TL", "19n"),
    ("TN", "20n"),
    ("TR", "6n16c"),
    ("UA", "6n19c"),
    ("VA", "18n"),
    ("VG", "4a16n"),
    ("XK", "16n"),
    ("YE", "4a4n18c"),
];

/// The international bank account numbers in `text`.
pub(super) fn ibans(text: &Text, out: &mut Vec<Found>) {
    let mut from = 0;
    while from < text.chars.len() {
        let found = iban(text, from);
        from = found.as_ref().map_or(from + 1, |found| found.at.end);
        out.extend(found);
    }
}

fn iban(text: &Text, from: usize) -> Option<Found> {
    let start = |at: usize| text.at(from + at);
    if !start(0).is_ascii_alphabetic() || !start(1).is_ascii_alphabetic() {
        return None;
    }
    let country: String = [start(0), start(1)].iter().collect();
    let country = country.to_ascii_uppercase();
    let account = ACCOUNTS.iter().find(|(own, _)| *own == country)?;
    let length = 4 + parts(account.1).map(|(count, _)| count).sum::<usize>();

    // Its characters, and how many there are between two signs.
    let (mut number, mut lengths, mut now) = (String::new(), vec![0_usize], from);
    while number.len() < length {
        let own = text.at(now);
        if own.is_ascii_alphanumeric() {
            number.push(own.to_ascii_uppercase());
            *lengths.last_mut()? += 1;
        } else if (text.is_space(now) || own == '-') && lengths.last() != Some(&0) {
            lengths.push(0);
        } else {
            return None;
        }
        now += 1;
    }
    let at = from..now;
    let is_in_fours = match &lengths[..] {
        [fours @ .., last] => fours.iter().all(|length| *length == 4) && *last <= 4,
        [] => false,
    };
    let is_written = lengths.len() == 1 || is_in_fours || is_all_digits(number.get(2..)?);
    let is_one = is_written && is_made_as(number.get(4..)?, account.1) && text.is_alone(&at);
    (is_one && remainder_of_97(&number) == Some(1)).then_some(Found {
        kind: PatternKind::Iban,
        at,
        value: number,
    })
}

fn is_all_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The parts of `account`, one of [`ACCOUNTS`]: how many characters each has, and of which kind.
fn parts(account: &str) -> impl Iterator<Item = (usize, u8)> + '_ {
    let ends = account.match_indices(|kind: char| kind.is_ascii_lowercase());
    let mut from = 0;
    ends.map(move |(at, kind)| {
        let count = account.get(from..at).and_then(|count| count.parse().ok());
        from = at + 1;
        (count.unwrap_or(0), kind.bytes().next().unwrap_or(0))
    })
}

/// Whether `number`, what follows the check digits, is made as `account` says.
fn is_made_as(number: &str, account: &str) -> bool {
    let mut left = number.bytes();
    parts(account).all(|(count, kind)| {
        let own = left.by_ref().take(count);
        let is_right = |byte: u8| match kind {
            b'n' => byte.is_ascii_digit(),
            b'a' => byte.is_ascii_uppercase(),
            _ => byte.is_ascii_alphanumeric(),
        };
        own.map(is_right).filter(|is_it| *is_it).count() == count
    })
}

/// What is left of `number` by 97 once its first four characters are put behind the others and
/// each letter is a number from 10 on, which is 1 where its check digits are right (ISO/IEC 7064
/// MOD 97-10, as ISO 13616-1 has it).
pub(super) fn remainder_of_97(number: &str) -> Option<u32> {
    let (first, rest) = number.split_at_checked(4)?;
    rest.chars().chain(first.chars()).try_fold(0, |left, own| {
        let value = own.to_digit(36)?;
        let shift = if value < 10 { 10 } else { 100 };
        Some((left * shift + value) % 97)
    })
}

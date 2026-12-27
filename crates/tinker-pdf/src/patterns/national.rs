//! The numbers that states give persons, each with the forms it is written in and the rule of
//! its check digits.

use super::dates::is_a_day;
use super::forms::written;
use super::numbers::{digits, luhn, weighed};
use super::text::Text;
use super::{Found, PatternKind};

/// A number that a state gives a person, or several states by one rule.
///
/// Each is found by its rule, in the forms that it is written in. One whose rule more than one
/// number in a hundred of that length passes is found only where one of its names stands before
/// it, at most forty characters away: the variant says which.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum NationalId {
    /// Austria's social insurance number, `1237 010180`.
    AustrianSvnr,
    /// The personal code of Estonia, and Lithuania's, which has the same rule: `37605030299`.
    BalticPersonalCode,
    /// Belgium's number of the national register, `85.07.30-033 28`.
    BelgianRegisterNumber,
    /// Brazil's taxpayer number, `111.444.777-35`. In one piece it needs its name, CPF.
    BrazilianCpf,
    /// The number of the National Health Service in England and Wales, `943 476 5919`, which a
    /// telephone number may look like. It needs its name, NHS.
    BritishNhsNumber,
    /// Bulgaria's uniform civil number. It needs its name, ЕГН.
    BulgarianEgn,
    /// Canada's social insurance number, `046 454 286`. It needs its name, SIN or NAS.
    CanadianSin,
    /// The number of a Chinese resident's identity card, `11010519491231002X`.
    ChineseResidentId,
    /// Croatia's personal identification number. It needs its name, OIB.
    CroatianOib,
    /// The birth number of Czechia and of Slovakia, `710319/2745`. In one piece it needs its
    /// name, rodné číslo.
    CzechBirthNumber,
    /// The citizen service number of the Netherlands. It needs its name, BSN.
    DutchBsn,
    /// Finland's personal identity code, `131052-308T`.
    FinnishHetu,
    /// France's number of the register of persons, `2 69 05 49 588 157 80`.
    FrenchNir,
    /// Germany's tax identification number, `86 095 742 719`.
    GermanTaxId,
    /// India's Aadhaar number, `2341 2341 2346`. It needs its name.
    IndianAadhaar,
    /// Ireland's personal public service number, `1234567T`.
    IrishPpsNumber,
    /// Italy's fiscal code, `RSSMRA85T10A562S`.
    ItalianCodiceFiscale,
    /// Japan's individual number, `1234 5678 9018`. It needs its name, 個人番号 or マイナンバー.
    JapaneseMyNumber,
    /// Mexico's population registry code, `HEGG560427MVZRRL04`.
    MexicanCurp,
    /// Norway's national identity number, or the D number of a foreigner: `010100 01233`.
    NorwegianIdentityNumber,
    /// Poland's PESEL number. It needs its name.
    PolishPesel,
    /// Romania's personal numerical code.
    RomanianCnp,
    /// South Africa's identity number, `8001015009087`.
    SouthAfricanId,
    /// The number of Spain's identity document, `12345678Z`, or of a foreigner, `X1234567L`.
    SpanishDni,
    /// Sweden's personal identity number, or a co-ordination number: `811228-9874`.
    SwedishPersonnummer,
    /// Switzerland's old age and survivors' insurance number, `756.9217.0769.85`.
    SwissAhv,
    /// Turkey's identity number.
    TurkishKimlik,
    /// The social security number of the United States, which has **no check digit**: one is
    /// found that is written `123-45-6789` and that the Social Security Administration does not
    /// call impossible. Any other way it needs its name, SSN or social security.
    UnitedStatesSsn,
}

impl NationalId {
    /// Every one there is a rule for.
    pub const ALL: &'static [NationalId] = &[
        NationalId::AustrianSvnr,
        NationalId::BalticPersonalCode,
        NationalId::BelgianRegisterNumber,
        NationalId::BrazilianCpf,
        NationalId::BritishNhsNumber,
        NationalId::BulgarianEgn,
        NationalId::CanadianSin,
        NationalId::ChineseResidentId,
        NationalId::CroatianOib,
        NationalId::CzechBirthNumber,
        NationalId::DutchBsn,
        NationalId::FinnishHetu,
        NationalId::FrenchNir,
        NationalId::GermanTaxId,
        NationalId::IndianAadhaar,
        NationalId::IrishPpsNumber,
        NationalId::ItalianCodiceFiscale,
        NationalId::JapaneseMyNumber,
        NationalId::MexicanCurp,
        NationalId::NorwegianIdentityNumber,
        NationalId::PolishPesel,
        NationalId::RomanianCnp,
        NationalId::SouthAfricanId,
        NationalId::SpanishDni,
        NationalId::SwedishPersonnummer,
        NationalId::SwissAhv,
        NationalId::TurkishKimlik,
        NationalId::UnitedStatesSsn,
    ];

    fn rule(self) -> Rule {
        let (forms, named, names, check): (_, _, _, fn(&str) -> bool) = match self {
            NationalId::AustrianSvnr => (
                &["9999 999999", "9999999999"][..],
                &[][..],
                &[][..],
                austrian,
            ),
            NationalId::BalticPersonalCode => (&["99999999999"], &[], &[], baltic),
            NationalId::BelgianRegisterNumber => (
                &[
                    "99.99.99-999.99",
                    "99.99.99-999 99",
                    "999999 999 99",
                    "999999-999 99",
                    "999999-999-99",
                    "99999999999",
                ],
                &[],
                &[],
                belgian,
            ),
            NationalId::BrazilianCpf => (
                &["999.999.999-99"],
                &["999999999-99", "99999999999"],
                &["cpf"],
                brazilian,
            ),
            NationalId::BritishNhsNumber => (
                &[],
                &["999 999 9999", "999-999-9999", "9999999999"],
                &["nhs"],
                british,
            ),
            NationalId::BulgarianEgn => (&[], &["9999999999"], &["егн", "egn"], bulgarian),
            NationalId::CanadianSin => (
                &[],
                &["999 999 999", "999-999-999", "999999999"],
                &["sin", "nas", "social insurance", "assurance sociale"],
                canadian,
            ),
            NationalId::ChineseResidentId => (&["99999999999999999*"], &[], &[], chinese),
            NationalId::CroatianOib => (&[], &["99999999999"], &["oib"], croatian),
            NationalId::CzechBirthNumber => (
                &["999999/9999", "999999 / 9999"],
                &["9999999999"],
                &["rodné číslo", "rod. číslo", "r. č.", "r.č.", "rč"],
                czech,
            ),
            NationalId::DutchBsn => (
                &[],
                &["999999999", "9999.99.999", "999 999 999"],
                &["bsn", "burgerservicenummer", "sofinummer", "sofi-nummer"],
                dutch,
            ),
            NationalId::FinnishHetu => (
                &["999999-999*", "999999+999*", "999999A999*"],
                &[],
                &[],
                finnish,
            ),
            NationalId::FrenchNir => (
                &[
                    "9 99 99 9* 999 999 99",
                    "9 99 99 9* 999 999 / 99",
                    "999999*999999 99",
                    "999999*99999999",
                ],
                &[],
                &[],
                french,
            ),
            NationalId::GermanTaxId => (&["99 999 999 999", "99999999999"], &[], &[], german),
            NationalId::IndianAadhaar => (
                &[],
                &["9999 9999 9999", "9999-9999-9999", "999999999999"],
                &["aadhaar", "aadhar", "uidai", "uid", "आधार"],
                indian,
            ),
            NationalId::IrishPpsNumber => (
                &["9999999A", "9999999AA", "9999999 A", "9999999 AA"],
                &[],
                &[],
                irish,
            ),
            NationalId::ItalianCodiceFiscale => (
                &[
                    "AAAAAA**A**A***A",
                    "AAA AAA **A** A*** A",
                    "AAA AAA **A** A***A",
                ],
                &[],
                &[],
                italian,
            ),
            NationalId::JapaneseMyNumber => (
                &[],
                &["9999 9999 9999", "9999-9999-9999", "999999999999"],
                &["個人番号", "マイナンバー", "my number"],
                japanese,
            ),
            NationalId::MexicanCurp => (&["AAAA999999AAAAAA*9"], &[], &[], mexican),
            NationalId::NorwegianIdentityNumber => {
                (&["999999 99999", "99999999999"], &[], &[], norwegian)
            }
            NationalId::PolishPesel => (&[], &["99999999999"], &["pesel"], polish),
            NationalId::RomanianCnp => (&["9999999999999"], &[], &[], romanian),
            NationalId::SouthAfricanId => (
                &["999999 9999 999", "999999 9999 99 9", "9999999999999"],
                &[],
                &[],
                south_african,
            ),
            NationalId::SpanishDni => (
                &[
                    "99999999A",
                    "99999999-A",
                    "99999999 A",
                    "99.999.999-A",
                    "99.999.999 A",
                    "A9999999A",
                    "A9999999-A",
                    "A-9999999-A",
                ],
                &[],
                &[],
                spanish,
            ),
            NationalId::SwedishPersonnummer => (
                &[
                    "999999-9999",
                    "999999+9999",
                    "99999999-9999",
                    "99999999+9999",
                    "999999999999",
                    "9999999999",
                ],
                &[],
                &[],
                swedish,
            ),
            NationalId::SwissAhv => (
                &["999.9999.9999.99", "999 9999 9999 99", "9999999999999"],
                &[],
                &[],
                swiss,
            ),
            NationalId::TurkishKimlik => (&["99999999999"], &[], &[], turkish),
            NationalId::UnitedStatesSsn => (
                &["999-99-9999"],
                &["999 99 9999", "999999999"],
                &["ssn", "social security", "ss#"],
                american,
            ),
        };
        Rule {
            forms,
            named,
            names,
            check,
        }
    }
}

/// How one of the numbers is told.
struct Rule {
    /// The forms in which it needs no more than its rule.
    forms: &'static [&'static str],
    /// Those in which it needs one of its `names` before it.
    named: &'static [&'static str],
    /// Its names, in lower case.
    names: &'static [&'static str],
    /// Whether its digits and letters, without anything between them, are such a number.
    check: fn(&str) -> bool,
}

/// The numbers of `ids` in `text`.
pub(super) fn all(text: &Text, ids: &[NationalId], out: &mut Vec<Found>) {
    let rules: Vec<(NationalId, Rule)> = ids.iter().map(|id| (*id, id.rule())).collect();
    let starts = (0..text.chars.len()).filter(|at| {
        text.at(*at).is_ascii_alphanumeric() && !text.before(*at).is_ascii_alphanumeric()
    });
    for from in starts {
        for (id, rule) in &rules {
            let by_itself = rule.forms.iter().map(|form| (form, false));
            let named = rule.named.iter().map(|form| (form, true));
            let found = by_itself.chain(named).find_map(|(form, needs_a_name)| {
                let (at, value) = written(text, from, form)?;
                let is_whole = !form.contains(' ') || !text.is_in_a_row(&at);
                let is_it = text.is_alone(&at) && is_whole && (rule.check)(&value);
                let is_it = is_it && (!needs_a_name || text.is_named(at.start, rule.names));
                is_it.then_some(Found {
                    kind: PatternKind::NationalId(*id),
                    at,
                    value,
                })
            });
            out.extend(found);
        }
    }
}

// ---- What the rules are made of --------------------------------------------------------------

/// The digits of `at` of `number` as one number.
fn number(digits: &[u32], at: std::ops::Range<usize>) -> u64 {
    let digits = digits.get(at).unwrap_or_default().iter();
    digits.fold(0, |number, digit| number * 10 + u64::from(*digit))
}

/// Whether `month` of `added` months beside twelve, one of `added`, and `day` are a day of some
/// year: the numbers add to a month to tell the century.
fn is_dated(month: u64, day: u64, added: &[u64]) -> bool {
    let months = added.iter().filter_map(|added| month.checked_sub(*added));
    let mut months = months.filter_map(|month| u32::try_from(month).ok());
    let day = u32::try_from(day).unwrap_or(0);
    months.any(|month| is_a_day(None, month, day))
}

/// Whether the last of `digits` is their check digit by ISO/IEC 7064 MOD 11,10.
fn mod_11_10(digits: &[u32]) -> bool {
    let Some((check, digits)) = digits.split_last() else {
        return false;
    };
    let product = digits.iter().fold(10, |product, digit| {
        let sum = (product + digit) % 10;
        (if sum == 0 { 10 } else { sum }) * 2 % 11
    });
    (11 - product) % 10 == *check
}

// ---- The rules, in the order of the variants -------------------------------------------------

/// Three digits, their check digit, and the day of birth: the sum of the others, each times its
/// weight, by 11.
fn austrian(value: &str) -> bool {
    let own = digits(value);
    let sum = weighed(&own, &[3, 7, 9, 0, 5, 8, 4, 2, 1, 6]);
    Some(&(sum % 11)) == own.get(3) && is_dated(number(&own, 6..8), number(&own, 4..6), &[0])
}

/// The century and the sex, the day of birth, three digits, and the sum by 11 of all with the
/// weights 1 to 9 and 1, or, where that is ten, with 3 to 9 and 1 to 3.
fn baltic(value: &str) -> bool {
    let own = digits(value);
    let first = weighed(&own, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 1]) % 11;
    let second = weighed(&own, &[3, 4, 5, 6, 7, 8, 9, 1, 2, 3]) % 11;
    let check = if first < 10 { first } else { second % 10 };
    let is_of_a_century = own.first().is_some_and(|first| (1..=8).contains(first));
    let is_born = is_dated(number(&own, 3..5), number(&own, 5..7), &[0]);
    is_of_a_century && is_born && own.last() == Some(&check)
}

/// The day of birth, as far as it is known, three digits, and what 97 lacks of them by 97, with
/// a 2 before them for one born from 2000 on.
fn belgian(value: &str) -> bool {
    let own = digits(value);
    let (born, check) = (number(&own, 0..9), number(&own, 9..11));
    let is_checked = [born, born + 2_000_000_000]
        .iter()
        .any(|born| 97 - born % 97 == check);
    let (month, day) = (number(&own, 2..4), number(&own, 4..6));
    // A month and a day that are not known are nought, and one of a foreigner has 20 or 40 more.
    let is_born = [0, 20, 40]
        .iter()
        .any(|added| (0..=12).contains(&(month.wrapping_sub(*added))));
    is_checked && is_born && day <= 31
}

/// Nine digits and two check digits, each from the sum by 11 of those before it.
fn brazilian(value: &str) -> bool {
    let own = digits(value);
    let check = |weights: &[u32]| match weighed(&own, weights) % 11 {
        0 | 1 => 0,
        rest => 11 - rest,
    };
    let first = check(&[10, 9, 8, 7, 6, 5, 4, 3, 2]);
    let second = check(&[11, 10, 9, 8, 7, 6, 5, 4, 3, 2]);
    let is_one_digit = own.iter().all(|digit| Some(digit) == own.first());
    !is_one_digit && own.get(9..) == Some(&[first, second][..])
}

/// Nine digits and what 11 lacks of their sum by 11; one for which that is ten is not given.
fn british(value: &str) -> bool {
    let own = digits(value);
    let sum = weighed(&own, &[10, 9, 8, 7, 6, 5, 4, 3, 2]);
    own.last() == Some(&((11 - sum % 11) % 11))
}

/// The day of birth, with 20 or 40 more for the month in another century, three digits, and the
/// sum by 11.
fn bulgarian(value: &str) -> bool {
    let own = digits(value);
    let sum = weighed(&own, &[2, 4, 8, 5, 10, 9, 7, 3, 6]);
    let is_born = is_dated(number(&own, 2..4), number(&own, 4..6), &[0, 20, 40]);
    is_born && own.last() == Some(&(sum % 11 % 10))
}

/// Eight digits, of which the first is not 8, a business's, and not every one nought, and Luhn's.
fn canadian(value: &str) -> bool {
    let own = digits(value);
    own.first() != Some(&8) && number(&own, 0..9) > 0 && luhn(&own)
}

/// GB 11643: a region, the day of birth, three digits, and the check character of ISO/IEC 7064
/// MOD 11-2.
fn chinese(value: &str) -> bool {
    let (body, check) = value.split_at(value.len().saturating_sub(1));
    let own = digits(body);
    let weights = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    let left = (weighed(&own, &weights) % 11) as usize;
    let year = u32::try_from(number(&own, 6..10)).unwrap_or(0);
    let (month, day) = (number(&own, 10..12) as u32, number(&own, 12..14) as u32);
    let is_born = (1800..2200).contains(&year) && is_a_day(Some(year), month, day);
    let is_of_a_region = own.first().is_some_and(|first| (1..=8).contains(first));
    is_born && is_of_a_region && "10X98765432".get(left..=left) == Some(check)
}

/// Ten digits and the check digit of ISO/IEC 7064 MOD 11,10.
fn croatian(value: &str) -> bool {
    mod_11_10(&digits(value))
}

/// The day of birth, with 50 more for the month of a woman and 20 more where the numbers of a day
/// were used up, and four digits that make the whole a multiple of 11. Until 1985 one was given
/// for which the last would have been ten, with nought there.
fn czech(value: &str) -> bool {
    let own = digits(value);
    let (first, last) = (number(&own, 0..9), number(&own, 9..10));
    let is_checked = (first * 10 + last) % 11 == 0 || first % 11 == 10 && last == 0;
    let is_born = is_dated(number(&own, 2..4), number(&own, 4..6), &[0, 20, 50, 70]);
    is_checked && is_born
}

/// Nine digits whose sum, with the last counted once less than nought, is a multiple of 11.
fn dutch(value: &str) -> bool {
    let own = digits(value);
    let sum = weighed(&own, &[9, 8, 7, 6, 5, 4, 3, 2]);
    let last = own.last().copied().unwrap_or(0);
    sum > 0 && sum % 11 == last
}

/// The day of birth, a sign for the century, three digits, and the character for what is left of
/// the nine digits by 31.
fn finnish(value: &str) -> bool {
    // The sign is a letter for some centuries, and is not in the value where it is none.
    let sign = value.get(6..7).filter(|sign| !is_digit(sign));
    let rest = value
        .get(6 + sign.map_or(0, str::len)..)
        .unwrap_or_default();
    let (three, check) = rest.split_at(rest.len().min(3));
    let own = digits(value.get(..6).unwrap_or_default());
    let of_three = digits(three);
    if own.len() != 6
        || of_three.len() != 3
        || !sign.is_none_or(|sign| "ABCDEFUVWXY".contains(sign))
    {
        return false;
    }
    let left = (number(&own, 0..6) * 1000 + number(&of_three, 0..3)) % 31;
    let left = usize::try_from(left).unwrap_or(0);
    let is_born = is_dated(number(&own, 2..4), number(&own, 0..2), &[0]);
    is_born && "0123456789ABCDEFHJKLMNPRSTUVWXY".get(left..=left) == Some(check)
}

fn is_digit(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The sex, the year and the month of birth, where that was, three digits, and what 97 lacks of
/// them by 97, with 2A and 2B, for Corsica, read as 19 and 18.
fn french(value: &str) -> bool {
    let place = value.get(5..7).unwrap_or_default();
    let place = match place {
        "2A" => "19",
        "2B" => "18",
        other => other,
    };
    let (Some(before), Some(after)) = (value.get(..5), value.get(7..)) else {
        return false;
    };
    let own = digits(&[before, place, after].concat());
    if own.len() != 15 {
        return false;
    }
    let month = number(&own, 3..5);
    // Twenty and more are for a month that is not known.
    let is_born = (1..=12).contains(&month) || month >= 20;
    let is_of_a_sex = matches!(own.first(), Some(1..=4 | 7 | 8));
    is_of_a_sex && is_born && 97 - number(&own, 0..13) % 97 == number(&own, 13..15)
}

/// Ten digits, of which the first is not nought and one alone is there twice or three times, and
/// the check digit of ISO/IEC 7064 MOD 11,10.
fn german(value: &str) -> bool {
    let own = digits(value);
    let ten = own.get(..10).unwrap_or_default();
    let mut times = [0_u8; 10];
    for digit in ten {
        if let Some(times) = times.get_mut(*digit as usize) {
            *times += 1;
        }
    }
    let twice = times.iter().filter(|times| matches!(times, 2 | 3)).count();
    let more = times.iter().filter(|times| **times > 3).count();
    own.first() != Some(&0) && (twice, more) == (1, 0) && mod_11_10(&own)
}

/// Eleven digits, of which the first is neither 0 nor 1, and Verhoeff's check digit: what the
/// permutations of all of them, each at its place, come to in the dihedral group of ten.
fn indian(value: &str) -> bool {
    /// How the group adds: the product of the row and of the column.
    const TIMES: [[u8; 10]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
        [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
        [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
        [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
        [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
        [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
        [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
        [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
    ];
    /// What a digit is one place further from the last.
    const NEXT: [usize; 10] = [1, 5, 7, 6, 2, 8, 3, 0, 9, 4];
    let own = digits(value);
    let sum = own.iter().rev().enumerate().fold(0, |sum, (place, digit)| {
        let digit = (0..place % 8).fold(*digit as usize, |digit, _| NEXT[digit]);
        usize::from(TIMES[sum][digit])
    });
    own.first().is_some_and(|first| *first > 1) && sum == 0
}

/// Seven digits, the letter for their sum by 23, and after it, since 2013, another letter that is
/// part of the sum.
fn irish(value: &str) -> bool {
    let (seven, letters) = value.split_at(value.len().min(7));
    let order = |letter: u8| u32::from(letter - b'A' + 1) % 23;
    let letters: Vec<u32> = letters.bytes().map(order).collect();
    let sum = weighed(&digits(seven), &[8, 7, 6, 5, 4, 3, 2]);
    let more = letters.get(1).map_or(0, |second| second * 9);
    letters.first() == Some(&((sum + more) % 23))
}

/// The consonants of the name, the year, the month and the day of birth, the place, and a letter
/// for the sum by 26: of each character at an odd place what the table has for it, and at an even
/// one its order. A digit may have a letter in its place, where two persons would have one code.
fn italian(value: &str) -> bool {
    const ODD: [u32; 26] = [
        1, 0, 5, 7, 9, 13, 15, 17, 19, 21, 2, 4, 18, 20, 11, 3, 6, 8, 12, 14, 16, 10, 22, 25, 24,
        23,
    ];
    let own = value.as_bytes();
    let stands_for = |at: usize| {
        let own = own.get(at).copied()?;
        let place = b"LMNPQRSTUV".iter().position(|letter| *letter == own);
        char::from(own)
            .to_digit(10)
            .or_else(|| place.and_then(|place| u32::try_from(place).ok()))
    };
    let two = |at: usize| Some(stands_for(at)? * 10 + stands_for(at + 1)?);
    let is_numbered = [6, 9, 12, 13].iter().all(|at| two(*at).is_some());
    let is_of_a_month = own
        .get(8)
        .is_some_and(|month| b"ABCDEHLMPRST".contains(month));
    let is_of_a_day = two(9).is_some_and(|day| matches!(day, 1..=31 | 41..=71));
    let sum: u32 = (own.iter().take(15).enumerate())
        .map(|(at, own)| {
            let order = match own {
                b'0'..=b'9' => u32::from(own - b'0'),
                letter => u32::from(letter.saturating_sub(b'A')),
            };
            match at % 2 {
                0 => ODD.get(order as usize).copied().unwrap_or(0),
                _ => order,
            }
        })
        .sum();
    let is_checked = own
        .last()
        .is_some_and(|last| u32::from(last - b'A') == sum % 26);
    is_numbered && is_of_a_month && is_of_a_day && is_checked
}

/// Eleven digits and what 11 lacks of their sum by 11, or nought where that would be more than
/// one digit.
fn japanese(value: &str) -> bool {
    let own = digits(value);
    let check = match weighed(&own, &[6, 5, 4, 3, 2, 7, 6, 5, 4, 3, 2]) % 11 {
        0 | 1 => 0,
        rest => 11 - rest,
    };
    own.last() == Some(&check)
}

/// Four letters of the name, the day of birth, the sex, the state, three consonants, a character
/// for the century and what ten lacks of the sum of all by ten, each times a weight from 18 down
/// and a letter counted from ten on with Ñ after N.
fn mexican(value: &str) -> bool {
    const STATES: &str =
        "AS BC BS CC CL CM CS CH DF DG GT GR HG JC MC MN MS NT NL OC PL QT QR SP SL \
                          SR TC TS TL VZ YN ZS NE";
    let own = value.as_bytes();
    let order = |own: u8| match own {
        b'0'..=b'9' => u32::from(own - b'0'),
        b'A'..=b'N' => u32::from(own - b'A') + 10,
        other => u32::from(other.saturating_sub(b'A')) + 11,
    };
    let sum: u32 = (own.iter().take(17).zip((2..=18).rev()))
        .map(|(own, weight)| order(*own) * weight)
        .sum();
    let born = digits(value.get(4..10).unwrap_or_default());
    let is_born = is_dated(number(&born, 2..4), number(&born, 4..6), &[0]);
    let is_of_a_state = value
        .get(11..13)
        .is_some_and(|state| STATES.contains(state));
    let is_checked = own
        .last()
        .is_some_and(|last| order(*last) == (10 - sum % 10) % 10);
    let is_of_a_sex = matches!(own.get(10), Some(b'H' | b'M' | b'X'));
    is_born && is_of_a_sex && is_of_a_state && is_checked
}

/// The day of birth, with 40 more for the day in a D number, three digits, and two check digits,
/// each from the sum by 11 of all before it.
fn norwegian(value: &str) -> bool {
    let own = digits(value);
    let day = number(&own, 0..2);
    let is_born = is_dated(
        number(&own, 2..4),
        if day > 40 { day - 40 } else { day },
        &[0],
    );
    let first = weighed(&own, &[3, 7, 6, 1, 8, 9, 4, 5, 2, 1]);
    let second = weighed(&own, &[5, 4, 3, 2, 7, 6, 5, 4, 3, 2, 1]);
    is_born && first % 11 == 0 && second % 11 == 0
}

/// The day of birth, with 80, 20, 40 or 60 more for the month in another century, four digits,
/// and what ten lacks of the sum by ten.
fn polish(value: &str) -> bool {
    let own = digits(value);
    let sum = weighed(&own, &[1, 3, 7, 9, 1, 3, 7, 9, 1, 3, 1]);
    let is_born = is_dated(number(&own, 2..4), number(&own, 4..6), &[0, 20, 40, 60, 80]);
    is_born && sum % 10 == 0
}

/// The sex and the century, the day of birth, the county, three digits, and the sum by 11, or 1
/// where that is ten.
fn romanian(value: &str) -> bool {
    let own = digits(value);
    let check = match weighed(&own, &[2, 7, 9, 1, 4, 6, 3, 5, 8, 2, 7, 9]) % 11 {
        10 => 1,
        rest => rest,
    };
    let is_born = is_dated(number(&own, 3..5), number(&own, 5..7), &[0]);
    let is_of_a_county = number(&own, 7..9) > 0;
    let is_of_a_sex = own.first() != Some(&0);
    is_of_a_sex && is_born && is_of_a_county && own.last() == Some(&check)
}

/// The day of birth, four digits for the sex, whether a citizen, a digit, and Luhn's.
fn south_african(value: &str) -> bool {
    let own = digits(value);
    let is_born = is_dated(number(&own, 2..4), number(&own, 4..6), &[0]);
    is_born && own.get(10).is_some_and(|citizen| *citizen <= 2) && luhn(&own)
}

/// Eight digits, or X, Y or Z for 0, 1 or 2 and seven, and the letter for what is left of them by
/// 23.
fn spanish(value: &str) -> bool {
    let (body, check) = value.split_at(value.len().saturating_sub(1));
    let body = match body.as_bytes().first() {
        Some(b'X') => body.replacen('X', "0", 1),
        Some(b'Y') => body.replacen('Y', "1", 1),
        Some(b'Z') => body.replacen('Z', "2", 1),
        _ => body.to_owned(),
    };
    let own = digits(&body);
    let left = usize::try_from(number(&own, 0..8) % 23).unwrap_or(0);
    own.len() == 8 && "TRWAGMYFPDXBNJZSQVHLCKE".get(left..=left) == Some(check)
}

/// The day of birth, with 60 more for the day in a co-ordination number, three digits, and Luhn's
/// of these ten; the century may be before them.
fn swedish(value: &str) -> bool {
    let own = digits(value);
    let century = own.len().saturating_sub(10);
    let is_of_a_century = century == 0 || matches!(number(&own, 0..century), 18..=20);
    let ten = own.get(century..).unwrap_or_default();
    let day = number(ten, 4..6);
    let is_born = is_dated(
        number(ten, 2..4),
        if day > 60 { day - 60 } else { day },
        &[0],
    );
    is_of_a_century && is_born && luhn(ten)
}

/// 756, nine digits, and the check digit that an article's number has (EAN-13).
fn swiss(value: &str) -> bool {
    let own = digits(value);
    let sum = weighed(&own, &[1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1]);
    value.starts_with("756") && sum % 10 == 0
}

/// Nine digits, of which the first is not nought, and two check digits: seven times those at the
/// odd places less those at the even ones, by ten, and all before the last, by ten.
fn turkish(value: &str) -> bool {
    let own = digits(value);
    let odd = weighed(&own, &[1, 0, 1, 0, 1, 0, 1, 0, 1]);
    let even = weighed(&own, &[0, 1, 0, 1, 0, 1, 0, 1]);
    let first = (odd * 7 + 100 - even) % 10;
    let second = own.iter().take(10).sum::<u32>() % 10;
    own.first() != Some(&0) && own.get(9..) == Some(&[first, second][..])
}

/// Nine digits that are none the Social Security Administration calls impossible (POMS RM
/// 10201.035): with 000, 666 or 900 and more first, 00 in the middle, or 0000 last.
fn american(value: &str) -> bool {
    let own = digits(value);
    let [area, group, serial] = [0..3, 3..5, 5..9].map(|at| number(&own, at));
    !matches!(area, 0 | 666 | 900..) && group > 0 && serial > 0
}

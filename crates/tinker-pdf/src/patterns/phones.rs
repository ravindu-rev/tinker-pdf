//! Telephone numbers: as they are written for a caller abroad, and as each region writes its own.

use std::ops::Range;

use super::text::{Text, LINE_END};
use super::{Found, PatternKind, PatternOptions};

/// A region whose telephone numbers are found as they are written in it
/// ([`PatternOptions::phone_regions`]): with the nought that a call within the country begins
/// with, where it does, and without the code of the country.
///
/// Each is held to how many digits its plan gives a number, to those one begins with, and to the
/// groups it is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PhoneRegion {
    /// Australia: `(02) 9876 5432`, `0412 345 678`.
    Australia,
    /// Austria: `01 5123456`, `0664 1234567`.
    Austria,
    /// Belgium: `02 123 45 67`, `0470 12 34 56`.
    Belgium,
    /// Brazil: `(11) 91234-5678`.
    Brazil,
    /// Denmark: `32 34 56 78`.
    Denmark,
    /// France: `01 23 45 67 89`.
    France,
    /// Germany: `030 123456`, `0170/1234567`.
    Germany,
    /// India: `98765 43210`, `022 2345 6789`.
    India,
    /// Ireland: `01 234 5678`, `087 123 4567`.
    Ireland,
    /// Italy: `06 1234 5678`, `347 123 4567`.
    Italy,
    /// Japan: `03-1234-5678`, `090-1234-5678`.
    Japan,
    /// The Netherlands: `020 123 4567`, `06 12345678`.
    Netherlands,
    /// The countries of the North American plan, the United States and Canada among them:
    /// `(212) 555-0123`.
    NorthAmerica,
    /// Norway: `22 33 44 55`, `912 34 567`.
    Norway,
    /// Poland: `22 123 45 67`, `501 234 567`.
    Poland,
    /// Portugal: `21 123 4567`, `912 345 678`.
    Portugal,
    /// Spain: `912 345 678`, `91 234 56 78`.
    Spain,
    /// Sweden: `08-123 456 78`, `070-123 45 67`.
    Sweden,
    /// Switzerland: `044 668 18 00`.
    Switzerland,
    /// The United Kingdom: `020 7946 0958`, `07700 900123`.
    UnitedKingdom,
}

impl PhoneRegion {
    /// Every one there is a rule for.
    pub const ALL: &'static [PhoneRegion] = &[
        PhoneRegion::Australia,
        PhoneRegion::Austria,
        PhoneRegion::Belgium,
        PhoneRegion::Brazil,
        PhoneRegion::Denmark,
        PhoneRegion::France,
        PhoneRegion::Germany,
        PhoneRegion::India,
        PhoneRegion::Ireland,
        PhoneRegion::Italy,
        PhoneRegion::Japan,
        PhoneRegion::Netherlands,
        PhoneRegion::NorthAmerica,
        PhoneRegion::Norway,
        PhoneRegion::Poland,
        PhoneRegion::Portugal,
        PhoneRegion::Spain,
        PhoneRegion::Sweden,
        PhoneRegion::Switzerland,
        PhoneRegion::UnitedKingdom,
    ];
}

/// How some of the numbers of a region are made.
struct Plan {
    region: PhoneRegion,
    /// The code of its country (ITU-T E.164).
    code: &'static str,
    /// What a call within it begins with, before the number itself.
    trunk: &'static str,
    /// The fewest and the most digits a number has, without either.
    shortest: usize,
    longest: usize,
    /// The digits one begins with.
    starts: &'static str,
    /// The groups it is written in within the country, how many digits each has, those of the
    /// trunk in the first; and none where there may be any after the code of a town.
    groups: &'static [&'static [usize]],
}

const fn plan(
    region: PhoneRegion,
    (code, trunk): (&'static str, &'static str),
    (shortest, longest): (usize, usize),
    starts: &'static str,
    groups: &'static [&'static [usize]],
) -> Plan {
    Plan {
        region,
        code,
        trunk,
        shortest,
        longest,
        starts,
        groups,
    }
}

const PLANS: [Plan; 21] = [
    plan(
        PhoneRegion::Australia,
        ("61", "0"),
        (9, 9),
        "23478",
        &[&[2, 4, 4], &[4, 3, 3], &[10]],
    ),
    plan(PhoneRegion::Austria, ("43", "0"), (7, 12), "1234567", &[]),
    plan(
        PhoneRegion::Belgium,
        ("32", "0"),
        (8, 9),
        "123456789",
        &[
            &[2, 3, 2, 2],
            &[3, 2, 2, 2],
            &[4, 2, 2, 2],
            &[4, 3, 3],
            &[4, 6],
            &[10],
        ],
    ),
    plan(
        PhoneRegion::Brazil,
        ("55", ""),
        (10, 11),
        "123456789",
        &[&[2, 5, 4], &[2, 4, 4]],
    ),
    plan(
        PhoneRegion::Denmark,
        ("45", ""),
        (8, 8),
        "23456789",
        &[&[2, 2, 2, 2]],
    ),
    plan(
        PhoneRegion::France,
        ("33", "0"),
        (9, 9),
        "123456789",
        &[&[2, 2, 2, 2, 2], &[10]],
    ),
    plan(PhoneRegion::Germany, ("49", "0"), (7, 11), "123456789", &[]),
    // Of a town, and then a mobile one, which has no nought before it.
    plan(
        PhoneRegion::India,
        ("91", "0"),
        (10, 10),
        "123456789",
        &[&[3, 4, 4], &[4, 3, 4], &[3, 8], &[5, 6], &[11]],
    ),
    plan(PhoneRegion::India, ("91", ""), (10, 10), "6789", &[&[5, 5]]),
    plan(
        PhoneRegion::Ireland,
        ("353", "0"),
        (8, 9),
        "12456789",
        &[&[2, 3, 4], &[3, 3, 4], &[3, 7], &[10]],
    ),
    // The nought is the number's own, and is dialled from abroad too.
    plan(
        PhoneRegion::Italy,
        ("39", ""),
        (9, 11),
        "03",
        &[
            &[2, 4, 4],
            &[2, 8],
            &[3, 3, 4],
            &[3, 7],
            &[4, 6],
            &[4, 3, 3],
        ],
    ),
    plan(
        PhoneRegion::Japan,
        ("81", "0"),
        (9, 10),
        "123456789",
        &[
            &[2, 4, 4],
            &[3, 3, 4],
            &[3, 4, 4],
            &[4, 2, 4],
            &[4, 3, 3],
            &[11],
        ],
    ),
    plan(
        PhoneRegion::Netherlands,
        ("31", "0"),
        (9, 9),
        "123456789",
        &[
            &[3, 3, 4],
            &[3, 7],
            &[4, 3, 3],
            &[4, 6],
            &[2, 8],
            &[2, 4, 4],
            &[10],
        ],
    ),
    plan(
        PhoneRegion::NorthAmerica,
        ("1", ""),
        (10, 10),
        "23456789",
        &[&[3, 3, 4]],
    ),
    plan(
        PhoneRegion::Norway,
        ("47", ""),
        (8, 8),
        "2345679",
        &[&[2, 2, 2, 2], &[3, 2, 3]],
    ),
    plan(
        PhoneRegion::Poland,
        ("48", ""),
        (9, 9),
        "12345678",
        &[&[2, 3, 2, 2], &[3, 3, 3]],
    ),
    plan(
        PhoneRegion::Portugal,
        ("351", ""),
        (9, 9),
        "29",
        &[&[2, 3, 4], &[3, 3, 3], &[2, 3, 2, 2]],
    ),
    plan(
        PhoneRegion::Spain,
        ("34", ""),
        (9, 9),
        "6789",
        &[&[3, 3, 3], &[2, 3, 2, 2], &[3, 2, 2, 2]],
    ),
    plan(
        PhoneRegion::Sweden,
        ("46", "0"),
        (7, 9),
        "123456789",
        &[
            &[2, 3, 3, 2],
            &[2, 2, 2, 2],
            &[2, 3, 2, 2],
            &[3, 3, 2, 2],
            &[3, 2, 2, 2],
            &[4, 2, 2, 2],
            &[4, 3, 2],
            &[3, 7],
        ],
    ),
    plan(
        PhoneRegion::Switzerland,
        ("41", "0"),
        (9, 9),
        "23456789",
        &[&[3, 3, 2, 2], &[10]],
    ),
    plan(
        PhoneRegion::UnitedKingdom,
        ("44", "0"),
        (9, 10),
        "1235789",
        &[
            &[3, 4, 4],
            &[4, 3, 4],
            &[4, 3, 3],
            &[4, 7],
            &[5, 6],
            &[5, 3, 3],
            &[5, 5],
            &[3, 8],
            &[6, 5],
            &[11],
        ],
    ),
];

impl Plan {
    /// Whether `number`, without the code and the trunk, is as long as one of the plan and begins
    /// as one does.
    fn has(&self, number: &str) -> bool {
        let is_as_long = (self.shortest..=self.longest).contains(&number.len());
        let is_one = number
            .chars()
            .next()
            .is_some_and(|own| self.starts.contains(own));
        // Of the North American plan: the exchange begins as the area does, and neither ends in
        // 11, which is a service's.
        let of_the_exchange = number.get(3..4).is_some_and(|own| !"01".contains(own));
        let is_a_service = [1..3, 4..6]
            .iter()
            .any(|at| number.get(at.clone()) == Some("11"));
        is_as_long && is_one && (self.code != "1" || of_the_exchange && !is_a_service)
    }

    /// Whether these are groups that a number is written in within the country, `lengths` digits
    /// each.
    fn is_written(&self, lengths: &[usize]) -> bool {
        match (self.groups, lengths) {
            ([], [town, rest @ ..]) => {
                let is_of_a_town = (2..=6).contains(town) && !rest.is_empty();
                is_of_a_town && rest.iter().all(|length| *length > 1)
            }
            (groups, lengths) => groups.contains(&lengths),
        }
    }
}

/// The codes that are assigned to a country or to a service of all countries (ITU, *List of
/// Recommendation ITU-T E.164 assigned country codes*): those of one or two digits, and then those
/// of three, by the first two of them with the last digits there are.
const CODES: &str =
    "1 7 20 27 30 31 32 33 34 36 39 40 41 43 44 45 46 47 48 49 51 52 53 54 55 56 57 \
                     58 60 61 62 63 64 65 66 81 82 84 86 90 91 92 93 94 95 98";
const LONG_CODES: [(&str, &str); 23] = [
    ("21", "12368"),
    ("22", "0123456789"),
    ("23", "0123456789"),
    ("24", "0123456789"),
    ("25", "012345678"),
    ("26", "0123456789"),
    ("29", "01789"),
    ("35", "0123456789"),
    ("37", "0123456789"),
    ("38", "01235679"),
    ("42", "013"),
    ("50", "0123456789"),
    ("59", "0123456789"),
    ("67", "023456789"),
    ("68", "012356789"),
    ("69", "012"),
    ("80", "08"),
    ("85", "02356"),
    ("87", "08"),
    ("88", "01236"),
    ("96", "012345678"),
    ("97", "12345679"),
    ("99", "234568"),
];

/// The code of a country that `digits` begin with: none begins with another.
fn code_of(digits: &str) -> Option<&str> {
    let short = CODES.split(' ').find(|code| digits.starts_with(code));
    let is_long = |(first, last): &&(&str, &str)| {
        let third = digits.strip_prefix(first).and_then(|rest| rest.get(..1));
        third.is_some_and(|third| last.contains(third))
    };
    let length = short.map(str::len);
    let length = length.or_else(|| LONG_CODES.iter().find(is_long).map(|_| 3))?;
    digits.get(..length)
}

/// The fewest and the most digits that a number has with its code where its plan is not here
/// (E.164, 6.1, has the most): with fewer it might be a sum with a sign before it.
const SHORTEST: usize = 10;
const LONGEST: usize = 15;

/// The telephone numbers in `text`.
pub(super) fn all(text: &Text, options: &PatternOptions, out: &mut Vec<Found>) {
    let is_of = |plan: &&Plan| options.phone_regions.contains(&plan.region);
    let plans: Vec<&Plan> = PLANS.iter().filter(is_of).collect();
    let mut from = 0;
    while from < text.chars.len() {
        let is_a_start = !text.before(from).is_ascii_digit();
        let has_a_code = match (text.at(from), text.at(from + 1)) {
            ('+', _) => Some(from + 1),
            // The code has to stand behind the two noughts: with a space there it is any row of
            // pairs.
            ('0', '0') if is_a_start && text.at(from + 2).is_ascii_digit() => Some(from + 2),
            _ => None,
        };
        let has_a_code = has_a_code.filter(|_| options.phone_numbers);
        let found = has_a_code.and_then(|digits| abroad(text, from, digits));
        let may_begin = text.at(from) == '(' || is_a_start && text.at(from).is_ascii_digit();
        let found = found.or_else(|| at_home(text, from, &plans).filter(|_| may_begin));
        from = found.as_ref().map_or(from + 1, |found| found.at.end);
        out.extend(found);
    }
}

/// A group of digits.
struct Group {
    digits: String,
    /// Whether it is in brackets.
    is_bracketed: bool,
    /// Where it ends, a bracket with it.
    end: usize,
}

/// The groups of digits from `at` on: between two of them stands one space, dash, full stop or
/// slash, or a dash or a slash with a space on each side, or a bracket.
fn groups(text: &Text, at: usize) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let (mut now, mut count) = (at, 0);
    while count <= LONGEST {
        let is_bracketed = text.at(now) == '(';
        let start = now + usize::from(is_bracketed);
        let mut end = start;
        while text.at(end).is_ascii_digit() && end - start <= LONGEST {
            end += 1;
        }
        let digits: String = (start..end).map(|at| text.at(at)).collect();
        if digits.is_empty() || is_bracketed && text.at(end) != ')' {
            break;
        }
        end += usize::from(is_bracketed);
        count += digits.len();
        groups.push(Group {
            digits,
            is_bracketed,
            end,
        });
        let next = past_a_sign(text, end);
        if !matches!(text.at(next), '(' | '0'..='9')
            || next == end && !is_bracketed && text.at(next) != '('
        {
            break;
        }
        now = next;
    }
    groups
}

/// Where what follows the sign between two groups begins, or `at` where there is no sign.
fn past_a_sign(text: &Text, at: usize) -> usize {
    let is_sign = |at: usize| matches!(text.at(at), '-' | '/' | '.');
    match text.at(at) {
        ' ' if is_sign(at + 1) && text.is_space(at + 2) => at + 3,
        _ if is_sign(at) && text.at(at + 1) == LINE_END => at + 2,
        _ if is_sign(at) || text.is_space(at) => at + 1,
        _ => at,
    }
}

fn found(text: &Text, at: Range<usize>, value: String) -> Option<Found> {
    text.is_alone(&at).then_some(Found {
        kind: PatternKind::PhoneNumber,
        at,
        value,
    })
}

/// The number from `from` on whose digits, the code of its country first, begin at `digits`: the
/// longest there is. A nought in brackets behind the code is for calls within the country, and
/// so is one that is written there without them.
fn abroad(text: &Text, from: usize, digits: usize) -> Option<Found> {
    let groups = groups(text, past_a_sign(text, digits));
    let mut number = String::new();
    let mut ends = Vec::new();
    for group in &groups {
        let is_the_trunk = group.is_bracketed && group.digits == "0" && !number.is_empty();
        if !is_the_trunk {
            number.push_str(&group.digits);
            ends.push((number.len(), group.end));
        }
    }
    let code = code_of(&number)?;
    let plan = PLANS.iter().find(|plan| plan.code == code);
    ends.into_iter().rev().find_map(|(length, end)| {
        let own = number.get(code.len()..length)?;
        let own = match plan {
            Some(plan) if !plan.trunk.is_empty() => own.strip_prefix(plan.trunk).unwrap_or(own),
            _ => own,
        };
        let is_one = match plan {
            Some(plan) => plan.has(own),
            None => (SHORTEST..=LONGEST).contains(&length),
        };
        let found = found(text, from..end, format!("+{code}{own}"));
        found.filter(|_| is_one)
    })
}

/// The number of one of `plans` that begins at `from`, as it is written in its region.
fn at_home(text: &Text, from: usize, plans: &[&Plan]) -> Option<Found> {
    if plans.is_empty() {
        return None;
    }
    let groups = groups(text, from);
    let is_plain = groups.iter().skip(1).all(|group| !group.is_bracketed);
    (1..=groups.len())
        .rev()
        .filter(|_| is_plain)
        .find_map(|count| {
            let groups = groups.get(..count)?;
            let at = from..groups.last()?.end;
            let digits: String = groups.iter().map(|group| group.digits.as_str()).collect();
            let lengths: Vec<usize> = groups.iter().map(|group| group.digits.len()).collect();
            let (plan, number) = plans.iter().find_map(|plan| {
                let number = digits.strip_prefix(plan.trunk)?;
                (plan.has(number) && plan.is_written(&lengths)).then_some((plan, number))
            })?;
            let value = format!("+{}{number}", plan.code);
            found(text, at.clone(), value).filter(|_| !text.is_in_a_row(&at))
        })
}

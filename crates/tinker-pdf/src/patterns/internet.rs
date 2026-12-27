//! The addresses of the internet: of people's mail and of machines.

use std::ops::Range;

use super::text::{Text, LINE_END};
use super::{Found, PatternKind};

/// What a machine's address may be introduced by.
const NAMES: [&str; 6] = [
    "ip",
    "ipv4",
    "ipv6",
    "ip-adresse",
    "adresse ip",
    "dirección ip",
];

/// The longest name before an `@`, and the longest domain, in bytes (RFC 5321, 4.5.3.1).
const LONGEST_NAME: usize = 64;
const LONGEST_DOMAIN: usize = 255;

/// The longest part of a domain, between two full stops (RFC 1035, 2.3.4).
const LONGEST_LABEL: usize = 63;

/// The e-mail addresses in `text`: a name of letters, digits and the signs that people have in
/// one, and a domain of two parts at the least, whose last is letters.
pub(super) fn emails(text: &Text, out: &mut Vec<Found>) {
    let mut past = 0;
    for sign in 0..text.chars.len() {
        if text.at(sign) != '@' {
            continue;
        }
        let Some(start) = name_before(text, sign, past) else {
            continue;
        };
        let Some(end) = domain_after(text, sign + 1) else {
            continue;
        };
        let at = start..end;
        past = end;
        let value = text.written(&at).replace(' ', "");
        out.push(Found {
            kind: PatternKind::Email,
            at,
            value,
        });
    }
}

/// Where the name before the `@` at `sign` begins, not before `past`.
fn name_before(text: &Text, sign: usize, past: usize) -> Option<usize> {
    let is_of_a_name = |own: char| {
        own.is_alphanumeric() || matches!(own, '.' | '_' | '%' | '+' | '-' | '&' | '=' | '~' | '\'')
    };
    let least = past.max(sign.saturating_sub(LONGEST_NAME));
    let mut start = sign;
    while start > least && is_of_a_name(text.at(start - 1)) {
        start -= 1;
    }
    // A sign that stands before a word is none of the name.
    while start < sign && !text.at(start).is_alphanumeric() && text.at(start) != '_' {
        start += 1;
    }
    let is_dotted = text.before(sign) == '.' || text.chars.get(start..sign)?.ends_with(&['.']);
    (start < sign && !is_dotted).then_some(start)
}

/// Where the domain that begins at `at` ends. It may go on over the end of a line after the `@`,
/// a full stop or a dash, as long as what stands before that is none.
fn domain_after(text: &Text, at: usize) -> Option<usize> {
    let mut now = at + usize::from(text.at(at) == LINE_END);
    // Where the last part that may end the domain does.
    let (mut end, mut parts) = (None, 0);
    loop {
        let start = now;
        while text.at(now).is_alphanumeric() || text.at(now) == '-' {
            let goes_on = text.at(now) == '-' && text.at(now + 1) == LINE_END && end.is_none();
            now += if goes_on { 2 } else { 1 };
        }
        while now > start && matches!(text.before(now), '-' | LINE_END) {
            now -= 1;
        }
        let part = text.chars.get(start..now)?;
        if part.is_empty() || part.len() > LONGEST_LABEL || part.first() == Some(&'-') {
            break;
        }
        parts += 1;
        let is_a_country = part.len() > 1 && part.iter().all(|own| own.is_alphabetic());
        let is_encoded = part.starts_with(&['x', 'n', '-', '-']);
        if parts > 1 && (is_a_country || is_encoded) {
            end = Some(now);
        }
        if text.at(now) != '.' {
            break;
        }
        now += 1;
        if text.at(now) == LINE_END && end.is_none() {
            now += 1;
        }
    }
    end.filter(|end| end - at <= LONGEST_DOMAIN)
}

/// The addresses of machines in `text`.
pub(super) fn addresses(text: &Text, out: &mut Vec<Found>) {
    let mut from = 0;
    while from < text.chars.len() {
        let before = text.before(from);
        let is_a_start = !before.is_alphanumeric() && !matches!(before, ':' | '.' | '_');
        let end = is_a_start
            .then(|| version_4(text, from).or_else(|| version_6(text, from)))
            .flatten();
        if let Some(end) = end {
            let at = from..end;
            let value = text.written(&at);
            out.push(Found {
                kind: PatternKind::IpAddress,
                at,
                value,
            });
        }
        from = end.unwrap_or(from + 1);
    }
}

/// Where the four numbers that begin at `at` end, each up to 255 and without a nought before it.
fn four_numbers(text: &Text, at: usize) -> Option<(usize, [u32; 4])> {
    let (mut now, mut numbers) = (at, [0; 4]);
    for (place, number) in numbers.iter_mut().enumerate() {
        if place > 0 {
            if text.at(now) != '.' {
                return None;
            }
            now += 1;
        }
        let start = now;
        while text.at(now).is_ascii_digit() && now - start < 4 {
            now += 1;
        }
        let digits: String = (start..now).map(|at| text.at(at)).collect();
        let is_plain = digits.len() == 1 || !digits.starts_with('0');
        *number = digits
            .parse()
            .ok()
            .filter(|number| *number < 256 && is_plain)?;
    }
    Some((now, numbers))
}

/// The address of version 4 at `at` (RFC 791), or its end. A clause of a standard is called by four
/// numbers too, `7.6.4.2`: those are taken for an address only where one of them is nought or more
/// than thirty, where a port or the length of a network follows, or where the text says that it is
/// one.
fn version_4(text: &Text, from: usize) -> Option<usize> {
    let (end, numbers) = four_numbers(text, from)?;
    let at = from..end;
    let follows = |sign: char| text.at(end) == sign && text.at(end + 1).is_ascii_digit();
    let is_no_clause = numbers.iter().any(|number| *number == 0 || *number > 30);
    let goes_on = text.at(end) == '.' && text.at(end + 1).is_alphanumeric();
    let is_whole = !text.at(end).is_alphanumeric() && !goes_on && text.at(end) != '-';
    let is_one = is_no_clause || follows(':') || follows('/') || text.is_named(at.start, &NAMES);
    let is_a_version = text.before(from) == '-' || text.before(from) == '+';
    (is_whole && is_one && !is_a_version).then_some(end)
}

/// The end of the address of version 6 at `at` (RFC 4291, 2.2): eight groups of up to four
/// hexadecimal digits with a colon between two, or fewer with `::` for those left out, of which the
/// last two may be written as an address of version 4. Where groups are left out it needs three, or
/// a digit in one of two, so that no name of a program's is one.
fn version_6(text: &Text, from: usize) -> Option<usize> {
    let (mut now, mut groups, mut is_short) = (from, 0, false);
    let mut has_a_digit = false;
    if (text.at(now), text.at(now + 1)) == (':', ':') {
        (now, is_short) = (now + 2, true);
    }
    loop {
        if let Some((end, _)) = four_numbers(text, now).filter(|_| groups > 0 || is_short) {
            (now, groups, has_a_digit) = (end, groups + 2, true);
            break;
        }
        let start = now;
        while text.at(now).is_ascii_hexdigit() {
            now += 1;
        }
        let group = text.chars.get(start..now)?;
        if group.is_empty() || group.len() > 4 {
            return None;
        }
        has_a_digit |= group.iter().any(char::is_ascii_digit);
        groups += 1;
        if text.at(now) != ':' {
            break;
        }
        if text.at(now + 1) == ':' {
            if is_short {
                return None;
            }
            (now, is_short) = (now + 2, true);
            if !text.at(now).is_ascii_hexdigit() {
                break;
            }
        } else if text.at(now + 1).is_ascii_hexdigit() {
            now += 1;
        } else {
            break;
        }
    }
    let at: Range<usize> = from..now;
    let is_whole = !text.at(now).is_alphanumeric() && text.at(now) != ':';
    let is_one = match is_short {
        true => groups < 8 && (groups > 2 || groups == 2 && has_a_digit),
        false => groups == 8,
    };
    let is_said = is_one || is_short && groups < 8 && text.is_named(at.start, &NAMES);
    (is_whole && is_said).then_some(at.end)
}

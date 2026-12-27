//! What begins a construct of Markdown by CommonMark 0.31.2: the few rules that the reader of it,
//! the module `markdown`, and the writer of it ([`crate::export`]) both go by, so that what the
//! one writes the other reads as it was meant. A build without the reader writes Markdown all
//! the same.

/// `^#{1,6}(?:[ \t]+|$)`, answering the number of `#`.
pub(crate) fn atx_marker(rest: &str) -> Option<usize> {
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    match rest.as_bytes().get(hashes) {
        None | Some(b' ' | b'\t') => Some(hashes),
        _ => None,
    }
}

/// `^`{3,}(?!.*`)|^~{3,}`: the fence character and length.
pub(crate) fn opening_fence(rest: &str) -> Option<(u8, usize)> {
    let c = *rest.as_bytes().first()?;
    if c != b'`' && c != b'~' {
        return None;
    }
    let len = rest.bytes().take_while(|&b| b == c).count();
    if len < 3 {
        return None;
    }
    if c == b'`' && rest.get(len..).unwrap_or("").contains('`') {
        return None;
    }
    Some((c, len))
}

/// Three or more of one of `*`, `-`, `_`, with only spaces and tabs between.
pub(crate) fn thematic_break(rest: &str) -> bool {
    let Some(&c) = rest.as_bytes().first() else {
        return false;
    };
    if !matches!(c, b'*' | b'-' | b'_') {
        return false;
    }
    let mut count = 0;
    for b in rest.bytes() {
        if b == c {
            count += 1;
        } else if b != b' ' && b != b'\t' {
            return false;
        }
    }
    count >= 3
}

/// Where in `line`, which begins a paragraph, a backslash keeps it from beginning
/// another block, and `None` where it begins none. `hyphen` says that the `-` of a
/// list's item is before it on its line, with which two more are a thematic break.
/// The line is under an empty one or behind an item's marker, so what is a block only
/// under a paragraph is not asked of; and it begins with no space, bracket or tag.
pub(crate) fn opens_block(line: &str, hyphen: bool) -> Option<usize> {
    let bytes = line.as_bytes();
    let ends_at = |at: usize| matches!(bytes.get(at), None | Some(b' ' | b'\t'));
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    let opens = match bytes.first()? {
        b'>' => true,
        b'#' => atx_marker(line).is_some(),
        b'`' | b'~' => opening_fence(line).is_some(),
        b'*' | b'+' | b'-' if ends_at(1) => true,
        b'*' | b'-' | b'_' => thematic_break(line) || (hyphen && line == "--"),
        b'0'..=b'9' if digits <= 9 => {
            matches!(bytes.get(digits), Some(b'.' | b')')) && ends_at(digits + 1)
        }
        _ => false,
    };
    opens.then_some(digits)
}

/// Whether `text` begins with what a reader takes for a character reference (§2.5):
/// any of HTML's by the form of it, more of them than the reader knows by name.
pub(crate) fn opens_reference(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('&') else {
        return false;
    };
    let name = rest.strip_prefix('#').unwrap_or(rest);
    let after = name.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    after.len() < name.len() && after.starts_with(';')
}

pub(crate) fn is_unicode_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

pub(crate) fn is_punctuation(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_punctuation()
    } else {
        tinker_pdf_unicode::unicode::is_punctuation_or_symbol(c)
    }
}

/// Whether a run of delimiters with `before` and `after` on its two sides, a line's
/// end where the text has none, is left-flanking and whether it is right-flanking
/// (§6.2): a run of asterisks opens an emphasis where it is the one, and closes one
/// where it is the other.
pub(crate) fn flanking(before: char, after: char) -> (bool, bool) {
    let (before_ws, after_ws) = (is_unicode_whitespace(before), is_unicode_whitespace(after));
    let (before_punct, after_punct) = (is_punctuation(before), is_punctuation(after));
    (
        !after_ws && (!after_punct || before_ws || before_punct),
        !before_ws && (!before_punct || after_ws || after_punct),
    )
}

//! The Adobe Glyph List: the characters a glyph name stands for.
//!
//! `data/agl/glyphlist.txt` is the list as Adobe publishes it, table version
//! 2.0, and it is read where it stands: a record a line, a glyph name and its
//! value, in the ASCII order of the names. The value is one Unicode scalar
//! value, or for 81 names — pointed Hebrew letters and Arabic ligatures —
//! the sequence the glyph draws.
//!
//! The list's names and nothing else. The glyph list specification's
//! algorithmic names, `uni0410` and `u1F600`, are read by
//! [`crate::encoding::glyph_name_to_char`], and are on no list: a rule that
//! asks for a name *on* the list, as ISO 19005-2 6.2.11.6 asks of a TrueType
//! font's `/Differences`, asks this module.

/// The file as published, comments and all, which its licence asks a copy to
/// keep.
const LIST: &str = include_str!("../data/agl/glyphlist.txt");

/// The records, after the comments that open the file, each of which sorts
/// before every name, and without the one that closes it, which does too.
fn records() -> &'static str {
    LIST.rfind("\n#")
        .and_then(|at| LIST.get(..=at))
        .unwrap_or(LIST)
}

/// The characters the list gives `name`, in order; `None` for a name that is
/// not on it.
///
/// ```
/// use tinker_pdf_font::agl;
///
/// assert!(agl::characters("Gammagreek").is_none());
/// assert_eq!(agl::characters("Gamma").map(|c| c.collect()), Some("Γ".to_owned()));
/// assert_eq!(
///     agl::characters("daletpatah").map(|c| c.collect()),
///     Some("\u{5D3}\u{5B7}".to_owned()),
/// );
/// ```
#[must_use]
pub fn characters(name: &str) -> Option<impl Iterator<Item = char> + Clone> {
    let value = value_of(name)?;
    Some(value.split(' ').filter_map(scalar))
}

/// The character the list gives `name`, where it gives it one alone.
#[must_use]
pub fn character(name: &str) -> Option<char> {
    let mut characters = characters(name)?;
    characters
        .next()
        .filter(|_| characters.clone().next().is_none())
}

/// Every name the list gives `c` alone, in the list's order: `Acyrillic` and
/// `afii10017` for U+0410.
///
/// The list is ordered by name, so this reads the whole of it: a caller asks
/// once a character, not once a glyph drawn.
pub fn names_of(c: char) -> impl Iterator<Item = &'static str> {
    let value = format!("{:04X}", u32::from(c));
    LIST.lines()
        .filter_map(|line| line.split_once(';'))
        .filter(move |(_, listed)| *listed == value)
        .map(|(name, _)| name)
}

/// The value of the record named `name`, by bisection over the lines.
fn value_of(name: &str) -> Option<&'static str> {
    let records = records();
    // Both always at the start of a line, or past the last.
    let (mut from, mut to) = (0usize, records.len());
    while from < to {
        let middle = from + (to - from) / 2;
        let start = records
            .get(from..middle)?
            .rfind('\n')
            .map_or(from, |at| from + at + 1);
        let line = records.get(start..)?.split('\n').next()?;
        let (listed, value) = line.split_once(';').unwrap_or((line, ""));
        match listed.cmp(name) {
            core::cmp::Ordering::Equal => return scalars(value),
            core::cmp::Ordering::Less => from = start + line.len() + 1,
            core::cmp::Ordering::Greater => to = start,
        }
    }
    None
}

/// `value`, where every field of it is a scalar value.
fn scalars(value: &str) -> Option<&str> {
    value
        .split(' ')
        .all(|field| scalar(field).is_some())
        .then_some(value)
}

/// The scalar value one field of a record spells.
fn scalar(field: &str) -> Option<char> {
    u32::from_str_radix(field, 16).ok().and_then(char::from_u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The records read line by line, apart from the lookup: each name and
    /// the characters its fields spell.
    fn listed() -> Vec<(&'static str, String)> {
        LIST.lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(|line| {
                let mut fields = line.split([';', ' ']);
                let name = fields.next().expect("a name");
                let characters = fields
                    .map(|field| {
                        assert_eq!(field.len(), 4, "{line}");
                        char::from_u32(u32::from_str_radix(field, 16).expect(line)).expect(line)
                    })
                    .collect();
                (name, characters)
            })
            .collect()
    }

    /// Every name on the list resolves to its code points, and none off it:
    /// not a listed name with a letter more or a letter less where that is no
    /// name itself, nor an algorithmic one, nor a line that is a comment.
    #[test]
    fn every_name_on_the_list_and_none_off_it() {
        assert!(LIST.is_ascii());
        let listed = listed();
        assert_eq!(listed.len(), 4281, "table version 2.0's records");
        assert!(listed.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let names: std::collections::BTreeSet<&str> =
            listed.iter().map(|(name, _)| *name).collect();
        for (name, expected) in &listed {
            assert_eq!(
                characters(name).map(|c| c.collect::<String>()).as_ref(),
                Some(expected),
                "{name}"
            );
            let alone = expected.chars().count() == 1;
            assert_eq!(
                character(name),
                expected.chars().next().filter(|_| alone),
                "{name}"
            );
            let longer = format!("{name}x");
            let shorter = &name[..name.len() - 1];
            for other in [longer.as_str(), shorter] {
                assert_eq!(
                    characters(other).is_some(),
                    names.contains(other),
                    "{other}"
                );
            }
        }
        for name in [
            "",
            "!",
            "~",
            "uni0410",
            "u0410",
            "A;0041",
            ".notdef",
            "# END",
            "# Name:          Adobe Glyph List",
            "#",
        ] {
            assert!(characters(name).is_none(), "{name}");
        }
    }

    /// The names of a character are read back by it, all of them, and a
    /// character no name stands for alone has none.
    #[test]
    fn a_characters_names_are_those_that_stand_for_it() {
        for c in [
            'A', 'é', '\u{410}', '\u{3A9}', '\u{2126}', '\u{FB01}', '\u{5D3}',
        ] {
            let expected: Vec<&str> = listed()
                .iter()
                .filter(|(_, characters)| characters.chars().eq([c]))
                .map(|(name, _)| *name)
                .collect();
            assert!(!expected.is_empty(), "{c}");
            assert_eq!(names_of(c).collect::<Vec<_>>(), expected, "{c}");
        }
        assert_eq!(
            names_of('\u{410}').collect::<Vec<_>>(),
            ["Acyrillic", "afii10017"]
        );
        assert_eq!(names_of('\u{1F600}').count(), 0);
        assert_eq!(names_of('\u{4E00}').count(), 0);
    }
}

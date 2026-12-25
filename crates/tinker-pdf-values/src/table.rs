//! What each type of the facade is made of, by which a language without types
//! of its own to generate makes its objects.

use crate::TYPES;

/// A type, by the number its nodes carry.
#[derive(Clone, Copy, Debug)]
pub struct Type {
    /// Its number in the ledger.
    pub number: u16,
    /// The name every surface has it under.
    pub name: &'static str,
    /// What it is.
    pub shape: Shape,
}

impl Type {
    /// One line of the table.
    pub(crate) const fn new(number: u16, name: &'static str, shape: Shape) -> Type {
        Type {
            number,
            name,
            shape,
        }
    }
}

/// A field, by its name and what it is.
pub(crate) const fn f(name: &'static str, is: &'static str) -> Field {
    Field { name, is }
}

/// An arm, by its number and its name.
#[allow(dead_code)] // Where there is an enum.
pub(crate) const fn a(number: u16, name: &'static str) -> Arm {
    Arm { number, name }
}

/// What a type is.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// An enum none of whose arms carry anything: the arms' names.
    Plain(&'static [Arm]),
    /// A struct: its fields.
    Struct(&'static [Field]),
    /// An enum with payloads: its arms with their fields.
    Arms(&'static [(Arm, &'static [Field])]),
    /// A live object.
    Object,
}

/// An arm of an enum.
#[derive(Clone, Copy, Debug)]
pub struct Arm {
    /// Its number in the ledger.
    pub number: u16,
    /// Its name, as the facade has it.
    pub name: &'static str,
}

/// A field of a record, at its place in the ledger.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// Its name, as the facade has it; `value` for a tuple's only part, and
    /// `value_0`, `value_1` for one of several.
    pub name: &'static str,
    /// What stands in it, in the letters [`read`] reads.
    pub is: &'static str,
}

impl Type {
    /// The type numbered `number`.
    #[must_use]
    pub fn of(number: u16) -> Option<&'static Type> {
        let at = TYPES.binary_search_by_key(&number, |ty| ty.number).ok()?;
        TYPES.get(at)
    }

    /// The fields of arm `arm`, which is 0 for a struct.
    #[must_use]
    pub fn fields(&self, arm: u16) -> Option<&'static [Field]> {
        match self.shape {
            Shape::Struct(fields) => Some(fields),
            Shape::Arms(arms) => {
                let found = arms.iter().find(|(own, _)| own.number == arm);
                found.map(|(_, fields)| *fields)
            }
            Shape::Plain(_) | Shape::Object => None,
        }
    }

    /// The arms, where it is an enum.
    pub fn arms(&self) -> impl Iterator<Item = &'static Arm> {
        let (plain, carrying) = match self.shape {
            Shape::Plain(arms) => (arms, &[][..]),
            Shape::Arms(arms) => (&[][..], arms),
            Shape::Struct(_) | Shape::Object => (&[][..], &[][..]),
        };
        plain.iter().chain(carrying.iter().map(|(arm, _)| arm))
    }

    /// The arm of that name in snake case, which is how a language that has
    /// no enums of its own names one.
    #[must_use]
    pub fn arm(&self, name: &str) -> Option<u16> {
        let found = self.arms().find(|arm| snake(arm.name) == name);
        found.map(|arm| arm.number)
    }
}

/// `PascalCase` as `snake_case`, a run of capitals one word.
#[must_use]
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut before = None;
    let mut letters = name.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter.is_ascii_uppercase() {
            let lower = |letter: &char| letter.is_ascii_lowercase();
            let begins = before.is_some_and(|before: char| !before.is_ascii_uppercase())
                || (before.is_some() && letters.peek().is_some_and(lower));
            if begins {
                out.push('_');
            }
        }
        out.push(letter.to_ascii_lowercase());
        before = Some(letter);
    }
    out
}

/// What a value is, as the letters of [`Field::is`] say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Is<'a> {
    /// `n`: nothing.
    Nothing,
    /// `b`: a boolean.
    Bool,
    /// `i` and its bits: a signed integer.
    Int(u8),
    /// `u` and its bits: an unsigned integer.
    Uint(u8),
    /// `z`: a size, an unsigned integer as wide as the machine's memory.
    Size,
    /// `r`: a double.
    Real,
    /// `c`: a character, by its code point.
    Char,
    /// `t`: text.
    Text,
    /// `y`: bytes.
    Bytes,
    /// `?`: what follows, or nothing.
    Option(&'a str),
    /// `[`: a list of what follows.
    List(&'a str),
    /// `(` parts `)`: a tuple of them.
    Tuple(Vec<&'a str>),
    /// `=`: a result of the two that follow.
    Result(&'a str, &'a str),
    /// `#`, a number and `;`: the type of that number.
    Type(u16),
}

/// What `letters` says, and what is left of it; `None` for letters that say
/// nothing.
#[must_use]
pub fn read(letters: &str) -> Option<(Is<'_>, &str)> {
    let first = letters.chars().next()?;
    let rest = letters.get(first.len_utf8()..)?;
    let number = |rest: &str| {
        let end = rest.find(|letter: char| !letter.is_ascii_digit());
        end.unwrap_or(rest.len())
    };
    // One whole kind at the front of `rest`, as its letters.
    fn one(rest: &str) -> Option<(&str, &str)> {
        let (_, left) = read(rest)?;
        Some(rest.split_at(rest.len() - left.len()))
    }
    Some(match first {
        'n' => (Is::Nothing, rest),
        'b' => (Is::Bool, rest),
        'z' => (Is::Size, rest),
        'r' => (Is::Real, rest),
        'c' => (Is::Char, rest),
        't' => (Is::Text, rest),
        'y' => (Is::Bytes, rest),
        'i' | 'u' => {
            let (bits, rest) = rest.split_at(number(rest));
            let bits = bits.parse().ok()?;
            let is = if first == 'i' {
                Is::Int(bits)
            } else {
                Is::Uint(bits)
            };
            (is, rest)
        }
        '?' => {
            let (of, rest) = one(rest)?;
            (Is::Option(of), rest)
        }
        '[' => {
            let (of, rest) = one(rest)?;
            (Is::List(of), rest)
        }
        '(' => {
            let mut rest = rest;
            let mut parts = Vec::new();
            loop {
                if let Some(rest) = rest.strip_prefix(')') {
                    return Some((Is::Tuple(parts), rest));
                }
                let (part, left) = one(rest)?;
                parts.push(part);
                rest = left;
            }
        }
        '=' => {
            let (right, rest) = one(rest)?;
            let (wrong, rest) = one(rest)?;
            (Is::Result(right, wrong), rest)
        }
        '#' => {
            let (own, rest) = rest.split_at(number(rest));
            (Is::Type(own.parse().ok()?), rest.strip_prefix(';')?)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_say_what_the_table_means_by_them() {
        for (letters, is, rest) in [
            ("u32r", Is::Uint(32), "r"),
            ("?[#12;b", Is::Option("[#12;"), "b"),
            ("(ri64?t)y", Is::Tuple(vec!["r", "i64", "?t"]), "y"),
            ("=#1;[(rr)", Is::Result("#1;", "[(rr)"), ""),
        ] {
            assert_eq!(read(letters), Some((is, rest)), "{letters}");
        }
        for letters in ["", "x", "u", "(r", "#12", "?"] {
            assert_eq!(read(letters), None, "{letters}");
        }
    }

    /// Every field of the table reads whole, and every type in one is there.
    #[test]
    fn every_line_of_the_table_reads() {
        fn holds(letters: &str) {
            let (is, rest) = read(letters).unwrap_or_else(|| panic!("{letters}"));
            assert_eq!(rest, "", "{letters}");
            match is {
                Is::Option(of) | Is::List(of) => holds(of),
                Is::Tuple(parts) => parts.into_iter().for_each(holds),
                Is::Result(right, wrong) => {
                    holds(right);
                    holds(wrong);
                }
                Is::Type(number) => assert!(Type::of(number).is_some(), "{letters}"),
                _ => {}
            }
        }
        assert!(TYPES.windows(2).all(|two| two[0].number < two[1].number));
        for ty in TYPES {
            let arms: Vec<u16> = ty.arms().map(|arm| arm.number).collect();
            for arm in if arms.is_empty() { vec![0] } else { arms } {
                for field in ty.fields(arm).unwrap_or_default() {
                    holds(field.is);
                }
            }
            for arm in ty.arms() {
                assert_eq!(ty.arm(&snake(arm.name)), Some(arm.number), "{}", ty.name);
            }
        }
    }

    #[test]
    fn a_name_in_snake_case_keeps_a_run_of_capitals_whole() {
        for (name, as_snake) in [
            ("OpenedLenient", "opened_lenient"),
            ("PdfA", "pdf_a"),
            ("URIKind", "uri_kind"),
            ("Jbig2", "jbig2"),
            ("Rc4V2", "rc4_v2"),
        ] {
            assert_eq!(snake(name), as_snake);
        }
    }
}

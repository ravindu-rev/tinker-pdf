//! The grammar of PDF's objects: each type of object that ISO 32000 and its predecessors define,
//! from PDF 1.0 to 2.0, and of each of its keys what it may be.
//!
//! The tables are the PDF Association's Arlington PDF Model (THIRDPARTY.md), in which every
//! version has its own. `build.rs` compiles them, every cell as it is published, and they are
//! read here into what each says: a version, a type of value, the values there may be. What a
//! rule depends on, another key's value for one, the model says in predicates of its own, which
//! begin with `fn:`; those stand here as it has them.
//!
//! Nothing that opens, draws or writes a document comes here, so what does no more than that is
//! built without the tables.

include!(concat!(env!("OUT_DIR"), "/grammar_tables.rs"));

/// The versions of PDF there is a table of.
pub const VERSIONS: [(u8, u8); 9] = [
    (1, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (1, 6),
    (1, 7),
    (2, 0),
];

/// The columns of the model's tables, as it names them.
pub const COLUMNS: [&str; 12] = [
    "Key",
    "Type",
    "SinceVersion",
    "DeprecatedIn",
    "Required",
    "IndirectReference",
    "Inheritable",
    "DefaultValue",
    "PossibleValues",
    "SpecialCase",
    "Link",
    "Note",
];

/// The types of object of one version of PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grammar {
    /// Which of [`VERSIONS`] it is of.
    version: usize,
}

impl Grammar {
    /// That of PDF `version`. `None` for one that is none of [`VERSIONS`].
    #[must_use]
    pub fn of(version: (u8, u8)) -> Option<Grammar> {
        let version = VERSIONS.iter().position(|own| *own == version)?;
        Some(Grammar { version })
    }

    fn has(self, versions: u16) -> bool {
        versions >> self.version & 1 == 1
    }

    /// Every type of object that the version has, in the order of their names.
    pub fn types(self) -> impl Iterator<Item = ObjectType> {
        (0..TYPES.len()).filter_map(move |place| self.at(place))
    }

    /// The type of object that the model calls `name`, `Catalog` for one.
    #[must_use]
    pub fn object(self, name: &str) -> Option<ObjectType> {
        self.at(TYPES.binary_search_by(|(own, ..)| (*own).cmp(name)).ok()?)
    }

    /// The type at `place` of them all, where the version has it.
    fn at(self, place: usize) -> Option<ObjectType> {
        let (name, without_keys, lines) = TYPES.get(place)?;
        let of = ObjectType {
            name,
            lines: LINES.get(lines.clone())?,
            grammar: self,
        };
        let is_there = self.has(*without_keys) || of.rows().next().is_some();
        is_there.then_some(of)
    }
}

/// A type of object: a dictionary or an array of one kind, or what a stream's dictionary has.
#[derive(Clone, Copy, Debug)]
pub struct ObjectType {
    name: &'static str,
    lines: &'static [(u16, [u16; 12])],
    grammar: Grammar,
}

impl ObjectType {
    /// What the model calls it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The cells of each of its keys, by [`COLUMNS`], as they are published and in their order.
    pub fn rows(&self) -> impl Iterator<Item = [&'static str; 12]> {
        let grammar = self.grammar;
        let own = self
            .lines
            .iter()
            .filter(move |(versions, _)| grammar.has(*versions));
        own.map(|(_, cells)| cells.map(|cell| TEXTS.get(usize::from(cell)).copied().unwrap_or("")))
    }

    /// What it says of each of its keys, in their order.
    ///
    /// # Errors
    ///
    /// The first cell that says nothing this reads.
    pub fn keys(&self) -> Result<Vec<KeyRule>, UnreadCell> {
        self.rows().map(|cells| rule(self.name, &cells)).collect()
    }
}

/// A cell of the tables that is none of the forms its column has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnreadCell {
    /// The type of object, and the key.
    pub of: (&'static str, &'static str),
    /// The column, one of [`COLUMNS`].
    pub column: &'static str,
    /// The cell.
    pub cell: &'static str,
}

impl core::fmt::Display for UnreadCell {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (of, key) = self.of;
        write!(
            f,
            "the {} of {of}'s {key} is {:?}, which is none of the forms that column has",
            self.column, self.cell
        )
    }
}

impl std::error::Error for UnreadCell {}

/// Which entries of an object a rule is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyName {
    /// The key of a dictionary.
    Named(&'static str),
    /// The item of an array at this position, from 0.
    At(u32),
    /// Each item from this position on, in turn with the others of the kind.
    Repeated(u32),
    /// Any that no other rule is of.
    Any,
}

/// The rule of one key of a type of object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRule {
    /// Which it is of.
    pub key: KeyName,
    /// The version that brought it.
    pub since: Since,
    /// The version that deprecated it.
    pub deprecated: Option<(u8, u8)>,
    /// Whether it has to be there.
    pub required: Required,
    /// Whether a page or a field has it from what it hangs from (7.7.3.4, 12.7.3.1).
    pub is_inheritable: bool,
    /// What it may be, one for each type of value.
    pub values: Vec<ValueRule>,
    /// Where the standard says so, and what else there is to say.
    pub note: &'static str,
}

/// Since when a key is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    /// This version.
    Version((u8, u8)),
    /// What the predicate says: an extension's, or an extension's and later a version's.
    When(&'static str),
}

/// Whether something has to be so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Required {
    /// Always.
    Always,
    /// Never.
    Never,
    /// Where the predicate is true.
    When(&'static str),
}

/// What a key's value may be, where it is of one type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueRule {
    /// The type.
    pub kind: ValueKind,
    /// The predicate that has to be true for the value to be of it, where there is one.
    pub when: Option<&'static str>,
    /// Whether it has to be an object of its own.
    pub indirect: Required,
    /// Whether it has to stand in the object itself.
    pub direct: Required,
    /// What it is where the key is not there, as the model spells it.
    pub default: Option<&'static str>,
    /// The values there may be, or predicates of them. Any, where there is none.
    pub possible: Vec<&'static str>,
    /// What else has to be true of it.
    pub special: Option<&'static str>,
    /// The types of object that it may be, or predicates that name them.
    pub links: Vec<&'static str>,
}

/// The types that the model has of values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueKind {
    /// An array.
    Array,
    /// An integer whose bits are flags.
    Bitmask,
    /// A boolean.
    Boolean,
    /// A date (7.9.4).
    Date,
    /// A dictionary.
    Dictionary,
    /// An integer.
    Integer,
    /// Six numbers, a transformation (8.3.4).
    Matrix,
    /// A name.
    Name,
    /// A name tree (7.9.6).
    NameTree,
    /// Null, where the standard speaks of it.
    Null,
    /// An integer or a real.
    Number,
    /// A number tree (7.9.7).
    NumberTree,
    /// Four numbers, a rectangle (7.9.5).
    Rectangle,
    /// A stream.
    Stream,
    /// A string of whatever is in it.
    String,
    /// A string of ASCII (7.9.2).
    StringAscii,
    /// A string of bytes.
    StringByte,
    /// A text string.
    StringText,
}

impl ValueKind {
    /// Every type, by the model's name of it.
    const NAMES: [(&'static str, ValueKind); 18] = [
        ("array", ValueKind::Array),
        ("bitmask", ValueKind::Bitmask),
        ("boolean", ValueKind::Boolean),
        ("date", ValueKind::Date),
        ("dictionary", ValueKind::Dictionary),
        ("integer", ValueKind::Integer),
        ("matrix", ValueKind::Matrix),
        ("name", ValueKind::Name),
        ("name-tree", ValueKind::NameTree),
        ("null", ValueKind::Null),
        ("number", ValueKind::Number),
        ("number-tree", ValueKind::NumberTree),
        ("rectangle", ValueKind::Rectangle),
        ("stream", ValueKind::Stream),
        ("string", ValueKind::String),
        ("string-ascii", ValueKind::StringAscii),
        ("string-byte", ValueKind::StringByte),
        ("string-text", ValueKind::StringText),
    ];

    /// The type that the model calls `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<ValueKind> {
        let mut names = ValueKind::NAMES.iter();
        names.find(|(own, _)| *own == name).map(|(_, kind)| *kind)
    }
}

/// `cells` read, of the type of object `of`.
fn rule(of: &'static str, cells: &[&'static str; 12]) -> Result<KeyRule, UnreadCell> {
    let [key, kinds, since, deprecated, required, indirect, inheritable, values @ ..] = *cells;
    let [default, possible, special, links, note] = values;
    let none_such = |column: usize| UnreadCell {
        of: (of, key),
        column: COLUMNS.get(column).copied().unwrap_or_default(),
        cell: cells.get(column).copied().unwrap_or_default(),
    };
    let kinds = split(kinds, ';');
    let count = kinds.len();
    let columns = [(7, default), (8, possible), (9, special), (10, links)];
    let mut lists = columns.map(|(column, cell)| {
        // A cell of one type may do without its brackets, and says nothing where it is empty.
        let parts = match cell {
            "" => vec![""; count],
            cell => split(cell, ';'),
        };
        (column, parts)
    });
    let indirects = match split(indirect, ';') {
        one if one.len() == 1 => vec![one[0]; count],
        each => each.into_iter().map(bare).collect(),
    };
    if indirects.len() != count {
        return Err(none_such(5));
    }
    if let Some((column, _)) = lists.iter().find(|(_, parts)| parts.len() != count) {
        return Err(none_such(*column));
    }
    let mut values = Vec::with_capacity(count);
    for (at, stated) in kinds.iter().enumerate() {
        let (kind, when) = match stated.strip_prefix("fn:") {
            // `fn:SinceVersion(2.0,string-text)`: the type is what the predicate is of.
            Some(predicate) => {
                let inner = predicate.split_once('(').map(|(_, inner)| inner);
                let inner = inner.and_then(|inner| inner.strip_suffix(')'));
                let last = inner.and_then(|inner| split(inner, ',').pop());
                (last.unwrap_or_default(), Some(*stated))
            }
            None => (*stated, None),
        };
        let kind = ValueKind::named(kind).ok_or_else(|| none_such(1))?;
        let own = indirects[at];
        let (indirect, direct) = match own {
            "TRUE" => (Required::Always, Required::Never),
            "FALSE" => (Required::Never, Required::Never),
            "fn:MustBeDirect()" => (Required::Never, Required::Always),
            "fn:MustBeIndirect()" => (Required::Always, Required::Never),
            own if own.starts_with("fn:MustBeDirect(") => (Required::Never, Required::When(own)),
            own if own.starts_with("fn:MustBeIndirect(") => (Required::When(own), Required::Never),
            _ => return Err(none_such(5)),
        };
        let mut part = |list: usize| std::mem::take(&mut lists[list].1[at]);
        let said = |part: &'static str| Some(part).filter(|part| !part.is_empty());
        // The default of a value that is an array alone has the array's brackets.
        let default = match count {
            1 => part(0),
            _ => bare(part(0)),
        };
        let listed = |part: &'static str| match bare(part) {
            "" => Vec::new(),
            part => split(part, ','),
        };
        values.push(ValueRule {
            kind,
            when,
            indirect,
            direct,
            default: said(default),
            possible: listed(part(1)),
            special: said(bare(part(2))),
            links: listed(part(3)),
        });
    }
    let version = |cell: &str| {
        let (major, minor) = cell.split_once('.')?;
        let version = (major.parse().ok()?, minor.parse().ok()?);
        VERSIONS.contains(&version).then_some(version)
    };
    Ok(KeyRule {
        key: key_name(key).ok_or_else(|| none_such(0))?,
        since: match since {
            since if since.starts_with("fn:") => Since::When(since),
            since => Since::Version(version(since).ok_or_else(|| none_such(2))?),
        },
        deprecated: match deprecated {
            "" => None,
            cell => Some(version(cell).ok_or_else(|| none_such(3))?),
        },
        required: match required {
            "TRUE" => Required::Always,
            "FALSE" => Required::Never,
            cell if cell.starts_with("fn:IsRequired(") => Required::When(cell),
            _ => return Err(none_such(4)),
        },
        is_inheritable: match inheritable {
            "TRUE" => true,
            "FALSE" => false,
            _ => return Err(none_such(6)),
        },
        values,
        note,
    })
}

fn key_name(key: &'static str) -> Option<KeyName> {
    let number = |digits: &str| {
        let is_one = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        is_one.then(|| digits.parse().ok()).flatten()
    };
    Some(match key {
        "" => return None,
        "*" => KeyName::Any,
        key => match key.strip_suffix('*').map(number) {
            Some(from) => KeyName::Repeated(from?),
            None => number(key).map_or(KeyName::Named(key), KeyName::At),
        },
    })
}

/// What is between the brackets of `part`, where it has some.
fn bare(part: &'static str) -> &'static str {
    let inner = part
        .strip_prefix('[')
        .and_then(|part| part.strip_suffix(']'));
    inner.unwrap_or(part)
}

/// The parts of `text` that `between` parts, which it does not within brackets, nor within the
/// quotes of a string.
fn split(text: &'static str, between: char) -> Vec<&'static str> {
    let mut parts = Vec::new();
    let (mut from, mut depth, mut is_quoted) = (0, 0i32, false);
    for (at, c) in text.char_indices() {
        match c {
            '\'' => is_quoted = !is_quoted,
            _ if is_quoted => {}
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            c if c == between && depth == 0 => {
                parts.extend(text.get(from..at));
                from = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.extend(text.get(from..));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    /// The published tables, as the repository has them.
    const PUBLISHED: &str = include_str!("../../data/grammar/tables.tsv");

    /// **Every type and every line of the published tables is here**: each version has as many of
    /// each as the file states, and written out again as the model publishes them they are its
    /// files to the byte, which the SHA-256 of each version's says.
    #[test]
    fn every_type_and_every_line_of_the_tables_is_loaded() {
        let stated = PUBLISHED.lines().take_while(|line| line.starts_with('#'));
        let stated: Vec<Vec<&str>> = stated
            .map(|line| line.trim_start_matches("# ").split('\t').collect())
            .filter(|cells: &Vec<&str>| cells.len() == 4)
            .collect();
        assert_eq!(stated.len(), VERSIONS.len());
        for (version, stated) in VERSIONS.iter().zip(stated) {
            let grammar = Grammar::of(*version).expect("there is a table of it");
            assert_eq!(stated[0], format!("{}.{}", version.0, version.1));
            let mut whole = String::new();
            let (mut types, mut lines) = (0, 0);
            for of in grammar.types() {
                types += 1;
                write!(whole, "{}\n{}\n", of.name(), COLUMNS.join("\t")).expect("it takes it");
                for cells in of.rows() {
                    lines += 1;
                    writeln!(whole, "{}", cells.join("\t")).expect("it takes it");
                }
                assert_eq!(
                    grammar.object(of.name()).map(|of| of.name()),
                    Some(of.name())
                );
            }
            let digest = tinker_pdf_crypto::sha2::sha256(whole.as_bytes());
            let digest = digest.iter().fold(String::new(), |mut out, byte| {
                write!(out, "{byte:02x}").expect("it takes it");
                out
            });
            let is = [types.to_string(), lines.to_string(), digest];
            assert_eq!(is[..], stated[1..], "PDF {}", stated[0]);
        }
        assert_eq!((Grammar::of((1, 8)), Grammar::of((3, 0))), (None, None));
    }

    /// **Every cell of every line says something that is read**, and every type of object that
    /// one names by itself is one that the version has.
    #[test]
    fn every_cell_is_read() {
        let mut rules = 0;
        for version in VERSIONS {
            let grammar = Grammar::of(version).expect("there is a table of it");
            for of in grammar.types() {
                let keys = of.keys().unwrap_or_else(|unread| panic!("{unread:?}"));
                rules += keys.len();
                for rule in &keys {
                    assert!(!rule.values.is_empty(), "{}", of.name());
                    let links = rule.values.iter().flat_map(|value| &value.links);
                    for link in links.filter(|link| !link.starts_with("fn:")) {
                        assert!(grammar.object(link).is_some(), "{}: {link}", of.name());
                    }
                }
            }
        }
        assert_eq!(
            rules,
            LINES
                .iter()
                .map(|(versions, _)| versions.count_ones() as usize)
                .sum()
        );
    }

    /// The rule of `key` in the type `of` of PDF `version`.
    fn rule_of(version: (u8, u8), of: &str, key: &str) -> KeyRule {
        let of = Grammar::of(version).and_then(|grammar| grammar.object(of));
        let keys = of.expect("the type").keys().expect("it is read");
        let mut keys = keys.into_iter();
        let own = keys.find(|rule| matches!(rule.key, KeyName::Named(own) if own == key));
        own.expect("the key")
    }

    /// What is read of a few keys is what the standard says of them: the catalog's (Table 29), a
    /// page's (Table 31) and a resource dictionary's (Table 34).
    #[test]
    fn what_is_read_is_what_the_standard_says() {
        let pages = rule_of((1, 7), "Catalog", "Pages");
        assert_eq!(pages.since, Since::Version((1, 0)));
        assert_eq!((pages.required, pages.deprecated), (Required::Always, None));
        assert_eq!(pages.values.len(), 1);
        assert_eq!(pages.values[0].kind, ValueKind::Dictionary);
        assert_eq!(pages.values[0].indirect, Required::Always);
        assert_eq!(pages.values[0].links, ["PageTreeNodeRoot"]);

        let version = rule_of((2, 0), "Catalog", "Version");
        assert_eq!(
            (version.since, version.required),
            (Since::Version((1, 4)), Required::Never)
        );
        assert_eq!(version.values[0].kind, ValueKind::Name);
        assert_eq!(version.values[0].possible.last(), Some(&"2.0"));

        let media = rule_of((1, 7), "PageObject", "MediaBox");
        assert!(media.is_inheritable);
        assert_eq!(media.values[0].kind, ValueKind::Rectangle);

        let sets = rule_of((1, 7), "Resource", "ProcSet");
        assert_eq!(
            (sets.since, sets.deprecated),
            (Since::Version((1, 0)), Some((2, 0)))
        );
        assert_eq!(sets.values[0].links, ["ArrayOfNamesForProcSet"]);
    }

    /// A cell that is none of its column's forms is an error that says which.
    #[test]
    fn a_cell_of_no_form_is_told() {
        let cells = [
            "A", "name", "1.0", "", "TRUE", "FALSE", "FALSE", "", "", "", "", "",
        ];
        assert!(rule("T", &cells).is_ok());
        for (column, cell) in [
            (0, ""),
            (0, "x*"),
            (1, "word"),
            (2, "1.9"),
            (3, "soon"),
            (4, "true"),
            (5, "MAYBE"),
            (5, "[TRUE];[FALSE]"),
            (6, ""),
            (8, "[A];[B]"),
        ] {
            let mut other = cells;
            other[column] = cell;
            let unread = rule("T", &other).expect_err(cell);
            assert_eq!((unread.column, unread.cell), (COLUMNS[column], cell));
            let told: Box<dyn std::error::Error + Send + Sync> = unread.into();
            assert!(told.to_string().contains(COLUMNS[column]), "{told}");
        }
        let mut both = cells;
        both[1] = "array;fn:SinceVersion(2.0,string-text)";
        both[7] = "[[0 1]];['a;b']";
        both[8] = "[[0 1],[1 0]];[]";
        both[10] = "[Dest,ArrayOf];[]";
        let both = rule("T", &both).expect("it is read");
        let [array, text] = &both.values[..] else {
            panic!("{both:?}");
        };
        assert_eq!(
            (array.kind, array.default),
            (ValueKind::Array, Some("[0 1]"))
        );
        assert_eq!(array.possible, ["[0 1]", "[1 0]"]);
        assert_eq!(array.links, ["Dest", "ArrayOf"]);
        assert_eq!(
            (text.kind, text.default),
            (ValueKind::StringText, Some("'a;b'"))
        );
        assert_eq!(text.when, Some("fn:SinceVersion(2.0,string-text)"));
        assert!(text.possible.is_empty() && text.links.is_empty());
    }
}

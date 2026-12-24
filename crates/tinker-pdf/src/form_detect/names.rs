//! The names that fields are given for the labels of their places
//! (`docs/design/form-detection.md`, "Names").

use std::collections::{HashMap, HashSet};

use tinker_pdf_shape::unicode::{default_ignorable, mark_category};

/// The most characters of a label's name.
const LONGEST: usize = 40;

/// The names in use, and those that are given out.
#[derive(Debug, Default)]
pub(super) struct Names {
    taken: HashSet<String>,
    /// The last number each name was given out with.
    numbers: HashMap<String, usize>,
}

impl Names {
    /// Those of a form, or of a group of its fields, that has `taken` in use.
    pub fn beside(taken: HashSet<String>) -> Names {
        Names {
            taken,
            numbers: HashMap::new(),
        }
    }

    /// The name that `label` makes, or `without` where it makes none, followed by the first
    /// number from 2 on with which nothing has it where something does.
    pub fn give(&mut self, label: Option<&str>, without: &str) -> String {
        self.once(named(label, without))
    }

    /// `name`, which was given to a place of `label` beside other names, or by a caller: as it
    /// is where nothing has it, and otherwise with another number.
    pub fn again(&mut self, name: &str, label: Option<&str>, without: &str) -> String {
        if self.taken.insert(name.to_owned()) {
            return name.to_owned();
        }
        let of_label = named(label, without);
        let number = name.strip_prefix(&of_label);
        let number = number.and_then(|rest| rest.strip_prefix('_'));
        let is_numbered = number.is_some_and(|number| number.parse::<u64>().is_ok());
        self.once(if is_numbered {
            of_label
        } else {
            name.to_owned()
        })
    }

    fn once(&mut self, name: String) -> String {
        let last = self.numbers.entry(name.clone()).or_insert(0);
        loop {
            *last += 1;
            let given = match *last {
                1 => name.clone(),
                n => format!("{name}_{n}"),
            };
            if self.taken.insert(given.clone()) {
                return given;
            }
        }
    }
}

/// The name that `label` makes, or `without` where it makes none.
fn named(label: Option<&str>, without: &str) -> String {
    let name = label.map(name_of).filter(|name| !name.is_empty());
    name.unwrap_or_else(|| without.to_owned())
}

/// `label` in lower case, each run of what is no letter, digit or mark on one as a low line,
/// none at its ends, and cut at one of them where it is too long.
fn name_of(label: &str) -> String {
    let mut out = String::new();
    let mut parted = false;
    for c in label
        .to_lowercase()
        .chars()
        .filter(|c| !default_ignorable(*c))
    {
        let mark = is_mark(c);
        if !mark && !c.is_alphanumeric() {
            parted = true;
            continue;
        }
        if parted || out.is_empty() {
            // A mark is written on the letter before it, or on nothing.
            if mark {
                continue;
            }
            if !out.is_empty() {
                out.push('_');
            }
            parted = false;
        }
        out.push(c);
    }
    let Some((end, next)) = out.char_indices().nth(LONGEST) else {
        return out;
    };
    let mut head = out.get(..end).unwrap_or(&out);
    if next != '_' {
        if let Some(at) = head.rfind('_') {
            head = head.get(..at).unwrap_or(head);
        } else if is_mark(next) {
            // Nor is a letter given without its marks.
            head = head.trim_end_matches(is_mark);
            let letter = head.char_indices().next_back();
            head = letter.and_then(|(at, _)| head.get(..at)).unwrap_or(head);
        }
    }
    head.to_owned()
}

fn is_mark(c: char) -> bool {
    mark_category(c).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is no letter of a label is no part of its name but where two words part, and no
    /// letter of any script is lost.
    #[test]
    fn a_name_is_the_letters_of_its_label() {
        for (label, name) in [
            ("First name", "first_name"),
            ("  Name (as in passport) *", "name_as_in_passport"),
            ("a.b/c - d", "a_b_c_d"),
            ("Stra\u{DF}e & Nr. 12", "stra\u{DF}e_nr_12"),
            (
                "\u{39F}\u{394}\u{39F}\u{3A3}",
                "\u{3BF}\u{3B4}\u{3BF}\u{3C2}",
            ),
            (
                "\u{5E9}\u{5C1}\u{5B5}\u{5DD}:",
                "\u{5E9}\u{5C1}\u{5B5}\u{5DD}",
            ),
            (
                "\u{6C0F}\u{540D}\u{3000}\u{30AB}\u{30CA}",
                "\u{6C0F}\u{540D}_\u{30AB}\u{30CA}",
            ),
            // Joiners and soft hyphens are not seen; a mark stands on something.
            ("\u{645}\u{6CC}\u{200C}\u{62E}", "\u{645}\u{6CC}\u{62E}"),
            ("e\u{AD}mail \u{301}x", "email_x"),
            ("$ %", ""),
        ] {
            assert_eq!(name_of(label), name, "{label:?}");
        }
    }

    /// A long label's name ends with a word of it, or within the word where it has one alone.
    #[test]
    fn a_long_label_is_cut_where_a_word_ends() {
        let label = "The name of the person to be told in an emergency";
        assert_eq!(name_of(label), "the_name_of_the_person_to_be_told_in_an");
        let word = |n: usize| "x".repeat(n);
        assert_eq!(name_of(&format!("{} y", word(40))), word(40));
        assert_eq!(name_of(&format!("a {}", word(40))), "a");
        assert_eq!(name_of(&word(41)), word(40));
        assert_eq!(name_of(&format!("{}\u{301}", word(40))), word(39));
    }

    /// No name is given twice, nor one that is in use, whatever it is that has it.
    #[test]
    fn a_name_is_given_once() {
        let taken = ["name", "date_2"].map(str::to_owned);
        let mut names = Names::beside(HashSet::from(taken));
        let mut give = |label: Option<&str>| names.give(label, "text");
        assert_eq!(give(Some("Name")), "name_2");
        assert_eq!(give(Some("Name:")), "name_3");
        assert_eq!(give(Some("Date")), "date");
        assert_eq!(give(Some("Date")), "date_3");
        assert_eq!(give(Some("Name 4")), "name_4");
        assert_eq!(give(Some("name")), "name_5");
        assert_eq!(give(None), "text");
        assert_eq!(give(Some("***")), "text_2");
    }

    /// A name that was given before stays what it is while nothing has it, and is numbered
    /// again as its label's where something does, not with a number after the one it has.
    #[test]
    fn a_name_that_was_given_is_numbered_again() {
        let taken = ["name", "name_2", "of_mine", "name_4"].map(str::to_owned);
        let mut names = Names::beside(HashSet::from(taken));
        let mut again = |name: &str, label: Option<&str>| names.again(name, label, "text");
        assert_eq!(again("name", Some("Name")), "name_3");
        assert_eq!(again("name_2", Some("Name:")), "name_5");
        assert_eq!(again("name_7", Some("Name")), "name_7");
        assert_eq!(again("name_7", Some("Name")), "name_6");
        assert_eq!(again("name_3", Some("Name")), "name_8");
        assert_eq!(again("name_4", Some("Name 4")), "name_4_2");
        assert_eq!(again("of_mine", Some("Name")), "of_mine_2");
        assert_eq!(again("text", None), "text");
        assert_eq!(again("text", None), "text_2");
        assert_eq!(again("text_2", None), "text_3");
    }
}

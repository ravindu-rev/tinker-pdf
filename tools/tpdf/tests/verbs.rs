//! The table of `tpdf`'s verbs, held to the binary: what `tpdf help` lists, what
//! `tpdf` runs and what the table in `src/main.rs` has are the same verbs.
//!
//! A binary hands a test none of its items, so the table is read as it is written:
//! the names of its entries, and that nothing else in `main` and in the function it
//! asks for a verb is the name of one.

use std::collections::BTreeSet;
use std::process::{Command, Output};

/// The file the table is in.
const SOURCE: &str = include_str!("../src/main.rs");

/// The lines of [`SOURCE`] from the one that is `begins` to the first after it that is
/// `ends`, without either.
fn between(begins: &str, ends: &str) -> Vec<&'static str> {
    let mut lines = SOURCE.lines().skip_while(|line| *line != begins);
    assert_eq!(lines.next(), Some(begins), "src/main.rs has no such line");
    let lines: Vec<&str> = lines.take_while(|line| *line != ends).collect();
    assert!(!lines.is_empty(), "nothing after `{begins}`");
    lines
}

/// The names of the table's entries.
fn table() -> BTreeSet<&'static str> {
    let table = between("const VERBS: &[Verb] = &[", "];");
    let entries = table.iter().filter(|line| **line == "    Verb {").count();
    let name = |line: &&'static str| {
        let name = line.strip_prefix("        name: \"")?;
        name.strip_suffix("\",")
    };
    let names: Vec<&str> = table.iter().filter_map(name).collect();
    assert_eq!(
        names.len(),
        entries,
        "an entry without a name of its own line"
    );
    let verbs: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(
        verbs.len(),
        entries,
        "a name that two entries have: {names:?}"
    );
    verbs
}

/// `tpdf` with `args`.
fn tpdf(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tpdf"))
        .args(args)
        .output()
        .expect("tpdf runs")
}

/// What `tpdf` with `args` prints, which is all it says.
fn printed(args: &[&str]) -> String {
    let out = tpdf(args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    assert_eq!(out.stderr, b"", "{args:?}");
    String::from_utf8(out.stdout).expect("UTF-8")
}

/// What `tpdf` with `args` says on its two outputs, and the status it ends with.
fn answered(args: &[&str]) -> (Option<i32>, String) {
    let out = tpdf(args);
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.code(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

/// The verbs whose usage `help` has: the words after `tpdf` on each line that begins
/// one, as far as they are words and not a file, a flag or a choice.
fn listed(help: &str) -> BTreeSet<String> {
    let is_word = |word: &&str| {
        word.starts_with(|c: char| c.is_ascii_lowercase())
            && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
    };
    help.lines()
        .filter_map(|line| line.strip_prefix("  tpdf "))
        .map(|usage| {
            let words = usage.split_whitespace().take_while(is_word);
            words.collect::<Vec<_>>().join(" ")
        })
        .collect()
}

/// **`tpdf help` lists exactly the table's verbs**, and is what `tpdf`, `tpdf -h` and
/// `tpdf --help` print.
#[test]
fn tpdf_help_lists_exactly_the_tables_verbs() {
    let help = printed(&["help"]);
    let table: BTreeSet<String> = table().iter().map(|name| name.to_string()).collect();
    assert_eq!(listed(&help), table);
    for same in [&[][..], &["-h"], &["--help"]] {
        assert_eq!(printed(same), help, "{same:?}");
    }
}

/// **Every verb of the table is run**: given a file that is not there, each says that of
/// the file, or says by its own name what it needs besides, and none is a name that
/// `tpdf` does not know.
#[test]
fn every_verb_of_the_table_is_run() {
    const NOWHERE: &str = "/no/such/directory/a.pdf";
    for name in table() {
        let mut args: Vec<&str> = name.split(' ').collect();
        args.push(NOWHERE);
        let (_, said) = answered(&args);
        assert!(!said.contains(&format!("`{name}`")), "{name}: {said}");
        assert!(
            !said.contains("is followed by what it does"),
            "{name}: {said}"
        );
        let its_own = said.contains(NOWHERE) || said.contains(&format!("tpdf: {name} needs "));
        assert!(its_own, "{name}: {said}");
    }
}

/// **A name the table does not have is run by nothing**: a word of no meaning, a
/// family's word without the family, a family without its word, and with another's.
#[test]
fn a_name_the_table_does_not_have_is_no_command() {
    for args in [
        &["frobnicate", "a.pdf"][..],
        &["frobnicate"],
        &["list", "annots"],
        &["INFO", "a.pdf"],
        &["", "a.pdf"],
        &["help", "frobnicate"],
    ] {
        let name = args[usize::from(args[0] == "help")];
        let says = format!("tpdf: unknown command `{name}`; try --help\n");
        assert_eq!(answered(args), (Some(1), says), "{args:?}");
    }
    let verbs = table();
    let families: BTreeSet<&str> = verbs
        .iter()
        .filter_map(|name| Some(name.split_once(' ')?.0))
        .collect();
    assert!(families.contains("annots"), "{families:?}");
    for family in families {
        let of_it = |name: &&str| {
            let rest = name.strip_prefix(family)?;
            rest.strip_prefix(' ').map(str::to_string)
        };
        let words: BTreeSet<String> = verbs.iter().filter_map(of_it).collect();
        for args in [&[family][..], &[family, "a.pdf"], &[family, "frobnicate"]] {
            let (status, said) = answered(args);
            assert_eq!(status, Some(2), "{args:?}: {said}");
            let begins = format!("tpdf: {family} is followed by what it does: ");
            let told = said.strip_prefix(&begins).expect(&said).trim_end();
            let told: BTreeSet<String> = told.split(" or ").map(str::to_string).collect();
            assert_eq!(told, words, "{args:?}");
        }
    }
}

/// **Nothing is run past the table**: `main`, and the function that finds it a verb,
/// name none themselves, so a command that is run has an entry.
#[test]
fn nothing_is_run_past_the_table() {
    let signature = |name: &str| {
        let begins = format!("fn {name}(");
        let found = SOURCE.lines().find(|line| line.starts_with(&begins));
        found.unwrap_or_else(|| panic!("src/main.rs has no `{begins}`"))
    };
    for function in ["main", "command"] {
        let body = between(signature(function), "}").join("\n");
        for (at, literal) in body.split('"').enumerate() {
            let is_word = !literal.is_empty()
                && literal.chars().all(|c| c.is_ascii_lowercase() || c == '-')
                && !literal.starts_with('-');
            assert!(at % 2 == 0 || !is_word, "`{function}` names `{literal}`");
        }
    }
    // The table's entries are found by the second alone.
    let main = between(signature("main"), "}").join("\n");
    assert_eq!(main.matches("command(&args)").count(), 1, "{main}");
}

/// **Of one command, or of one family, `tpdf help` prints its usage** as the whole of the
/// help has it, and what that says of it.
#[test]
fn help_with_a_name_is_what_the_help_says_of_it() {
    let help = printed(&["help"]);
    for name in table() {
        let words: Vec<&str> = name.split(' ').collect();
        let of_it = printed(&[&["help"], &words[..]].concat());
        assert_eq!(listed(&of_it), BTreeSet::from([name.to_string()]));
        let (usage, notes) = of_it.split_once("\n\n").expect("a usage, then the rest");
        let usage = usage.strip_prefix("usage:\n").expect("a usage");
        for line in usage.lines() {
            assert!(help.contains(&format!("\n{line}\n")), "{name}: {line}");
        }
        for note in notes.trim_end().split("\n\n") {
            let everywhere = note.starts_with("`tpdf help` says what each flag means");
            assert!(everywhere || help.contains(note), "{name}: {note}");
        }
    }
    let annots = printed(&["help", "annots"]);
    let of_it = table()
        .into_iter()
        .filter(|name| name.starts_with("annots "));
    assert_eq!(listed(&annots), of_it.map(str::to_string).collect());
}

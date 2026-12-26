//! What a macro of the engine's writes, in its place: a public method that
//! `macro_rules!` makes for several types is an item as one written out is.
//!
//! A crate's own `macro_rules!` whose text has something `pub` in it are read,
//! and each use of one is replaced by the text it stands for. Nothing else is
//! expanded: a use no rule of its macro matches, and a macro from anywhere
//! else, stays as it is written.

use std::collections::{BTreeMap, BTreeSet};

use super::Tree;

/// `tree` with every use of such a macro replaced, in the engine crates.
pub(crate) fn expanded(tree: &Tree) -> Tree {
    let is_engine = |path: &str| path.starts_with("crates/") && path.contains("/src/");
    let sources = tree.iter().filter(|(path, _)| is_engine(path));
    let sources: Vec<(&String, &String)> =
        sources.filter(|(path, _)| path.ends_with(".rs")).collect();
    // Each crate's, by their names.
    let mut known: BTreeMap<&str, BTreeMap<String, Vec<Rule>>> = BTreeMap::new();
    let krate = |path: &str| path.split('/').nth(1).map_or(0, str::len) + "crates/".len();
    for (path, text) in &sources {
        if text.contains("macro_rules!") {
            let own = known.entry(&path[..krate(path)]).or_default();
            own.extend(defined(text));
        }
    }
    let mut out = tree.clone();
    for (path, text) in sources {
        let Some(own) = known.get(&path[..krate(path)]) else {
            continue;
        };
        if let Some(whole) = replaced(text, own) {
            out.insert(path.clone(), whole);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Literal,
    /// One character of punctuation.
    Mark,
    /// A line of a doc comment.
    Doc,
}

/// A token, by where it stands.
#[derive(Clone, Copy, Debug)]
struct Tok<'t> {
    kind: Kind,
    text: &'t str,
    from: usize,
}

impl Tok<'_> {
    fn is(&self, text: &str) -> bool {
        self.kind != Kind::Literal && self.text == text
    }
}

/// The tokens of a source, its comments aside.
fn tokens(text: &str) -> Vec<Tok<'_>> {
    let bytes = text.as_bytes();
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
    let word_end = |mut at: usize| {
        while bytes.get(at).is_some_and(|byte| is_word(*byte)) {
            at += 1;
        }
        at
    };
    // The end of what is in `quote`s from `at` on, after the first of them.
    let quoted = |mut at: usize, quote: u8| {
        while at < bytes.len() && bytes[at] != quote {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        (at + 1).min(bytes.len())
    };
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let from = at;
        let rest = &text[at..];
        let kind = match bytes[at] {
            byte if byte.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            b'/' if rest.starts_with("//") => {
                at += rest.find('\n').unwrap_or(rest.len());
                if !rest.starts_with("///") || rest.starts_with("////") {
                    continue;
                }
                Kind::Doc
            }
            b'/' if rest.starts_with("/*") => {
                let mut depth = 0usize;
                while at < bytes.len() {
                    if text[at..].starts_with("/*") {
                        depth += 1;
                        at += 2;
                    } else if text[at..].starts_with("*/") {
                        depth -= 1;
                        at += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        at += text[at..].chars().next().map_or(1, char::len_utf8);
                    }
                }
                continue;
            }
            b'"' => {
                at = quoted(at + 1, b'"');
                Kind::Literal
            }
            b'\'' => {
                // A character, or a lifetime.
                let one = text[at + 1..].chars().next().map_or(0, char::len_utf8);
                if bytes.get(at + 1) == Some(&b'\\') || bytes.get(at + 1 + one) == Some(&b'\'') {
                    at = quoted(at + 1, b'\'');
                    Kind::Literal
                } else {
                    at = word_end(at + 1);
                    Kind::Word
                }
            }
            byte if byte.is_ascii_digit() => {
                at = word_end(at);
                while bytes.get(at) == Some(&b'.')
                    && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
                {
                    at = word_end(at + 1);
                }
                Kind::Literal
            }
            byte if is_word(byte) => {
                at = word_end(at);
                // A string after `b`, `c` or `r`, and one with hashes.
                let hashes = bytes[at..].iter().take_while(|byte| **byte == b'#').count();
                let is_raw = matches!(&text[from..at], "r" | "br" | "cr");
                let is_plain = matches!(&text[from..at], "b" | "c") && hashes == 0;
                if is_raw && bytes.get(at + hashes) == Some(&b'"') {
                    let end = format!("\"{}", "#".repeat(hashes));
                    let inside = at + hashes + 1;
                    let found = text[inside..].find(&end);
                    at = found.map_or(text.len(), |found| inside + found + end.len());
                    Kind::Literal
                } else if is_plain && matches!(bytes.get(at), Some(b'"' | b'\'')) {
                    at = quoted(at + 1, bytes[at]);
                    Kind::Literal
                } else {
                    Kind::Word
                }
            }
            _ => {
                at += rest.chars().next().map_or(1, char::len_utf8);
                Kind::Mark
            }
        };
        out.push(Tok {
            kind,
            text: &text[from..at],
            from,
        });
    }
    out
}

/// Where the group that opens at `at` ends, after what closes it.
fn close(toks: &[Tok<'_>], at: usize) -> usize {
    let mut depth = 0usize;
    for (place, tok) in toks.iter().enumerate().skip(at) {
        if tok.kind != Kind::Mark {
            continue;
        }
        match tok.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return place + 1;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// A part of what a rule matches or writes.
#[derive(Clone, Debug)]
enum Part {
    Is(Kind, String),
    /// `$name`, with what it stands for where it is matched.
    Var(String, String),
    /// `$(...)`, what stands between two of it, and how many there are.
    Several(Vec<Part>, Option<String>, String),
}

/// What a macro's use is held to, and what it is then.
#[derive(Clone, Debug)]
struct Rule {
    matched: Vec<Part>,
    written: Vec<Part>,
}

fn parts(toks: &[Tok<'_>], is_matched: bool) -> Vec<Part> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(tok) = toks.get(at) {
        at += 1;
        let next = toks.get(at);
        let Some(next) = next.filter(|_| tok.is("$")) else {
            out.push(Part::Is(tok.kind, tok.text.to_string()));
            continue;
        };
        if next.is("(") {
            let end = close(toks, at);
            let inside = parts(&toks[at + 1..end - 1], is_matched);
            at = end;
            let is_count = |tok: &&Tok<'_>| ["*", "+", "?"].iter().any(|count| tok.is(count));
            let between = match toks.get(at).filter(|tok| !is_count(tok)) {
                Some(mark) => {
                    at += 1;
                    Some(mark.text.to_string())
                }
                None => None,
            };
            let count = toks.get(at).map_or("*", |tok| tok.text).to_string();
            at += 1;
            out.push(Part::Several(inside, between, count));
        } else if next.text == "crate" {
            at += 1;
            out.push(Part::Is(Kind::Word, "crate".to_string()));
        } else {
            at += 1;
            let mut of = String::new();
            if is_matched && toks.get(at).is_some_and(|tok| tok.is(":")) {
                of = toks.get(at + 1).map_or("", |tok| tok.text).to_string();
                at += 2;
            }
            out.push(Part::Var(next.text.to_string(), of));
        }
    }
    out
}

/// The macros a source defines that write something public, by their names.
fn defined(text: &str) -> BTreeMap<String, Vec<Rule>> {
    let toks = tokens(text);
    let mut out = BTreeMap::new();
    for at in 0..toks.len() {
        if !toks[at].is("macro_rules") {
            continue;
        }
        let (Some(name), Some(_)) = (toks.get(at + 2), toks.get(at + 3)) else {
            continue;
        };
        let end = close(&toks, at + 3);
        let body = &toks[at + 4..end - 1];
        if !body.iter().any(|tok| tok.is("pub")) {
            continue;
        }
        let mut rules = Vec::new();
        let mut inside = 0;
        while inside < body.len() {
            let matched = close(body, inside);
            // `=>`, two marks here.
            let begins = matched + 2;
            if begins >= body.len() {
                break;
            }
            let written = close(body, begins);
            rules.push(Rule {
                matched: parts(&body[inside + 1..matched - 1], true),
                written: parts(&body[begins + 1..written - 1], false),
            });
            inside = written + usize::from(body.get(written).is_some_and(|tok| tok.is(";")));
        }
        out.insert(name.text.to_string(), rules);
    }
    out
}

/// What a `$name` stands for: text, or one for each time round.
#[derive(Clone, Debug)]
enum Held {
    Text(String),
    Each(Vec<Held>),
}

type Holds = BTreeMap<String, Held>;

/// The end of the fragment `of` that begins at `at`, if one does.
fn fragment(toks: &[Tok<'_>], at: usize, of: &str) -> Option<usize> {
    let first = toks.get(at)?;
    let group = |first: &Tok<'_>| ["(", "[", "{"].iter().any(|open| first.is(open));
    match of {
        "ident" => (first.kind == Kind::Word && !first.text.starts_with('\'')).then_some(at + 1),
        "lifetime" => first.text.starts_with('\'').then_some(at + 1),
        "literal" => {
            let at = at + usize::from(first.is("-"));
            let is_one = toks.get(at)?.kind == Kind::Literal || first.is("true");
            (is_one || first.is("false")).then_some(at + 1)
        }
        "tt" => Some(if group(first) {
            close(toks, at)
        } else {
            at + 1
        }),
        "ty" | "path" | "expr" | "meta" => {
            // To what ends one, outside of brackets.
            let (mut end, mut depth) = (at, 0usize);
            while let Some(tok) = toks.get(end) {
                let is_arrow = toks.get(end + 1).is_some_and(|next| next.is(">"));
                if group(tok) {
                    end = close(toks, end);
                    continue;
                }
                match tok.text {
                    "<" if of != "expr" => depth += 1,
                    ">" if depth > 0 => depth -= 1,
                    "," if depth > 0 => {}
                    "," | ";" | ")" | "]" | "}" => break,
                    "=" if is_arrow => break,
                    _ => {}
                }
                end += 1;
            }
            (end > at).then_some(end)
        }
        _ => None,
    }
}

/// Holds the tokens from `at` on to `parts`, and says where they end.
fn held(text: &str, toks: &[Tok<'_>], at: usize, own: &[Part], holds: &mut Holds) -> Option<usize> {
    let mut at = at;
    let mut place = 0;
    while let Some(part) = own.get(place) {
        place += 1;
        match part {
            // A doc comment is an attribute, `#[$doc:meta]`.
            Part::Is(_, mark)
                if mark == "#" && toks.get(at).is_some_and(|tok| tok.kind == Kind::Doc) =>
            {
                let Some(Part::Var(name, _)) = own.get(place + 1) else {
                    return None;
                };
                holds.insert(name.clone(), Held::Text(toks[at].text.to_string()));
                place += 3;
                at += 1;
            }
            Part::Is(_, mark) => {
                toks.get(at).filter(|tok| tok.text == *mark)?;
                at += 1;
            }
            Part::Var(name, of) => {
                let end = fragment(toks, at, of)?;
                let last = toks[end - 1];
                let whole = &text[toks[at].from..last.from + last.text.len()];
                holds.insert(name.clone(), Held::Text(whole.to_string()));
                at = end;
            }
            Part::Several(inside, between, count) => {
                let mut each: BTreeMap<String, Vec<Held>> = names(inside)
                    .into_iter()
                    .map(|name| (name, Vec::new()))
                    .collect();
                loop {
                    let mut round = Holds::new();
                    let Some(end) = held(text, toks, at, inside, &mut round) else {
                        break;
                    };
                    if end == at {
                        break;
                    }
                    at = end;
                    for (name, one) in round {
                        each.entry(name).or_default().push(one);
                    }
                    if count == "?" {
                        break;
                    }
                    if let Some(mark) = between {
                        // One more follows, or what stands after them all.
                        let next = toks.get(at).filter(|tok| tok.text == *mark);
                        if next.is_none() {
                            break;
                        }
                        at += 1;
                    }
                }
                holds.extend(each.into_iter().map(|(name, all)| (name, Held::Each(all))));
            }
        }
    }
    Some(at)
}

/// Every `$name` there is in `own`.
fn names(own: &[Part]) -> BTreeSet<String> {
    let each = own.iter().flat_map(|part| match part {
        Part::Is(..) => BTreeSet::new(),
        Part::Var(name, _) => BTreeSet::from([name.clone()]),
        Part::Several(inside, ..) => names(inside),
    });
    each.collect()
}

fn write(own: &[Part], holds: &Holds, out: &mut String) {
    let mut place = 0;
    while let Some(part) = own.get(place) {
        place += 1;
        match part {
            Part::Is(Kind::Doc, line) => document(line, out),
            Part::Is(_, mark) => {
                let of = match (mark.as_str(), own.get(place + 1)) {
                    ("#", Some(Part::Var(name, _))) => holds.get(name),
                    _ => None,
                };
                if let Some(Held::Text(line)) = of.filter(|of| is_doc(of)) {
                    document(line, out);
                    place += 3;
                } else {
                    out.push(' ');
                    out.push_str(mark);
                }
            }
            Part::Var(name, _) => {
                if let Some(Held::Text(text)) = holds.get(name) {
                    out.push(' ');
                    out.push_str(text);
                }
            }
            Part::Several(inside, between, _) => {
                let each: Vec<(String, &Vec<Held>)> = names(inside)
                    .into_iter()
                    .filter_map(|name| match holds.get(&name) {
                        Some(Held::Each(all)) => Some((name, all)),
                        _ => None,
                    })
                    .collect();
                let rounds = each.iter().map(|(_, all)| all.len()).max().unwrap_or(0);
                for round in 0..rounds {
                    if let Some(mark) = between.as_ref().filter(|_| round > 0) {
                        out.push_str(mark);
                    }
                    let mut own = holds.clone();
                    for (name, all) in &each {
                        if let Some(one) = all.get(round) {
                            own.insert(name.clone(), one.clone());
                        }
                    }
                    write(inside, &own, out);
                }
            }
        }
    }
}

/// A line of a doc comment, on a line of its own.
fn document(line: &str, out: &mut String) {
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(line);
    out.push('\n');
}

fn is_doc(held: &Held) -> bool {
    matches!(held, Held::Text(text) if text.starts_with("///"))
}

/// `text` with every use of a macro of `known` replaced by what it writes, or
/// nothing where it has none.
fn replaced(text: &str, known: &BTreeMap<String, Vec<Rule>>) -> Option<String> {
    if !known.keys().any(|name| text.contains(&format!("{name}!"))) {
        return None;
    }
    let toks = tokens(text);
    let mut out = String::new();
    let mut done = 0;
    let mut at = 0;
    while at < toks.len() {
        let tok = toks[at];
        at += 1;
        let rules = known.get(tok.text).filter(|_| tok.kind == Kind::Word);
        let is_use = toks.get(at).is_some_and(|next| next.is("!"));
        let (Some(rules), true, Some(_)) = (rules, is_use, toks.get(at + 1)) else {
            continue;
        };
        let end = close(&toks, at + 1);
        let given = &toks[at + 2..end - 1];
        let found = rules.iter().find_map(|rule| {
            let mut holds = Holds::new();
            let ends = held(text, given, 0, &rule.matched, &mut holds)?;
            (ends == given.len()).then_some((rule, holds))
        });
        let Some((rule, holds)) = found else {
            continue;
        };
        out.push_str(&text[done..tok.from]);
        write(&rule.written, &holds, &mut out);
        let is_ended = toks.get(end).is_some_and(|next| next.is(";"));
        let last = toks[end - 1 + usize::from(is_ended)];
        done = last.from + last.text.len();
        at = end;
    }
    if done == 0 {
        return None;
    }
    out.push_str(&text[done..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> Tree {
        let files = files.iter();
        files
            .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
            .collect()
    }

    /// `text` without a space.
    fn close_set(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn what_a_macro_writes_stands_in_its_place_in_every_file_of_its_crate() {
        let shapes = "/// Not this.\nmacro_rules! made {\n    ($($name:ident of $what:ty;)*) => {$(\n\
                      impl $name {\n/// Adds one.\npub fn add(self, more: impl Into<$what>) -> $name { self }\n}\n)*};\n}\n\
                      made! { Row of Vec<Cell>; Cell of &'static str; }\n";
        let whole = expanded(&tree(&[
            ("crates/a/src/lib.rs", shapes),
            (
                "crates/a/src/b.rs",
                "made! { List of Item; }\nfn after() {}\n",
            ),
            // Another crate's use of that name is its own.
            ("crates/b/src/lib.rs", "made! { Other of Item; }\n"),
            ("docs/a.md", "made! { None of these; }"),
        ]));
        let own = close_set(&whole["crates/a/src/lib.rs"]);
        for wanted in [
            "implRow{///Addsone.pubfnadd(self,more:implInto<Vec<Cell>>)->Row{self}}",
            "implCell{///Addsone.pubfnadd(self,more:implInto<&'staticstr>)->Cell{self}}",
        ] {
            assert!(own.contains(wanted), "no {wanted} in {own}");
        }
        // A doc comment has a line of its own.
        assert!(whole["crates/a/src/lib.rs"].contains("\n/// Adds one.\n"));
        let other = close_set(&whole["crates/a/src/b.rs"]);
        assert!(other.starts_with("implList{"), "{other}");
        assert!(other.ends_with("fnafter(){}"), "{other}");
        assert_eq!(whole["crates/b/src/lib.rs"], "made! { Other of Item; }\n");
        assert_eq!(whole["docs/a.md"], "made! { None of these; }");
    }

    #[test]
    fn a_list_in_a_list_is_written_as_often_as_it_is_given() {
        let text = "macro_rules! kinds {\n($($number:literal $name:ident [$($field:literal),* $(,)?])*) => {\n\
                    pub enum Kind { $(#[doc = \"one\"] $name,)* }\n\
                    pub const ALL: &[&[&str]] = &[$(&[$($field),*]),*];\n};\n}\n\
                    kinds! { 0 End [] -1 Two [\"a, b\", \"c\",] }\n";
        let whole = expanded(&tree(&[("crates/a/src/lib.rs", text)]));
        let own = close_set(&whole["crates/a/src/lib.rs"]);
        for wanted in [
            "pubenumKind{#[doc=\"one\"]End,#[doc=\"one\"]Two,}",
            "&[&[],&[\"a,b\",\"c\"]];",
        ] {
            assert!(own.contains(wanted), "no {wanted} in {own}");
        }
    }

    #[test]
    fn docs_a_use_is_given_are_what_it_writes_them_on() {
        let text = "macro_rules! lengths {\n($($(#[$doc:meta])* $method:ident: $property:literal;)*) => {$(\n\
                    $(#[$doc])*\n#[must_use]\npub fn $method(self) -> Style { self.with($property) }\n)*};\n}\n\
                    impl Style {\n    lengths! {\n        /// How wide.\n        ///\n        /// At most.\n\
                    \x20       width: \"width\";\n        height: \"height\";\n    }\n}\n";
        let whole = expanded(&tree(&[("crates/a/src/lib.rs", text)]));
        let own = &whole["crates/a/src/lib.rs"];
        assert!(
            own.contains("\n/// How wide.\n///\n/// At most.\n"),
            "{own}"
        );
        let set = close_set(own);
        for wanted in [
            "#[must_use]pubfnwidth(self)->Style{self.with(\"width\")}",
            "#[must_use]pubfnheight(self)->Style{self.with(\"height\")}",
        ] {
            assert!(set.contains(wanted), "no {wanted} in {set}");
        }
    }

    #[test]
    fn a_macro_of_nothing_public_and_a_use_no_rule_has_stay_as_they_are() {
        let text = "macro_rules! sum { ($one:expr) => { $one + 1 } }\n\
                    macro_rules! made { ($name:ident) => { pub struct $name; } }\n\
                    const A: u8 = sum!(2);\nmade! { 5 }\nmade!(Real);\nfn b() { let s = \"made!(Not)\"; }\n";
        let whole = expanded(&tree(&[("crates/a/src/lib.rs", text)]));
        let own = &whole["crates/a/src/lib.rs"];
        for wanted in [
            "sum!(2)",
            "made! { 5 }",
            "\"made!(Not)\"",
            "pub struct Real ;",
        ] {
            assert!(own.contains(wanted), "no {wanted} in {own}");
        }
    }
}

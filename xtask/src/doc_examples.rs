//! `cargo xtask doc-examples`: every public item of the facade is used by name
//! in an example that is tested (row SU-19).
//!
//! # The items
//!
//! They are those `cargo xtask bindings-coverage` finds — the facade's types,
//! functions, constants, methods and associated constants, those it re-exports
//! from the engine crates among them — and the public fields and the arms of
//! those types, which cross a binding with their type and are each a name of
//! their own to a reader.
//!
//! # What shows an item
//!
//! An example that uses it by name, where a reader of the item finds the
//! example: on the item's own page, which for a method, a field or an arm is its
//! type's, or on the page of a public module the item is in. A page has the
//! comments of the item, of what is on the page with it, of a type's `impl`
//! blocks and of a `pub use` of the facade's that brings the item in; a module's
//! has the comment of the module alone. A comment on a private module, or on a
//! module of an engine crate that the facade does not re-export, is on no page
//! of the facade's.
//!
//! By name is: a type where the code names it, or where a value of it stands by
//! a name or has something called on it or read of it; a trait where the code
//! names it, or calls what it gives a type; a method where it is called, an
//! associated constant and an arm by their names, a field in a literal, in a
//! pattern and where it is read, a function and a constant by theirs. Whose
//! method a call is, is told from the facade's signatures ([`uses`]). Where that
//! cannot tell the type of a value, a call or a field of it counts for the one
//! type on those pages that has it, and for none where several have, or where a
//! type of the standard library has a call of that name.
//!
//! # What counts as an example
//!
//! A fenced block that rustdoc compiles and runs: without a language, or `rust`,
//! with or without `should_panic` or an edition. `ignore`, `compile_fail` and
//! any other language are none. `no_run` counts for an item that needs a network
//! or a file of the host's and for no other ([`OUTSIDE`]): the engine opens
//! neither, so an example of anything else has what it needs in its own lines.
//!
//! Only lines that are shown count: what a line hidden behind `# ` uses is not
//! seen by a reader. Neither does a `use`, which lists names and does nothing
//! with them, and nor does an example that asserts nothing, in a line that is
//! shown or in one that is hidden.
//!
//! # What is still owed
//!
//! [`OWED`] names the modules, one a line, that still have items without an
//! example, each by the crate and the module that its source file is: where an
//! item is written, and so its comment, says whose it is. The list only gets
//! shorter: the check fails on an item without an example in a module that is
//! not on it, and on a module on it that owes nothing.

mod standard;
#[cfg(test)]
mod tests;
mod uses;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::coverage::macros::expanded;
use crate::coverage::{
    self, items, listed, module_of, reached, shortest, use_leaves, Def, Facade, Items, Reached,
    Source, Tree, FACADE,
};
use crate::projection::read::{self as signatures, Surface};
use crate::projection::types::Name;
use uses::{Code, Names, Uses};

/// The modules that still owe an example of something, one a line.
pub const OWED: &str = "xtask/src/doc_examples_owed.txt";

/// The items whose examples may be `no_run`, each with the network or the file
/// of the host's that it needs. The engine opens neither: a document comes to it
/// as bytes, and what it asks for beside them a host answers. So it has none.
pub const OUTSIDE: &[(&str, &str)] = &[];

/// What an item is, which says how an example uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Type,
    Function,
    Method,
    Constant,
    Field,
    Arm,
}

/// Every kind, with what the tally calls several of it.
const KINDS: [(Kind, &str); 6] = [
    (Kind::Type, "types"),
    (Kind::Function, "functions"),
    (Kind::Method, "methods"),
    (Kind::Constant, "constants"),
    (Kind::Field, "fields"),
    (Kind::Arm, "arms"),
];

/// A public item, and where a reader finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// The item whose page it is on: the type it is of, or itself.
    pub page: String,
    /// The module its source file is, `tinker_pdf_cos::edit::layers`.
    pub module: String,
}

/// How rustdoc takes a fenced block of Rust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    /// It compiles it and runs it.
    Runs,
    /// It compiles it alone, `no_run`.
    Compiles,
}

/// An example, and the pages it is on.
#[derive(Clone, Debug)]
struct Example {
    /// What its comment is on, as a message says it.
    on: String,
    /// The items on whose pages it is.
    pages: BTreeSet<String>,
    /// The public modules on whose pages it is, the root's path empty.
    modules: BTreeSet<String>,
    run: Run,
    code: Code,
}

/// Why an example that uses an item does not show it, the nearest miss first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Miss {
    /// Only lines that are hidden use it.
    Hidden,
    /// The example asserts nothing.
    AssertsNothing,
    /// The example is `no_run`.
    NotRun,
    /// It calls or reads that name of a value whose type is not told, and more
    /// than one type here has it, or one of the standard library's.
    Unsure,
    /// The example is on another page.
    Elsewhere,
}

/// How an item stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Shown,
    /// Not shown, with the nearest miss there is and what that example is on.
    Not(Option<(Miss, String)>),
}

/// The facade's documentation as a reader has it.
struct Book {
    items: BTreeMap<String, Item>,
    /// The public modules each page is listed on.
    homes: BTreeMap<String, BTreeSet<String>>,
    examples: Vec<Example>,
    names: Names,
    surface: Surface,
}

/// What the check finds.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Every public item by its path from the facade's root, a field as
    /// `Type.field`, and how it stands.
    pub items: BTreeMap<String, (Item, Standing)>,
    pub problems: Vec<String>,
}

// ---- comments ----------------------------------------------------------------------

/// The lines of a doc comment, or nothing of a comment that is none; `inner` is
/// one on what it stands in, `//!`.
fn said(comment: &str, inner: bool) -> Vec<String> {
    let (line, block) = if inner {
        ("//!", "/*!")
    } else {
        ("///", "/**")
    };
    if let Some(text) = comment.strip_prefix(line) {
        // A row of slashes is no doc comment.
        return if text.starts_with('/') {
            Vec::new()
        } else {
            vec![text.to_string()]
        };
    }
    let text = comment.strip_prefix(block);
    let text = text.and_then(|text| text.strip_suffix("*/"));
    let Some(text) = text.filter(|text| !text.starts_with('*')) else {
        return Vec::new();
    };
    let each = text.lines().map(|line| {
        let own = line.trim_start();
        own.strip_prefix('*').unwrap_or(own).to_string()
    });
    each.collect()
}

/// The first token at or after `at` that begins no attribute.
fn after_attributes(src: &Source, at: usize) -> usize {
    let mut at = at;
    loop {
        let open = at + 1 + usize::from(src.is(at + 1, '!'));
        if !src.is(at, '#') || !src.is(open, '[') {
            return at;
        }
        at = src.close(open, src.toks.len());
    }
}

/// The doc comment on the item, the field or the arm whose first token is
/// `from`, or, `inner`, on the module whose first token that is: what stands
/// after the token before it and before the first that is no attribute's.
fn comment(text: &str, src: &Source, from: usize, inner: bool) -> Vec<String> {
    let offset = |at: usize| src.toks.get(at).map_or(text.len(), |(offset, _)| *offset);
    let begins = from.checked_sub(1).map_or(0, offset);
    let ends = offset(after_attributes(src, from));
    let first = src.comments.partition_point(|(at, _)| *at < begins);
    let each = src.comments[first..].iter();
    each.take_while(|(at, _)| *at < ends)
        .flat_map(|&(from, to)| said(&text[from..to], inner))
        .collect()
}

/// How rustdoc takes the block whose fence says `info`, or nothing where it is
/// no example.
fn run_of(info: &str) -> Option<Run> {
    let mut run = Run::Runs;
    let words = info.split(|mark: char| mark == ',' || mark.is_whitespace());
    for word in words.filter(|word| !word.is_empty()) {
        match word {
            "rust" | "should_panic" | "test_harness" | "standalone_crate" => {}
            "no_run" => run = Run::Compiles,
            _ if word.starts_with("edition") => {}
            _ => return None,
        }
    }
    Some(run)
}

/// The examples among the fenced blocks of a comment.
fn examples_in(lines: &[String]) -> Vec<(Run, Code)> {
    let mut out = Vec::new();
    // The fence that is open, its mark and its length, with what it says.
    let mut open: Option<(char, usize, &str)> = None;
    let mut inside: Vec<String> = Vec::new();
    let mut close = |says: &str, inside: &mut Vec<String>| {
        let lines = std::mem::take(inside);
        out.extend(run_of(says).map(|run| (run, Code::of(&lines))));
    };
    for line in lines {
        let text = line.trim();
        let mark = text.chars().next().filter(|mark| matches!(mark, '`' | '~'));
        let count = text.chars().take_while(|own| Some(*own) == mark).count();
        match open {
            Some((own, least, says)) => {
                if mark == Some(own) && count >= least && count == text.len() {
                    close(says, &mut inside);
                    open = None;
                } else {
                    inside.push(line.clone());
                }
            }
            None => {
                let says = text[count..].trim();
                // A span of code in a line of text is no fence.
                if let Some(mark) = mark.filter(|_| count >= 3 && !says.contains('`')) {
                    open = Some((mark, count, says));
                }
            }
        }
    }
    // One that nothing closes runs to the end of its comment.
    if let Some((_, _, says)) = open {
        close(says, &mut inside);
    }
    out
}

// ---- the book ----------------------------------------------------------------------

/// The parent of a path: its module's, or its type's.
fn parent(path: &str) -> &str {
    path.rsplit_once("::").map_or("", |(parent, _)| parent)
}

/// The last name of a path, a field's after its `.`.
fn last(path: &str) -> &str {
    path.rsplit([':', '.']).next().unwrap_or(path)
}

/// The module a source file is, its crate's name first.
fn module_name(file: &str) -> String {
    let krate = file.strip_prefix("crates/").unwrap_or(file);
    let krate = krate.split('/').next().unwrap_or(krate).replace('-', "_");
    let mut whole = vec![krate];
    whole.extend(module_of(file));
    whole.join("::")
}

/// The items of `all`, each with its kind, its page and its module. A field is
/// written `Type.field`, since a type may have a method of that name too.
fn items_of(all: &Items, surface: &Surface) -> BTreeMap<String, Item> {
    let module = |path: &str| {
        let file = all.files.get(path);
        file.map_or_else(|| FACADE.to_string(), |file| module_name(file))
    };
    let mut out = BTreeMap::new();
    for (path, item) in &all.items {
        let (kind, page) = match item.kind {
            coverage::Kind::Type => (Kind::Type, path.as_str()),
            coverage::Kind::Function => (Kind::Function, path.as_str()),
            coverage::Kind::Constant => (Kind::Constant, path.as_str()),
            coverage::Kind::Method => (Kind::Method, parent(path)),
        };
        let item = Item {
            kind,
            page: page.to_string(),
            module: module(path),
        };
        out.insert(path.clone(), item);
    }
    for part in &all.parts {
        let own = parent(part);
        let shape = surface.types.get(own).map(|ty| &ty.kind);
        let (kind, path) = if matches!(shape, Some(signatures::Kind::Enum(_))) {
            (Kind::Arm, part.clone())
        } else {
            (Kind::Field, format!("{own}.{}", last(part)))
        };
        let item = Item {
            kind,
            page: own.to_string(),
            module: module(own),
        };
        out.insert(path, item);
    }
    out
}

/// What each path of the crates that an example may name names: of the facade
/// everything, and of the engine crates what the facade has of theirs and the
/// types it has not.
fn names_of(facade: &mut Facade<'_>, paths: &BTreeMap<Def, String>, crates: &[String]) -> Names {
    let mut out = Names::new();
    for krate in crates {
        for (def, own) in reached(facade, krate).defs {
            let is_type = matches!(def.keyword.as_str(), "struct" | "enum" | "union" | "trait");
            let name = match paths.get(&def) {
                Some(path) => Name::Facade(path.clone()),
                None if is_type => Name::Inner(def.krate, def.name),
                None => continue,
            };
            let own = own.into_iter();
            out.extend(own.map(|path| (format!("{krate}::{path}"), name.clone())));
        }
    }
    out
}

/// Whether a source may have an example in a comment.
fn has_fences(text: &str) -> bool {
    text.contains("```") || text.contains("~~~")
}

/// The examples on the pages of the items in `paths`: those in the comments of
/// each, of its parts and of its methods.
fn examples_of_items(
    tree: &Tree,
    facade: &mut Facade<'_>,
    paths: &BTreeMap<Def, String>,
) -> Vec<Example> {
    let mut out = Vec::new();
    for (def, path) in paths {
        // Each comment of the page: what it is on, its file and first token.
        let mut comments: Vec<(String, String, usize)> = Vec::new();
        let is_fenced = |file: &str| tree.get(file).is_some_and(|text| has_fences(text));
        if is_fenced(&def.file) {
            if let Some((item, _)) = facade.raw(def) {
                comments.push((path.clone(), def.file.clone(), item.from));
                let body = item.body.filter(|_| def.keyword == "trait");
                if let (Some((from, to)), Some(src)) = (body, facade.source(&def.file)) {
                    for asked in items(src, from, to) {
                        let name = asked.name.clone().unwrap_or_default();
                        let on = format!("{path}::{name}");
                        comments.push((on, def.file.clone(), asked.from));
                    }
                }
            }
            let mark = if def.keyword == "enum" { "::" } else { "." };
            for (part, from) in facade.parts(def) {
                comments.push((format!("{path}{mark}{part}"), def.file.clone(), from));
            }
        }
        for file in facade.blocks(def) {
            if !is_fenced(&file) {
                continue;
            }
            for block in facade.blocks_in(def, &file) {
                comments.push((path.clone(), file.clone(), block.item.from));
                let Some(src) = facade.source(&file) else {
                    continue;
                };
                for method in items(src, block.body.0, block.body.1) {
                    let is_own = method.public && !method.hidden(src);
                    if let Some(name) = method.name.filter(|_| is_own) {
                        comments.push((format!("{path}::{name}"), file.clone(), method.from));
                    }
                }
            }
        }
        for (on, file, from) in comments {
            let (Some(text), Some(src)) = (tree.get(&file), facade.source(&file)) else {
                continue;
            };
            for (run, code) in examples_in(&comment(text, src, from, false)) {
                out.push(Example {
                    on: format!("`{on}`"),
                    pages: BTreeSet::from([path.clone()]),
                    modules: BTreeSet::new(),
                    run,
                    code,
                });
            }
        }
    }
    out
}

/// The examples in the comments of the facade's public modules, and those on
/// its `pub use`s, which are on the page of each item they bring in.
fn examples_of_modules(
    tree: &Tree,
    facade: &mut Facade<'_>,
    paths: &BTreeMap<Def, String>,
    modules: &BTreeMap<String, (String, Vec<String>)>,
) -> Vec<Example> {
    let mut out = Vec::new();
    let mut add =
        |on: String, pages: &BTreeSet<String>, own: &BTreeSet<String>, lines: &[String]| {
            for (run, code) in examples_in(lines) {
                out.push(Example {
                    on: on.clone(),
                    pages: pages.clone(),
                    modules: own.clone(),
                    run,
                    code,
                });
            }
        };
    let on = |path: &str| match path {
        "" => "the crate".to_string(),
        path => format!("the module `{path}`"),
    };
    // Each module once, with every path it has.
    let mut each: BTreeMap<&(String, Vec<String>), BTreeSet<String>> = BTreeMap::new();
    for (path, module) in modules {
        each.entry(module).or_default().insert(path.clone());
    }
    for ((krate, module), own) in each {
        let Some(loc) = facade.locate(krate, module) else {
            continue;
        };
        let listed = facade.items_at(&loc);
        let (Some(text), Some(src)) = (tree.get(&loc.file), facade.source(&loc.file)) else {
            continue;
        };
        if !has_fences(text) {
            continue;
        }
        let first = own.iter().next().cloned().unwrap_or_default();
        let lines = comment(text, src, loc.range.0, true);
        add(on(&first), &BTreeSet::new(), &own, &lines);
        if krate != FACADE {
            continue;
        }
        // What stands on a `mod` and a `use` of the module's.
        let mut uses = Vec::new();
        for item in listed.iter() {
            if !item.public || item.hidden(src) || !matches!(item.keyword.as_str(), "mod" | "use") {
                continue;
            }
            let lines = comment(text, src, item.from, false);
            if examples_in(&lines).is_empty() {
                continue;
            }
            match &item.name {
                Some(name) => {
                    let inner = own.iter().map(|path| match path.as_str() {
                        "" => name.clone(),
                        path => format!("{path}::{name}"),
                    });
                    let inner: BTreeSet<String> = inner.collect();
                    let first = inner.iter().next().cloned().unwrap_or_default();
                    add(on(&first), &BTreeSet::new(), &inner, &lines);
                }
                None => uses.push((use_leaves(src, item.head.0, item.head.1), lines)),
            }
        }
        for (leaves, lines) in uses {
            let mut pages = BTreeSet::new();
            let mut inner = BTreeSet::new();
            for leaf in leaves.iter().filter(|leaf| !leaf.glob) {
                let found = facade.resolve(krate, module, &leaf.path, 0);
                pages.extend(found.iter().filter_map(|def| paths.get(def).cloned()));
                if found.is_empty() {
                    let name = leaf.name().unwrap_or_default();
                    let own = own.iter().map(|path| format!("{path}::{name}"));
                    inner.extend(own.map(|path| path.trim_start_matches("::").to_string()));
                }
            }
            let names: Vec<String> = pages.iter().map(|path| format!("`{path}`")).collect();
            let on = format!("the `pub use` of {}", names.join(", "));
            add(on, &pages, &inner, &lines);
        }
    }
    out
}

/// The crates whose paths the examples name.
fn crates_named(tree: &Tree, examples: &[Example]) -> Vec<String> {
    let dirs = tree.keys().filter_map(|path| path.strip_prefix("crates/"));
    let crates: BTreeSet<String> = dirs
        .filter_map(|rest| rest.split('/').next())
        .map(|dir| dir.replace('-', "_"))
        .collect();
    let is_named = |krate: &String| {
        let path = format!("{krate}::");
        let mut lines = examples.iter().flat_map(|example| &example.code.lines);
        lines.any(|(_, line)| line.contains(&path))
    };
    crates.into_iter().filter(is_named).collect()
}

/// Reads the facade's documentation.
fn read(tree: &Tree) -> Book {
    let tree = &expanded(tree);
    let mut facade = Facade::new(tree);
    let Reached {
        defs,
        modules,
        unresolved,
    } = reached(&mut facade, FACADE);
    let mut homes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for (def, all) in defs {
        let path = shortest(&all).to_string();
        let parents = all.iter().map(|path| parent(path).to_string());
        homes.entry(path.clone()).or_default().extend(parents);
        paths.insert(def, path);
    }
    let (surface, mut facade) = signatures::read_with(tree, facade, paths.clone());
    let mut examples = examples_of_items(tree, &mut facade, &paths);
    examples.extend(examples_of_modules(tree, &mut facade, &paths, &modules));
    let crates = crates_named(tree, &examples);
    let names = names_of(&mut facade, &paths, &crates);
    let items = items_of(&listed(&mut facade, paths, unresolved), &surface);
    Book {
        items,
        homes,
        examples,
        names,
        surface,
    }
}

// ---- the judgement -------------------------------------------------------------------

/// How each item of `book` stands, where the examples of the items `outside`
/// may be `no_run`.
fn standings(book: &Book, outside: &[(&str, &str)]) -> BTreeMap<String, Standing> {
    let mut out: BTreeMap<String, Standing> = book
        .items
        .keys()
        .map(|path| (path.clone(), Standing::Not(None)))
        .collect();
    // The items of each kind and name.
    let mut members: BTreeMap<(Kind, &str), Vec<&String>> = BTreeMap::new();
    for (path, item) in &book.items {
        let own = members.entry((item.kind, last(path))).or_default();
        own.push(path);
    }
    let none = BTreeSet::new();
    for example in &book.examples {
        let is_here = |path: &str| {
            let page = book.items.get(path).map(|item| item.page.as_str());
            let homes = page.and_then(|page| book.homes.get(page)).unwrap_or(&none);
            page.is_some_and(|page| example.pages.contains(page))
                || !homes.is_disjoint(&example.modules)
        };
        let Uses {
            items,
            calls,
            fields,
            asserts,
        } = uses::read(&example.code, &book.names, &book.surface);
        let mut found: Vec<(&str, Option<Miss>)> = Vec::new();
        for (path, is_shown) in &items {
            let may_not_run = outside.iter().any(|(own, _)| own == path);
            let miss = if !is_here(path) {
                Some(Miss::Elsewhere)
            } else if !is_shown {
                Some(Miss::Hidden)
            } else if !asserts {
                Some(Miss::AssertsNothing)
            } else if example.run == Run::Compiles && !may_not_run {
                Some(Miss::NotRun)
            } else {
                None
            };
            found.push((path, miss));
        }
        let calls = calls
            .iter()
            .map(|(name, shown)| (Kind::Method, name, shown));
        let fields = fields
            .iter()
            .map(|(name, shown)| (Kind::Field, name, shown));
        for (kind, name, is_shown) in calls.chain(fields) {
            let all = members.get(&(kind, name.as_str())).into_iter().flatten();
            let here: Vec<&&String> = all.filter(|path| is_here(path)).collect();
            let is_common = kind == Kind::Method && standard::is_common(name);
            let is_told = here.len() == 1 && !is_common;
            let counts = is_told && *is_shown && asserts && example.run == Run::Runs;
            let miss = (!counts).then_some(Miss::Unsure);
            found.extend(here.into_iter().map(|path| (path.as_str(), miss)));
        }
        for (path, miss) in found {
            let Some(standing) = out.get_mut(path) else {
                continue;
            };
            let Some(miss) = miss else {
                *standing = Standing::Shown;
                continue;
            };
            let is_nearer = match standing {
                Standing::Shown => false,
                Standing::Not(None) => true,
                Standing::Not(Some((own, _))) => miss < *own,
            };
            if is_nearer {
                *standing = Standing::Not(Some((miss, example.on.clone())));
            }
        }
    }
    out
}

/// Why an item that stands so is not shown, as a line says it.
fn reason(standing: &Standing) -> String {
    let Standing::Not(Some((miss, on))) = standing else {
        return "no example uses it".to_string();
    };
    match miss {
        Miss::Hidden => format!("the example on {on} uses it in hidden lines alone"),
        Miss::AssertsNothing => format!("the example on {on} uses it and asserts nothing"),
        Miss::NotRun => format!("the example on {on} uses it and is `no_run`"),
        Miss::Unsure => format!(
            "the example on {on} calls or reads that name on a value whose type the check \
             cannot tell"
        ),
        Miss::Elsewhere => format!("the example on {on} uses it, on another page"),
    }
}

/// The modules a list names, one a line; a line that begins with `#` is about
/// the list.
fn modules_in(list: &str) -> Vec<&str> {
    let lines = list.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// Judges the facade in `tree` against the modules that `owed` names, where the
/// examples of the items `outside` may be `no_run`.
pub fn judge(tree: &Tree, owed: &str, outside: &[(&str, &str)]) -> Outcome {
    let book = read(tree);
    let standings = standings(&book, outside);
    let mut problems = Vec::new();
    let owed = modules_in(owed);
    let mut owing: BTreeSet<&str> = BTreeSet::new();
    for (path, item) in &book.items {
        let standing = &standings[path];
        if *standing == Standing::Shown {
            continue;
        }
        owing.insert(&item.module);
        if !owed.contains(&item.module.as_str()) {
            problems.push(format!(
                "`{path}`, in {}, is shown by no example: {}",
                item.module,
                reason(standing)
            ));
        }
    }
    let mut seen = BTreeSet::new();
    for module in owed {
        if !seen.insert(module) {
            problems.push(format!("{OWED} has {module} twice"));
        } else if !owing.contains(module) {
            problems.push(format!("{OWED}: {module} owes nothing: take its line off"));
        }
    }
    if !outside.is_empty() {
        // An allowance that outlives its need is how the next one gets in.
        let run = self::standings(&book, &[]);
        for (path, needs) in outside {
            match run.get(*path) {
                None => problems.push(format!("`{path}`, said to need {needs}, is no public item")),
                Some(Standing::Shown) => problems.push(format!(
                    "`{path}`, said to need {needs}, is shown by an example that runs: take it off"
                )),
                Some(Standing::Not(_)) => {}
            }
        }
    }
    // Both have the same paths in the same order.
    let items = book.items.into_iter().zip(standings.into_values());
    let items = items.map(|((path, item), standing)| (path, (item, standing)));
    Outcome {
        items: items.collect(),
        problems,
    }
}

// ---- the task ------------------------------------------------------------------------

fn outcome(root: &Path) -> Result<Outcome, Vec<String>> {
    let tree = coverage::read_tree(root).map_err(|problem| vec![problem])?;
    let owed = std::fs::read_to_string(root.join(OWED));
    let owed = owed.map_err(|error| vec![format!("{OWED}: {error}")])?;
    Ok(judge(&tree, &owed, OUTSIDE))
}

/// `cargo xtask check`'s part: the problems, none printed.
///
/// # Errors
///
/// Each item without an example in a module that is not owed, and each owed
/// module that owes nothing.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let Outcome { problems, .. } = outcome(root)?;
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// `cargo xtask doc-examples [MODULE...]`: each item without an example, its
/// module first, with why the nearest example is none; those of the modules
/// named, and of the modules inside them, where any is. Then the tally, and the
/// problems.
///
/// # Errors
///
/// What [`check`] finds, and a name that is no module of an item's.
pub fn run(root: &Path, modules: &[String]) -> Result<(), Vec<String>> {
    let Outcome { items, problems } = outcome(root)?;
    let is_in =
        |module: &str, asked: &String| module == asked || module.starts_with(&format!("{asked}::"));
    let has_any = |asked: &&String| items.values().any(|(item, _)| is_in(&item.module, asked));
    let unknown: Vec<String> = modules
        .iter()
        .filter(|asked| !has_any(asked))
        .map(|asked| format!("no public item is written in {asked}"))
        .collect();
    if !unknown.is_empty() {
        return Err(unknown);
    }
    let mut counts: BTreeMap<Kind, (usize, usize)> = BTreeMap::new();
    let mut lines = Vec::new();
    let mut owing = BTreeSet::new();
    for (path, (item, standing)) in &items {
        if !modules.is_empty() && !modules.iter().any(|asked| is_in(&item.module, asked)) {
            continue;
        }
        let (all, shown) = counts.entry(item.kind).or_default();
        *all += 1;
        if *standing == Standing::Shown {
            *shown += 1;
        } else {
            owing.insert(&item.module);
            lines.push((&item.module, path, reason(standing)));
        }
    }
    lines.sort();
    for (module, path, why) in &lines {
        println!("{module}\t{path}\t{why}");
    }
    let each = KINDS.iter().filter_map(|(kind, name)| {
        let (all, shown) = counts.get(kind)?;
        Some(format!("{shown} of {all} {name}"))
    });
    let each: Vec<String> = each.collect();
    let (all, shown) = counts
        .values()
        .fold((0, 0), |(all, shown), one| (all + one.0, shown + one.1));
    println!(
        "doc-examples: RAN {all} public items, {shown} shown ({}); {} without an example in {} \
         module(s), {} problem(s)",
        each.join(", "),
        lines.len(),
        owing.len(),
        problems.len()
    );
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

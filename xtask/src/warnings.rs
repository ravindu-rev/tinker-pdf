//! `cargo xtask warnings`: writes [`FILE`], the catalogue of every typed
//! warning and refusal the facade gives, with what each means and what to do
//! about it (row SU-19). `cargo xtask check` makes it again and fails where the
//! two differ, so the file is never edited: what it says stands where the
//! variants are.
//!
//! # What it is of
//!
//! Every type by which the facade says that something was not as it should be:
//!
//! - what a public call refuses with: the error of a `Result` that a function, a
//!   method, a trait's method or a closure it takes gives;
//! - what is named as one: a type whose name ends in one of [`WORDS`], a `Kind`
//!   after it aside;
//! - each of [`ALSO`], which say it by another name.
//!
//! An enum has an entry for each of its variants. A struct that holds one of
//! these types says where it stands and nothing more (`PatternError` is its
//! `PatternErrorKind` and the place), so it has none; a struct that holds none is
//! an entry itself.
//!
//! # Where the words come from
//!
//! From the doc comments, read as `bindings-coverage` reads the items. What a
//! variant means is the first paragraph of its comment, and its remedy is the
//! paragraph that begins with `Remedy:`:
//!
//! ```text
//! /// 7.5.5: the file does not say where its cross-reference table begins, and
//! /// was read from end to end to find its objects.
//! ///
//! /// Remedy: save the document, which writes a file that says it.
//! StartxrefMissing,
//! ```
//!
//! A remedy that is the same whichever variant it is stands once, in the
//! comment of the type, and a variant that has one of its own has that one. A
//! variant that hands on what another type of the catalogue says, as
//! `Cos(CosError)` does, needs neither: its remedy is that type's.
//!
//! # What fails
//!
//! A variant without a meaning or without a remedy, by the file it stands in, so
//! that one is written with the variant; a remedy that is no paragraph of its
//! own, since the bindings repeat the first; and a name of [`ALSO`] that the
//! facade does not have.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::coverage::{literals, read_tree, Source, Tree};
use crate::projection::emit::said;
use crate::projection::read::{read, Arm, Kind, Surface, Type};
use crate::projection::types::{Name, Ty};

/// The catalogue.
pub const FILE: &str = "docs/warnings.md";

/// What the name of a type that says a warning or a refusal ends in, a `Kind`
/// after it aside.
const WORDS: &[&str] = &[
    "Defect", "Error", "Fault", "Problem", "Reason", "Refusal", "Warning", "Weakness",
];

/// The types that say one by another name: why a thing that was asked for was
/// left as it was.
const ALSO: &[&str] = &[
    "HandlerNote",
    "NotCarried",
    "NotDrawn",
    "ProofUnavailable",
    "Unchecked",
    "UnreachedPart",
    "WhyKept",
    "bookmarks::Unwritten",
    "layout_api::NotStreamed",
    "outline_text::WhyLeft",
    "recolour::WhyLeft",
    "trim::WhyLeft",
];

/// What the paragraph of a remedy begins with.
const REMEDY: &str = "Remedy:";

/// The method of a type that gives the name each of its variants is printed by.
const PRINTED: &str = "as_str";

/// A type of the catalogue.
struct Entry {
    /// Its path from the facade's root.
    path: String,
    /// What it is, and what to do whichever of it is the case.
    means: String,
    remedy: Option<String>,
    /// Its variants, and none where it is a struct.
    variants: Vec<Variant>,
}

/// A variant of one.
struct Variant {
    name: String,
    /// What it is called where it is printed.
    printed: Option<String>,
    means: String,
    remedy: Option<String>,
    /// The type of the catalogue that it hands on, by its path.
    hands_on: Option<String>,
}

/// Whether the name of the type at `path` says a warning or a refusal.
fn is_named(path: &str) -> bool {
    let name = path.rsplit("::").next().unwrap_or(path);
    let name = name.strip_suffix("Kind").unwrap_or(name);
    WORDS.iter().any(|word| name.ends_with(word))
}

/// The facade's types that are an error of a `Result` in `ty`, into `found`.
fn refused(ty: &Ty, found: &mut BTreeSet<String>) {
    if let Some(("Result", [_, error])) = ty.std() {
        found.extend(facade_names(error).map(str::to_string));
    }
    match ty {
        Ty::Prim(_) => {}
        Ty::Ref { to, .. } | Ty::Slice(to) | Ty::Array(to, _) | Ty::Bound(_, to) => {
            refused(to, found);
        }
        Ty::Tuple(all) | Ty::Bounds { all, .. } | Ty::Path { args: all, .. } => {
            all.iter().for_each(|ty| refused(ty, found));
        }
        Ty::Call { args, answer } => {
            args.iter().for_each(|ty| refused(ty, found));
            refused(answer, found);
        }
    }
}

/// The types of the facade that `ty` names.
fn facade_names(ty: &Ty) -> impl Iterator<Item = &str> {
    ty.names().into_iter().filter_map(|name| match name {
        Name::Facade(path) => Some(path.as_str()),
        _ => None,
    })
}

/// The types that say a warning or a refusal, those that hold one among them.
fn members(surface: &Surface) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = ALSO.iter().map(ToString::to_string).collect();
    found.extend(surface.types.keys().filter(|path| is_named(path)).cloned());
    for call in surface
        .calls
        .values()
        .chain(surface.asked.values().flatten())
    {
        refused(&call.answer, &mut found);
        call.args.iter().for_each(|(_, ty)| refused(ty, &mut found));
    }
    found.retain(|path| {
        let kind = surface.types.get(path).map(|ty| &ty.kind);
        matches!(kind, Some(Kind::Enum(_) | Kind::Struct { .. }))
    });
    found
}

/// The type of the catalogue that the fields of a type at `path` lead to: the
/// type itself, or what a struct of `members` holds.
fn leads<'a>(surface: &'a Surface, members: &BTreeSet<String>, path: &'a str) -> Option<&'a str> {
    let ty = members.get(path).and_then(|_| surface.types.get(path))?;
    let Kind::Struct { fields, .. } = &ty.kind else {
        return Some(path);
    };
    let mut held = fields.iter().flat_map(|field| facade_names(&field.ty));
    held.find_map(|held| {
        let ty = surface.types.get(held)?;
        let is_enum = matches!(ty.kind, Kind::Enum(_)) && members.contains(held);
        is_enum.then_some(held)
    })
    .or(Some(path))
}

/// The first paragraph of `doc`, which says what the thing is.
fn means(doc: &[String]) -> String {
    let first = said(doc).join(" ");
    if first.starts_with(REMEDY) {
        String::new()
    } else {
        first
    }
}

/// The paragraph of `doc` that says a remedy, without its first word.
fn remedy(doc: &[String]) -> Option<String> {
    let at = doc.iter().position(|line| line.starts_with(REMEDY))?;
    let whole = said(&doc[at..]).join(" ");
    let text = whole.strip_prefix(REMEDY)?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Whether a remedy in `doc` begins a paragraph, or there is none.
fn is_apart(doc: &[String]) -> bool {
    let at = doc.iter().position(|line| line.starts_with(REMEDY));
    at.is_none_or(|at| at == 0 || doc[at - 1].trim().is_empty())
}

/// The types of the catalogue, in the order of their paths, and what is wrong
/// with them.
fn entries(tree: &Tree) -> (Vec<Entry>, Vec<String>) {
    let surface = read(tree);
    let members = members(&surface);
    let mut problems: Vec<String> = ALSO
        .iter()
        .filter(|path| !members.contains(**path))
        .map(|path| format!("`{path}` of `ALSO` is no type of the facade"))
        .collect();
    let mut out = Vec::new();
    for path in &members {
        let Some(ty) = surface.types.get(path) else {
            continue;
        };
        if leads(&surface, &members, path) != Some(path) {
            continue;
        }
        let entry = entry(tree, &surface, &members, ty);
        judge(ty, &entry, &mut problems);
        out.push(entry);
    }
    (out, problems)
}

/// The entry of `ty`.
fn entry(tree: &Tree, surface: &Surface, members: &BTreeSet<String>, ty: &Type) -> Entry {
    let printed = || {
        // Few files have one, and to read a file for it takes a while.
        let text = tree.get(&ty.file).filter(|text| text.contains(PRINTED));
        Some(literals(&Source::new(text?), &ty.name, PRINTED))
    };
    let hands_on = |arm: &Arm| {
        let mut held = arm.fields.iter().flat_map(|field| facade_names(&field.ty));
        held.find_map(|held| leads(surface, members, held))
            .map(str::to_string)
    };
    let variants = match &ty.kind {
        Kind::Enum(arms) => {
            let printed = printed().unwrap_or_default();
            let variant = |arm: &Arm| Variant {
                name: arm.name.clone(),
                printed: printed.get(&arm.name).cloned(),
                means: means(&arm.doc),
                remedy: remedy(&arm.doc),
                hands_on: hands_on(arm),
            };
            arms.iter().map(variant).collect()
        }
        _ => Vec::new(),
    };
    Entry {
        path: ty.path.clone(),
        means: means(&ty.doc),
        remedy: remedy(&ty.doc),
        variants,
    }
}

/// What is wrong with the comments of `ty`, whose entry is `entry`.
fn judge(ty: &Type, entry: &Entry, problems: &mut Vec<String>) {
    let mut wrong = |name: &str, what: &str| {
        problems.push(format!("{}: `{name}` {what}", ty.file));
    };
    let apart = "has a remedy that is no paragraph of its own: a line `///` before it";
    let none = "says no remedy: a paragraph `Remedy: …` in its doc comment";
    let unsaid = "has no meaning: the first paragraph of its doc comment says it";
    if entry.means.is_empty() {
        wrong(&ty.path, unsaid);
    }
    if !is_apart(&ty.doc) {
        wrong(&ty.path, apart);
    }
    if let (Kind::Struct { .. }, None) = (&ty.kind, &entry.remedy) {
        wrong(&ty.path, none);
    }
    let Kind::Enum(arms) = &ty.kind else {
        return;
    };
    for (arm, variant) in arms.iter().zip(&entry.variants) {
        let name = format!("{}::{}", ty.path, arm.name);
        if variant.means.is_empty() {
            wrong(&name, unsaid);
        }
        if !is_apart(&arm.doc) {
            wrong(&name, apart);
        }
        let is_said = variant.remedy.is_some() || variant.hands_on.is_some();
        if !is_said && entry.remedy.is_none() {
            let or = "or in its type's, where every variant has the same";
            wrong(&name, &format!("{none}, {or}"));
        }
    }
}

/// `text` as a cell of a table has it, or a paragraph: a `|` would end a cell,
/// and a `<` outside code begin an element.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    let mut is_code = false;
    for letter in text.chars() {
        match letter {
            '`' => is_code = !is_code,
            '|' => out.push('\\'),
            '<' if !is_code => out.push('\\'),
            _ => {}
        }
        out.push(letter);
    }
    out
}

/// A remedy as a sentence.
fn sentence(remedy: &str) -> String {
    let mut letters = remedy.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    escaped(&(first.unwrap_or_default() + letters.as_str()))
}

/// The link to the entry of the type at `path`, called `name` there: the anchor
/// is the heading's letters, numbers and underscores in lower case.
fn link(name: &str, path: &str) -> String {
    let anchor: String = path
        .chars()
        .filter(|letter| letter.is_alphanumeric() || *letter == '_')
        .flat_map(char::to_lowercase)
        .collect();
    format!("[`{name}`](#{anchor})")
}

/// The part of the facade that the type at `path` is in.
fn part(path: &str) -> &str {
    path.split_once("::").map_or("", |(part, _)| part)
}

/// The heading of a part.
fn heading(part: &str) -> String {
    if part.is_empty() {
        "The crate itself".to_string()
    } else {
        format!("`{part}`")
    }
}

/// The catalogue's text.
fn written(entries: &[Entry]) -> String {
    let mut parts: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        parts.entry(part(&entry.path)).or_default().push(entry);
    }
    let mut out = String::from(HEAD);
    for (part, entries) in &parts {
        let within = |path: &str| path[part.len()..].trim_start_matches(':').to_string();
        let links = entries
            .iter()
            .map(|entry| link(&within(&entry.path), &entry.path));
        let links: Vec<String> = links.collect();
        let _ = writeln!(out, "- {}: {}", heading(part), links.join(", "));
    }
    for (part, entries) in &parts {
        let _ = writeln!(out, "\n## {}", heading(part));
        for entry in entries {
            section(entry, &mut out);
        }
    }
    out
}

/// One type's section.
fn section(entry: &Entry, out: &mut String) {
    let _ = writeln!(out, "\n### `{}`\n\n{}", entry.path, escaped(&entry.means));
    if let Some(remedy) = &entry.remedy {
        let _ = writeln!(out, "\n**Remedy.** {}", sentence(remedy));
    }
    if entry.variants.is_empty() {
        return;
    }
    let is_own = |variant: &Variant| variant.remedy.is_some() || variant.hands_on.is_some();
    // Where none has its own, what stands above is all there is to say.
    let is_wide = entry.variants.iter().any(is_own);
    out.push_str(if is_wide {
        "\n| Variant | What it means | Remedy |\n| --- | --- | --- |\n"
    } else {
        "\n| Variant | What it means |\n| --- | --- |\n"
    });
    for variant in &entry.variants {
        let printed = variant.printed.as_ref();
        let printed = printed.map_or(String::new(), |own| format!("<br>`{own}`"));
        let means = escaped(&variant.means);
        let _ = write!(out, "| `{}`{printed} | {means} |", variant.name);
        if is_wide {
            let remedy = match (&variant.remedy, &variant.hands_on) {
                (Some(remedy), _) => sentence(remedy),
                (None, Some(path)) => format!("What {} says", link(path, path)),
                (None, None) => "As above".to_string(),
            };
            let _ = write!(out, " {remedy} |");
        }
        out.push('\n');
    }
}

/// What the catalogue begins with.
const HEAD: &str = "\
<!-- Generated by `cargo xtask warnings` from the doc comments of the facade's \
types. Do not edit: a meaning and a remedy stand with the variant they are of. -->

# Warnings and refusals

Every typed warning and refusal of the engine: what each means, and what to do
about it. A warning stands beside a result, and says what the result was made in
spite of. A refusal stands in place of one.

Each type is under its path in the `tinker_pdf` crate, which the bindings name
theirs after. Where a variant has a name that is printed, as `tpdf` prints a
document's warnings, that name is under its own.

What a validator finds of a document that claims PDF/A, PDF/UA or PDF/X is no
warning of the engine's: [features/pdfa.md](features/pdfa.md),
[features/pdfua.md](features/pdfua.md) and [features/pdfx.md](features/pdfx.md)
have those by the clauses they are of.

";

/// The catalogue of `tree`.
///
/// # Errors
///
/// Each variant that has no meaning or no remedy, and whatever else the head of
/// this module says fails.
pub fn catalogue(tree: &Tree) -> Result<String, Vec<String>> {
    let (entries, problems) = entries(tree);
    if problems.is_empty() {
        Ok(written(&entries))
    } else {
        Err(problems)
    }
}

/// `cargo xtask check`'s part: that what is committed is what the generator
/// writes.
///
/// # Errors
///
/// What [`catalogue`] says, or that the file is another.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let tree = read_tree(root).map_err(|problem| vec![problem])?;
    let text = catalogue(&tree)?;
    let found = std::fs::read_to_string(root.join(FILE)).unwrap_or_default();
    if found.replace("\r\n", "\n") == text {
        Ok(())
    } else {
        Err(vec![format!(
            "{FILE} is not what `cargo xtask warnings` writes"
        )])
    }
}

/// `cargo xtask warnings`: writes the catalogue.
///
/// # Errors
///
/// What [`catalogue`] says, and a file that could not be written.
pub fn run(root: &Path) -> Result<(), Vec<String>> {
    let tree = read_tree(root).map_err(|problem| vec![problem])?;
    let text = catalogue(&tree)?;
    std::fs::write(root.join(FILE), text).map_err(|error| vec![format!("{FILE}: {error}")])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A facade with a type of each kind there is: what a call refuses with,
    /// what a warning's name says, a struct round one, a struct that is one, an
    /// error of another crate under another name, and what is neither.
    const FACADE: &str = r#"
pub use tinker_pdf_leaf::Error as LeafError;

/// Turns a page.
pub fn turn(page: u32) -> Result<(), Refused> { Ok(()) }
/// Feeds it, `ask` being who knows.
pub fn feed(ask: &dyn Fn(u32) -> Result<u8, Unfed>) -> bool { true }

/// Why a page
/// is not turned.
pub enum Refused {
    /// There is no page at [`Refused::NoPage`], `a|b` or <none>.
    ///
    /// More of it.
    ///
    /// Remedy: name a page that there is, and look twice at what
    /// the document has.
    NoPage(u32),
    /// The leaf refused it.
    Leaf(LeafError),
    /// It is held by what is round it.
    Held { by: LeafProblem },
}

/// What stands round one of a leaf's.
pub struct LeafProblem {
    /// Where.
    pub at: usize,
    pub kind: LeafError,
}

/// Nothing to feed it with.
///
/// Remedy: `feed` it later.
pub struct Unfed;

/// What was put up with.
///
/// Remedy: none is needed.
// A note.
#[derive(Clone)]
pub enum LooseWarningKind {
    /// One is loose.
    One,
    /// Two are.
    ///
    /// Remedy: tie one.
    Two { of: u8 },
}

impl LooseWarningKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LooseWarningKind::One => "one-loose",
            Self::Two { .. } => "two",
        }
    }
}

/// How it is turned.
pub enum Way {
    /// Round.
    Round,
}
"#;

    const LEAF: &str = "/// Why a leaf fell.\npub enum Error {\n    /// It was cold.\n    \
                        ///\n    /// Remedy: wait.\n    Cold,\n}\n";

    fn tree(facade: &str) -> Tree {
        Tree::from([
            (
                "crates/tinker-pdf/src/lib.rs".to_string(),
                facade.to_string(),
            ),
            (
                "crates/tinker-pdf-leaf/src/lib.rs".to_string(),
                LEAF.to_string(),
            ),
        ])
    }

    /// The entries of a small facade, without what the real one's `ALSO` has.
    fn made(facade: &str) -> (Vec<Entry>, Vec<String>) {
        let (entries, problems) = entries(&tree(facade));
        let own = problems.into_iter().filter(|why| !why.contains("`ALSO`"));
        (entries, own.collect())
    }

    #[test]
    fn a_catalogue_has_what_each_variant_means_and_what_to_do_about_it() {
        let (entries, problems) = made(FACADE);
        assert_eq!(problems, Vec::<String>::new());
        let text = written(&entries);
        assert_eq!(
            text.strip_prefix(HEAD),
            Some(
                "\
- The crate itself: [`LeafError`](#leaferror), [`LooseWarningKind`](#loosewarningkind), \
[`Refused`](#refused), [`Unfed`](#unfed)

## The crate itself

### `LeafError`

Why a leaf fell.

| Variant | What it means | Remedy |
| --- | --- | --- |
| `Cold` | It was cold. | Wait. |

### `LooseWarningKind`

What was put up with.

**Remedy.** None is needed.

| Variant | What it means | Remedy |
| --- | --- | --- |
| `One`<br>`one-loose` | One is loose. | As above |
| `Two`<br>`two` | Two are. | Tie one. |

### `Refused`

Why a page is not turned.

| Variant | What it means | Remedy |
| --- | --- | --- |
| `NoPage` | There is no page at `Refused::NoPage`, `a\\|b` or \\<none>. | \
Name a page that there is, and look twice at what the document has. |
| `Leaf` | The leaf refused it. | What [`LeafError`](#leaferror) says |
| `Held` | It is held by what is round it. | What [`LeafError`](#leaferror) says |

### `Unfed`

Nothing to feed it with.

**Remedy.** `feed` it later.
"
            )
        );
    }

    #[test]
    fn a_variant_that_says_no_remedy_fails_by_its_file() {
        let own = "crates/tinker-pdf/src/lib.rs";
        // Each change of the facade, and what is wrong with it then.
        for (from, to, wrong) in [
            (
                "    /// Remedy: name a page that there is, and look twice at what\n    \
                 /// the document has.\n",
                "",
                "`Refused::NoPage` says no remedy: a paragraph `Remedy: …` in its doc comment, \
                 or in its type's, where every variant has the same",
            ),
            (
                "    /// More of it.\n    ///\n",
                "    /// More of it.\n",
                "`Refused::NoPage` has a remedy that is no paragraph of its own: a line `///` \
                 before it",
            ),
            (
                "/// Remedy: `feed` it later.\n",
                "/// Remedy:\n",
                "`Unfed` says no remedy: a paragraph `Remedy: …` in its doc comment",
            ),
            (
                "    /// The leaf refused it.\n",
                "",
                "`Refused::Leaf` has no meaning: the first paragraph of its doc comment says it",
            ),
            (
                "/// What was put up with.\n///\n",
                "",
                "`LooseWarningKind` has no meaning: the first paragraph of its doc comment says it",
            ),
        ] {
            assert_eq!(FACADE.matches(from).count(), 1, "{from}");
            let (_, problems) = made(&FACADE.replace(from, to));
            assert!(
                problems.contains(&format!("{own}: {wrong}")),
                "{problems:#?}"
            );
        }
        // One of the type's own does for a variant that has none.
        let (_, problems) = made(&FACADE.replace("///\n/// Remedy: none is needed.\n", ""));
        let one = "`LooseWarningKind::One` says no remedy";
        assert!(
            problems.iter().any(|why| why.contains(one)),
            "{problems:#?}"
        );
        assert!(
            !problems.iter().any(|why| why.contains("::Two")),
            "{problems:#?}"
        );
    }

    #[test]
    fn a_name_that_the_facade_does_not_have_fails() {
        let (_, problems) = entries(&tree(FACADE));
        let gone: Vec<String> = ALSO
            .iter()
            .map(|path| format!("`{path}` of `ALSO` is no type of the facade"))
            .collect();
        assert_eq!(problems, gone);
    }
}

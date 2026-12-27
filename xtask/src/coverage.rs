//! `cargo xtask bindings-coverage`: every public facade item, listed against
//! the C ABI and each binding (row SU-12, ruling 11).
//!
//! Ruling 11 makes the facade the only public surface and every binding a
//! projection of it, so an item the facade has and a surface lacks is a debt.
//! This check finds the debts: it reads the facade's public items from its
//! source, each surface's exports from its own, joins the two, and fails on an
//! item a surface lacks that `docs/features/bindings.md` neither refuses by
//! name nor owes to a step of SU-12. It reads files and spawns nothing.
//!
//! # The items
//!
//! An item is a public type (struct, enum, union, trait or alias), a public
//! function, a public constant or static, or a public inherent method or
//! constant of a public struct, enum or union, and the `next` of one that is an
//! iterator, each named by its path from the facade's root: `Document`,
//! `Document::open`, `pdfa::Profile`, `CharFlags::BOLD`. They are found by
//! walking `crates/tinker-pdf/src/lib.rs` and its public modules: a definition
//! is an item where it stands, and a `pub use` is followed — into the facade's
//! own modules and into the engine crates it re-exports from, through their
//! own re-exports and globs — to the definition, whose inherent `impl` blocks
//! in that crate give its methods. An item reached by two paths is one item,
//! under the shorter. A variant or a field crosses with its type and is not an
//! item; a ledger entry may still name one (`Target::Named`), and must name
//! one that exists. Test modules, `#[doc(hidden)]` items and restricted
//! visibility are not the surface.
//!
//! # The surfaces
//!
//! - **The C ABI**: the `tpdf_*` functions and `Tpdf*` types of
//!   `crates/tinker-pdf-ffi/include/tinker_pdf.h`, each function with the
//!   `Tpdf*` types its declaration names.
//! - **.NET, Go, Ruby and Java**, each over the C ABI: the `tpdf_*` functions
//!   its own code calls — `Native.tpdf_*` in C# and Ruby, that of any class
//!   whose name begins so in Java, `C.tpdf_*` in Go — outside comments, and the
//!   types the files `cargo xtask bindings-project` writes declare. The
//!   declarations each transcribes from the header (C#'s and Ruby's `extern`
//!   lines, Java's `Native.java`) are not calls.
//! - **Python**: the classes of `bindings/python/src` (`#[pyclass]`, by their
//!   Python name), the methods of their `#[pymethods]` blocks, by their Rust
//!   name and any `#[pyo3(name = …)]`, the `#[pyfunction]`s, and the
//!   module's attributes, each `module.add("NAME", …)` by its name; and what
//!   the projected modules hang on it, each `method(module, "Class", "name", …)`,
//!   `static_method` as well, and `add(module, "path", "name", …)`, with a class
//!   for each type of the table `tinker-pdf-values` holds.
//! - **JavaScript**: the classes of `bindings/js/src` (`#[wasm_bindgen]`
//!   structs, by their Rust name and any `js_name`), the methods of their
//!   `#[wasm_bindgen]` `impl` blocks, by their Rust name and any `js_name`, the
//!   exported functions, and the types its TypeScript sections export.
//!
//! # The join
//!
//! `docs/features/bindings.md`'s **Projections** table names how an item
//! crosses where the names do not say it; everything else is joined by name.
//! On the C ABI a method `T::m` is `tpdf_<t>_m`, `<t>` the type's name in
//! snake case, its whole path's where another type shares its name, or a
//! prefix the table gives the type (`DocumentEditor` crosses as `TpdfEditor`,
//! so its methods as `tpdf_editor_*`); a function `m::f` is `tpdf_m_f` or
//! `tpdf_f`; a constant is a function of its path in lower case, a type's own a
//! method of it without arguments; a type is its
//! `Tpdf` type or any of its methods. A wrapper over the C ABI has an item when
//! it calls every function the C ABI crosses it by, or, for an item the C ABI
//! crosses as a type alone, a function whose declaration names that type, or
//! declares the type itself. Python and JavaScript have a method when the
//! class the type crosses as has it — the type's own name or its path's, `Pdf`
//! and the name on JavaScript, or the classes the table gives — and a function
//! or a constant when the module exports it; JavaScript, whose values are plain
//! objects, has the method of one as a function, `<t>_m`. A row's
//! names are its own item's, by the item's path: two types defined under one
//! name and re-exported as two items keep apart. A table row's cell overrides
//! the join for its surface: the names it lists must all be there, and `—`
//! says the item is not.
//!
//! # The ledger, and the outcomes
//!
//! An item a surface lacks is **refused** when a backticked name in the What
//! column of the **Refused by name** table matches it, on every surface, and
//! **owed** when a row of the **Owed** table does — its step, its items, its
//! surfaces (`every`, or names), and a reason the check does not read — for
//! the surfaces the row names, to the step of SU-12 the row names. A name matches an item exactly,
//! and `T::*` matches `T` and everything under it. Anything else fails, named
//! with the surfaces that lack it. So does a ledger that has drifted from the
//! tree: a projection row naming no item or a name its surface lacks, an owed
//! row naming no item or a step no longer on the roadmap, and an owed row
//! none of whose items is still missing where it says — an allowance that
//! outlives its need is how the next one gets in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

use crate::written::{lex, lexed, Lexed};

/// The header the C ABI is read from.
pub const HEADER: &str = "crates/tinker-pdf-ffi/include/tinker_pdf.h";

/// The C header of the projected values.
pub const VALUES: &str = "crates/tinker-pdf-ffi/include/tinker_pdf_values.h";

/// The feature document that holds the ledger.
pub const LEDGER: &str = "docs/features/bindings.md";

/// The table of the types that cross as values, each of which Python makes a
/// class of.
const TABLE: &str = "crates/tinker-pdf-values/src/projected/table.rs";

/// The step file whose SU-12 steps an owed row may name.
pub const STEPS: &str = "docs/roadmap/SU.md";

/// The facade, as a path names it.
pub(crate) const FACADE: &str = "tinker_pdf";

/// How deep a chain of re-exports is followed before it is given up on.
const MAX_HOPS: usize = 24;

/// The seven surfaces, in the order a listing gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Surface {
    CAbi,
    DotNet,
    Go,
    Ruby,
    Java,
    Python,
    JavaScript,
}

/// Every surface, in listing order.
pub const SURFACES: [Surface; 7] = [
    Surface::CAbi,
    Surface::DotNet,
    Surface::Go,
    Surface::Ruby,
    Surface::Java,
    Surface::Python,
    Surface::JavaScript,
];

/// The four surfaces over the C ABI.
const WRAPPERS: [Surface; 4] = [Surface::DotNet, Surface::Go, Surface::Ruby, Surface::Java];

impl Surface {
    /// The name the ledger and the listing use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Surface::CAbi => "C ABI",
            Surface::DotNet => ".NET",
            Surface::Go => "Go",
            Surface::Ruby => "Ruby",
            Surface::Java => "Java",
            Surface::Python => "Python",
            Surface::JavaScript => "JavaScript",
        }
    }

    /// The surface a ledger cell names, case aside.
    #[must_use]
    pub fn parse(text: &str) -> Option<Surface> {
        let text = text.trim();
        SURFACES
            .into_iter()
            .find(|surface| surface.name().eq_ignore_ascii_case(text))
    }
}

// ---- the tree ------------------------------------------------------------------

/// The files the check reads, by path from the repository root with forward
/// slashes, and their text.
pub type Tree = BTreeMap<String, String>;

/// Reads every file the check needs: the engine crates' sources, the header,
/// the bindings' sources, the ledger and the step file.
pub fn read_tree(root: &Path) -> Result<Tree, String> {
    let mut tree = Tree::new();
    let crates =
        std::fs::read_dir(root.join("crates")).map_err(|error| format!("crates/: {error}"))?;
    for entry in crates.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("tinker-pdf") {
            collect(root, &format!("crates/{name}/src"), &["rs"], &mut tree);
        }
    }
    for (dir, extensions) in [
        ("bindings/dotnet", &["cs"][..]),
        ("bindings/go", &["go"][..]),
        ("bindings/ruby/lib", &["rb"][..]),
        ("bindings/java/src", &["java"][..]),
        ("bindings/python/src", &["rs"][..]),
        ("bindings/js/src", &["rs"][..]),
    ] {
        collect(root, dir, extensions, &mut tree);
    }
    for file in [HEADER, VALUES, LEDGER, STEPS] {
        let text =
            std::fs::read_to_string(root.join(file)).map_err(|error| format!("{file}: {error}"))?;
        tree.insert(file.to_string(), text);
    }
    Ok(tree)
}

/// Every file under `dir` with one of `extensions`, into `tree`.
fn collect(root: &Path, dir: &str, extensions: &[&str], tree: &mut Tree) {
    let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{dir}/{name}");
        if entry.path().is_dir() {
            collect(root, &path, extensions, tree);
        } else if extensions
            .iter()
            .any(|extension| name.ends_with(&format!(".{extension}")))
        {
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                tree.insert(path, text);
            }
        }
    }
}

// ---- tokens --------------------------------------------------------------------

/// A token of code: an identifier or number, or one punctuation byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    Ident(String),
    Punct(char),
}

/// A file lexed (comments and the insides of literals blanked) and cut into
/// tokens, each with its byte offset, beside its string literals by offset and
/// where each of its comments begins and ends.
pub(crate) struct Source {
    pub(crate) toks: Vec<(usize, Tok)>,
    strings: Vec<(usize, String)>,
    pub(crate) comments: Vec<(usize, usize)>,
}

impl Source {
    pub(crate) fn new(text: &str) -> Source {
        let Lexed {
            code,
            strings,
            comments,
        } = lexed(text);
        Source {
            toks: tokens(&code),
            strings,
            comments,
        }
    }

    pub(crate) fn ident(&self, at: usize) -> Option<&str> {
        match self.toks.get(at) {
            Some((_, Tok::Ident(name))) => Some(name),
            _ => None,
        }
    }

    pub(crate) fn is(&self, at: usize, punct: char) -> bool {
        matches!(self.toks.get(at), Some((_, Tok::Punct(p))) if *p == punct)
    }

    /// The string literal that begins inside token range `from..to`, if any:
    /// a lexed literal keeps its quotes as code, so its contents start one
    /// byte after a `"` token's offset.
    fn string_in(&self, from: usize, to: usize) -> Option<&str> {
        let start = self.toks.get(from)?.0;
        let end = self.toks.get(to).map_or(usize::MAX, |(offset, _)| *offset);
        self.strings
            .iter()
            .find(|(offset, _)| *offset > start && *offset < end)
            .map(|(_, text)| text.as_str())
    }

    /// The token after the bracket that matches the opening one at `open`,
    /// counting `()`, `[]` and `{}` together.
    pub(crate) fn close(&self, open: usize, to: usize) -> usize {
        let mut depth = 0usize;
        let mut at = open;
        while at < to {
            match self.toks.get(at) {
                Some((_, Tok::Punct('(' | '[' | '{'))) => depth += 1,
                Some((_, Tok::Punct(')' | ']' | '}'))) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return at + 1;
                    }
                }
                _ => {}
            }
            at += 1;
        }
        to
    }

    /// The first token at or after `from` that is `punct` outside every
    /// bracket, or `to`.
    pub(crate) fn find_outside(&self, from: usize, to: usize, punct: &[char]) -> usize {
        let mut at = from;
        while at < to {
            match self.toks.get(at) {
                Some((_, Tok::Punct(p))) if punct.contains(p) => return at,
                Some((_, Tok::Punct('(' | '[' | '{'))) => at = self.close(at, to),
                _ => at += 1,
            }
        }
        to
    }
}

/// `code`'s tokens: identifiers and numbers whole, every other printable
/// ASCII byte alone.
fn tokens(code: &str) -> Vec<(usize, Tok)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_alphanumeric() || byte == b'_' {
            let start = at;
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            out.push((start, Tok::Ident(code[start..at].to_string())));
        } else {
            if byte.is_ascii_graphic() {
                out.push((at, Tok::Punct(char::from(byte))));
            }
            at += 1;
        }
    }
    out
}

/// One item of a module, an `impl` block or a trait, as its tokens give it.
#[derive(Clone, Debug)]
pub(crate) struct RawItem {
    /// The attributes' token ranges, inside their brackets.
    pub(crate) attrs: Vec<(usize, usize)>,
    /// Exactly `pub`: not private and not `pub(crate)` or the like.
    pub(crate) public: bool,
    pub(crate) keyword: String,
    pub(crate) name: Option<String>,
    /// The tokens inside the item's braces, for a module, a type, a trait or
    /// an `impl` block.
    pub(crate) body: Option<(usize, usize)>,
    /// The tokens after the keyword, up to the body or the `;`.
    pub(crate) head: (usize, usize),
    /// The item's first token: its first attribute's, its `pub` or its
    /// keyword.
    pub(crate) from: usize,
}

impl RawItem {
    /// Whether it is a type, by any name.
    fn is_type(&self) -> bool {
        matches!(
            self.keyword.as_str(),
            "struct" | "enum" | "union" | "trait" | "type"
        )
    }

    /// Whether an attribute says the item is not the surface: `#[cfg(test)]`
    /// (and not `not(test)`) or `#[doc(hidden)]`.
    pub(crate) fn hidden(&self, src: &Source) -> bool {
        self.attrs.iter().any(|&(from, to)| {
            let words: Vec<&str> = (from..to).filter_map(|at| src.ident(at)).collect();
            match words.first() {
                Some(&"cfg") => words.contains(&"test") && !words.contains(&"not"),
                Some(&"doc") => words.contains(&"hidden"),
                _ => false,
            }
        })
    }

    /// Whether an attribute's first word is `name`.
    fn has_attr(&self, src: &Source, name: &str) -> bool {
        self.attr(src, name).is_some()
    }

    /// The token range of the attribute whose first word is `name`.
    fn attr(&self, src: &Source, name: &str) -> Option<(usize, usize)> {
        self.attrs
            .iter()
            .copied()
            .find(|&(from, _)| src.ident(from) == Some(name))
    }
}

/// The items of `src` between tokens `from` and `to`, at that level.
pub(crate) fn items(src: &Source, from: usize, to: usize) -> Vec<RawItem> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        let first = at;
        let mut attrs = Vec::new();
        while src.is(at, '#') {
            let mut open = at + 1;
            if src.is(open, '!') {
                open += 1;
            }
            if !src.is(open, '[') {
                break;
            }
            let close = src.close(open, to);
            attrs.push((open + 1, close.saturating_sub(1)));
            at = close;
        }
        if at >= to {
            break;
        }
        let mut public = false;
        if src.ident(at) == Some("pub") {
            if src.is(at + 1, '(') {
                at = src.close(at + 1, to);
            } else {
                public = true;
                at += 1;
            }
        }
        // Qualifiers before the keyword: `const fn`, `unsafe fn`, `async fn`,
        // `extern "C" fn`, `default fn`.
        loop {
            match src.ident(at) {
                Some("unsafe" | "async" | "default") => at += 1,
                Some("const") if src.ident(at + 1) == Some("fn") => at += 1,
                // `extern "C"`: the literal is its two quotes once lexed.
                Some("extern") if src.is(at + 1, '"') && src.is(at + 2, '"') => at += 3,
                _ => break,
            }
        }
        let keyword = src.ident(at).unwrap_or_default().to_string();
        let start = at + 1;
        let (name, body, head, next) = match keyword.as_str() {
            "mod" => {
                let name = src.ident(start).map(str::to_string);
                if src.is(start + 1, '{') {
                    let close = src.close(start + 1, to);
                    (
                        name,
                        Some((start + 2, close - 1)),
                        (start, start + 1),
                        close,
                    )
                } else {
                    let end = src.find_outside(start, to, &[';']);
                    (name, None, (start, end), end + 1)
                }
            }
            "use" | "const" | "static" | "type" => {
                let end = src.find_outside(start, to, &[';']);
                let name = match keyword.as_str() {
                    "use" => None,
                    "static" if src.ident(start) == Some("mut") => {
                        src.ident(start + 1).map(str::to_string)
                    }
                    _ => src.ident(start).map(str::to_string),
                };
                (name, None, (start, end), end + 1)
            }
            "struct" | "enum" | "union" | "trait" | "fn" | "impl" => {
                let name = if keyword == "impl" {
                    None
                } else {
                    src.ident(start).map(str::to_string)
                };
                // The body is the first `{` outside brackets, unless a `;`
                // comes first: a tuple or unit struct, a declared method.
                let stop = src.find_outside(start, to, &['{', ';']);
                if src.is(stop, '{') {
                    let close = src.close(stop, to);
                    (name, Some((stop + 1, close - 1)), (start, stop), close)
                } else {
                    (name, None, (start, stop), stop + 1)
                }
            }
            _ => {
                // A macro, `extern crate`, or anything else: to its `;` or
                // through its braces.
                let stop = src.find_outside(at, to, &['{', ';']);
                let next = if src.is(stop, '{') {
                    let close = src.close(stop, to);
                    if src.is(close, ';') {
                        close + 1
                    } else {
                        close
                    }
                } else {
                    stop + 1
                };
                (None, None, (start, stop), next)
            }
        };
        out.push(RawItem {
            attrs,
            public,
            keyword,
            name,
            body,
            head,
            from: first,
        });
        at = next.max(at + 1);
    }
    out
}

/// One leaf of a `use` tree: its path and the name it is brought in as, or a
/// glob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UseLeaf {
    pub(crate) path: Vec<String>,
    alias: Option<String>,
    pub(crate) glob: bool,
}

impl UseLeaf {
    /// The name the leaf is brought in as.
    pub(crate) fn name(&self) -> Option<&str> {
        self.alias
            .as_deref()
            .or_else(|| self.path.last().map(String::as_str))
    }
}

/// The leaves of the `use` tree in tokens `from..to`.
pub(crate) fn use_leaves(src: &Source, from: usize, to: usize) -> Vec<UseLeaf> {
    let mut out = Vec::new();
    use_tree(src, from, to, &[], &mut out);
    out
}

fn use_tree(src: &Source, from: usize, to: usize, prefix: &[String], out: &mut Vec<UseLeaf>) {
    let mut path = prefix.to_vec();
    let mut at = from;
    // A leading `::`.
    while src.is(at, ':') {
        at += 1;
    }
    while at < to {
        if src.is(at, '{') {
            let close = src.close(at, to);
            let mut part = at + 1;
            while part < close - 1 {
                let end = src.find_outside(part, close - 1, &[',']);
                if end > part {
                    use_tree(src, part, end, &path, out);
                }
                part = end + 1;
            }
            return;
        }
        if src.is(at, '*') {
            out.push(UseLeaf {
                path,
                alias: None,
                glob: true,
            });
            return;
        }
        match src.ident(at) {
            Some("as") => {
                let alias = src.ident(at + 1).map(str::to_string);
                out.push(UseLeaf {
                    path,
                    alias,
                    glob: false,
                });
                return;
            }
            Some(segment) => {
                path.push(segment.to_string());
                at += 1;
            }
            None => at += 1,
        }
    }
    if path.len() > prefix.len() {
        out.push(UseLeaf {
            path,
            alias: None,
            glob: false,
        });
    }
}

// ---- the facade ------------------------------------------------------------------

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Type,
    Function,
    Method,
    Constant,
}

/// One public item of the facade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its path from the facade's root.
    pub path: String,
    pub kind: Kind,
    /// Its own name: the type's, the function's, the method's, as the crate
    /// that defines it has it.
    pub name: String,
    /// For a method, the name its type is defined under, which need not be
    /// the one it is exported under: the join reads that off the path.
    pub owner: Option<String>,
}

/// Where an item is defined: its crate, its file and its name, which is what
/// makes two paths to it one item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Def {
    pub(crate) krate: String,
    pub(crate) file: String,
    pub(crate) name: String,
    pub(crate) keyword: String,
    /// The tokens inside its braces, for an enum or a struct.
    pub(crate) body: Option<(usize, usize)>,
}

/// A module: the file it is in and the tokens that are its contents.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Loc {
    pub(crate) file: String,
    pub(crate) range: (usize, usize),
}

/// The facade and the crates it re-exports from, as the walk reads them.
pub(crate) struct Facade<'a> {
    tree: &'a Tree,
    sources: BTreeMap<String, Source>,
    /// The engine crates the tree holds, by the name a path names them by.
    crates: BTreeSet<String>,
    /// Each crate's definitions and `impl` blocks, read once a crate.
    indexes: BTreeMap<String, CrateIndex>,
    /// Each file's items, as [`module_items`] has them, read once a file, and
    /// each module's own, read once a module.
    listed: BTreeMap<String, Listed>,
    modules: BTreeMap<Loc, Rc<Vec<RawItem>>>,
}

/// The items of a file, each with the module inside it that it stands in.
type Listed = Rc<Vec<(RawItem, Vec<String>)>>;

/// One crate's public definitions by name, and the public methods of its
/// inherent `impl` blocks by the type they name, with the file of each and the
/// path it names the type by.
#[derive(Default)]
pub(crate) struct CrateIndex {
    pub(crate) defs: BTreeMap<String, Vec<Def>>,
    /// The files each name of a type is defined in, whoever may see it.
    named: BTreeMap<String, BTreeSet<String>>,
    impls: BTreeMap<String, Vec<Block>>,
}

/// An inherent `impl` block, or the one that makes a type an iterator.
struct Block {
    file: String,
    /// The type, as it is written there.
    of: Vec<String>,
    /// Its public methods and constants.
    methods: BTreeSet<String>,
}

/// One of a type's own `impl` blocks, in the file it stands in.
pub(crate) struct OwnBlock {
    pub(crate) item: RawItem,
    /// The module inside its file that it stands in.
    pub(crate) module: Vec<String>,
    /// The tokens inside its braces.
    pub(crate) body: (usize, usize),
    /// Whether it is the one that makes the type an iterator.
    pub(crate) steps: bool,
}

/// The public items of the facade, by path, and the variants and fields of
/// its types a ledger entry may name.
#[derive(Debug, Default)]
pub struct Items {
    pub items: BTreeMap<String, Item>,
    pub parts: BTreeSet<String>,
    /// The file each item is written in, where the walk could follow it.
    pub files: BTreeMap<String, String>,
}

impl<'a> Facade<'a> {
    pub(crate) fn new(tree: &'a Tree) -> Facade<'a> {
        let crates = tree
            .keys()
            .filter_map(|path| path.strip_prefix("crates/"))
            .filter_map(|rest| rest.split('/').next())
            .map(|dir| dir.replace('-', "_"))
            .collect();
        Facade {
            tree,
            sources: BTreeMap::new(),
            crates,
            indexes: BTreeMap::new(),
            listed: BTreeMap::new(),
            modules: BTreeMap::new(),
        }
    }

    /// The items of the module at `loc`, at its own level.
    pub(crate) fn items_at(&mut self, loc: &Loc) -> Rc<Vec<RawItem>> {
        if let Some(listed) = self.modules.get(loc) {
            return Rc::clone(listed);
        }
        let own = self.source(&loc.file);
        let listed = own.map(|src| items(src, loc.range.0, loc.range.1));
        let listed = Rc::new(listed.unwrap_or_default());
        self.modules.insert(loc.clone(), Rc::clone(&listed));
        listed
    }

    /// The items of `file`, at its top level and in its modules.
    pub(crate) fn items_in(&mut self, file: &str) -> Listed {
        if let Some(listed) = self.listed.get(file) {
            return Rc::clone(listed);
        }
        let listed = self.source(file).map(module_items).unwrap_or_default();
        let listed = Rc::new(listed);
        self.listed.insert(file.to_string(), Rc::clone(&listed));
        listed
    }

    /// `krate`'s index, read from its non-test files the first time.
    pub(crate) fn index(&mut self, krate: &str) -> &CrateIndex {
        if !self.indexes.contains_key(krate) {
            let dir = format!("{}/", Facade::src_dir(krate));
            let files: Vec<String> = self
                .tree
                .keys()
                .filter(|path| {
                    path.starts_with(&dir) && path.ends_with(".rs") && !is_test_file(path)
                })
                .cloned()
                .collect();
            let mut index = CrateIndex::default();
            for file in files {
                let Some(src) = self.source(&file) else {
                    continue;
                };
                for (item, _) in module_items(src) {
                    if let Some(name) = item.name.as_ref().filter(|_| item.is_type()) {
                        let files = index.named.entry(name.clone()).or_default();
                        files.insert(file.clone());
                    }
                    if item.hidden(src) {
                        continue;
                    }
                    match item.keyword.as_str() {
                        "struct" | "enum" | "union" | "trait" | "type" | "fn" | "const"
                        | "static"
                            if item.public =>
                        {
                            if let Some(name) = &item.name {
                                index.defs.entry(name.clone()).or_default().push(Def {
                                    krate: krate.to_string(),
                                    file: file.clone(),
                                    name: name.clone(),
                                    keyword: item.keyword.clone(),
                                    body: item.body,
                                });
                            }
                        }
                        "impl" => {
                            let Some(body) = item.body else { continue };
                            let steps = iterator_of(src, item.head);
                            let own = impl_path(src, item.head);
                            let Some(own) = own.or_else(|| steps.map(|own| vec![own])) else {
                                continue;
                            };
                            let of: Vec<String> = own.iter().map(ToString::to_string).collect();
                            let owner = of.last().cloned().unwrap_or_default();
                            let is_own = |inner: &RawItem| match steps {
                                Some(_) => inner.name.as_deref() == Some("next"),
                                None => {
                                    matches!(inner.keyword.as_str(), "fn" | "const")
                                        && inner.public
                                        && !inner.hidden(src)
                                }
                            };
                            let methods: BTreeSet<String> = items(src, body.0, body.1)
                                .into_iter()
                                .filter(is_own)
                                .filter_map(|inner| inner.name)
                                .collect();
                            index.impls.entry(owner).or_default().push(Block {
                                file: file.clone(),
                                of,
                                methods,
                            });
                        }
                        _ => {}
                    }
                }
            }
            self.indexes.insert(krate.to_string(), index);
        }
        self.indexes.entry(krate.to_string()).or_default()
    }

    pub(crate) fn source(&mut self, file: &str) -> Option<&Source> {
        if !self.sources.contains_key(file) {
            let text = self.tree.get(file)?;
            self.sources.insert(file.to_string(), Source::new(text));
        }
        self.sources.get(file)
    }

    /// The directory a crate's sources are in.
    pub(crate) fn src_dir(krate: &str) -> String {
        format!("crates/{}/src", krate.replace('_', "-"))
    }

    /// Where module `module` of `krate` is: a file of its own, or a `mod`
    /// with braces inside its parent's.
    pub(crate) fn locate(&mut self, krate: &str, module: &[String]) -> Option<Loc> {
        let dir = Facade::src_dir(krate);
        if module.is_empty() {
            let file = format!("{dir}/lib.rs");
            let len = self.source(&file)?.toks.len();
            return Some(Loc {
                file,
                range: (0, len),
            });
        }
        let joined = module.join("/");
        for file in [
            format!("{dir}/{joined}.rs"),
            format!("{dir}/{joined}/mod.rs"),
        ] {
            if let Some(src) = self.source(&file) {
                let len = src.toks.len();
                return Some(Loc {
                    file,
                    range: (0, len),
                });
            }
        }
        let (last, parent) = module.split_last()?;
        let parent = self.locate(krate, parent)?;
        self.items_at(&parent)
            .iter()
            .find(|item| item.keyword == "mod" && item.name.as_deref() == Some(last.as_str()))
            .and_then(|item| item.body)
            .map(|range| Loc {
                file: parent.file.clone(),
                range,
            })
    }

    /// The crate and module a `use` path's leading segments name, from
    /// module `module` of `krate`, and the segments left after them.
    pub(crate) fn start(
        &mut self,
        krate: &str,
        module: &[String],
        path: &[String],
    ) -> Option<(String, Vec<String>, usize)> {
        let first = path.first()?;
        match first.as_str() {
            "crate" => Some((krate.to_string(), Vec::new(), 1)),
            "self" => Some((krate.to_string(), module.to_vec(), 1)),
            "super" => {
                let mut parent = module.to_vec();
                let mut used = 0;
                while path.get(used).map(String::as_str) == Some("super") {
                    parent.pop();
                    used += 1;
                }
                Some((krate.to_string(), parent, used))
            }
            name if self.crates.contains(name) => Some((name.to_string(), Vec::new(), 1)),
            name => {
                // A child module of this one, as a path in a `use` reads.
                let mut child = module.to_vec();
                child.push(name.to_string());
                self.locate(krate, &child)
                    .map(|_| (krate.to_string(), child, 1))
            }
        }
    }

    /// The definitions `path` names from module `module` of `krate`.
    pub(crate) fn resolve(
        &mut self,
        krate: &str,
        module: &[String],
        path: &[String],
        hops: usize,
    ) -> Vec<Def> {
        if hops > MAX_HOPS {
            return Vec::new();
        }
        let Some((target, mut at_module, used)) = self.start(krate, module, path) else {
            return Vec::new();
        };
        let rest = &path[used..];
        let Some((name, modules)) = rest.split_last() else {
            return Vec::new();
        };
        at_module.extend(modules.iter().cloned());
        let found = self.find(&target, &at_module, name, hops + 1);
        if found.is_empty() {
            self.anywhere(&target, name)
        } else {
            found
        }
    }

    /// The definitions of `name` in module `module` of `krate`: one written
    /// there, or one its `pub use`s bring in.
    pub(crate) fn find(
        &mut self,
        krate: &str,
        module: &[String],
        name: &str,
        hops: usize,
    ) -> Vec<Def> {
        if hops > MAX_HOPS {
            return Vec::new();
        }
        let Some(loc) = self.locate(krate, module) else {
            return Vec::new();
        };
        let listed = self.items_at(&loc);
        let Some(src) = self.source(&loc.file) else {
            return Vec::new();
        };
        let mut uses = Vec::new();
        for item in listed.iter() {
            if !item.public || item.hidden(src) {
                continue;
            }
            match item.keyword.as_str() {
                "struct" | "enum" | "union" | "trait" | "type" | "fn" | "const" | "static"
                    if item.name.as_deref() == Some(name) =>
                {
                    return vec![Def {
                        krate: krate.to_string(),
                        file: loc.file.clone(),
                        name: name.to_string(),
                        keyword: item.keyword.clone(),
                        body: item.body,
                    }];
                }
                "use" => uses.extend(use_leaves(src, item.head.0, item.head.1)),
                _ => {}
            }
        }
        for leaf in uses {
            if leaf.glob {
                let mut path = leaf.path.clone();
                path.push(name.to_string());
                let found = self.resolve(krate, module, &path, hops + 1);
                if !found.is_empty() {
                    return found;
                }
            } else if leaf.name() == Some(name) {
                return self.resolve(krate, module, &leaf.path, hops + 1);
            }
        }
        Vec::new()
    }

    /// Every public definition of `name` anywhere in `krate`'s non-test
    /// files: the last resort for a re-export the walk could not follow.
    fn anywhere(&mut self, krate: &str, name: &str) -> Vec<Def> {
        self.index(krate)
            .defs
            .get(name)
            .cloned()
            .unwrap_or_default()
    }

    /// The public inherent methods and constants of `def`, from the `impl`
    /// blocks of its crate that are of it ([`Facade::is_of`]), and the `next`
    /// of an iterator, each with the file it is written in.
    fn methods(&mut self, def: &Def) -> BTreeMap<String, String> {
        let blocks = self.index(&def.krate).impls.get(&def.name);
        let blocks = blocks.into_iter().flatten();
        let blocks: Vec<(String, Vec<String>, BTreeSet<String>)> = blocks
            .map(|own| (own.file.clone(), own.of.clone(), own.methods.clone()))
            .collect();
        let mut out = BTreeMap::new();
        for (file, of, methods) in blocks {
            if self.is_of(def, &file, &of) {
                out.extend(methods.into_iter().map(|method| (method, file.clone())));
            }
        }
        out
    }

    /// The files with `impl` blocks of a type called as `def` is.
    pub(crate) fn blocks(&mut self, def: &Def) -> BTreeSet<String> {
        let blocks = self.index(&def.krate).impls.get(&def.name);
        let blocks = blocks.into_iter().flatten();
        blocks.map(|own| own.file.clone()).collect()
    }

    /// The item `def` is, and the module inside its file that it stands in.
    pub(crate) fn raw(&mut self, def: &Def) -> Option<(RawItem, Vec<String>)> {
        let listed = self.items_in(&def.file);
        let src = self.source(&def.file)?;
        let found = listed.iter().find(|(item, _)| {
            item.public
                && item.keyword == def.keyword
                && item.name.as_deref() == Some(def.name.as_str())
                && item.body == def.body
                && !item.hidden(src)
        });
        found.cloned()
    }

    /// The `impl` blocks of `def` that stand in `file`, by the rule
    /// [`Facade::methods`] finds its methods by.
    pub(crate) fn blocks_in(&mut self, def: &Def, file: &str) -> Vec<OwnBlock> {
        let own = def.name.as_str();
        let listed = self.items_in(file);
        let Some(src) = self.source(file) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (item, module) in listed.iter() {
            if item.keyword != "impl" || item.hidden(src) {
                continue;
            }
            let steps = iterator_of(src, item.head) == Some(own);
            let of = impl_path(src, item.head).filter(|of| of.last() == Some(&own));
            let of = of.or(steps.then(|| vec![own]));
            if let (Some(body), Some(of)) = (item.body, of) {
                let of: Vec<String> = of.iter().map(ToString::to_string).collect();
                let block = OwnBlock {
                    item: item.clone(),
                    module: module.clone(),
                    body,
                    steps,
                };
                found.push((block, of));
            }
        }
        found.retain(|(_, of)| self.is_of(def, file, of));
        found.into_iter().map(|(block, _)| block).collect()
    }

    /// Whether the type that `file`, one of `def`'s crate, names `of` is `def`:
    /// any of that name is where the crate has one type called so, and where it
    /// has more, whoever may see them, the one the path leads to.
    pub(crate) fn is_of(&mut self, def: &Def, file: &str, of: &[String]) -> bool {
        let named = &self.index(&def.krate).named;
        if named.get(&def.name).map_or(0, BTreeSet::len) < 2 {
            return true;
        }
        let home = self.led(&def.krate, &module_of(file), of, 0);
        home.as_ref() == Some(&def.file)
    }

    /// The file of the type that `path` is in module `module` of `krate`.
    fn led(
        &mut self,
        krate: &str,
        module: &[String],
        path: &[String],
        hops: usize,
    ) -> Option<String> {
        if let [name] = path {
            return self.home(krate, module, name, hops);
        }
        let (target, mut at, used) = self.start(krate, module, path)?;
        let (last, modules) = path[used..].split_last()?;
        if target != krate {
            return None;
        }
        at.extend(modules.iter().cloned());
        self.home(krate, &at, last, hops)
    }

    /// The file of the type `name` is in module `module` of `krate`, whoever
    /// may see it: one written there, or one a `use` brings in from elsewhere
    /// in the crate.
    fn home(&mut self, krate: &str, module: &[String], name: &str, hops: usize) -> Option<String> {
        if hops > MAX_HOPS {
            return None;
        }
        let loc = self.locate(krate, module)?;
        let listed = self.items_at(&loc);
        let src = self.source(&loc.file)?;
        let mut uses = Vec::new();
        for item in listed.iter() {
            if item.is_type() && item.name.as_deref() == Some(name) {
                return Some(loc.file);
            }
            if item.keyword == "use" {
                uses.extend(use_leaves(src, item.head.0, item.head.1));
            }
        }
        // One by its name stands before what a glob brings in.
        let is_named = |leaf: &&UseLeaf| !leaf.glob && leaf.name() == Some(name);
        let named = uses.iter().find(is_named);
        let globs = uses.iter().filter(|leaf| leaf.glob && named.is_none());
        for leaf in named.into_iter().chain(globs) {
            let mut path = leaf.path.clone();
            if leaf.glob {
                path.push(name.to_string());
            }
            let found = self.led(krate, module, &path, hops + 1);
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// The variants of an enum, or the public fields of a struct, each with
    /// the token it begins at, its attributes among it.
    pub(crate) fn parts(&mut self, def: &Def) -> Vec<(String, usize)> {
        let Some((from, to)) = def.body else {
            return Vec::new();
        };
        let Some(src) = self.source(&def.file) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut at = from;
        while at < to {
            // One variant or field: attributes, then its name.
            let begins = at;
            while src.is(at, '#') && src.is(at + 1, '[') {
                at = src.close(at + 1, to);
            }
            let end = src.find_outside(at, to, &[',']);
            match def.keyword.as_str() {
                "enum" => {
                    if let Some(name) = src.ident(at) {
                        out.push((name.to_string(), begins));
                    }
                }
                _ => {
                    if src.ident(at) == Some("pub") && !src.is(at + 1, '(') {
                        if let Some(name) = src.ident(at + 1) {
                            out.push((name.to_string(), begins));
                        }
                    }
                }
            }
            at = end + 1;
        }
        out
    }
}

/// The module a file of a crate is: `src/a/b.rs` and `src/a/b/mod.rs` are
/// `a::b`.
pub(crate) fn module_of(file: &str) -> Vec<String> {
    let inner = file.split_once("/src/").map_or(file, |(_, inner)| inner);
    let inner = inner.trim_end_matches(".rs");
    let mut module: Vec<String> = inner.split('/').map(str::to_string).collect();
    if matches!(module.last().map(String::as_str), Some("mod" | "lib")) {
        module.pop();
    }
    module
}

/// Whether a file is a test's, which is never the surface: a `tests.rs`, a
/// `*_tests.rs`, or anything under a `tests` directory.
fn is_test_file(path: &str) -> bool {
    path.ends_with("/tests.rs") || path.ends_with("_tests.rs") || path.contains("/tests/")
}

/// Every item of a file at its top level and inside its non-test modules with
/// braces, each with the module path inside the file.
pub(crate) fn module_items(src: &Source) -> Vec<(RawItem, Vec<String>)> {
    let mut out = Vec::new();
    let mut pending = vec![((0, src.toks.len()), Vec::new())];
    while let Some(((from, to), path)) = pending.pop() {
        for item in items(src, from, to) {
            if item.keyword == "mod" && !item.hidden(src) {
                if let (Some(body), Some(name)) = (item.body, &item.name) {
                    let mut inner = path.clone();
                    inner.push(name.clone());
                    pending.push((body, inner));
                }
            }
            out.push((item, path.clone()));
        }
    }
    out
}

/// What the method `method` of the type `of`, whose body is a `match` of the
/// type's own variants, gives for each that it gives a literal for.
pub(crate) fn literals(src: &Source, of: &str, method: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (item, _) in module_items(src) {
        let (true, Some((from, to))) = (item.keyword == "impl", item.body) else {
            continue;
        };
        if impl_self(src, item.head) != Some(of) {
            continue;
        }
        let own = items(src, from, to).into_iter();
        let body = own.filter(|own| own.name.as_deref() == Some(method));
        for (from, to) in body.filter_map(|own| own.body) {
            for at in from..to {
                let is_own = matches!(src.ident(at), Some(name) if name == of || name == "Self");
                let (true, true, true) = (is_own, src.is(at + 1, ':'), src.is(at + 2, ':')) else {
                    continue;
                };
                let Some(variant) = src.ident(at + 3) else {
                    continue;
                };
                // What the variant holds, then `=>` and the literal's two quotes.
                let holds = src.is(at + 4, '(') || src.is(at + 4, '{');
                let then = if holds { src.close(at + 4, to) } else { at + 4 };
                if src.is(then, '=') && src.is(then + 1, '>') && src.is(then + 2, '"') {
                    if let Some(text) = src.string_in(then + 2, then + 3) {
                        out.insert(variant.to_string(), text.to_string());
                    }
                }
            }
        }
    }
    out
}

/// The type an `impl Iterator for Type` is of, or `None` for any other block.
pub(crate) fn iterator_of(src: &Source, (from, to): (usize, usize)) -> Option<&str> {
    let words = [src.ident(from)?, src.ident(from + 1)?];
    let name = (words == ["Iterator", "for"]).then(|| src.ident(from + 2))?;
    // A type's own path or parameters are none of the facade's iterators'.
    name.filter(|_| from + 3 == to)
}

/// What the surfaces call a method or a constant of a type: a constant is a
/// call without arguments, in lower case.
pub(crate) fn spoken(name: &str) -> String {
    if name.chars().any(|letter| letter.is_ascii_lowercase()) {
        name.to_string()
    } else {
        name.to_lowercase()
    }
}

/// The type an inherent `impl` block's head names, or `None` for a trait's
/// (`impl Trait for Type`): the last segment of the path, its generics aside.
pub(crate) fn impl_self(src: &Source, head: (usize, usize)) -> Option<&str> {
    impl_path(src, head)?.pop()
}

/// The same with all of its path.
pub(crate) fn impl_path(src: &Source, head: (usize, usize)) -> Option<Vec<&str>> {
    let (mut at, to) = head;
    // The block's own generics.
    if src.is(at, '<') {
        let mut depth = 0usize;
        while at < to {
            if src.is(at, '<') {
                depth += 1;
            } else if src.is(at, '>') && !src.is(at.saturating_sub(1), '-') {
                depth -= 1;
                if depth == 0 {
                    at += 1;
                    break;
                }
            }
            at += 1;
        }
    }
    let mut path = Vec::new();
    let mut depth = 0usize;
    while at < to {
        if src.is(at, '<') {
            depth += 1;
        } else if src.is(at, '>') && !src.is(at.saturating_sub(1), '-') {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            match src.ident(at) {
                Some("for") => return None,
                Some("where") => break,
                Some("dyn" | "mut") => {}
                Some(name) => path.push(name),
                None => {}
            }
        }
        at += 1;
    }
    (!path.is_empty()).then_some(path)
}

/// What a crate's public modules lead to.
#[derive(Default)]
pub(crate) struct Reached {
    /// Each public definition, under every path that reaches it.
    pub(crate) defs: BTreeMap<Def, BTreeSet<String>>,
    /// Each public module by its path, the root's empty, as the crate and the
    /// module that it is.
    pub(crate) modules: BTreeMap<String, (String, Vec<String>)>,
    /// The re-exports whose definition the walk could not find.
    pub(crate) unresolved: BTreeSet<String>,
}

/// Everything `krate`'s public modules lead to, walked from its root with
/// every `pub use` followed. A module is walked under each path that reaches
/// it, but for one that would lead through the module itself.
pub(crate) fn reached(facade: &mut Facade<'_>, krate: &str) -> Reached {
    type Module = (String, Vec<String>);
    let mut out = Reached::default();
    let root = (krate.to_string(), Vec::new());
    out.modules.insert(String::new(), root.clone());
    // Each module still to walk, the path it has, `a::`, and the modules that
    // lead to it.
    let mut pending: Vec<(Module, String, Vec<Module>)> = vec![(root, String::new(), Vec::new())];
    let mut walked: BTreeSet<(Module, String)> = BTreeSet::new();
    while let Some((at, prefix, through)) = pending.pop() {
        if through.contains(&at) || !walked.insert((at.clone(), prefix.clone())) {
            continue;
        }
        let (krate, module) = &at;
        let Some(loc) = facade.locate(krate, module) else {
            continue;
        };
        let listed = facade.items_at(&loc);
        let Some(src) = facade.source(&loc.file) else {
            continue;
        };
        let mut through = through;
        through.push(at.clone());
        let mut uses = Vec::new();
        let mut inside = |out: &mut Reached, name: &str, at: Module| {
            if !through.contains(&at) {
                out.modules.insert(format!("{prefix}{name}"), at.clone());
                pending.push((at, format!("{prefix}{name}::"), through.clone()));
            }
        };
        for item in listed.iter() {
            if !item.public || item.hidden(src) {
                continue;
            }
            match item.keyword.as_str() {
                "mod" => {
                    if let Some(name) = &item.name {
                        let mut inner = module.clone();
                        inner.push(name.clone());
                        inside(&mut out, name, (krate.clone(), inner));
                    }
                }
                "use" => uses.extend(use_leaves(src, item.head.0, item.head.1)),
                "struct" | "enum" | "union" | "trait" | "type" | "fn" | "const" | "static" => {
                    if let Some(name) = &item.name {
                        let def = Def {
                            krate: krate.clone(),
                            file: loc.file.clone(),
                            name: name.clone(),
                            keyword: item.keyword.clone(),
                            body: item.body,
                        };
                        let paths = out.defs.entry(def).or_default();
                        paths.insert(format!("{prefix}{name}"));
                    }
                }
                _ => {}
            }
        }
        let mut globs = Vec::new();
        for leaf in uses {
            // The module that the leaf is, or that its glob is of.
            let module_at = |facade: &mut Facade<'_>| -> Option<Module> {
                let (target, mut at, used) = facade.start(krate, module, &leaf.path)?;
                at.extend(leaf.path[used..].iter().cloned());
                Some((target, at))
            };
            if leaf.glob {
                // Everything the glob's module holds, at this level.
                globs.extend(module_at(facade));
                continue;
            }
            let Some(name) = leaf.name().map(str::to_string) else {
                continue;
            };
            let found = facade.resolve(krate, module, &leaf.path, 0);
            if found.is_empty() {
                // A module brought in by name is walked under that name.
                if let Some(at) = module_at(facade) {
                    if facade.locate(&at.0, &at.1).is_some() {
                        inside(&mut out, &name, at);
                        continue;
                    }
                }
                out.unresolved.insert(format!("{prefix}{name}"));
            }
            for def in found {
                let paths = out.defs.entry(def).or_default();
                paths.insert(format!("{prefix}{name}"));
            }
        }
        let globs = globs.into_iter();
        pending.extend(globs.map(|at| (at, prefix.clone(), through.clone())));
    }
    out
}

/// The facade's public definitions, each under the shortest path that reaches
/// it, walked from its root with every `pub use` followed; and the paths of
/// those re-exports whose definition the walk could not find.
pub(crate) fn walk(facade: &mut Facade<'_>) -> (BTreeMap<Def, String>, BTreeSet<String>) {
    let Reached {
        defs, unresolved, ..
    } = reached(facade, FACADE);
    let each = defs.into_iter();
    let each = each.map(|(def, paths)| (def, shortest(&paths).to_string()));
    (each.collect(), unresolved)
}

/// The path a definition is known by, of all those that reach it: the shortest,
/// and the first by the alphabet of two as short.
pub(crate) fn shortest(paths: &BTreeSet<String>) -> &str {
    let length = |path: &&String| (path.matches("::").count(), path.len());
    paths.iter().min_by_key(length).map_or("", String::as_str)
}

/// The facade's public items: every definition the walk finds, each type's
/// inherent methods with it.
pub fn facade(tree: &Tree) -> Items {
    let tree = &macros::expanded(tree);
    let mut facade = Facade::new(tree);
    let (defs, unresolved) = walk(&mut facade);
    listed(&mut facade, defs, unresolved)
}

/// The items of the definitions that a walk found, and of the re-exports it
/// could not follow.
pub(crate) fn listed(
    facade: &mut Facade<'_>,
    defs: BTreeMap<Def, String>,
    unresolved: BTreeSet<String>,
) -> Items {
    let mut out = Items::default();
    for path in unresolved {
        if !defs.values().any(|known| *known == path) {
            let name = path.rsplit("::").next().unwrap_or(&path).to_string();
            out.items.insert(
                path.clone(),
                Item {
                    path,
                    kind: Kind::Type,
                    name,
                    owner: None,
                },
            );
        }
    }
    // An alias is another name of what it stands for, and no item of its own.
    let own = defs.into_iter().filter(|(def, _)| def.keyword != "type");
    for (def, path) in own {
        let kind = match def.keyword.as_str() {
            "fn" => Kind::Function,
            "const" | "static" => Kind::Constant,
            _ => Kind::Type,
        };
        if matches!(def.keyword.as_str(), "struct" | "enum" | "union") {
            for (method, file) in facade.methods(&def) {
                let method_path = format!("{path}::{method}");
                out.files.insert(method_path.clone(), file);
                out.items.insert(
                    method_path.clone(),
                    Item {
                        path: method_path,
                        kind: Kind::Method,
                        name: spoken(&method),
                        owner: Some(def.name.clone()),
                    },
                );
            }
            for (part, _) in facade.parts(&def) {
                out.parts.insert(format!("{path}::{part}"));
            }
        }
        out.files.insert(path.clone(), def.file.clone());
        out.items.insert(
            path.clone(),
            Item {
                path,
                kind,
                name: def.name.clone(),
                owner: None,
            },
        );
    }
    out
}

// ---- the surfaces ----------------------------------------------------------------

/// A binding's classes, module functions and module attributes, by the names
/// the join reads.
#[derive(Debug, Default, Clone)]
pub struct Binding {
    /// Each class, under every name it is known by, with its methods' names.
    pub classes: BTreeMap<String, BTreeSet<String>>,
    pub functions: BTreeSet<String>,
    /// The module's attributes that are neither a class nor a function:
    /// Python's constants, which `module.add` sets. A Projections row names
    /// one; the join by name reads none.
    pub attributes: BTreeSet<String>,
}

/// What each surface exports.
#[derive(Debug, Default)]
pub struct Surfaces {
    /// The C ABI's functions, each with the `Tpdf` types its declaration
    /// names.
    pub functions: BTreeMap<String, BTreeSet<String>>,
    /// The C ABI's `Tpdf` types.
    pub types: BTreeSet<String>,
    /// The functions of the C ABI each wrapper calls.
    pub wrappers: BTreeMap<Surface, BTreeSet<String>>,
    /// The types each wrapper's generated files declare.
    pub declared: BTreeMap<Surface, BTreeSet<String>>,
    pub python: Binding,
    pub javascript: Binding,
}

/// Every surface, read from `tree`.
pub fn surfaces(tree: &Tree) -> Surfaces {
    let mut out = Surfaces::default();
    if let Some(header) = tree.get(HEADER) {
        let (functions, types) = header_exports(header);
        out.functions = functions;
        out.types = types;
    }
    if let Some(header) = tree.get(VALUES) {
        out.types.extend(value_types(header));
    }
    for surface in WRAPPERS {
        let mut calls = BTreeSet::new();
        let mut declared = BTreeSet::new();
        for (path, text) in tree {
            if let Some(found) = wrapper_calls(surface, path, text) {
                calls.extend(found);
                if is_projected(text) {
                    declared.extend(declared_types(surface, text));
                }
            }
        }
        out.wrappers.insert(surface, calls);
        out.declared.insert(surface, declared);
    }
    let python: Vec<&str> = tree
        .iter()
        .filter(|(path, _)| path.starts_with("bindings/python/src/") && path.ends_with(".rs"))
        .map(|(_, text)| text.as_str())
        .collect();
    python_exports(&python, &mut out.python);
    if let Some(table) = tree.get(TABLE) {
        for name in table_types(table) {
            out.python.classes.entry(name).or_default();
        }
    }
    for (path, text) in tree {
        if path.starts_with("bindings/js/src/") && path.ends_with(".rs") {
            javascript_exports(text, &mut out.javascript);
        }
    }
    out
}

/// The header's functions, each with the `Tpdf` types its declaration names,
/// and every `Tpdf` type it names.
fn header_exports(header: &str) -> (BTreeMap<String, BTreeSet<String>>, BTreeSet<String>) {
    let src = Source::new(header);
    let mut functions = BTreeMap::new();
    let mut types = BTreeSet::new();
    let mut statement_start = 0;
    for at in 0..src.toks.len() {
        match &src.toks[at].1 {
            Tok::Punct(';' | '{' | '}') => statement_start = at + 1,
            Tok::Ident(name) if name.starts_with("Tpdf") => {
                types.insert(name.clone());
            }
            Tok::Ident(name) if name.starts_with("tpdf_") && src.is(at + 1, '(') => {
                let end = src.close(at + 1, src.toks.len());
                let named: BTreeSet<String> = (statement_start..end)
                    .filter_map(|i| src.ident(i))
                    .filter(|word| word.starts_with("Tpdf"))
                    .map(str::to_string)
                    .collect();
                functions
                    .entry(name.clone())
                    .or_insert_with(BTreeSet::new)
                    .extend(named);
            }
            _ => {}
        }
    }
    (functions, types)
}

/// The types the header of the values names: each `typedef TpdfValue TpdfX;`
/// of one that crosses inside others alone, and each `typedef enum TpdfXKind`
/// of one whose arms carry nothing.
fn value_types(header: &str) -> BTreeSet<String> {
    let each = header.lines().filter_map(|line| {
        let rest = line.strip_prefix("typedef ")?;
        let own = rest
            .strip_prefix("TpdfValue ")
            .map(|own| own.trim_end_matches(';'));
        let arms = || {
            rest.strip_prefix("enum ")?
                .split(' ')
                .next()?
                .strip_suffix("Kind")
        };
        Some(own.or_else(arms)?.to_string())
    });
    each.collect()
}

/// What Python calls an item whose name is a word it keeps for itself.
fn kept(name: &str) -> String {
    format!("{name}_")
}

/// The names an item may have where another of a surface's own has its first:
/// `Value` after a type's and `_value` after a call's.
fn beside(name: &str) -> String {
    let is_type = name.starts_with(|first: char| first.is_ascii_uppercase());
    format!("{name}{}", if is_type { "Value" } else { "_value" })
}

/// The C functions a wrapper's file calls, or `None` for a file that is no
/// part of that wrapper's library.
fn wrapper_calls(surface: Surface, path: &str, text: &str) -> Option<BTreeSet<String>> {
    let (prefix, qualifier) = match surface {
        Surface::DotNet => ("bindings/dotnet/", "Native"),
        Surface::Go => ("bindings/go/", "C"),
        Surface::Ruby => ("bindings/ruby/lib/", "Native"),
        Surface::Java => ("bindings/java/src/", "Native"),
        _ => return None,
    };
    if !path.starts_with(prefix) {
        return None;
    }
    let rest = &path[prefix.len()..];
    let own = match surface {
        // The library's own files: not its tests, which sit in a directory.
        Surface::DotNet => {
            let rest = rest.strip_prefix("Projected/").unwrap_or(rest);
            rest.ends_with(".cs") && !rest.contains('/')
        }
        Surface::Go => rest.ends_with(".go") && !rest.contains('/') && !rest.ends_with("_test.go"),
        Surface::Ruby => rest.ends_with(".rb"),
        Surface::Java => rest.ends_with(".java"),
        _ => false,
    };
    if !own {
        return None;
    }
    let code = match surface {
        Surface::Ruby => ruby_code(text),
        _ => lex(text).0,
    };
    let src = Source {
        toks: tokens(&code),
        strings: Vec::new(),
        comments: Vec::new(),
    };
    let mut calls = BTreeSet::new();
    for at in 2..src.toks.len() {
        if let Some(name) = src.ident(at) {
            // Java's declarations are a class an area.
            let is_qualifier = |own: &str| match surface {
                Surface::Java => own.starts_with(qualifier),
                _ => own == qualifier,
            };
            if name.starts_with("tpdf_")
                && src.is(at - 1, '.')
                && src.ident(at - 2).is_some_and(is_qualifier)
            {
                calls.insert(name.to_string());
            }
        }
    }
    Some(calls)
}

/// Whether a file is one `cargo xtask bindings-project` writes, as its first
/// lines say.
fn is_projected(text: &str) -> bool {
    let mut lines = text.lines().take(3);
    lines.any(|line| line.contains("Generated by `cargo xtask bindings-project`"))
}

/// The types a wrapper's file declares, by the word each language has before
/// one, and in Ruby by what makes one after it.
fn declared_types(surface: Surface, text: &str) -> BTreeSet<String> {
    let code = match surface {
        Surface::Ruby => ruby_code(text),
        _ => lex(text).0,
    };
    let src = Source {
        toks: tokens(&code),
        strings: Vec::new(),
        comments: Vec::new(),
    };
    let mut found = BTreeSet::new();
    for at in 0..src.toks.len() {
        let name = match (surface, src.ident(at)) {
            (Surface::Go, Some("type"))
            | (Surface::DotNet | Surface::Java, Some("record" | "enum" | "interface")) => {
                src.ident(at + 1)
            }
            (Surface::Ruby, Some("Values")) if at >= 2 && src.is(at - 1, '=') => src.ident(at - 2),
            _ => None,
        };
        found.extend(name.map(str::to_string));
    }
    found
}

/// The names of the types in the table: each `Type::new(3, "Rect", …)`.
fn table_types(text: &str) -> Vec<String> {
    let src = Source::new(text);
    let mut found = Vec::new();
    for at in 0..src.toks.len() {
        let is_line = src.ident(at) == Some("Type") && src.ident(at + 3) == Some("new");
        if is_line {
            let end = src.close(at + 4, src.toks.len());
            found.extend(src.string_in(at + 4, end).map(str::to_string));
        }
    }
    found
}

/// Ruby source with its `#` comments blanked: a `#` outside a string to the
/// end of its line.
fn ruby_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut quote: Option<char> = None;
        let mut escaped = false;
        let mut cut = line.len();
        for (at, ch) in line.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match (quote, ch) {
                (Some(_), '\\') => escaped = true,
                (Some(open), c) if c == open => quote = None,
                (None, '\'' | '"') => quote = Some(ch),
                (None, '#') => {
                    cut = at;
                    break;
                }
                _ => {}
            }
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

/// A PyO3 module's classes, methods and functions, over all its files: a
/// class's methods may be in another file than the class.
pub fn python_exports(texts: &[&str], binding: &mut Binding) {
    let sources: Vec<Source> = texts.iter().map(|text| Source::new(text)).collect();
    // Each struct's class name: `#[pyclass(name = "X")]`, else its own.
    let mut classes: BTreeMap<String, String> = BTreeMap::new();
    for src in &sources {
        for (item, _) in module_items(src) {
            if item.keyword == "struct" {
                if let (Some(name), Some((from, to))) = (&item.name, item.attr(src, "pyclass")) {
                    let python = named(src, from, to, "name").unwrap_or_else(|| name.clone());
                    classes.insert(name.clone(), python);
                }
            }
        }
    }
    for src in &sources {
        python_items(src, &classes, binding);
    }
    for python in classes.into_values() {
        binding.classes.entry(python).or_default();
    }
}

/// One PyO3 file's methods, functions and module attributes, its classes
/// named by `classes`.
fn python_items(src: &Source, classes: &BTreeMap<String, String>, binding: &mut Binding) {
    // `module.add("NAME", value)`: an attribute of the module by the name its
    // first argument spells, which only a string literal there makes one.
    for at in 0..src.toks.len() {
        if src.is(at, '.')
            && src.ident(at + 1) == Some("add")
            && src.is(at + 2, '(')
            && src.is(at + 3, '"')
        {
            if let Some(name) = src.string_in(at + 3, at + 4) {
                binding.attributes.insert(name.to_string());
            }
        }
    }
    // What a projected module hangs on the module: `method(module, "Class",
    // "name", …)`, and `add(module, "path", "name", …)`.
    for at in 0..src.toks.len() {
        let is_call = src.is(at + 1, '(') && src.ident(at + 2) == Some("module");
        let two = || {
            // What stands at the root has an empty path.
            let first = src.string_in(at + 4, at + 5).unwrap_or_default();
            let second = (at + 5..at + 9).find_map(|at| src.string_in(at, at + 1))?;
            Some((first.to_string(), second.to_string()))
        };
        let is_after = is_call && src.is(at + 3, ',') && src.is(at + 4, '"');
        match src.ident(at).filter(|_| is_after) {
            Some("method" | "static_method") => {
                if let Some((class, name)) = two() {
                    binding.classes.entry(class).or_default().insert(name);
                }
            }
            Some("add") => {
                if let Some((path, name)) = two() {
                    let full = if path.is_empty() {
                        name
                    } else {
                        format!("{path}.{name}")
                    };
                    binding.functions.insert(full.clone());
                    binding.attributes.insert(full);
                }
            }
            _ => {}
        }
    }
    let listed = module_items(src);
    for (item, _) in &listed {
        match item.keyword.as_str() {
            "impl" if item.has_attr(src, "pymethods") => {
                let Some(owner) = impl_self(src, item.head) else {
                    continue;
                };
                let class = classes
                    .get(owner)
                    .cloned()
                    .unwrap_or_else(|| owner.to_string());
                let Some(body) = item.body else { continue };
                let methods = binding.classes.entry(class).or_default();
                for inner in items(src, body.0, body.1) {
                    if inner.keyword != "fn" {
                        continue;
                    }
                    if let Some(name) = &inner.name {
                        methods.insert(name.clone());
                    }
                    if let Some((from, to)) = inner.attr(src, "pyo3") {
                        if let Some(renamed) = named(src, from, to, "name") {
                            methods.insert(renamed);
                        }
                    }
                    if inner.has_attr(src, "new") {
                        methods.insert("__new__".to_string());
                    }
                }
            }
            "fn" if item.has_attr(src, "pyfunction") => {
                if let Some(name) = &item.name {
                    binding.functions.insert(name.clone());
                }
                if let Some((from, to)) = item.attr(src, "pyo3") {
                    if let Some(renamed) = named(src, from, to, "name") {
                        binding.functions.insert(renamed);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A wasm-bindgen module's classes, methods and functions, and the types its
/// TypeScript sections export.
pub fn javascript_exports(text: &str, binding: &mut Binding) {
    let src = Source::new(text);
    if is_projected(text) {
        for line in text.lines() {
            let rest = line.strip_prefix("export interface ");
            let rest = rest.or_else(|| line.strip_prefix("export type "));
            if let Some(name) = rest.and_then(|rest| rest.split_whitespace().next()) {
                binding.classes.entry(name.to_string()).or_default();
            }
        }
    }
    let listed = module_items(&src);
    for (item, _) in &listed {
        let Some(attr) = item.attr(&src, "wasm_bindgen") else {
            continue;
        };
        match item.keyword.as_str() {
            "struct" => {
                if let Some(name) = &item.name {
                    binding.classes.entry(name.clone()).or_default();
                    if let Some(js) = js_name(&src, attr) {
                        binding.classes.entry(js).or_default();
                    }
                }
            }
            "impl" => {
                let Some(owner) = impl_self(&src, item.head) else {
                    continue;
                };
                let Some(body) = item.body else { continue };
                let mut found = BTreeSet::new();
                for inner in items(&src, body.0, body.1) {
                    if inner.keyword != "fn" || !inner.public {
                        continue;
                    }
                    if let Some(name) = &inner.name {
                        found.insert(name.clone());
                    }
                    if let Some(js) = inner
                        .attr(&src, "wasm_bindgen")
                        .and_then(|a| js_name(&src, a))
                    {
                        found.insert(js);
                    }
                }
                binding
                    .classes
                    .entry(owner.to_string())
                    .or_default()
                    .extend(found);
            }
            "fn" if item.public => {
                if let Some(name) = &item.name {
                    binding.functions.insert(name.clone());
                }
                if let Some(js) = js_name(&src, attr) {
                    binding.functions.insert(js);
                }
            }
            _ => {}
        }
    }
}

/// The string an attribute gives `key` (`key = "value"`).
fn named(src: &Source, from: usize, to: usize, key: &str) -> Option<String> {
    (from..to)
        .find(|&at| src.ident(at) == Some(key) && src.is(at + 1, '='))
        .and_then(|at| src.string_in(at + 1, to.min(at + 5)))
        .map(str::to_string)
}

/// The `js_name` of a `#[wasm_bindgen(...)]` attribute: an identifier or a
/// string.
fn js_name(src: &Source, (from, to): (usize, usize)) -> Option<String> {
    let at = (from..to).find(|&at| src.ident(at) == Some("js_name") && src.is(at + 1, '='))?;
    if let Some(ident) = src.ident(at + 2) {
        return Some(ident.to_string());
    }
    src.string_in(at + 1, to.min(at + 5)).map(str::to_string)
}

// ---- the ledger --------------------------------------------------------------------

/// How a projection row's cell says an item crosses one surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Empty: the join by name decides.
    Join,
    /// `—`: not on this surface.
    Absent,
    /// These names, every one of which the surface must have.
    Names(Vec<String>),
}

/// One row of the Projections table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    pub item: String,
    pub c: Cell,
    pub python: Cell,
    pub javascript: Cell,
}

/// One row of the Owed table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owed {
    pub step: String,
    pub items: Vec<String>,
    pub surfaces: Vec<Surface>,
}

/// `docs/features/bindings.md`'s three tables, and what in them would not
/// parse.
#[derive(Debug, Default)]
pub struct Ledger {
    pub projections: Vec<Projection>,
    pub owed: Vec<Owed>,
    /// The names in the refusal table's What column.
    pub refused: Vec<String>,
    pub problems: Vec<String>,
}

/// The ledger, read from the feature document's text.
pub fn ledger(text: &str) -> Ledger {
    let mut out = Ledger::default();
    for (section, rows) in tables(text) {
        match section.as_str() {
            "Projections" => {
                for (line, cells) in rows {
                    if cells.len() != 4 {
                        out.problems.push(format!(
                            "{LEDGER}:{line}: a Projections row has {} cells, not 4",
                            cells.len()
                        ));
                        continue;
                    }
                    let item = backticked(&cells[0]);
                    let [one] = item.as_slice() else {
                        out.problems.push(format!(
                            "{LEDGER}:{line}: a Projections row names {} facade items, not one",
                            item.len()
                        ));
                        continue;
                    };
                    out.projections.push(Projection {
                        item: one.clone(),
                        c: cell(&cells[1]),
                        python: cell(&cells[2]),
                        javascript: cell(&cells[3]),
                    });
                }
            }
            "Owed" => {
                for (line, cells) in rows {
                    // The step, the items, the surfaces, and a reason, which
                    // the check does not read.
                    if !matches!(cells.len(), 3 | 4) {
                        out.problems.push(format!(
                            "{LEDGER}:{line}: an Owed row has {} cells, not 3 or 4",
                            cells.len()
                        ));
                        continue;
                    }
                    let step = cells[0].trim().to_string();
                    let items = backticked(&cells[1]);
                    let surfaces = if cells[2].trim().eq_ignore_ascii_case("every") {
                        SURFACES.to_vec()
                    } else {
                        let mut surfaces = Vec::new();
                        for name in cells[2].split(',') {
                            match Surface::parse(name) {
                                Some(surface) => surfaces.push(surface),
                                None => out.problems.push(format!(
                                    "{LEDGER}:{line}: `{}` is no surface",
                                    name.trim()
                                )),
                            }
                        }
                        surfaces
                    };
                    if items.is_empty() {
                        out.problems
                            .push(format!("{LEDGER}:{line}: an Owed row names no item"));
                    }
                    out.owed.push(Owed {
                        step,
                        items,
                        surfaces,
                    });
                }
            }
            "Refused by name" => {
                for (_, cells) in rows {
                    if let Some(what) = cells.first() {
                        out.refused.extend(backticked(what));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// One table row: its line number and its cells.
type TableRow = (usize, Vec<String>);

/// Each `## ` section's table rows, header and rule aside, with each row's
/// line number and cells.
fn tables(text: &str) -> Vec<(String, Vec<TableRow>)> {
    let mut out: Vec<(String, Vec<TableRow>)> = Vec::new();
    let mut header_seen = false;
    for (index, line) in text.lines().enumerate() {
        if let Some(title) = line.strip_prefix("## ") {
            out.push((title.trim().to_string(), Vec::new()));
            header_seen = false;
            continue;
        }
        let Some((_, rows)) = out.last_mut() else {
            continue;
        };
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            header_seen = false;
            continue;
        }
        let cells: Vec<String> = trimmed
            .trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect();
        if cells
            .iter()
            .all(|cell| !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':'))
        {
            continue;
        }
        if !header_seen {
            header_seen = true;
            continue;
        }
        rows.push((index + 1, cells));
    }
    out
}

/// The backticked spans of `text`, in order.
fn backticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(|span| span.trim().to_string())
        .filter(|span| !span.is_empty())
        .collect()
}

/// A projection cell: empty, `—`, or backticked names.
fn cell(text: &str) -> Cell {
    let text = text.trim();
    if text.is_empty() {
        Cell::Join
    } else if text == "—" || text == "-" {
        Cell::Absent
    } else {
        Cell::Names(backticked(text))
    }
}

/// Whether ledger name `pattern` matches item `path`: exactly, or `T::*`
/// matching `T` and everything under it.
pub(crate) fn matches(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix("::*") {
        Some(base) => path == base || path.starts_with(&format!("{base}::")),
        None => pattern == path,
    }
}

/// The steps of SU-12 a step file still holds.
fn open_steps(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("| SU-12."))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(|number| format!("SU-12.{number}"))
        .collect()
}

// ---- the join ------------------------------------------------------------------------

/// How one item stands on one surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Projected, by these names of the surface's.
    Projected(Vec<String>),
    /// Owed, to this step.
    Owed(String),
    Refused,
    /// None of the three: a gap the check fails on.
    Missing,
}

impl Standing {
    fn label(&self) -> String {
        match self {
            Standing::Projected(_) => "yes".to_string(),
            Standing::Owed(step) => format!("owed {step}"),
            Standing::Refused => "refused".to_string(),
            Standing::Missing => "MISSING".to_string(),
        }
    }
}

/// The snake-case spelling of a type's name: `DocumentEditor` →
/// `document_editor`.
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (at, ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
            let after_lower = at > 0 && !chars[at - 1].is_ascii_uppercase();
            let before_lower = chars.get(at + 1).is_some_and(|c| c.is_ascii_lowercase());
            if at > 0 && (after_lower || before_lower) {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(*ch);
        }
    }
    out
}

/// The join of the facade, the surfaces and the ledger.
pub struct Coverage {
    /// Every item, and how it stands on each surface.
    pub standings: BTreeMap<String, BTreeMap<Surface, Standing>>,
    pub problems: Vec<String>,
}

/// Joins `items` with what `surfaces` export, through `ledger`, holding owed
/// rows to the steps `open` still lists.
pub fn join(
    items: &Items,
    surfaces: &Surfaces,
    ledger: &Ledger,
    open: &BTreeSet<String>,
) -> Coverage {
    let mut problems = ledger.problems.clone();
    let rows: BTreeMap<&str, &Projection> = ledger
        .projections
        .iter()
        .map(|row| (row.item.as_str(), row))
        .collect();

    // The ledger's names, held to the tree.
    let known = |name: &str| {
        items.items.contains_key(name)
            || items.parts.contains(name)
            || (name.ends_with("::*") && items.items.keys().any(|path| matches(name, path)))
    };
    for row in &ledger.projections {
        if !known(&row.item) {
            problems.push(format!(
                "Projections row `{}` names no facade item",
                row.item
            ));
        }
        for (surface, cell) in [
            (Surface::CAbi, &row.c),
            (Surface::Python, &row.python),
            (Surface::JavaScript, &row.javascript),
        ] {
            if let Cell::Names(names) = cell {
                for name in names {
                    if !has_name(surfaces, surface, name) {
                        problems.push(format!(
                            "Projections row `{}`: `{name}` is not on the {}",
                            row.item,
                            surface.name()
                        ));
                    }
                }
            }
        }
    }
    for row in &ledger.owed {
        if !row.step.starts_with("SU-12.") || !open.contains(&row.step) {
            problems.push(format!(
                "Owed row for {} names {}, which is no step of SU-12 still in {STEPS}",
                row.items.join(", "),
                row.step
            ));
        }
        for name in &row.items {
            if !known(name) {
                problems.push(format!(
                    "Owed row {}: `{name}` names no facade item",
                    row.step
                ));
            }
        }
    }

    // The names the Projections table gives a type, by surface and the
    // type's path, for the join by name: two types defined under one name,
    // re-exported as two items, each keep their own.
    let mut given: BTreeMap<(Surface, String), Vec<String>> = BTreeMap::new();
    for item in items.items.values().filter(|item| item.kind == Kind::Type) {
        let Some(row) = rows.get(item.path.as_str()) else {
            continue;
        };
        for (surface, cell) in [
            (Surface::CAbi, &row.c),
            (Surface::Python, &row.python),
            (Surface::JavaScript, &row.javascript),
        ] {
            if let Cell::Names(names) = cell {
                given
                    .entry((surface, item.path.clone()))
                    .or_default()
                    .extend(names.iter().cloned());
            }
        }
    }
    let aliases = |surface: Surface, type_path: &str| -> Vec<String> {
        given
            .get(&(surface, type_path.to_string()))
            .cloned()
            .unwrap_or_default()
    };

    let mut standings = BTreeMap::new();
    let mut owed_used: BTreeSet<(usize, usize)> = BTreeSet::new();
    for item in items.items.values() {
        let mut by_surface = BTreeMap::new();
        let c = c_projection(item, &rows, surfaces, items, &aliases);
        for surface in SURFACES {
            let projected = match surface {
                Surface::CAbi => c.clone(),
                Surface::Python | Surface::JavaScript => {
                    binding_projection(item, &rows, surface, surfaces, items, &aliases)
                }
                wrapper => c.as_ref().and_then(|names| {
                    let calls = surfaces.wrappers.get(&wrapper)?;
                    let any = item.kind == Kind::Type;
                    let declared = surfaces.declared.get(&wrapper);
                    // Its own names, and those the C ABI has it by, which a row may
                    // give it on every surface.
                    let given = names.iter().filter_map(|name| name.strip_prefix("Tpdf"));
                    let own = names_of(&item.path);
                    let own = own.iter().map(String::as_str).chain(given);
                    let mut own = own.flat_map(|name| [name.to_string(), beside(name)]);
                    let declares = declared.is_some_and(|all| own.any(|name| all.contains(&name)));
                    let has = wrapper_has(names, calls, surfaces, any);
                    (has || (any && declares)).then(|| names.clone())
                }),
            };
            let standing = match projected {
                Some(names) => Standing::Projected(names),
                None => {
                    let owed = ledger.owed.iter().enumerate().find_map(|(row_at, row)| {
                        if !row.surfaces.contains(&surface) {
                            return None;
                        }
                        row.items
                            .iter()
                            .position(|pattern| matches(pattern, &item.path))
                            .map(|pattern_at| (row_at, pattern_at, row.step.clone()))
                    });
                    if let Some((row_at, pattern_at, step)) = owed {
                        owed_used.insert((row_at, pattern_at));
                        Standing::Owed(step)
                    } else if ledger
                        .refused
                        .iter()
                        .any(|pattern| matches(pattern, &item.path))
                    {
                        Standing::Refused
                    } else {
                        Standing::Missing
                    }
                }
            };
            by_surface.insert(surface, standing);
        }
        let missing: Vec<&str> = by_surface
            .iter()
            .filter(|(_, standing)| **standing == Standing::Missing)
            .map(|(surface, _)| surface.name())
            .collect();
        if !missing.is_empty() {
            problems.push(format!(
                "`{}` is not on the {}, and is neither owed nor refused",
                item.path,
                missing.join(", ")
            ));
        }
        standings.insert(item.path.clone(), by_surface);
    }

    // An owed name that stands for no missing projection outlived its need.
    // A variant or a field crosses with its type, so its row is held only to
    // its step.
    for (row_at, row) in ledger.owed.iter().enumerate() {
        for (pattern_at, pattern) in row.items.iter().enumerate() {
            let is_part = items.parts.contains(pattern) && !items.items.contains_key(pattern);
            if !is_part && known(pattern) && !owed_used.contains(&(row_at, pattern_at)) {
                problems.push(format!(
                    "Owed row {}: `{pattern}` is projected on every surface it is owed on: take it off",
                    row.step
                ));
            }
        }
    }
    problems.sort();
    problems.dedup();
    Coverage {
        standings,
        problems,
    }
}

/// Whether `surface` has `name` as a projection row may name it.
fn has_name(surfaces: &Surfaces, surface: Surface, name: &str) -> bool {
    match surface {
        Surface::CAbi => surfaces.functions.contains_key(name) || surfaces.types.contains(name),
        Surface::Python => binding_has(&surfaces.python, name),
        Surface::JavaScript => binding_has(&surfaces.javascript, name),
        _ => false,
    }
}

/// Whether a binding has `Class.method`, a class, or a function or an
/// attribute of its module or of one inside it.
fn binding_has(binding: &Binding, name: &str) -> bool {
    let is_method = name.split_once('.').is_some_and(|(class, method)| {
        let methods = binding.classes.get(class);
        methods.is_some_and(|methods| methods.contains(method))
    });
    is_method
        || binding.functions.contains(name)
        || binding.classes.contains_key(name)
        || binding.attributes.contains(name)
}

/// The rows of the Projections table, by the item each names.
type Rows<'a> = BTreeMap<&'a str, &'a Projection>;

/// The methods of the type at `path`: the items just after it in path order
/// whose paths it begins.
fn methods_of<'a>(items: &'a Items, path: &str) -> impl Iterator<Item = &'a Item> + 'a {
    let prefix = format!("{path}::");
    items
        .items
        .range(prefix.clone()..)
        .take_while(move |(other, _)| other.starts_with(&prefix))
        .map(|(_, item)| item)
        .filter(|item| item.kind == Kind::Method)
}

/// The path of the type a method or a constant is of: its own without its
/// last segment.
fn owner_path(method: &Item) -> &str {
    let split = method.path.rsplit_once("::");
    split.map(|(owner, _)| owner).unwrap_or_default()
}

/// The names a surface may have for the type at `path`: every segment's of it,
/// and the last, which is the name it is exported under, whatever the crate
/// that defines it calls it.
fn names_of(path: &str) -> [String; 2] {
    [whole_name(path), own_name(path).to_string()]
}

/// The last segment of a path.
fn own_name(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// The name a type of `path` has where another shares its last: every
/// segment's, one after another.
fn whole_name(path: &str) -> String {
    let pascal = |segment: &str| -> String {
        let words = segment.split('_');
        let each = words.map(|word| {
            let mut letters = word.chars();
            let first = letters.next().map(|first| first.to_ascii_uppercase());
            first.into_iter().chain(letters).collect::<String>()
        });
        each.collect()
    };
    path.split("::").map(pascal).collect()
}

/// The C ABI's names for `item`, or `None` where it has none; `aliases`
/// gives the names a type's row gives it, by the type's path.
fn c_projection(
    item: &Item,
    rows: &Rows<'_>,
    surfaces: &Surfaces,
    items: &Items,
    aliases: &dyn Fn(Surface, &str) -> Vec<String>,
) -> Option<Vec<String>> {
    match rows.get(item.path.as_str()).map(|row| &row.c) {
        Some(Cell::Absent) => return None,
        Some(Cell::Names(names)) => {
            return names
                .iter()
                .all(|name| has_name(surfaces, Surface::CAbi, name))
                .then(|| names.clone());
        }
        Some(Cell::Join) | None => {}
    }
    match item.kind {
        Kind::Method => {
            let [whole, last] = names_of(owner_path(item));
            let own = [last, whole];
            let own = own.iter().flat_map(|name| [beside(name), name.clone()]);
            let mut prefixes: Vec<String> = own.map(|name| snake(&name)).collect();
            for alias in aliases(Surface::CAbi, owner_path(item)) {
                if let Some(rest) = alias.strip_prefix("Tpdf") {
                    prefixes.push(snake(rest));
                }
            }
            // The generated one first, where another has its name.
            let names = [beside(&item.name), item.name.clone()];
            let mut all = names.iter().flat_map(|name| {
                let each = prefixes.iter();
                each.map(move |prefix| format!("tpdf_{prefix}_{name}"))
            });
            let found = all.find(|name| surfaces.functions.contains_key(name));
            found.map(|name| vec![name])
        }
        Kind::Function | Kind::Constant => {
            let mut names = vec![format!(
                "tpdf_{}",
                item.path.replace("::", "_").to_lowercase()
            )];
            if item.kind == Kind::Function {
                names.push(format!("tpdf_{}", item.name));
            }
            let found = names
                .into_iter()
                .find(|name| surfaces.functions.contains_key(name));
            found.map(|name| vec![name])
        }
        Kind::Type => {
            // Its methods the C ABI crosses, else its own type.
            let methods: Vec<String> = methods_of(items, &item.path)
                .filter_map(|method| c_projection(method, rows, surfaces, items, aliases))
                .flatten()
                .collect();
            if !methods.is_empty() {
                return Some(methods);
            }
            let own = names_of(&item.path);
            let own = own.iter().flat_map(|name| [beside(name), name.clone()]);
            let mut names: Vec<String> = own.map(|name| format!("Tpdf{name}")).collect();
            names.extend(aliases(Surface::CAbi, &item.path));
            names
                .into_iter()
                .find(|name| surfaces.types.contains(name))
                .map(|name| vec![name])
        }
    }
}

/// Whether a wrapper that calls `calls` has an item the C ABI crosses by
/// `names`: every function among them called — any one, for a type, which
/// crosses by its methods — and for a type the C ABI crosses alone, a call to
/// a function whose declaration names it.
fn wrapper_has(names: &[String], calls: &BTreeSet<String>, surfaces: &Surfaces, any: bool) -> bool {
    let has = |name: &String| {
        if surfaces.functions.contains_key(name) {
            calls.contains(name)
        } else {
            surfaces
                .functions
                .iter()
                .any(|(function, types)| types.contains(name) && calls.contains(function))
        }
    };
    if any {
        names.iter().any(has)
    } else {
        names.iter().all(has)
    }
}

/// Python's or JavaScript's names for `item`, or `None` where it has none;
/// `aliases` gives the names a type's row gives it, by the type's path.
fn binding_projection(
    item: &Item,
    rows: &Rows<'_>,
    surface: Surface,
    surfaces: &Surfaces,
    items: &Items,
    aliases: &dyn Fn(Surface, &str) -> Vec<String>,
) -> Option<Vec<String>> {
    let row = rows.get(item.path.as_str()).copied();
    let (binding, cell) = match surface {
        Surface::Python => (&surfaces.python, row.map(|row| &row.python)),
        _ => (&surfaces.javascript, row.map(|row| &row.javascript)),
    };
    match cell {
        Some(Cell::Absent) => return None,
        Some(Cell::Names(names)) => {
            return names
                .iter()
                .all(|name| binding_has(binding, name))
                .then(|| names.clone());
        }
        Some(Cell::Join) | None => {}
    }
    let classes = |type_path: &str| -> Vec<String> {
        let own = names_of(type_path);
        let own = own.iter().flat_map(|name| [beside(name), name.clone()]);
        let mut names: Vec<String> = own.collect();
        if surface == Surface::JavaScript {
            names.extend(names_of(type_path).map(|name| format!("Pdf{name}")));
        }
        names.extend(aliases(surface, type_path));
        names
    };
    match item.kind {
        Kind::Method => {
            let classes = classes(owner_path(item));
            let on_class = classes.iter().find_map(|class| {
                let methods = binding.classes.get(class)?;
                let names = [beside(&item.name), item.name.clone(), kept(&item.name)];
                let found = names.into_iter().find(|name| methods.contains(name));
                found.map(|name| vec![format!("{class}.{name}")])
            });
            // A type's `DEFAULT` is what is made of it with nothing said.
            let is_default = item.path.ends_with("::DEFAULT");
            let made = classes
                .iter()
                .find(|class| is_default && binding.classes.contains_key(*class));
            let on_class = on_class.or_else(|| Some(vec![made?.clone()]));
            // A plain object has no methods: a function takes one.
            let mut functions = classes.iter().flat_map(|class| {
                let names = [beside(&item.name), item.name.clone()];
                names.map(|name| format!("{}_{name}", snake(class)))
            });
            on_class.or_else(|| {
                let found = functions.find(|name| binding.functions.contains(name));
                found.map(|name| vec![name])
            })
        }
        Kind::Function => {
            let names = [
                item.path.replace("::", "."),
                item.path.replace("::", "_"),
                format!("call_{}", item.name),
                item.name.clone(),
                kept(&item.path.replace("::", ".")),
            ];
            let found = names
                .into_iter()
                .find(|name| binding.functions.contains(name));
            found.map(|name| vec![name])
        }
        Kind::Type => {
            if let Some(class) = classes(&item.path)
                .into_iter()
                .find(|class| binding.classes.contains_key(class))
            {
                return Some(vec![class]);
            }
            let methods: Vec<String> = methods_of(items, &item.path)
                .filter_map(|method| {
                    binding_projection(method, rows, surface, surfaces, items, aliases)
                })
                .flatten()
                .collect();
            (!methods.is_empty()).then_some(methods)
        }
        Kind::Constant => {
            let dotted = item.path.replace("::", ".");
            let function = format!("constant_{}", item.path.replace("::", "_").to_lowercase());
            if binding.attributes.contains(&dotted) {
                return Some(vec![dotted]);
            }
            binding
                .functions
                .contains(&function)
                .then(|| vec![function])
        }
    }
}

// ---- the task ----------------------------------------------------------------------

/// The check's outcome over a tree: the coverage, with every problem.
pub fn coverage(tree: &Tree) -> Coverage {
    let items = facade(tree);
    let surfaces = surfaces(tree);
    let ledger = tree
        .get(LEDGER)
        .map_or_else(Ledger::default, |text| ledger(text));
    let open = tree
        .get(STEPS)
        .map_or_else(BTreeSet::new, |text| open_steps(text));
    join(&items, &surfaces, &ledger, &open)
}

/// `cargo xtask check`'s part: the problems, none printed.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let tree = read_tree(root).map_err(|problem| vec![problem])?;
    let outcome = coverage(&tree);
    if outcome.problems.is_empty() {
        Ok(())
    } else {
        Err(outcome.problems)
    }
}

/// `cargo xtask bindings-coverage`: every item listed against every surface,
/// one line each, then the tally, then the problems.
pub fn run(root: &Path) -> Result<(), Vec<String>> {
    let tree = read_tree(root).map_err(|problem| vec![problem])?;
    let outcome = coverage(&tree);
    let header: Vec<&str> = SURFACES.iter().map(|surface| surface.name()).collect();
    println!("item\t{}", header.join("\t"));
    let mut everywhere = 0usize;
    let mut owed = 0usize;
    let mut refused = 0usize;
    for (path, standings) in &outcome.standings {
        let cells: Vec<String> = SURFACES
            .iter()
            .map(|surface| {
                standings
                    .get(surface)
                    .map_or_else(String::new, Standing::label)
            })
            .collect();
        println!("{path}\t{}", cells.join("\t"));
        if standings
            .values()
            .all(|standing| matches!(standing, Standing::Projected(_)))
        {
            everywhere += 1;
        }
        if standings
            .values()
            .any(|standing| matches!(standing, Standing::Owed(_)))
        {
            owed += 1;
        }
        if standings
            .values()
            .any(|standing| *standing == Standing::Refused)
        {
            refused += 1;
        }
    }
    println!(
        "bindings-coverage: RAN {} facade items: {everywhere} on every surface, {owed} owed \
         somewhere, {refused} refused somewhere, {} problem(s)",
        outcome.standings.len(),
        outcome.problems.len()
    );
    if outcome.problems.is_empty() {
        Ok(())
    } else {
        Err(outcome.problems)
    }
}

pub(crate) mod macros;
#[cfg(test)]
mod tests;

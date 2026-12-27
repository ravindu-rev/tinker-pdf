//! The check held to small facades whose answers are written out here, and the
//! list of what is owed to the repository's own.

use super::*;

fn tree(files: &[(&str, &str)]) -> Tree {
    files
        .iter()
        .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
        .collect()
}

/// A facade of one file.
fn lib(text: &str) -> Tree {
    tree(&[("crates/tinker-pdf/src/lib.rs", text)])
}

/// The items shown.
fn shown(outcome: &Outcome) -> Vec<&str> {
    let each = outcome.items.iter();
    each.filter(|(_, (_, standing))| *standing == Standing::Shown)
        .map(|(path, _)| path.as_str())
        .collect()
}

fn why(outcome: &Outcome, path: &str) -> String {
    reason(&outcome.items[path].1)
}

/// `text` with the example's lines on it.
fn with(example: &str, text: &str) -> String {
    let lines = example.lines().map(|line| format!("/// {line}\n"));
    format!("/// ```\n{}/// ```\n{text}", lines.collect::<String>())
}

const PICTURE: &str = "\
pub struct Picture { pub width: u32, pub format: Format, pub name: String }
impl Picture {
    pub const BLANK: Picture = Picture::blank();
    pub fn height(&self) -> u32 { 1 }
    pub fn turned(self) -> Picture { self }
}
pub enum Format { Grey, Colour }
pub const LARGEST: u32 = 2;
pub fn drawn(picture: &Picture) -> bool { picture.width > 0 }
";

const DRAWS: &str = "\
use tinker_pdf::{drawn, Format, Picture, LARGEST};

let picture = Picture { width: 2, format: Format::Grey, ..Picture::BLANK };
assert_eq!(picture.width * picture.height(), LARGEST);
assert!(drawn(&picture));";

/// **An example shows what it uses by name, on the page it is on**: the type,
/// the fields of its literal and those it reads, a constant and a method of it;
/// what it does not use is not shown, and nor is what is on another page.
#[test]
fn an_example_shows_what_its_page_has_and_it_uses_by_name() {
    let outcome = judge(&lib(&with(DRAWS, PICTURE)), "", &[]);
    assert_eq!(
        shown(&outcome),
        [
            "Picture",
            "Picture.format",
            "Picture.width",
            "Picture::BLANK",
            "Picture::height",
        ]
    );
    for path in ["Picture.name", "Picture::turned", "Format::Colour"] {
        assert_eq!(why(&outcome, path), "no example uses it");
    }
    for path in ["Format", "Format::Grey", "LARGEST", "drawn"] {
        let elsewhere = "the example on `Picture` uses it, on another page";
        assert_eq!(why(&outcome, path), elsewhere, "{path}");
    }
}

/// **A module's example shows whatever of the module it uses**, and only what is
/// in the module itself.
#[test]
fn a_module_s_example_shows_what_is_in_the_module() {
    let on_the_crate = format!("//! {}", with(DRAWS, "").replace("/// ", "//! "));
    let on_the_crate = on_the_crate
        .replace("//! //! ", "//! ")
        .replace("/// ```", "//! ```");
    let outcome = judge(&lib(&format!("{on_the_crate}{PICTURE}")), "", &[]);
    assert_eq!(
        shown(&outcome),
        [
            "Format",
            "Format::Grey",
            "LARGEST",
            "Picture",
            "Picture.format",
            "Picture.width",
            "Picture::BLANK",
            "Picture::height",
            "drawn",
        ]
    );

    let inner = "pub struct Edge(u8);\nimpl Edge { pub fn new() -> Edge { Edge(0) } }\n";
    let example = "//! ```\n//! use tinker_pdf::shapes::Edge;\n//! use tinker_pdf::edges;\n//!\n\
                   //! assert!(edges(&Edge::new()));\n//! ```\n";
    let outcome = judge(
        &tree(&[
            (
                "crates/tinker-pdf/src/lib.rs",
                "pub mod shapes;\npub fn edges(edge: &shapes::Edge) -> bool { true }\n",
            ),
            (
                "crates/tinker-pdf/src/shapes.rs",
                &format!("{example}{inner}"),
            ),
        ]),
        "",
        &[],
    );
    assert_eq!(shown(&outcome), ["shapes::Edge", "shapes::Edge::new"]);
    assert_eq!(
        why(&outcome, "edges"),
        "the example on the module `shapes` uses it, on another page"
    );
}

/// **A type's page has the comments of all it is made of**: an example on a
/// method, a field, an arm or an `impl` block shows the type and what else of it
/// the example uses.
#[test]
fn an_example_on_a_part_of_a_type_is_on_the_type_s_page() {
    let marked = "\
pub struct Pen { NARROW pub width: u32, pub ink: u8 }
BLOCK impl Pen {
    WIDER pub fn wider(self) -> Pen { self }
    pub fn new() -> Pen { Pen { width: 1, ink: 0 } }
}
pub enum Cap { BUTT Butt, Round }
";
    let fill = |mark: &str, code: &str| {
        let own = format!("\n{}", with(code, ""));
        let text = marked.replace(mark, &own);
        let others = ["NARROW", "BLOCK", "WIDER", "BUTT"];
        let text = others
            .iter()
            .fold(text, |text, mark| text.replace(mark, ""));
        judge(&lib(&text), "", &[])
    };
    let widens = "assert_eq!(tinker_pdf::Pen::new().wider().width, 1);";
    let of_pen = ["Pen", "Pen.width", "Pen::new", "Pen::wider"];
    for mark in ["NARROW", "BLOCK", "WIDER"] {
        assert_eq!(shown(&fill(mark, widens)), of_pen, "{mark}");
    }
    let compares = "assert!(matches!(tinker_pdf::Cap::Butt, tinker_pdf::Cap::Butt));";
    assert_eq!(shown(&fill("BUTT", compares)), ["Cap", "Cap::Butt"]);
}

/// **An example counts where a reader finds the item**: on a `pub use` of the
/// facade's for what it brings in, on the item in the engine crate that has it,
/// by that crate's paths, and on a module of such a crate that the facade
/// re-exports. A private module and an engine crate's root have a page that no
/// reader of the facade sees.
#[test]
fn an_example_counts_on_the_pages_a_reader_of_the_facade_has() {
    let facade = "\
mod inner;
pub mod kept;
/// ```
/// use tinker_pdf::Note;
///
/// assert_eq!(Note { text: \"a\".into() }.text, \"a\");
/// ```
pub use inner::{Note, Other};
pub use kept::Kept;
pub use tinker_pdf_cos::{form::flags as field_flags, Builder};
";
    let inner = "\
//! ```
//! assert_eq!(tinker_pdf::Other(1).doubled(), 2);
//! ```
pub struct Note { pub text: String }
pub struct Other(pub u8);
impl Other { pub fn doubled(&self) -> u8 { 2 * self.0 } }
";
    let kept = "\
//! ```
//! assert!(tinker_pdf::Kept::new().is_kept());
//! ```
pub struct Kept(u8);
impl Kept { pub fn new() -> Kept { Kept(0) } pub fn is_kept(&self) -> bool { true } }
";
    let cos = "\
//! ```
//! assert_eq!(tinker_pdf_cos::Builder::new().pages(), 0);
//! ```
pub mod form;
mod build;
pub use build::Builder;
";
    let build = "\
pub struct Builder(u8);
impl Builder {
    pub fn new() -> Builder { Builder(0) }
    /// ```
    /// let mut builder = tinker_pdf_cos::Builder::new();
    /// builder.page();
    /// assert_eq!(builder.finish().len(), 1);
    /// ```
    pub fn page(&mut self) {}
    pub fn pages(&self) -> usize { 0 }
    pub fn finish(self) -> Vec<u8> { vec![0] }
}
";
    let form = "\
pub mod flags {
    //! ```
    //! use tinker_pdf_cos::form::flags;
    //!
    //! assert_eq!(flags::READ_ONLY & flags::REQUIRED, 0);
    //! ```
    pub const READ_ONLY: u32 = 1;
    pub const REQUIRED: u32 = 2;
    pub const NO_EXPORT: u32 = 4;
}
";
    let outcome = judge(
        &tree(&[
            ("crates/tinker-pdf/src/lib.rs", facade),
            ("crates/tinker-pdf/src/inner.rs", inner),
            ("crates/tinker-pdf/src/kept.rs", kept),
            ("crates/tinker-pdf-cos/src/lib.rs", cos),
            ("crates/tinker-pdf-cos/src/build.rs", build),
            ("crates/tinker-pdf-cos/src/form.rs", form),
        ]),
        "",
        &[],
    );
    assert_eq!(
        shown(&outcome),
        [
            "Builder",
            "Builder::finish",
            "Builder::new",
            "Builder::page",
            // It is at the root too, by the shorter path.
            "Kept",
            "Kept::is_kept",
            "Kept::new",
            "Note",
            "Note.text",
            "field_flags::READ_ONLY",
            "field_flags::REQUIRED",
        ]
    );
    let modules = ["Builder::pages", "Other", "field_flags::NO_EXPORT", "Kept"];
    let modules = modules.map(|path| outcome.items[path].0.module.as_str());
    assert_eq!(
        modules,
        [
            "tinker_pdf_cos::build",
            "tinker_pdf::inner",
            "tinker_pdf_cos::form",
            "tinker_pdf::kept",
        ]
    );
}

/// **What a reader does not see, and what holds nothing to anything, shows
/// nothing**: a hidden line, a `use`, a comment, a text, and an example without
/// an assertion, which may stand in a hidden line.
#[test]
fn a_use_a_reader_does_not_see_or_nothing_is_asserted_of_shows_nothing() {
    let pen = "pub struct Pen(u8);\nimpl Pen { pub fn new() -> Pen { Pen(0) } }\n";
    for (example, reason) in [
        (
            "# let pen = tinker_pdf::Pen::new();\nassert!(true);",
            "the example on `Pen` uses it in hidden lines alone",
        ),
        (
            "use tinker_pdf::Pen;\nassert!(true); // Pen::new()\nassert!(\"Pen::new()\" != \"\");",
            "no example uses it",
        ),
        (
            "let _ = tinker_pdf::Pen::new();",
            "the example on `Pen` uses it and asserts nothing",
        ),
    ] {
        let outcome = judge(&lib(&with(example, pen)), "", &[]);
        assert!(shown(&outcome).is_empty(), "{example}");
        assert_eq!(why(&outcome, "Pen::new"), reason, "{example}");
    }
    let asserts = "let pen = tinker_pdf::Pen::new();\n# assert_eq!(pen.0, 0);";
    let outcome = judge(&lib(&with(asserts, pen)), "", &[]);
    assert_eq!(shown(&outcome), ["Pen", "Pen::new"]);
}

/// **An example is what rustdoc compiles and runs**, by what stands after its
/// fence; `no_run` is one for the items that need a network or a file of the
/// host's, and for no other.
#[test]
fn a_block_that_rustdoc_does_not_run_is_no_example() {
    let page = |fence: &str, says: &str| {
        let text = format!(
            "/// {fence}{says}\n/// assert_eq!(tinker_pdf::fetched(), 1);\n/// {fence}\n\
             pub fn fetched() -> u8 {{ 1 }}\n"
        );
        lib(&text)
    };
    for says in ["", "rust", "should_panic", "rust,edition2021", " rust "] {
        for fence in ["```", "~~~", "`````"] {
            let outcome = judge(&page(fence, says), "", &[]);
            assert_eq!(shown(&outcome), ["fetched"], "{fence}{says}");
        }
    }
    for says in [
        "text",
        "json",
        "ignore",
        "rust,ignore",
        "ignore-windows",
        "compile_fail",
        "compile_fail,E0433",
    ] {
        let outcome = judge(&page("```", says), "", &[]);
        assert_eq!(why(&outcome, "fetched"), "no example uses it", "{says}");
    }

    let not_run = page("```", "no_run");
    let outcome = judge(&not_run, "", &[]);
    assert_eq!(
        why(&outcome, "fetched"),
        "the example on `fetched` uses it and is `no_run`"
    );
    let outcome = judge(&not_run, "", &[("fetched", "a network")]);
    assert_eq!(shown(&outcome), ["fetched"]);
    assert!(outcome.problems.is_empty(), "{:?}", outcome.problems);
    let outside = [("fetched", "a network"), ("gone", "a file")];
    assert_eq!(
        judge(&page("```", ""), "", &outside).problems,
        [
            "`fetched`, said to need a network, is shown by an example that runs: take it off",
            "`gone`, said to need a file, is no public item",
        ]
    );
}

/// **A fenced block ends at its own fence**, one nothing closes at the end of
/// its comment, and a span of code in a line of text begins none.
#[test]
fn a_block_ends_at_its_own_fence() {
    let read = |text: &str| {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let each = examples_in(&lines).into_iter().map(|(_, code)| {
            let lines = code.lines.into_iter().map(|(_, line)| line);
            lines.collect::<Vec<_>>().join("|")
        });
        each.collect::<Vec<_>>()
    };
    assert_eq!(
        read(" ````\n a\n ```\n b\n ````\n c\n ~~~\n d\n ```\n ~~~"),
        [" a| ```| b", " d| ```"]
    );
    assert_eq!(read("```text\na\n```\n```\nb"), ["b"]);
    assert!(read("```one``` and ``two``\nc").is_empty());
}

/// **A method is shown by a call of it and not by one of its name**: the type
/// of the value says whose it is, a list's is none of the facade's, and a type
/// may have a field and a method of one name, which are two items.
#[test]
fn a_call_is_of_the_type_of_its_value() {
    let text = "\
//! ```
//! use tinker_pdf::{Lines, Rule, Words};
//!
//! let words = Words::read(\"a b\");
//! assert_eq!(words.len(), words.each.len() + vec![1].len());
//! assert_eq!(words.each.iter().map(|word| word.first()).count(), 2);
//! assert_eq!(Lines::read(\"a\").of().color(3).color, 3);
//! ```
pub struct Words { pub each: Vec<Word> }
impl Words { pub fn read(text: &str) -> Words { todo!() } pub fn len(&self) -> usize { 0 } }
pub struct Word(u8);
impl Word { pub fn first(&self) -> char { 'a' } pub fn len(&self) -> usize { 0 } }
pub struct Lines(u8);
impl Lines { pub fn read(text: &str) -> Lines { todo!() } pub fn len(&self) -> usize { 0 }
    pub fn of(&self) -> Rule { todo!() } }
pub struct Rule { pub color: u8, pub width: u8 }
impl Rule { pub fn color(self, color: u8) -> Rule { self } pub fn width(self) -> Rule { self } }
";
    let outcome = judge(&lib(text), "", &[]);
    assert_eq!(
        shown(&outcome),
        [
            "Lines",
            "Lines::of",
            "Lines::read",
            "Rule",
            "Rule.color",
            "Rule::color",
            "Word",
            "Word::first",
            "Words",
            "Words.each",
            "Words::len",
            "Words::read",
        ]
    );
    assert_eq!(why(&outcome, "Word::len"), "no example uses it");
}

/// **A call on a value whose type is not told counts where one type alone may
/// have it**: not where two on the page do, nor for a name that the standard
/// library's types have.
#[test]
fn a_call_on_a_value_of_no_told_type_counts_for_the_one_type_that_has_it() {
    let text = "\
//! ```
//! let made = tinker_pdf::made!();
//! assert_eq!(made.widened().both(), made.len());
//! assert_eq!(made.ink, made.shade);
//! ```
pub struct Pen { pub ink: u8, pub shade: u8 }
impl Pen { pub fn widened(&self) -> Pen { todo!() } pub fn both(&self) -> usize { 0 }
    pub fn len(&self) -> usize { 0 } }
pub struct Brush { pub shade: u8 }
impl Brush { pub fn both(&self) -> usize { 0 } }
";
    let outcome = judge(&lib(text), "", &[]);
    assert_eq!(shown(&outcome), ["Pen.ink", "Pen::widened"]);
    let unsure = "the example on the crate calls or reads that name on a value whose type the \
                  check cannot tell";
    for path in ["Pen::both", "Brush::both", "Pen::len", "Pen.shade"] {
        assert_eq!(why(&outcome, path), unsure, "{path}");
    }
}

/// **The items are those `bindings-coverage` finds, with the fields and the arms
/// of their types**, each once: a method and a field of one name are two.
#[test]
fn the_items_are_the_coverage_check_s_with_their_parts() {
    let text = "\
macro_rules! told { ($($name:ident)*) => {$( impl $name {
    /// How it looks.
    pub fn style(self) -> $name { self }
} )*} }
pub struct Row { pub color: u8, hidden: u8 }
impl Row { pub fn color(self) -> Row { self } pub const LAST: u8 = 1; fn own(&self) {} }
pub enum Side { Left, Right { by: u8 } }
told! { Row Side }
pub trait Looks { fn look(&self) -> u8; }
pub type Rows = Vec<Row>;
";
    let tree = lib(text);
    let outcome = judge(&tree, "", &[]);
    let kinds = outcome.items.iter();
    let kinds: Vec<(&str, Kind)> = kinds.map(|(path, of)| (path.as_str(), of.0.kind)).collect();
    assert_eq!(
        kinds,
        [
            ("Looks", Kind::Type),
            ("Row", Kind::Type),
            ("Row.color", Kind::Field),
            ("Row::LAST", Kind::Method),
            ("Row::color", Kind::Method),
            ("Row::style", Kind::Method),
            ("Side", Kind::Type),
            ("Side::Left", Kind::Arm),
            ("Side::Right", Kind::Arm),
            ("Side::style", Kind::Method),
        ]
    );
    let found = coverage::facade(&tree);
    assert_eq!(outcome.items.len(), found.items.len() + found.parts.len());
}

/// **An item without an example fails, but in a module on the list; a module on
/// the list that owes nothing fails too**, and so does one that is on it twice.
/// A module is its source file, and a line that begins with `#` is about the
/// list.
#[test]
fn the_list_excuses_the_modules_on_it_and_no_other() {
    let files = tree(&[
        (
            "crates/tinker-pdf/src/lib.rs",
            "mod pens;\npub use pens::Pen;\npub fn drawn() {}\npub fn told() {}\n",
        ),
        (
            "crates/tinker-pdf/src/pens.rs",
            "/// ```\n/// assert_eq!(tinker_pdf::Pen::new().ink(), 0);\n/// ```\n\
             pub struct Pen(u8);\n\
             impl Pen { pub fn new() -> Pen { Pen(0) } pub fn ink(&self) -> u8 { 0 } }\n",
        ),
    ]);
    let owed = "# What is owed.\n\ntinker_pdf\n";
    assert_eq!(judge(&files, owed, &[]).problems, Vec::<String>::new());
    assert_eq!(
        judge(&files, "", &[]).problems,
        [
            "`drawn`, in tinker_pdf, is shown by no example: no example uses it",
            "`told`, in tinker_pdf, is shown by no example: no example uses it",
        ]
    );
    let owed = "tinker_pdf\ntinker_pdf::pens\ntinker_pdf::gone\ntinker_pdf\n";
    assert_eq!(
        judge(&files, owed, &[]).problems,
        [
            "xtask/src/doc_examples_owed.txt: tinker_pdf::pens owes nothing: take its line off",
            "xtask/src/doc_examples_owed.txt: tinker_pdf::gone owes nothing: take its line off",
            "xtask/src/doc_examples_owed.txt has tinker_pdf twice",
        ]
    );
}

/// The list in the repository is what the repository owes.
#[test]
fn this_repository_owes_what_its_list_says() {
    let problems = check(&crate::repo_root()).err().unwrap_or_default();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// A facade with a type of each shape an example may meet.
const SHAPES: &str = "
use std::collections::BTreeMap;
pub struct Document(u8);
impl Document {
    pub fn open(bytes: impl Into<Vec<u8>>) -> Result<Self, OpenError> { todo!() }
    pub fn page(&self, index: u32) -> Option<Page> { todo!() }
    pub fn pages(&self) -> impl Iterator<Item = Page> + '_ { std::iter::empty() }
    pub fn areas(&self) -> BTreeMap<String, Rect> { todo!() }
    pub fn steps(&self) -> Steps { todo!() }
    pub fn draw(&mut self, with: impl FnOnce(&mut Canvas)) {}
    pub fn sum<F>(&self, each: F) -> u32 where F: Fn(&Page, Rect) -> u32 { 0 }
}
pub struct OpenError { pub reason: String }
pub struct Page { pub size: (f64, Rect), pub kids: Vec<Page>, pub kind: Kind, pub look: Option<Rect> }
impl Page {
    pub fn text(&self) -> &str { todo!() }
    pub fn turned(self, by: i32) -> Page { self }
    pub fn len(&self) -> usize { 0 }
}
#[derive(Default)]
pub struct Rect { pub x: f64, pub y: f64 }
impl Rect {
    pub const UNIT: Rect = Rect { x: 1.0, y: 1.0 };
    pub fn wide(&self) -> f64 { 0.0 }
}
pub struct Ink { pub r: u8, pub b: u8 }
pub struct Canvas(u8);
impl Canvas { pub fn line(&mut self, to: Rect) {} }
pub enum Kind { Blank, Drawn { area: Rect, by: String }, Held(Page) }
pub struct Steps(u8);
impl Iterator for Steps { type Item = Rect; fn next(&mut self) -> Option<Rect> { None } }
pub struct Shelf<T> { pub held: T }
impl<T> Shelf<T> { pub fn new(held: T) -> Shelf<T> { todo!() } pub fn into_inner(self) -> T { todo!() } }
pub trait Reads { fn read_all(&self) -> Page; }
impl Reads for Document { fn read_all(&self) -> Page { todo!() } }
pub trait FromText: Sized { fn from_text(text: &str) -> Result<(Self, Rect), OpenError>; }
pub fn open_all(files: &[Vec<u8>]) -> Vec<Document> { todo!() }
pub const MOST: usize = 3;
pub mod marks { pub struct Mark { pub at: f64 } }
";

/// What an example of `code` uses in the lines that are shown.
fn used(code: &str) -> Uses {
    let text = format!("{SHAPES}{}", with(code, "pub fn here() {}\n"));
    let book = read(&lib(&text));
    let [example] = &book.examples[..] else {
        panic!("one example: {code}");
    };
    uses::read(&example.code, &book.names, &book.surface)
}

/// **The reading gives each value its type**, through the answers of the
/// facade's calls, what the standard library does with them, closures, patterns
/// and the example's own functions.
#[test]
fn the_reading_tells_the_type_of_a_value() {
    let begin = "use tinker_pdf::*;\n# let doc = Document::open(vec![])?;\n";
    let page = "Document Document::page Page";
    let mut wrong = Vec::new();
    for (code, uses) in [
        // A chain, a `?` in it, and what a trait of the facade gives.
        ("doc.page(0).ok_or(\"none\")?.text().len();", format!("{page} Page::text")),
        ("doc.read_all().len();", "Document Page Page::len Reads".into()),
        ("let (made, _) = Document::from_text(\"a\")?; made.steps();",
         "Document Document::steps FromText".into()),
        // Bindings: a pattern, a type that is said, `else`, `if let` and what
        // follows it in one condition.
        ("let Page { kids, look: Some(own), .. } = doc.read_all() else { panic!() }; own.wide(); kids[0].len();",
         "Document Page Page.kids Page.look Page::len Reads Rect Rect::wide".into()),
        ("let all: Vec<Page> = Vec::new(); all[0].len();", "Page Page::len".into()),
        ("if let Some(page) = doc.page(0) && let Kind::Held(inner) = page.kind { inner.text(); }",
         format!("{page} Page.kind Page::text Kind Kind::Held")),
        ("while let Some(step) = doc.steps().next() { step.wide(); }",
         "Document Document::steps Rect Rect::wide Steps Steps::next".into()),
        // A match, its guard and an arm with fields.
        ("match doc.read_all().kind { Kind::Drawn { area, .. } if area.x > 1.0 => area.wide(), Kind::Blank | Kind::Held(_) => 0.0, };",
         "Document Kind Kind::Blank Kind::Drawn Kind::Held Page Page.kind Reads Rect Rect.x Rect::wide".into()),
        // Loops and iterators, the facade's own among them.
        ("for page in doc.pages() { page.size.1.wide(); }",
         "Document Document::pages Page Page.size Rect Rect::wide".into()),
        ("for (name, area) in &doc.areas() { name.len(); area.wide(); }",
         "Document Document::areas Rect Rect::wide".into()),
        ("doc.pages().filter(|page| page.kids.is_empty()).map(|page| page.look).flatten().next().unwrap().y;",
         "Document Document::pages Page Page.kids Page.look Rect Rect.y".into()),
        ("let all: Vec<_> = doc.pages().collect(); all.first().map(|page| page.len());",
         "Document Document::pages Page Page::len".into()),
        ("let all: Vec<_> = doc.pages().map(|page| Ok(page)).collect::<Result<_, String>>()?; all[0].len();",
         "Document Document::pages Page Page::len".into()),
        ("doc.pages().enumerate().collect::<Vec<_>>()[0].1.len();",
         "Document Document::pages Page Page::len".into()),
        ("doc.steps().map(|step| step.wide()).sum::<f64>();",
         "Document Document::steps Rect Rect::wide Steps".into()),
        // Closures: as an argument, by a bound of the call's, and by a name.
        ("doc.draw(|canvas| canvas.line(Rect { x: 1.0, y: 2.0 }));",
         "Canvas Canvas::line Document Document::draw Rect Rect.x Rect.y".into()),
        ("doc.sum(|page, area| page.len() as u32 + area.wide() as u32);",
         "Document Document::sum Page Page::len Rect Rect::wide".into()),
        ("let turn = |page: Page| page.turned(90); turn(doc.read_all()).len();",
         "Document Page Page::len Page::turned Reads".into()),
        // A struct with the rest of another, and the short way to name a field.
        ("let y = 1.0; let one = Rect { y, ..Rect::UNIT };", "Rect Rect.y Rect::UNIT".into()),
        ("Rect { x: 0.0, ..Default::default() }.wide();", "Rect Rect.x Rect::wide".into()),
        // Names that begin a literal elsewhere.
        ("let ink = Ink { r: 1, b: 2 }; let Ink { r, b } = ink; ink.r + ink.b + r;", "Ink Ink.b Ink.r".into()),
        // Shared, held and generic values, and a call by its path.
        ("let doc = std::sync::Arc::new(doc); std::sync::Arc::clone(&doc).steps();",
         "Document Document::steps".into()),
        ("Shelf::<Page>::new(doc.read_all()).into_inner().len();",
         "Document Page Page::len Reads Shelf Shelf::into_inner Shelf::new".into()),
        ("Page::len(&doc.read_all());", "Document Page Page::len Reads".into()),
        ("open_all(&[vec![1]])[0].steps();", "Document Document::steps open_all".into()),
        ("doc.pages().map(Page::text);",
         "Document Document::pages Page Page::text".into()),
        // Names that a `use` gives, a constant and a macro's argument.
        ("use tinker_pdf::{self as pdf, marks::{self, Mark as Dot}}; Dot { at: 1.0 }.at; pdf::MOST; marks::Mark { at: 1.0 };",
         "MOST marks::Mark marks::Mark.at".into()),
        ("use tinker_pdf::Kind::*; matches!(doc.read_all().kind, Blank);",
         "Document Kind Kind::Blank Page Page.kind Reads".into()),
        ("assert_eq!(format!(\"{}\", doc.read_all().len()), vec![\"Rect::UNIT\"][0]);",
         "Document Page Page::len Reads".into()),
        // What is no use of a name: a text, a comment, a raw text, a lifetime.
        ("let text = r#\"doc.page(0) \"}\" Rect::UNIT\"#; // doc.steps()\nlet mark = '{'; b\"Page::len\".len();",
         String::new()),
    ] {
        let found = used(&format!("{begin}{code}"));
        let shown = found.items.iter().filter(|(_, is_shown)| **is_shown);
        let shown: Vec<&str> = shown.map(|(path, _)| path.as_str()).collect();
        let mut uses: Vec<&str> = uses.split_whitespace().collect();
        uses.sort_unstable();
        if shown != uses || !found.calls.is_empty() || !found.fields.is_empty() {
            wrong.push(format!("{code}\n  read {found:?}\n  not {uses:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// **An example's own items are read as they stand**: the functions with their
/// parameters and answers, wherever in the block they are, and a trait of the
/// facade's where a type of the example's has it.
#[test]
fn the_reading_follows_the_example_s_own_items() {
    let found = used(
        "use tinker_pdf::{Document, Page, Reads, Rect};
struct Held<'a> { name: &'a str, page: Option<Page> }
impl Reads for Held<'_> {
    fn read_all(&self) -> Page {
        let rect: Rect = made(self.name);
        rect.wide();
        todo!()
    }
}
# fn main() -> Result<(), tinker_pdf::OpenError> {
let opened = opens(b\"a\").steps();
assert!(opened.count() == 0);
# Ok(())
# }
fn opens(bytes: &[u8]) -> Document { Document::open(bytes).unwrap_or_else(|error| panic!(\"{}\", error.reason)) }
fn made(name: &str) -> Rect { Rect::UNIT }",
    );
    let items: Vec<(&str, bool)> = found
        .items
        .iter()
        .map(|(path, is_shown)| (path.as_str(), *is_shown))
        .collect();
    assert_eq!(
        items,
        [
            ("Document", true),
            ("Document::open", true),
            ("Document::steps", true),
            ("OpenError", true),
            ("OpenError.reason", true),
            ("Page", true),
            ("Reads", true),
            ("Rect", true),
            ("Rect::UNIT", true),
            ("Rect::wide", true),
            ("Steps", true),
        ]
    );
    assert!(found.asserts);
    // What it is and holds is the example's own.
    assert_eq!(found.fields.keys().collect::<Vec<_>>(), ["name"]);
}

/// **Code the reading does not follow is passed over**, and what stands after it
/// read.
#[test]
fn the_reading_ends_whatever_it_is_given() {
    for code in [
        "",
        "}",
        ")(",
        "let",
        "let = ;",
        "match {",
        "if let Some(",
        "|a, |b",
        "Rect {",
        "a..=",
        "'a: loop { break 'a }",
        "<Page as Reads>::read_all",
        "macro_rules! m { ($a:tt) => { $a } }",
        "fn",
        "impl",
        "# [",
        "r#\"",
        "x.",
        "x.0.1.",
        "1.0.max(2.)",
        "async move { x.await? }",
        "unsafe {",
        "#![allow(unused)]",
    ] {
        let _ = used(code);
        let after = used(&format!("{{ {code} }}\nlet unit = tinker_pdf::Rect::UNIT;"));
        // A bracket left open takes the rest with it.
        let is_closed = !matches!(
            code,
            "}" | ")(" | "match {" | "Rect {" | "unsafe {" | "r#\""
        );
        let is_closed = is_closed && !code.ends_with(['(', '[']);
        if is_closed && !code.starts_with('#') {
            assert_eq!(
                after.items.get("Rect::UNIT"),
                Some(&true),
                "{code}: {after:?}"
            );
        }
    }
}

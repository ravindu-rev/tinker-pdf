//! A tagged document as semantic HTML (`docs/features/writing.md`, "Accessible
//! HTML"; roadmap row FO-15b.1).
//!
//! What is written is held to the structure tree by two readers that know nothing of
//! how it was written: the HTML is parsed as a browser parses it, and the tree is
//! walked with the text of its pages, each into the same list of what a reader is told.
//! Then each type, each attribute and each place where a document's own words go into
//! the markup is held to what it is to be.
//!
//! **Validate-on-save: not applicable.** The documents that are made here are spelled
//! byte by byte, and no save of any is written.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use tinker_pdf::structure::{StructElement, StructKid, StructureTree};
use tinker_pdf::{
    AccessibleHtml, AccessibleHtmlError, AccessibleHtmlOptions, AccessibleHtmlWarning, Bitmap,
    Document, PixelFormat, PixelRegion, RenderOptions,
};
use tinker_pdf_xml::html::{self, Element, Namespace, NodeData};
use tinker_pdf_xml::Limits;

// ---- what a reader is told -----------------------------------------------------------

/// One thing that a reader of a document is told, in the order it is.
#[derive(Clone, Debug, PartialEq)]
enum Told {
    /// Characters, white space and hyphens aside.
    Text(String),
    Heading(u32),
    List,
    Item,
    Label,
    Table,
    Row,
    Cell {
        header: bool,
        columns: u32,
        rows: u32,
        scope: Option<&'static str>,
        /// How many cells it says head it.
        headers: usize,
    },
    /// A figure, and what it is said to show.
    Picture(Option<String>),
    Formula,
    /// The end of the last of those that hold others.
    End,
}

#[derive(Default)]
struct Teller(Vec<Told>);

impl Teller {
    fn text(&mut self, text: &str) {
        // A word that a line's end cuts at its hyphen is one again in the HTML.
        let is_told = |c: &char| !(c.is_whitespace() || matches!(c, '-' | '\u{2010}' | '\u{AD}'));
        let text: String = text.chars().filter(is_told).collect();
        if text.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(Told::Text(last)) => last.push_str(&text),
            _ => self.0.push(Told::Text(text)),
        }
    }

    fn round(&mut self, what: Told, inside: impl FnOnce(&mut Teller)) {
        self.0.push(what);
        inside(self);
        self.0.push(Told::End);
    }
}

/// The HTML of `document`, which a browser's parser finds nothing wrong with, and it
/// parsed.
fn written(
    document: &Document,
    options: &AccessibleHtmlOptions,
) -> (AccessibleHtml, html::Document) {
    let html = document.accessible_html(options).expect("it is tagged");
    let read = html::parse(&html.markup, &Limits::DEFAULT);
    assert_eq!(read.stopped(), None);
    assert_eq!(read.errors(), 0, "{}", html.markup);
    (html, read)
}

/// What the parsed HTML `read` tells.
fn told_by_html(read: &html::Document) -> Vec<Told> {
    fn number(element: &Element, name: &str) -> u32 {
        let stated = element
            .attribute(name)
            .map(|own| own.parse().expect("a number"));
        stated.unwrap_or(1)
    }
    fn kids(read: &html::Document, at: usize, out: &mut Teller) {
        for kid in &read.nodes()[at].children {
            node(read, *kid, out);
        }
    }
    fn node(read: &html::Document, at: usize, out: &mut Teller) {
        let element = match &read.nodes()[at].data {
            NodeData::Text(text) => return out.text(text),
            NodeData::Element(element) => element,
            _ => return,
        };
        let (name, role) = (element.name.as_str(), element.attribute("role"));
        let level = element
            .attribute("aria-level")
            .map(|own| own.parse().expect("a level"));
        let class = element.attribute("class").unwrap_or_default();
        let mut round = |what: Told| out.round(what, |out| kids(read, at, out));
        match (name, role) {
            ("head", _) | (_, Some("doc-pagebreak")) => {}
            ("math", _) => out.0.push(Told::Formula),
            ("img", _) => {
                let alt = element.attribute("alt").map(str::to_owned);
                out.0.push(Told::Picture(alt));
            }
            (_, Some("img")) => {
                let alt = element.attribute("aria-label").map(str::to_owned);
                out.0.push(Told::Picture(alt));
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", _) => {
                let own = name.trim_start_matches('h').parse().expect("a level");
                round(Told::Heading(level.unwrap_or(own)));
            }
            (_, Some("heading")) => round(Told::Heading(level.expect("a level"))),
            ("ul" | "ol" | "dl", _) => round(Told::List),
            ("li", _) => round(Told::Item),
            ("div", _) if parent(read, at) == Some("dl") => round(Told::Item),
            ("dt", _) => round(Told::Label),
            ("span" | "div", _) if class == "Lbl" && parent(read, at) == Some("li") => {
                round(Told::Label);
            }
            ("table", _) => {
                // A caption that stands after the rows is drawn there.
                let own = &read.nodes()[at].children;
                let is_after = |kid: &&usize| {
                    let element = read.nodes()[**kid].element();
                    element.is_some_and(|own| own.attribute("class") == Some("after"))
                };
                out.round(Told::Table, |out| {
                    own.iter()
                        .filter(|kid| !is_after(kid))
                        .for_each(|kid| node(read, *kid, out));
                    own.iter()
                        .filter(is_after)
                        .for_each(|kid| node(read, *kid, out));
                });
            }
            ("tr", _) => round(Told::Row),
            ("td" | "th", _) => round(Told::Cell {
                header: name == "th",
                columns: number(element, "colspan"),
                rows: number(element, "rowspan"),
                scope: element.attribute("scope").map(|scope| match scope {
                    "row" => "row",
                    "col" => "col",
                    other => panic!("no scope: {other}"),
                }),
                headers: element
                    .attribute("headers")
                    .map_or(0, |own| own.split(' ').count()),
            }),
            _ => kids(read, at, out),
        }
    }
    let mut out = Teller::default();
    kids(read, read.root(), &mut out);
    out.0
}

fn parent(read: &html::Document, at: usize) -> Option<&str> {
    let parent = read.nodes()[at].parent?;
    read.nodes()[parent].element().map(|own| own.name.as_str())
}

/// What the structure tree of `document` tells, with the text of its pages.
fn told_by_the_tree(document: &Document) -> Vec<Told> {
    struct Walk<'t> {
        tree: &'t StructureTree,
        /// The characters of each sequence, by its page, its stream and its number.
        drawn: BTreeMap<(u32, u64, u32), String>,
        out: Teller,
    }
    impl Walk<'_> {
        fn kids(&mut self, kids: &[StructKid], sects: u32, round: &str) {
            for kid in kids {
                match kid {
                    StructKid::Element(own) => self.element(own, sects, round),
                    StructKid::Content {
                        page, mcid, stream, ..
                    } => {
                        let stream =
                            stream.map_or(0, |own| u64::from(own.num) << 16 | u64::from(own.gen));
                        let page = page.unwrap_or_default();
                        // The text of a sequence is told once.
                        let text = self.drawn.remove(&(page, stream, *mcid));
                        self.out.text(&text.unwrap_or_default());
                    }
                    StructKid::Object(_) => {}
                }
            }
        }

        fn element(&mut self, element: &StructElement, sects: u32, round: &str) {
            let kind = element.standard_type.as_str();
            let inner = sects + u32::from(kind == "Sect");
            let is_math = |own: &&StructElement| own.raw_type == "math";
            let what = match kind {
                "Artifact" | "Private" => return,
                "H" => Some(Told::Heading((sects + 1).min(6))),
                "L" | "TOC" => Some(Told::List),
                "LI" | "TOCI" => Some(Told::Item),
                "Lbl" if matches!(round, "LI" | "TOCI") => Some(Told::Label),
                "Table" => Some(Told::Table),
                "TR" => Some(Told::Row),
                "TH" | "TD" => {
                    let own = element.table.clone().unwrap_or_default();
                    let is_header = kind == "TH";
                    let known = |id: &&Vec<u8>| self.tree.element_by_id(id).is_some();
                    Some(Told::Cell {
                        header: is_header,
                        columns: own.col_span.unwrap_or(1),
                        rows: own.row_span.unwrap_or(1),
                        scope: own
                            .scope
                            .filter(|_| is_header)
                            .and_then(|scope| match scope {
                                tinker_pdf::TableScope::Row => Some("row"),
                                tinker_pdf::TableScope::Column => Some("col"),
                                tinker_pdf::TableScope::Both => None,
                            }),
                        headers: own.headers.iter().filter(known).count(),
                    })
                }
                "Figure" => {
                    let alt = element.alt.clone().or_else(|| element.actual_text.clone());
                    let is_told = alt.is_some();
                    self.out.0.push(Told::Picture(alt));
                    if is_told {
                        // Its letters are in the picture, but for its caption's.
                        for kid in &element.kids {
                            if let StructKid::Element(own) = kid {
                                if own.standard_type == "Caption" {
                                    self.element(own, inner, kind);
                                }
                            }
                        }
                        return;
                    }
                    None
                }
                "Formula" => {
                    let kids = element.kids.iter().filter_map(|kid| match kid {
                        StructKid::Element(own) => Some(&**own),
                        _ => None,
                    });
                    if kids.into_iter().any(|own| is_math(&own)) {
                        return self.out.0.push(Told::Formula);
                    }
                    None
                }
                other => {
                    let level = other.strip_prefix('H').and_then(|level| level.parse().ok());
                    level.map(Told::Heading)
                }
            };
            let is_round = what.is_some();
            self.out.0.extend(what);
            match &element.actual_text {
                Some(text) => self.out.text(text),
                None => self.kids(&element.kids, inner, kind),
            }
            if is_round {
                self.out.0.push(Told::End);
            }
        }
    }
    let tree = document.structure().expect("it is tagged");
    let mut drawn: BTreeMap<(u32, u64, u32), String> = BTreeMap::new();
    for page in (0..document.page_count()).filter_map(|page| document.page(page)) {
        let text = page.text();
        let lines = text.blocks().iter().flat_map(|block| &block.lines);
        for c in lines.flat_map(|line| &line.chars) {
            if let Some(mcid) = c.mcid {
                let own = drawn.entry((page.index(), c.stream, mcid)).or_default();
                own.push_str(&c.text);
            }
        }
    }
    let mut walk = Walk {
        tree: &tree,
        drawn,
        out: Teller::default(),
    };
    walk.kids(&tree.kids, 0, "");
    walk.out.0
}

/// The documents the repository commits, but for those that need a password.
fn committed() -> Vec<(String, Document)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    for directory in [
        "testdata",
        "crates/tinker-pdf/tests/epub",
        "crates/tinker-pdf/tests/xps",
    ] {
        let entries = std::fs::read_dir(root.join(directory)).expect("a committed directory");
        let mut paths: Vec<_> = entries
            .map(|entry| entry.expect("an entry").path())
            .collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a name");
            let document = std::fs::read(&path)
                .ok()
                .and_then(|bytes| Document::open(bytes).ok());
            out.extend(document.map(|document| (name.to_owned(), document)));
        }
    }
    out
}

/// The exit of FO-15b.1: every tagged document that the repository commits is read back
/// from its HTML as its structure tree has it, the same texts in the same order under
/// the same headings, in the same lists and in the same cells of the same tables.
#[cfg(feature = "epub")]
#[test]
fn every_committed_tagged_document_reads_back_as_its_structure_tree() {
    let (mut tagged, mut headings, mut items, mut cells) = (0, 0, 0, 0);
    for (name, document) in committed() {
        if document.structure().is_none() {
            let answer = document.accessible_html(&AccessibleHtmlOptions::default());
            assert_eq!(answer, Err(AccessibleHtmlError::NotTagged), "{name}");
            continue;
        }
        let (_, read) = written(&document, &AccessibleHtmlOptions::default());
        let (html, tree) = (told_by_html(&read), told_by_the_tree(&document));
        for (at, (html, tree)) in html.iter().zip(&tree).enumerate() {
            assert_eq!(html, tree, "{name}, the {at}th thing told");
        }
        assert_eq!(html.len(), tree.len(), "{name}");
        let count = |is: fn(&Told) -> bool| tree.iter().filter(|told| is(told)).count();
        tagged += 1;
        headings += count(|told| matches!(told, Told::Heading(_)));
        items += count(|told| matches!(told, Told::Item));
        cells += count(|told| matches!(told, Told::Cell { .. }));
    }
    assert!(
        tagged > 5 && headings > 20 && items > 20 && cells > 20,
        "{tagged} documents"
    );
}

// ---- documents made for a test -------------------------------------------------------

/// The references of what every made document has: its first page, its namespace of
/// MathML, and the first object that a test adds.
const PAGE: &str = "10 0 R";
const MATHML: &str = "4 0 R";
const FREE: u32 = 50;

/// A document spelled out: pages with their contents, a structure tree, and what a test
/// adds to them.
struct Made {
    pages: Vec<String>,
    tree: String,
    /// Further entries of the catalog, the structure tree root, the first page, the
    /// resources and the trailer.
    catalog: String,
    root: String,
    page: String,
    resources: String,
    trailer: String,
    objects: Vec<Vec<u8>>,
}

/// A document of one page that draws `content`, with the elements `tree`.
fn made(content: &str, tree: &str) -> Made {
    Made {
        pages: vec![content.to_owned()],
        tree: tree.to_owned(),
        catalog: String::new(),
        root: String::new(),
        page: String::new(),
        resources: String::new(),
        trailer: String::new(),
        objects: Vec::new(),
    }
}

impl Made {
    /// Adds an object, and gives the reference to it.
    fn object(&mut self, object: impl Into<Vec<u8>>) -> String {
        self.objects.push(object.into());
        format!("{} 0 R", FREE as usize + self.objects.len() - 1)
    }

    fn open(&self) -> Document {
        let Made {
            tree,
            catalog,
            root,
            page,
            resources,
            trailer,
            ..
        } = self;
        let count = self.pages.len();
        let kids: String = (0..count)
            .map(|at| format!("{} 0 R ", 10 + 2 * at))
            .collect();
        let mut objects: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        let mut add = |number: usize, object: String| {
            objects.insert(
                u32::try_from(number).expect("a number"),
                object.into_bytes(),
            );
        };
        add(1, format!("<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 3 0 R /MarkInfo << /Marked true >> {catalog} >>"));
        add(
            2,
            format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>"),
        );
        add(
            3,
            format!("<< /Type /StructTreeRoot /K [{tree}] /Namespaces [{MATHML}] {root} >>"),
        );
        add(
            4,
            "<< /Type /Namespace /NS (http://www.w3.org/1998/Math/MathML) >>".to_owned(),
        );
        add(
            5,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_owned(),
        );
        for (at, content) in self.pages.iter().enumerate() {
            let page = if at == 0 { page.as_str() } else { "" };
            add(
                10 + 2 * at,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents {} 0 R \
                 /Resources << /Font << /F 5 0 R >> {resources} >> {page} >>",
                    11 + 2 * at
                ),
            );
            add(
                11 + 2 * at,
                format!(
                    "<< /Length {} >>\nstream\n{content}\nendstream",
                    content.len()
                ),
            );
        }
        for (number, object) in (FREE..).zip(&self.objects) {
            objects.insert(number, object.clone());
        }
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut table = String::new();
        for (number, object) in &objects {
            let _ = write!(table, "{number} 1\n{:010} 00000 n \n", out.len());
            out.extend(format!("{number} 0 obj\n").into_bytes());
            out.extend(object);
            out.extend(b"\nendobj\n");
        }
        let size = objects.keys().next_back().expect("an object") + 1;
        let start = out.len();
        out.extend(format!(
            "xref\n0 1\n0000000000 65535 f \n{table}trailer\n<< /Size {size} /Root 1 0 R {trailer} >>\nstartxref\n{start}\n%%EOF\n"
        ).into_bytes());
        let document = Document::open(out).expect("it opens");
        assert_eq!(document.first_repair(), Ok(None), "it is spelled right");
        document
    }
}

/// The words `lines`, each on a line of its own and the sequence of its number.
fn lines(lines: &[&str]) -> String {
    let line = |(at, text): (usize, &&str)| {
        let up = 180 - 14 * at;
        format!("/P << /MCID {at} >> BDC BT /F 10 Tf 20 {up} Td ({text}) Tj ET EMC\n")
    };
    lines.iter().enumerate().map(line).collect()
}

/// An element of the type `kind`, on the first page.
fn element(kind: &str, kids: &str, entries: &str) -> String {
    format!("<< /Type /StructElem /S /{kind} /Pg {PAGE} /K [{kids}] {entries} >>")
}

/// The options most tests here have: no page is marked, which stands in what they read.
fn bare() -> AccessibleHtmlOptions {
    let mut options = AccessibleHtmlOptions::default();
    options.page_marks = false;
    options
}

/// The body of the HTML that `document` is written as, without its line ends.
fn body(document: &Document) -> String {
    let (html, _) = written(document, &bare());
    body_of(&html)
}

fn body_of(html: &AccessibleHtml) -> String {
    let (_, body) = html.markup.split_once("<body>\n").expect("a body");
    let (body, rest) = body.split_once("</body>").expect("its end");
    assert_eq!(rest, "\n</html>\n");
    body.replace(">\n", ">")
}

/// What `tree` is written as, over a page of the lines `drawn`.
fn body_with(drawn: &[&str], tree: &str) -> String {
    body(&made(&lines(drawn), tree).open())
}

#[test]
fn a_document_with_no_structure_tree_is_told_so() {
    let mut document = made(&lines(&["a"]), "");
    let document = {
        document.tree = element("P", "0", "");
        document.open()
    };
    assert!(document.accessible_html(&bare()).is_ok());
    let plain =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/simple-text.pdf"));
    let plain = Document::open(plain.expect("a document")).expect("it opens");
    let answer = plain.accessible_html(&AccessibleHtmlOptions::default());
    assert_eq!(answer, Err(AccessibleHtmlError::NotTagged));
    let said = AccessibleHtmlError::NotTagged.to_string();
    assert_eq!(said, "the document has no structure tree");
}

/// Each standard structure type (14.8.4, and ISO 32000-2's) is the element of HTML that
/// says what it does, or one that has its name where HTML has none.
#[test]
fn each_standard_structure_type_is_the_element_that_says_it() {
    let block = |kind: &str, open: &str, close: &str| {
        let tree = element(kind, &element("P", "0", ""), "");
        assert_eq!(
            body_with(&["a"], &tree),
            format!("{open}<p>a</p>{close}"),
            "{kind}"
        );
    };
    for (kind, open, close) in [
        ("Document", "<div>", "</div>"),
        ("DocumentFragment", "<div>", "</div>"),
        ("Part", "<div>", "</div>"),
        ("Art", "<article>", "</article>"),
        ("Sect", "<section>", "</section>"),
        ("Div", "<div>", "</div>"),
        ("Aside", "<aside>", "</aside>"),
        ("BlockQuote", "<blockquote>", "</blockquote>"),
        ("Index", "<section role=\"doc-index\">", "</section>"),
        ("Caption", "<div class=\"Caption\">", "</div>"),
        ("NonStruct", "", ""),
        ("Note", "<div class=\"Note\" role=\"note\">", "</div>"),
        (
            "FENote",
            "<div class=\"FENote\" role=\"doc-footnote\">",
            "</div>",
        ),
        ("Sidebar", "<div class=\"Sidebar\">", "</div>"),
    ] {
        block(kind, open, close);
    }
    let text = |kind: &str, open: &str, close: &str| {
        let tree = element(kind, "0", "");
        assert_eq!(
            body_with(&["a"], &tree),
            format!("{open}a{close}"),
            "{kind}"
        );
    };
    for (kind, open, close) in [
        ("P", "<p>", "</p>"),
        ("H", "<h1>", "</h1>"),
        ("H1", "<h1>", "</h1>"),
        ("H3", "<h3>", "</h3>"),
        ("H6", "<h6>", "</h6>"),
        ("H7", "<h6 aria-level=\"7\">", "</h6>"),
        ("Title", "<p class=\"Title\">", "</p>"),
        ("Note", "<div class=\"Note\" role=\"note\">", "</div>"),
        ("Sidebar", "<div class=\"Sidebar\">", "</div>"),
        // What groups texts holds each of its own.
        ("Sect", "<section><div>", "</div></section>"),
        // A part of a line that stands in no text is one by itself.
        ("Span", "<div><span>", "</span></div>"),
    ] {
        text(kind, open, close);
    }
    let within = |kind: &str, open: &str, close: &str| {
        let tree = element("P", &format!("0 {} 2", element(kind, "1", "")), "");
        let expected = format!("<p>a {open}b{close} c</p>");
        assert_eq!(body_with(&["a", "b", "c"], &tree), expected, "{kind}");
    };
    for (kind, open, close) in [
        ("Span", "<span>", "</span>"),
        ("Quote", "<q>", "</q>"),
        ("Code", "<code>", "</code>"),
        ("Em", "<em>", "</em>"),
        ("Strong", "<strong>", "</strong>"),
        ("Sub", "<span class=\"Sub\">", "</span>"),
        ("Reference", "<span class=\"Reference\">", "</span>"),
        ("BibEntry", "<span class=\"BibEntry\">", "</span>"),
        ("Note", "<span class=\"Note\" role=\"note\">", "</span>"),
        (
            "FENote",
            "<span class=\"FENote\" role=\"doc-footnote\">",
            "</span>",
        ),
        ("Lbl", "<span class=\"Lbl\">", "</span>"),
        ("Annot", "<span class=\"Annot\">", "</span>"),
        ("Form", "<span class=\"Form\">", "</span>"),
        ("Link", "<span class=\"Link\">", "</span>"),
        ("Warichu", "<span class=\"Warichu\">", "</span>"),
        ("NonStruct", "", ""),
        ("Mark", "<span class=\"Mark\">", "</span>"),
    ] {
        within(kind, open, close);
    }
    // A type that the role map maps is the one it is mapped to.
    let mut mapped = made(&lines(&["a"]), &element("Chapter", "0", ""));
    mapped.root = "/RoleMap << /Chapter /Kapitel /Kapitel /H2 >>".to_owned();
    assert_eq!(body(&mapped.open()), "<h2>a</h2>");
    // A heading is of as many divisions as are round it.
    let inner = element("Sect", &element("H", "1", ""), "");
    let tree = element("Sect", &format!("{} {inner}", element("H", "0", "")), "");
    let expected = "<section><h2>a</h2><section><h3>b</h3></section></section>";
    assert_eq!(body_with(&["a", "b"], &tree), expected);
    // Ruby has its base as its text.
    let ruby = [("RB", "x"), ("RP", "["), ("RT", "y"), ("RP", "]")];
    let drawn = ruby
        .iter()
        .enumerate()
        .map(|(at, (kind, text))| format!("/{kind} << /MCID {at} >> BDC ({text}) Tj EMC "));
    let drawn: String = drawn.collect();
    let kids = ruby.iter().enumerate();
    let kids: String = kids
        .map(|(at, (kind, _))| element(kind, &at.to_string(), ""))
        .collect();
    let tree = element("P", &element("Ruby", &kids, ""), "");
    let document = made(&format!("BT /F 10 Tf 20 180 Td {drawn}ET"), &tree).open();
    let expected = "<p><ruby>x<rp>[</rp><rt>y</rt><rp>]</rp></ruby></p>";
    assert_eq!(body(&document), expected);
}

/// What the document marks as none of its own, and what its producer keeps to itself, is
/// left out; what an element is said to say is said in the place of all it holds.
#[test]
fn what_is_replaced_or_left_out_is_not_told() {
    let kids = [
        element("P", "0", ""),
        element("Artifact", &element("P", "1", ""), ""),
        element("Private", "2", ""),
        element(
            "P",
            &format!("3 {}", element("Span", "4", "")),
            "/ActualText (Said)",
        ),
        element("Div", &element("P", "5", ""), "/ActualText (All)"),
    ];
    let html = body_with(&["a", "b", "c", "d", "e", "f"], &kids.concat());
    assert_eq!(html, "<p>a</p><p>Said</p><div>All</div>");
}

/// An element that holds blocks is written as one that may: a paragraph in HTML ends
/// where a list begins, and a heading where another does.
#[test]
fn an_element_that_holds_blocks_is_one_that_may() {
    let list = element("L", &element("LI", "1", ""), "");
    let p = |kids: &str| element("P", kids, "");
    for (tree, expected) in [
        (
            p(&format!("0 {list} 2")),
            "<div role=\"paragraph\"><div>a</div><ul><li>b</li></ul><div>c</div></div>",
        ),
        (
            element("H2", &format!("{} {}", p("0"), p("1")), ""),
            "<div role=\"heading\" aria-level=\"2\"><p>a</p><p>b</p></div>",
        ),
        (
            p(&format!("0 {}", element("Span", &p("1"), ""))),
            "<div role=\"paragraph\"><div>a</div><div class=\"Span\"><p>b</p></div></div>",
        ),
        (
            element("Quote", &p("0"), ""),
            "<blockquote><p>a</p></blockquote>",
        ),
        (
            element("LBody", &format!("0 {}", element("Em", &list, "")), ""),
            "<div class=\"LBody\"><div>a</div><div class=\"Em\"><ul><li>b</li></ul></div></div>",
        ),
        // A text that groups nothing is one, on however many lines it is drawn.
        (
            element("LBody", "0 1", ""),
            "<div class=\"LBody\">a b</div>",
        ),
        // What stands in no element of its own is as many as there are blocks of lines.
        (
            element("Sect", &format!("0 {} 2", element("Span", "1", "")), ""),
            "<section><div>a <span>b</span> c</div></section>",
        ),
    ] {
        assert_eq!(body_with(&["a", "b", "c"], &tree), expected);
    }
}

/// A list has its items, each with its label and its body, and its caption for a name;
/// a list in it is of the item it is in, or of the one before it; and what groups items
/// is none. A list whose items are labelled is drawn with no marks of a reader's own.
#[test]
fn a_list_has_its_items_and_their_labels() {
    let li = |label: &str, body: &str| {
        let kids = format!(
            "{} {}",
            element("Lbl", label, ""),
            element("LBody", body, "")
        );
        element("LI", &kids, "")
    };
    let numbered = "/A << /O /List /ListNumbering /Decimal >>";
    let inner = element("L", &element("LI", "4", ""), "");
    let kids = [
        element("Caption", "0", ""),
        li("1", "2"),
        li("3", &inner),
        element("Div", &li("5", "6"), ""),
        inner.replace("[4]", "[7]"),
    ];
    let document = made(
        &lines(&["All", "1.", "one", "2.", "in it", "3.", "three", "after"]),
        &element("L", &kids.concat(), numbered),
    );
    assert_eq!(
        body(&document.open()),
        "<div class=\"Caption\" id=\"caption-1\">All</div>\
         <ol class=\"labelled\" role=\"list\" aria-labelledby=\"caption-1\">\
         <li><span class=\"Lbl\">1.</span><div class=\"LBody\">one</div></li>\
         <li><span class=\"Lbl\">2.</span><div class=\"LBody\"><ul><li>in it</li></ul></div></li>\
         <li><span class=\"Lbl\">3.</span><div class=\"LBody\">three</div>\
         <ul><li>after</li></ul></li></ol>"
    );

    // One that labels none is numbered as it says, by a reader of the HTML.
    for (numbering, opening) in [
        ("/None", "<ul>"),
        ("/Disc", "<ul>"),
        ("/Unordered", "<ul>"),
        ("/Ordered", "<ol>"),
        ("/Decimal", "<ol>"),
        ("/UpperRoman", "<ol type=\"I\">"),
        ("/LowerRoman", "<ol type=\"i\">"),
        ("/UpperAlpha", "<ol type=\"A\">"),
        ("/LowerAlpha", "<ol type=\"a\">"),
    ] {
        let entries = format!("/A << /O /List /ListNumbering {numbering} >>");
        let html = body_with(&["a"], &element("L", &element("LI", "0", ""), &entries));
        assert!(html.starts_with(&format!("{opening}<li>a</li>")), "{html}");
    }
    let start = "/A [<< /O /List /ListNumbering /Decimal >> << /O /HTML-4.01 /start 3 >>]";
    let kids = [
        element("LI", "0", ""),
        element("LI", "1", "/A << /O /HTML-4.01 /value 9 >>"),
    ];
    let html = body_with(&["a", "b"], &element("L", &kids.concat(), start));
    assert_eq!(
        html,
        "<ol start=\"3\"><li>a</li><li value=\"9\">b</li></ol>"
    );

    // Of one of terms, each has what describes it.
    let described = "/A << /O /List /ListNumbering /Description >>";
    let html = body_with(
        &["word", "its meaning"],
        &element("L", &li("0", "1"), described),
    );
    assert_eq!(
        html,
        "<dl><div><dt>word</dt><dd>its meaning</dd></div></dl>"
    );

    // What is no item is one, and what is in none stands before the list or in the last.
    let kids = format!("0 {} 1 {}", element("LI", "2", ""), element("P", "3", ""));
    let html = body_with(&["before", "in", "item", "text"], &element("L", &kids, ""));
    assert_eq!(
        html,
        "<div>before</div><ul><li>item<div>in</div></li><li><p>text</p></li></ul>"
    );

    // A table of contents is one, in others that it holds too.
    let entry = |kids: &str| element("TOCI", kids, "");
    let inner = element("TOC", &entry("1"), "");
    let html = body_with(
        &["a", "b"],
        &element("TOC", &format!("{} {inner}", entry("0")), ""),
    );
    assert_eq!(
        html,
        "<nav role=\"doc-toc\"><ul class=\"TOC\"><li>a<ul class=\"TOC\"><li>b</li></ul></li></ul></nav>"
    );
}

/// A table has its rows in their groups and its cells with what they span, head and are
/// headed by (14.8.5.7); a row, a group and a cell that the document leaves out are there
/// all the same, for HTML wants them.
#[test]
fn a_table_has_its_header_cells_and_what_they_head() {
    let row = |cells: &str| element("TR", cells, "");
    let cell = |kind: &str, kids: &str, table: &str, entries: &str| {
        element(kind, kids, &format!("/A << /O /Table {table} >> {entries}"))
    };
    let kids = [
        element("Caption", "0", ""),
        element(
            "THead",
            &row(&[
                cell("TH", "1", "/Scope /Column /Short (N)", "/ID (n)"),
                cell("TH", "2", "/Scope /Column /ColSpan 2", "/ID (v)"),
            ]
            .concat()),
            "",
        ),
        element(
            "TBody",
            &row(&[
                cell("TH", "3", "/Scope /Row /RowSpan 2", "/ID (r)"),
                cell("TD", "4", "/Headers [(v) (r) (none)]", ""),
                cell("TD", "5", "/Headers [(v)]", ""),
            ]
            .concat()),
            "",
        ),
    ];
    let table = element(
        "Table",
        &kids.concat(),
        "/A << /O /Table /Summary (What it is for) >>",
    );
    let html = body_with(&["Of all", "Name", "Values", "x", "1", "2"], &table);
    assert_eq!(
        html,
        "<table title=\"What it is for\"><caption>Of all</caption>\
         <thead><tr><th abbr=\"N\" scope=\"col\">Name</th>\
         <th scope=\"col\" colspan=\"2\" id=\"cell-5\">Values</th></tr></thead>\
         <tbody><tr><th scope=\"row\" rowspan=\"2\" id=\"cell-8\">x</th>\
         <td headers=\"cell-5 cell-8\">1</td><td headers=\"cell-5\">2</td></tr></tbody></table>"
    );

    // Rows in no group, cells in no row, a caption behind them, one that heads its row and
    // its column, what groups rows and is none, and what is in no cell.
    let kids = [
        cell("TH", "0", "/Scope /Both", ""),
        element("TD", "1", ""),
        element("P", "2", ""),
        element("Div", &row(&element("TD", "3", "")), ""),
        element("Caption", "4", ""),
    ];
    let html = body_with(
        &["a", "b", "c", "d", "e"],
        &element("Table", &kids.concat(), ""),
    );
    assert_eq!(
        html,
        "<table><caption class=\"after\">e</caption><tbody><tr><th>a</th><td>b</td></tr>\
         <tr><td>d</td></tr></tbody></table><p>c</p>"
    );

    // A cell may hold blocks, a table among them, and the most that HTML reads is what a
    // span comes to.
    let inner = element("Table", &row(&element("TD", "1", "")), "");
    let kids = format!("{} {inner}", element("P", "0", ""));
    let html = body_with(
        &["a", "b"],
        &element("Table", &row(&cell("TD", &kids, "/ColSpan 70000", "")), ""),
    );
    assert_eq!(
        html,
        "<table><tbody><tr><td colspan=\"1000\"><p>a</p><table><tbody><tr><td>b</td></tr></tbody>\
         </table></td></tr></tbody></table>"
    );
}

/// The layout attributes (14.8.5.4) are CSS, stated by the element or by a class of it,
/// and handed down as the standard has them.
#[test]
fn the_layout_attributes_are_the_style() {
    let styled = |kind: &str, layout: &str, kids: &str| {
        element(kind, kids, &format!("/A << /O /Layout {layout} >>"))
    };
    let p = |layout: &str| body_with(&["a"], &styled("P", layout, "0"));
    let span = |layout: &str| {
        let html = body_with(&["a"], &element("P", &styled("Span", layout, "0"), ""));
        html.replace("<p>", "").replace("</p>", "")
    };
    let style = |tag: &str, css: &str| format!("<{tag} style=\"{css}\">a</{tag}>");
    for (layout, css) in [
        ("/BackgroundColor [1 0 0.5]", "background-color:#ff0080"),
        ("/Color [0 0.2 1]", "color:#0033ff"),
        (
            "/SpaceBefore 12 /SpaceAfter 6.5",
            "margin-block-start:12pt;margin-block-end:6.5pt",
        ),
        (
            "/StartIndent 36 /EndIndent -4",
            "margin-inline-start:36pt;margin-inline-end:-4pt",
        ),
        ("/TextIndent -18", "text-indent:-18pt"),
        ("/TextAlign /Justify", "text-align:justify"),
        ("/TextAlign /End", "text-align:end"),
        ("/LineHeight 14.4", "line-height:14.4pt"),
        ("/LineHeight /Normal", "line-height:normal"),
        ("/Padding 3", "padding:3pt"),
        (
            "/Padding [1 2 3 4]",
            "padding-block-start:1pt;padding-block-end:2pt;padding-inline-start:3pt;\
             padding-inline-end:4pt",
        ),
        ("/BorderStyle /Solid", "border-style:solid"),
        (
            "/BorderStyle /Dotted /BorderThickness 0.5 /BorderColor [0 0 0]",
            "border-style:dotted;border-width:0.5pt;border-color:#000000",
        ),
        (
            "/BorderStyle [/Solid null /Double /None] /BorderThickness [1 1 0 2]",
            "border-block-start-style:solid;border-block-end-style:none;\
             border-inline-start-style:none;border-inline-end-style:none;\
             border-block-start-width:1pt;border-block-end-width:1pt;\
             border-inline-start-width:0pt;border-inline-end-width:2pt",
        ),
        ("/Placement /End", "float:inline-end"),
        (
            "/ColumnCount 2 /ColumnGap [9 9]",
            "column-count:2;column-gap:9pt",
        ),
        ("/GlyphOrientationVertical 90", "text-orientation:sideways"),
        ("/WritingMode /TbRl", "writing-mode:vertical-rl"),
    ] {
        assert_eq!(p(layout), style("p", css), "{layout}");
    }
    for (layout, css) in [
        ("/BaselineShift 4", "vertical-align:4pt"),
        ("/TextPosition /Sup", "vertical-align:super"),
        ("/Placement /Block", "display:block"),
        (
            "/TextDecorationType /Underline /TextDecorationColor [1 0 0] /TextDecorationThickness 2",
            "text-decoration-line:underline;text-decoration-color:#ff0000;\
             text-decoration-thickness:2pt",
        ),
        ("/RubyAlign /Distribute /RubyPosition /After", "ruby-align:space-around;ruby-position:under"),
        // What is of blocks alone says nothing here.
        ("/SpaceBefore 12 /StartIndent 3 /TextAlign /End /Color [0 0 0]", "color:#000000"),
    ] {
        assert_eq!(span(layout), style("span", css), "{layout}");
    }
    // What an attribute cannot be, and what no attribute is.
    for layout in [
        "/Color [1 0]",
        "/Color (red)",
        "/TextAlign /Middle",
        "/TextAlign (center)",
        "/SpaceBefore /Auto",
        "/Placement /Inline",
        "/WritingMode /LrTb",
        "/ColumnCount 1",
        "/BorderStyle [/Solid]",
        "/Bogus 1",
    ] {
        assert_eq!(p(layout), "<p>a</p>", "{layout}");
    }

    // An indent is from the area that the text is laid out in, and not from the element
    // round it; in a cell there is another.
    let inner = styled("P", "/StartIndent 54", "0");
    let html = body_with(
        &["a", "b"],
        &styled(
            "Sect",
            "/StartIndent 36",
            &format!("{inner} {}", element("P", "1", "")),
        ),
    );
    assert_eq!(
        html,
        "<section style=\"margin-inline-start:36pt\"><p style=\"margin-inline-start:18pt\">a</p>\
         <p>b</p></section>"
    );
    // How cells are set is said of the table that they are in, and a border's colour of
    // whatever is round it.
    let cells = [
        styled("TD", "/Width 90 /Height 20 /BlockAlign /After", "0"),
        styled(
            "TH",
            "/BorderStyle /Double /TextAlign /Start /Padding 1",
            "1",
        ),
    ];
    let table = styled(
        "Table",
        "/TBorderStyle /Solid /TPadding 2 /BlockAlign /Middle /InlineAlign /Center \
         /BorderColor [0 1 0] /Width 180",
        &element("TR", &cells.concat(), ""),
    );
    let html = body_with(&["a", "b"], &table);
    assert_eq!(
        html,
        "<table style=\"width:180pt\"><tbody><tr>\
         <td style=\"border-style:solid;border-color:#00ff00;padding:2pt;text-align:center;\
         vertical-align:bottom;width:90pt;height:20pt\">a</td>\
         <th style=\"border-style:double;border-color:#00ff00;padding:1pt;text-align:start;\
         vertical-align:middle\">b</th></tr></tbody></table>"
    );

    // A class states what an element does not, and CSS itself what is said last; a page's
    // unit may be another than a point.
    let mut classed = made(
        &lines(&["a"]),
        &element(
            "P",
            "0",
            "/C [/Quiet 0 /Wide] /A [<< /O /Layout /Color [0 0 0] >> 0]",
        ),
    );
    let wide = classed.object("<< /O /Layout /StartIndent 10 >>");
    classed.root = format!(
        "/ClassMap << /Quiet [<< /O /Layout /Color [1 1 1] /TextAlign /Center >> \
         << /O /CSS-2.00 /color (rgb(1, 2, 3)) /font-size /small /letter-spacing 2 >>] /Wide {wide} >>"
    );
    classed.page = "/UserUnit 2".to_owned();
    assert_eq!(
        body(&classed.open()),
        "<p style=\"color:#000000;margin-inline-start:20pt;text-align:center;\
         color:rgb(1, 2, 3);font-size:small;letter-spacing:2\">a</p>"
    );
    let mut options = bare();
    options.styles = false;
    let (html, _) = written(&classed.open(), &options);
    assert_eq!(body_of(&html), "<p>a</p>");
}

// ---- what a document says in words ---------------------------------------------------

/// Every element of the parsed HTML `read`, with its attributes.
fn elements(read: &html::Document) -> Vec<&Element> {
    read.nodes()
        .iter()
        .filter_map(html::Node::element)
        .collect()
}

/// A document's own words are words wherever they are written, and never markup: what
/// is parsed again has the elements, the attributes and the addresses that are ours, and
/// the words as they were.
#[test]
fn a_documents_text_is_never_markup() {
    const EVIL: &str = "\"'><script>alert(1)</script></style><img src=x onerror=alert(2)>&lt;";
    let evil = EVIL.replace('(', "\\(").replace(')', "\\)");
    let name = "#22#3E#3Cscript#3Ealert#281#29#3C#2Fscript#3E#20onclick=x";
    let action = |uri: &str| format!("/A << /S /URI /URI ({uri}) >>");
    let annotation = |entries: &str| format!("<< /Type /Annot /Rect [10 10 90 20] {entries} >>");
    let mut hostile = made(&lines(&[&evil, "field", "link", "cell"]), "");
    let link = hostile.object(annotation(&format!(
        "/Subtype /Link /Contents ({evil}) {}",
        action(&format!("https://example.org/{evil}"))
    )));
    let widget = hostile.object(annotation(&format!(
        "/Subtype /Widget /FT /Tx /T (f) /TU ({evil}) /V ({evil})"
    )));
    let note = hostile.object(annotation(&format!("/Subtype /Text /Contents ({evil})")));
    let info = hostile.object(format!("<< /Title ({evil}) >>"));
    let says = format!("/Alt ({evil}) /E ({evil}) /Lang ({evil})");
    let table = format!("/A << /O /Table /Short ({evil}) /Headers [({evil})] >> /ID ({evil})");
    let css = format!(
        "/A [<< /O /CSS-2.00 /color ({evil}) /background-color (url\\(x\\)) /position (fixed) \
         /{name} (red) /font-family (x;}}</style>) /width (expression\\(1\\)) >> \
         << /O /Layout /TextAlign ({evil}) >> << /O /PrintField /Role /tv /Desc ({evil}) >>]"
    );
    let row = element("TR", &element("TH", "3", &table), "");
    let kids = [
        element("P", "0", &says),
        element(name, "", &format!("/ActualText ({evil})")),
        element("Link", &format!("2 << /Type /OBJR /Obj {link} >>"), ""),
        element("Annot", &format!("<< /Type /OBJR /Obj {note} >>"), ""),
        element("Form", &format!("<< /Type /OBJR /Obj {widget} >>"), ""),
        element("Form", "1", &css),
        element("Figure", "", &format!("/Alt ({evil})")),
        element(
            "Table",
            &row,
            &format!("/A << /O /Table /Summary ({evil}) >>"),
        ),
    ];
    hostile.tree = kids.concat();
    hostile.page = format!("/Annots [{link} {widget} {note}]");
    hostile.catalog = format!(
        "/Lang ({evil}) /AcroForm << /Fields [{widget}] >> \
         /PageLabels << /Nums [0 << /P ({evil}) >>] >>"
    );
    hostile.trailer = format!("/Info {info}");
    let (html, read) = written(&hostile.open(), &AccessibleHtmlOptions::default());
    let known = [
        "html", "head", "meta", "title", "style", "body", "p", "div", "span", "a", "figure",
        "table", "tbody", "tr", "th",
    ];
    let mut words = 0;
    for element in elements(&read) {
        assert_eq!(element.namespace, Namespace::Html);
        assert!(
            known.contains(&element.name.as_str()),
            "<{}> in {}",
            element.name,
            html.markup
        );
        for attribute in &element.attributes {
            let name = attribute.name.as_str();
            assert!(
                !name.starts_with("on") && name != "src",
                "{name} in {}",
                html.markup
            );
            words += usize::from(attribute.value.contains(EVIL));
            if name == "style" {
                assert_eq!(attribute.value, "", "{}", html.markup);
            }
            if name == "href" {
                assert!(attribute.value.starts_with("https://example.org/"));
            }
        }
    }
    let texts = read.nodes().iter().filter_map(|node| match &node.data {
        NodeData::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let texts = texts.filter(|text| text.contains(EVIL)).count();
    // The title, the page's own words, what the unknown element says, what is noted, what
    // the field holds and what the figure shows.
    assert_eq!(texts, 6, "{}", html.markup);
    assert_eq!(words, 11, "attributes in {}", html.markup);
}

/// A link goes to what a reader follows: an address that names a place, one that is from
/// here, a page of the document, or another file. One that would be run goes nowhere, by
/// name, however it is spelled; one that is round nothing says where it goes in words;
/// and of links in links the outer one is a link.
#[test]
fn a_link_goes_where_a_reader_may() {
    let page = |entries: &str, tree: &dyn Fn(&str) -> String| {
        let mut document = made(&lines(&["a", "b"]), "");
        document.pages.push(lines(&["second"]));
        let annotation = document.object(format!(
            "<< /Type /Annot /Subtype /Link /Rect [0 170 200 200] {entries} >>"
        ));
        document.tree = tree(&format!("<< /Type /OBJR /Obj {annotation} >>"));
        document.page = format!("/Annots [{annotation}]");
        document.open()
    };
    let uri = |uri: &str| format!("/A << /S /URI /URI ({uri}) >>");
    let whole = |held: &str| element("P", &element("Link", &format!("0 {held}"), ""), "");
    for (address, written) in [
        (
            "https://example.org/a?b=1&c=2#d",
            "https://example.org/a?b=1&amp;c=2#d",
        ),
        ("HTTP://EXAMPLE.ORG", "HTTP://EXAMPLE.ORG"),
        ("mailto:someone@example.org", "mailto:someone@example.org"),
        ("tel:+1", "tel:+1"),
        ("ftp://example.org/", "ftp://example.org/"),
        ("chapter2.html", "chapter2.html"),
        ("//example.org/x", "//example.org/x"),
        ("?q=a:b", "?q=a:b"),
    ] {
        let html = body(&page(&uri(address), &whole));
        assert_eq!(html, format!("<p><a href=\"{written}\">a</a></p>"));
    }
    for address in [
        "javascript:alert\\(1\\)",
        "JavaScript:alert\\(1\\)",
        "\\001javascript:alert\\(1\\)",
        "java\\011script:alert\\(1\\)",
        "data:text/html,x",
        "vbscript:x",
        "file:///etc/passwd",
    ] {
        let (html, _) = written(&page(&uri(address), &whole), &bare());
        assert_eq!(
            body_of(&html),
            "<p><span class=\"Link\">a</span></p>",
            "{address}"
        );
        let named = html.warnings.iter().filter_map(|warning| match warning {
            AccessibleHtmlWarning::AddressLeftOut { address } => Some(address.as_str()),
            _ => None,
        });
        let named: Vec<&str> = named.collect();
        assert!(
            matches!(named[..], [named] if named.contains(':')),
            "{named:?}"
        );
    }
    let to_page = "/Dest [12 0 R /Fit]";
    let (html, read) = written(&page(to_page, &whole), &bare());
    // Nothing of the second page is written, and its beginning is there to go to.
    assert_eq!(
        body_of(&html),
        "<p><a href=\"#page-2\">a</a></p>\
         <span id=\"page-2\" role=\"doc-pagebreak\" aria-label=\"2\"></span>"
    );
    assert!(elements(&read)
        .iter()
        .any(|own| own.attribute("id") == Some("page-2")));
    let remote = "/A << /S /GoToR /F (other.pdf) /D [2 /Fit] >>";
    assert_eq!(
        body(&page(remote, &whole)),
        "<p><a href=\"other.pdf#page=3\">a</a></p>"
    );
    let remote = "/A << /S /GoToR /F (other.pdf) /D (Here) >>";
    assert_eq!(
        body(&page(remote, &whole)),
        "<p><a href=\"other.pdf#nameddest=Here\">a</a></p>"
    );

    let address = uri("x.html");
    let inner = |held: &str| {
        let inner = element("Link", &format!("1 {held}"), "");
        element("P", &element("Link", &format!("0 {held} {inner}"), ""), "")
    };
    let html = body(&page(&address, &inner));
    assert_eq!(
        html,
        "<p><a href=\"x.html\">a <span class=\"Link\">b</span></a></p>"
    );
    // A link that holds blocks is round them.
    let blocks = |held: &str| element("Link", &format!("{} {held}", element("P", "0", "")), "");
    assert_eq!(
        body(&page(&address, &blocks)),
        "<a href=\"x.html\"><p>a</p></a>"
    );
    // One of which nothing is drawn says what its annotation, or the element, does.
    let empty = |held: &str| element("P", &format!("0 {}", element("Link", held, "")), "");
    let said = format!("{address} /Contents (The next one)");
    let html = body(&page(&said, &empty));
    assert_eq!(
        html,
        "<p><a href=\"x.html\">a</a> <a href=\"x.html\">The next one</a></p>"
    );

    let html = body(&page(&said, &whole));
    assert_eq!(
        html,
        "<p><a href=\"x.html\" title=\"The next one\">a</a></p>"
    );

    // A link that no element holds is of what the page draws where it can be followed.
    let unheld = |_: &str| element("P", "0 1", "");
    let (html, _) = written(&page(&address, &unheld), &bare());
    assert_eq!(body_of(&html), "<p><a href=\"x.html\">a</a> b</p>");
    assert_eq!(
        html.warnings,
        [AccessibleHtmlWarning::UntaggedPage { page: 1 }]
    );
    let elsewhere = |_: &str| element("P", "1", "");
    let (html, _) = written(&page(&address, &elsewhere), &bare());
    assert_eq!(body_of(&html), "<p>b</p>");
    assert_eq!(
        html.warnings,
        [
            AccessibleHtmlWarning::Unclaimed {
                page: 0,
                characters: 1,
                images: 0
            },
            AccessibleHtmlWarning::UntaggedPage { page: 1 },
            AccessibleHtmlWarning::LinkHoldsNothing { page: 0, index: 0 },
        ]
    );
    let (html, _) = written(&page("/A << /S /Named /N /Print >>", &whole), &bare());
    assert_eq!(body_of(&html), "<p><span class=\"Link\">a</span></p>");
    assert!(html
        .warnings
        .contains(&AccessibleHtmlWarning::LinkGoesNowhere { page: 0, index: 0 }));
}

/// The language of an element, of a sequence in one and of the document (14.9.2), what is
/// said of an element (14.9.3 to 14.9.5), and the direction that a text is read in, which
/// its letters say where nothing else does.
#[test]
fn a_text_says_its_language_its_direction_and_what_it_is_short_for() {
    let content = "/P << /MCID 0 >> BDC BT /F 10 Tf 20 180 Td (one ) Tj \
                   /Span << /Lang (de) >> BDC (zwei ) Tj EMC (three) Tj ET EMC \
                   /P << /MCID 1 /E (Portable Document Format) >> BDC BT /F 10 Tf 20 160 Td (PDF) Tj ET EMC \
                   /P << /MCID 2 >> BDC BT /F 10 Tf 20 140 Td (quatre) Tj ET EMC";
    let kids = [
        element("P", "0", ""),
        element(
            "P",
            &format!("1 {}", element("Span", "2", "/Lang (fr) /E (4)")),
            "/Alt (Of it)",
        ),
    ];
    let mut document = made(content, &kids.concat());
    document.catalog = "/Lang (en-GB)".to_owned();
    let (html, _) = written(&document.open(), &bare());
    assert_eq!(
        body_of(&html),
        "<p>one <span lang=\"de\">zwei</span> three</p>\
         <p title=\"Of it\"><abbr title=\"Portable Document Format\">PDF</abbr> \
         <abbr title=\"4\" lang=\"fr\">quatre</abbr></p>"
    );
    assert!(html.markup.contains("<html lang=\"en-GB\">"));

    // SHALOM in a document of Latin letters, and a word of those in one of Hebrew.
    let shalom = "/ActualText <FEFF05E905DC05D505DD>";
    let kids = [
        element("P", "0", ""),
        element("P", "1", shalom),
        element("Sect", "2", ""),
        element(
            "P",
            "3",
            &format!("{shalom} /A << /O /Layout /WritingMode /RlTb >>"),
        ),
    ];
    let html = body_with(&["the word", "x", "y", "z"], &kids.concat());
    assert_eq!(
        html,
        "<p>the word</p><p dir=\"auto\">\u{5E9}\u{5DC}\u{5D5}\u{5DD}</p><section><div>y</div></section>\
         <p dir=\"rtl\">\u{5E9}\u{5DC}\u{5D5}\u{5DD}</p>"
    );
    let kids = [
        element("P", "0", shalom),
        element("P", "1", ""),
        element("Sect", "2", ""),
    ];
    let (html, _) = written(
        &made(&lines(&["x", "y", "z"]), &kids.concat()).open(),
        &bare(),
    );
    assert!(html.markup.contains("<html dir=\"rtl\">"));
    assert_eq!(
        body_of(&html),
        "<p>\u{5E9}\u{5DC}\u{5D5}\u{5DD}</p><p dir=\"auto\">y</p>\
         <section><div dir=\"auto\">z</div></section>"
    );
}

/// A program on lines of its own keeps them, for a line's end there is one; in a text it
/// is where that was broken. And a word that a line's end cuts at a hyphen is one.
#[test]
fn a_programs_lines_are_its_own() {
    let code = element("Code", "0 1", "");
    assert_eq!(
        body_with(&["let a = 1;", "a + 1"], &code),
        "<div><code>let a = 1;\na + 1</code></div>"
    );
    assert_eq!(
        body_with(&["let a = 1;", "a + 1"], &element("P", &code, "")),
        "<p><code>let a = 1;\na + 1</code></p>"
    );
    let html = body_with(
        &["let a = 1;", "a + 1", "is it"],
        &element("P", &format!("{code} 2"), ""),
    );
    assert_eq!(html, "<p><code>let a = 1; a + 1</code> is it</p>");
    let html = body_with(
        &["exam-", "ple, done"],
        &element("P", &format!("0 {}", element("Em", "1", "")), ""),
    );
    assert_eq!(html, "<p>exam<em>ple, done</em></p>");
}

/// The beginning of each page is marked where the first of what it draws is, a page that
/// nothing is written of before the next that is, each by what the document calls it.
#[test]
fn each_page_is_marked_where_it_begins() {
    let mut document = made(&lines(&["one", "two"]), "");
    document.pages.push(String::new());
    document.pages.push(lines(&["three"]));
    document.pages.push(String::new());
    let on_third = "<< /Type /MCR /Pg 14 0 R /MCID 0 >>";
    document.tree = [
        element("P", "0", ""),
        element("P", &format!("1 {on_third}"), ""),
    ]
    .concat();
    document.catalog = "/PageLabels << /Nums [0 << /S /r >> 2 << /S /D /P (A-) >>] >>".to_owned();
    let document = document.open();
    let (html, _) = written(&document, &AccessibleHtmlOptions::default());
    let mark = |page: u32, label: &str| {
        format!("<span id=\"page-{page}\" role=\"doc-pagebreak\" aria-label=\"{label}\"></span>")
    };
    let [first, second, third, last] =
        [mark(1, "i"), mark(2, "ii"), mark(3, "A-1"), mark(4, "A-2")];
    assert_eq!(
        body_of(&html),
        format!("<p>{first}one</p><p>two {second}{third}three</p>{last}")
    );
    assert_eq!(body(&document), "<p>one</p><p>two three</p>");
}

// ---- figures -------------------------------------------------------------------------

/// The body of the HTML that `document` is written as at 72 pixels an inch, each picture
/// as a star; its warnings; and the pictures, in their order.
fn pictured(document: &Document) -> (String, Vec<AccessibleHtmlWarning>, Vec<Bitmap>) {
    let mut options = bare();
    options.figure_dpi = 72.0;
    let (html, read) = written(document, &options);
    let mut body = body_of(&html);
    let mut pictures = Vec::new();
    let sources = elements(&read)
        .into_iter()
        .filter_map(|own| own.attribute("src"));
    for source in sources {
        let coded = source
            .strip_prefix("data:image/png;base64,")
            .expect("a picture");
        let bytes = tinker_pdf::standalone::base64_decode(coded.as_bytes()).expect("base64");
        pictures.push(Bitmap::from_png(&bytes).expect("a PNG"));
        body = body.replacen(source, "*", 1);
    }
    (body, html.warnings, pictures)
}

/// The part of the first page of `document` that is `sides` large at `corner` from its top
/// left, at 72 pixels an inch.
fn part(document: &Document, corner: (u32, u32), sides: (u32, u32), annotations: bool) -> Bitmap {
    let options = RenderOptions {
        format: PixelFormat::Rgb8,
        region: Some(PixelRegion::new(corner.0, corner.1, sides.0, sides.1)),
        annotations,
        ..RenderOptions::default()
    };
    document.page(0).expect("a page").render(&options)
}

fn is_the_part(picture: &Bitmap, part: &Bitmap) {
    assert_eq!((picture.width, picture.height), (part.width, part.height));
    assert!(picture.data == part.data, "it is another picture");
    assert!(part.data.iter().any(|sample| *sample != 255), "it draws");
}

/// A square of 40 by 30 in red, a bar and some letters on it, and two texts above.
const DRAWN: &str = "/Figure << /MCID 0 >> BDC 1 0 0 rg 50 60 40 30 re f EMC \
                     /Figure << /MCID 1 >> BDC 0 0 1 rg 55 64 20 4 re f \
                     0 g BT /F 10 Tf 55 70 Td (in it) Tj ET EMC \
                     /P << /MCID 2 >> BDC BT /F 10 Tf 20 180 Td (text) Tj ET EMC \
                     /P << /MCID 3 >> BDC BT /F 10 Tf 60 180 Td (more) Tj ET EMC ";

/// A figure is the part of its page that it is drawn on, whatever draws it, or that it
/// says it is on; at the size it has there, with what it is said to show.
#[test]
fn a_figure_is_the_part_of_its_page_that_it_is_on() {
    // By what it claims, lines and letters.
    let document = made(DRAWN, &element("Figure", "0 1", "/Alt (A square)")).open();
    let (html, warnings, pictures) = pictured(&document);
    assert_eq!(
        html,
        "<figure><img alt=\"A square\" width=\"53\" height=\"40\" src=\"*\"></figure>"
    );
    assert_eq!(
        warnings,
        [AccessibleHtmlWarning::Unclaimed {
            page: 0,
            characters: 8,
            images: 0
        }]
    );
    let square = part(&document, (50, 110), (40, 30), false);
    is_the_part(&pictures[0], &square);

    // By the box it states, which is as large on a page that is turned, and twice that on
    // one whose unit is two points.
    let boxed = "/Alt (All) /A << /O /Layout /BBox [90 90 50 60] >>";
    for (entries, corner, sides, size) in [
        ("", (50, 110), (40, 30), "width=\"53\" height=\"40\""),
        (
            "/Rotate 90",
            (60, 50),
            (30, 40),
            "width=\"40\" height=\"53\"",
        ),
        (
            "/UserUnit 2",
            (100, 220),
            (80, 60),
            "width=\"107\" height=\"80\"",
        ),
    ] {
        let mut document = made(DRAWN, &element("Figure", "0", boxed));
        document.page = entries.to_owned();
        let document = document.open();
        let (html, _, pictures) = pictured(&document);
        assert_eq!(
            html,
            format!("<figure><img alt=\"All\" {size} src=\"*\"></figure>")
        );
        is_the_part(&pictures[0], &part(&document, corner, sides, false));
    }
    // One that states a box of nothing, or one that is on no page, is where it is drawn.
    for stated in ["[0 0 0 0]", "[900 900 990 990]"] {
        let entries = format!("/Alt (All) /A << /O /Layout /BBox {stated} >>");
        let document = made(DRAWN, &element("Figure", "0", &entries)).open();
        is_the_part(
            &pictured(&document).2[0],
            &part(&document, (50, 110), (40, 30), false),
        );
    }

    // By an image, a form or an annotation that it holds whole (14.7.4.3).
    let square = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
                  /BitsPerComponent 8 /Length 3 >>\nstream\nabc\nendstream";
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Length 21 >>\nstream\n\
                0 0 1 rg 0 0 1 1 re f\nendstream";
    let holds = |object: &str| {
        element(
            "Figure",
            &format!("<< /Type /OBJR /Obj {object} >>"),
            "/Alt (It)",
        )
    };
    for drawn in [square, form] {
        let mut document = made("q 40 0 0 30 50 60 cm /X Do Q", "");
        let object = document.object(drawn);
        document.resources = format!("/XObject << /X {object} >>");
        document.tree = holds(&object);
        let document = document.open();
        let (html, _, pictures) = pictured(&document);
        assert!(html.contains("width=\"53\" height=\"40\""), "{html}");
        is_the_part(&pictures[0], &part(&document, (50, 110), (40, 30), false));
    }
    let mut document = made("", "");
    let look = document.object(form);
    let stamp = document.object(format!(
        "<< /Type /Annot /Subtype /Stamp /Rect [50 60 90 90] /AP << /N {look} >> >>"
    ));
    document.page = format!("/Annots [{stamp}]");
    document.tree = holds(&stamp);
    let document = document.open();
    is_the_part(
        &pictured(&document).2[0],
        &part(&document, (50, 110), (40, 30), true),
    );
}

/// What a figure holds besides is in its picture, and is told beside it where nothing says
/// what that shows; its caption, and an element that is a text of its own, always are. One
/// that says nothing of itself and holds figures is a group of them; one in a text is a
/// part of a line; and what is an image and no figure is one all the same.
#[test]
fn a_figure_is_told_in_words_and_in_its_place() {
    let size = "width=\"53\" height=\"40\" src=\"*\"";
    let told = |tree: &str| pictured(&made(DRAWN, tree).open());
    let caption = element("Caption", "2", "");
    let held = format!("0 1 {caption} {}", element("P", "3", ""));
    let (html, warnings, _) = told(&element("Figure", &held, "/Alt (A square) /Lang (en)"));
    assert_eq!(
        html,
        format!(
            "<figure lang=\"en\"><img alt=\"A square\" {size}><figcaption>text</figcaption>\
             <p>more</p></figure>"
        )
    );
    assert_eq!(warnings, []);
    let (html, warnings, _) = told(&element("Figure", &held, ""));
    assert_eq!(
        html,
        format!(
            "<figure><img {size}><div>in it</div><figcaption>text</figcaption><p>more</p></figure>"
        )
    );
    assert_eq!(warnings, [AccessibleHtmlWarning::Undescribed { page: 0 }]);
    // What is an exact word for it (14.9.4) is what it is said to show.
    let (html, _, _) = told(&element("Figure", "0 1", "/ActualText (Red)"));
    assert_eq!(html, format!("<figure><img alt=\"Red\" {size}></figure>"));

    let one = element("Figure", "0", "/Alt (One)");
    let other = element("Figure", "1", "/Alt (Other)");
    let (html, warnings, pictures) =
        told(&element("Figure", &format!("{one} {other} {caption}"), ""));
    let (first, rest) = html.split_once("</figure>").expect("two of them");
    assert_eq!(first, format!("<figure><figure><img alt=\"One\" {size}>"));
    assert!(rest.starts_with("<figure><img alt=\"Other\" "), "{rest}");
    assert!(
        rest.ends_with("</figure><figcaption>text</figcaption></figure>"),
        "{rest}"
    );
    assert_eq!((pictures.len(), warnings.len()), (2, 1));

    for (layout, style) in [
        ("", ""),
        (
            "/A << /O /Layout /Placement /Block >>",
            " style=\"display:block\"",
        ),
        (
            "/A << /O /Layout /Placement /Start >>",
            " style=\"float:inline-start\"",
        ),
    ] {
        let figure = element("Figure", "0", &format!("/Alt (One) {layout}"));
        let (html, _, _) = told(&element("P", &format!("2 {figure} 3"), ""));
        let size = size.replace(" src", &format!("{style} src"));
        assert_eq!(html, format!("<p>text <img alt=\"One\" {size}> more</p>"));
    }
    // In a text that it cannot stand in, for its caption is a block, it is one.
    let figure = element("Figure", &format!("0 {caption}"), "/Alt (One)");
    let (html, _, _) = told(&element("P", &format!("{figure} 3"), ""));
    assert_eq!(
        html,
        format!(
            "<div role=\"paragraph\"><figure><img alt=\"One\" {size}><figcaption>text</figcaption>\
             </figure><div>more</div></div>"
        )
    );

    // One that is drawn nowhere is told in words, and one that says none is not told.
    let (html, warnings, _) = told(&element("Figure", "", "/Alt (Lost)"));
    assert_eq!(
        html,
        "<figure><span role=\"img\" aria-label=\"Lost\">Lost</span></figure>"
    );
    assert_eq!(
        warnings[1],
        AccessibleHtmlWarning::FigureUnplaced { page: Some(0) }
    );

    let mut document = made(
        "/P << /MCID 0 /Alt (A dot) >> BDC BT /F 10 Tf 20 180 Td (a ) Tj ET \
         q 40 0 0 30 50 60 cm /X Do Q EMC",
        &element("P", "0", ""),
    );
    let image = document.object(
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Length 3 >>\nstream\nabc\nendstream",
    );
    document.resources = format!("/XObject << /X {image} >>");
    let (html, warnings, _) = pictured(&document.open());
    assert_eq!(html, format!("<p><img alt=\"A dot\" {size}> a</p>"));
    assert_eq!(warnings, []);
}

/// What the pictures come to is held to what is asked for, and a figure past that is told
/// in words: at the default resolution or any other, which is held to its own bounds.
#[test]
fn the_pictures_of_a_document_have_a_budget() {
    let figures = [
        element("Figure", "0", "/Alt (One)"),
        element("Figure", "1", "/A << /O /Layout /BBox [0 0 200 200] >>"),
    ];
    let document = made(DRAWN, &figures.concat()).open();
    let html = |dpi: f64, most: usize| {
        let mut options = bare();
        (options.figure_dpi, options.max_picture_bytes) = (dpi, most);
        written(&document, &options).0
    };
    let sides = |html: &AccessibleHtml| {
        let read = html::parse(&html.markup, &Limits::DEFAULT);
        let sources = elements(&read)
            .into_iter()
            .filter_map(|own| own.attribute("src"));
        let sides = sources.map(|source| {
            let coded = source
                .strip_prefix("data:image/png;base64,")
                .expect("a picture");
            let bytes = tinker_pdf::standalone::base64_decode(coded.as_bytes()).expect("base64");
            let picture = Bitmap::from_png(&bytes).expect("a PNG");
            (picture.width, picture.height)
        });
        sides.collect::<Vec<_>>()
    };
    for (dpi, expected) in [
        (150.0, [(84, 63), (417, 417)]),
        (f64::NAN, [(84, 63), (417, 417)]),
        (1.0, [(20, 15), (100, 100)]),
        (9_000.0, [(334, 251), (1667, 1667)]),
    ] {
        let html = html(dpi, usize::MAX);
        assert_eq!(sides(&html), expected, "{dpi}");
    }
    // One of them, for the other's pixels are more than there is room for; and none.
    let one = html(72.0, 6_000);
    assert_eq!(sides(&one), [(40, 30)]);
    let left_out = |count: usize| AccessibleHtmlWarning::PicturesLeftOut { count };
    assert!(one.warnings.contains(&left_out(1)), "{:?}", one.warnings);
    let none = html(72.0, 0);
    assert!(none.warnings.contains(&left_out(2)), "{:?}", none.warnings);
    assert!(none
        .markup
        .contains("<span role=\"img\" aria-label=\"One\">One</span>"));
}

/// A picture that a PNG makes no smaller, as a photograph is, is a JPEG, and as large.
#[cfg(feature = "images")]
#[test]
fn a_photograph_is_a_jpeg() {
    let mut document = made("q 64 0 0 64 20 20 cm /X Do Q", "");
    // Noise, by the shortest generator there is of it.
    let mut state = 1u32;
    let mut noise = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        format!("{:02x}", state & 0xFF)
    };
    let samples: String = (0..64 * 64 * 3).map(|_| noise()).collect();
    let image = document.object(format!(
        "<< /Type /XObject /Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{samples}>\nendstream",
        samples.len() + 1
    ));
    document.resources = format!("/XObject << /X {image} >>");
    let held = format!("<< /Type /OBJR /Obj {image} >>");
    document.tree = element("Figure", &held, "/Alt (Noise)");
    let mut options = bare();
    options.figure_dpi = 72.0;
    let (_, read) = written(&document.open(), &options);
    let sources: Vec<&str> = elements(&read)
        .into_iter()
        .filter_map(|own| own.attribute("src"))
        .collect();
    let [source] = sources[..] else {
        panic!("one picture: {}", sources.len());
    };
    let coded = source
        .strip_prefix("data:image/jpeg;base64,")
        .expect("a JPEG");
    let bytes = tinker_pdf::standalone::base64_decode(coded.as_bytes()).expect("base64");
    let picture = Document::open(bytes).expect("it is one");
    let page = picture
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert_eq!((page.width, page.height), (64, 64));
}

// ---- forms, annotations and formulas ---------------------------------------------------

/// A field is told as one, with what it is called and what is in it: by its widget, and in
/// a form that is printed by its element's attributes (14.8.5.6), which its text is then.
#[test]
fn a_field_is_told_with_its_name_and_its_state() {
    let field = |entries: &str| {
        let mut document = made(&lines(&["Name"]), "");
        let widget = document.object(format!(
            "<< /Type /Annot /Subtype /Widget /Rect [50 170 90 190] {entries} >>"
        ));
        document.page = format!("/Annots [{widget}]");
        document.catalog = format!("/AcroForm << /Fields [{widget}] >>");
        let form = element("Form", &format!("<< /Type /OBJR /Obj {widget} >>"), "");
        document.tree = element("P", &format!("0 {form}"), "");
        body(&document.open())
    };
    for (entries, open, shown) in [
        (
            "/FT /Tx /T (n) /TU (Your name) /V (Ann)",
            "role=\"textbox\" aria-label=\"Your name\" aria-readonly=\"true\"",
            "Ann",
        ),
        (
            "/FT /Tx /T (n) /Ff 4096 /V (Ann\\nBee)",
            "role=\"textbox\" aria-label=\"n\" aria-multiline=\"true\" aria-readonly=\"true\"",
            "Ann\nBee",
        ),
        (
            "/FT /Tx /T (n) /Ff 8192 /V (secret)",
            "role=\"textbox\" aria-label=\"n\" aria-readonly=\"true\"",
            "",
        ),
        (
            "/FT /Ch /T (n) /Ff 131072 /Opt [[(a) (Ay)] [(b) (Bee)]] /V (b)",
            "role=\"textbox\" aria-label=\"n\" aria-readonly=\"true\"",
            "Bee",
        ),
        (
            "/FT /Ch /T (n) /Ff 2097152 /Opt [(One) (Two) (Three)] /V [(One) (Three)]",
            "role=\"textbox\" aria-label=\"n\" aria-readonly=\"true\"",
            "One, Three",
        ),
        (
            "/FT /Btn /T (n) /AS /Yes /V /Yes",
            "role=\"checkbox\" aria-label=\"n\" aria-checked=\"true\" aria-disabled=\"true\"",
            "\u{2611}",
        ),
        (
            "/FT /Btn /T (n) /AS /Off",
            "role=\"checkbox\" aria-label=\"n\" aria-checked=\"false\" aria-disabled=\"true\"",
            "\u{2610}",
        ),
        (
            "/FT /Btn /T (n) /Ff 32768 /AS /Yes",
            "role=\"radio\" aria-label=\"n\" aria-checked=\"true\" aria-disabled=\"true\"",
            "\u{25C9}",
        ),
        (
            "/FT /Btn /T (n) /Ff 65536 /MK << /CA (Send) >>",
            "role=\"button\" aria-label=\"n\" aria-disabled=\"true\"",
            "Send",
        ),
        (
            "/FT /Sig /T (n)",
            "role=\"textbox\" aria-label=\"n\" aria-readonly=\"true\"",
            "",
        ),
    ] {
        let space = if shown.is_empty() { "" } else { " " };
        let html = field(entries);
        let expected = format!("<p>Name{space}<span class=\"Form\" {open}>{shown}</span></p>");
        assert_eq!(html, expected, "{entries}");
    }
    let printed = |entries: &str| {
        let form = element("Form", "0", &format!("/A << /O /PrintField {entries} >>"));
        body_with(&["Ann"], &element("P", &form, ""))
    };
    for (entries, open) in [
        (
            "/Role /tv /Desc (Name)",
            "role=\"textbox\" aria-label=\"Name\" aria-readonly=\"true\"",
        ),
        (
            "/Role /cb /checked /on",
            "role=\"checkbox\" aria-checked=\"true\" aria-disabled=\"true\"",
        ),
        (
            "/Role /rb",
            "role=\"radio\" aria-checked=\"false\" aria-disabled=\"true\"",
        ),
        (
            "/Role /cb /Checked /neutral",
            "role=\"checkbox\" aria-checked=\"mixed\" aria-disabled=\"true\"",
        ),
        ("/Role /pb", "role=\"button\" aria-disabled=\"true\""),
        ("/Role /lb", "role=\"listbox\" aria-readonly=\"true\""),
    ] {
        let expected = format!("<p><span class=\"Form\" {open}>Ann</span></p>");
        assert_eq!(printed(entries), expected, "{entries}");
    }
}

/// An annotation that an element holds says what it says in words: beside what it is on,
/// or as the text of one that nothing is drawn of; and one that is hidden says nothing.
#[test]
fn an_annotation_is_told_in_its_own_words() {
    let noted = |entries: &str, kids: &str| {
        let mut document = made(&lines(&["marked"]), "");
        let note = document.object(format!(
            "<< /Type /Annot /Subtype /Highlight /Rect [20 170 90 190] {entries} >>"
        ));
        document.page = format!("/Annots [{note}]");
        let annot = element(
            "Annot",
            &format!("{kids} << /Type /OBJR /Obj {note} >>"),
            "",
        );
        document.tree = element("P", &annot, "");
        body(&document.open())
    };
    let says = "/Contents (Is this so?)";
    assert_eq!(
        noted(says, "0"),
        "<p><span class=\"Annot\" title=\"Is this so?\">marked</span></p>"
    );
    assert_eq!(
        noted(says, ""),
        "<p><span class=\"Annot\">Is this so?</span></p>"
    );
    let hidden = format!("{says} /F 2");
    assert_eq!(
        noted(&hidden, "0"),
        "<p><span class=\"Annot\">marked</span></p>"
    );
}

/// A formula is the MathML that the tree has of it; one that states none is read as what it
/// looks like, or is its characters, called what it is said to be; and one that is drawn
/// with no letter is a picture.
#[test]
fn a_formula_is_its_mathml() {
    let mathml = |kind: &str, kids: &str| element(kind, kids, &format!("/NS {MATHML}"));
    let tokens = [mathml("mi", "0"), mathml("mo", "1"), mathml("mn", "2")].concat();
    let label = element("Lbl", "3", "");
    let formula = element(
        "Formula",
        &format!("{} {label}", mathml("math", &tokens)),
        "/Alt (x is one)",
    );
    let html = body_with(&["x", "=", "1", "7"], &element("P", &formula, ""));
    assert_eq!(
        html,
        "<p><span class=\"Formula\"><math xmlns=\"http://www.w3.org/1998/Math/MathML\">\
         <mi>x</mi><mo>=</mo><mn>1</mn></math> <span class=\"Lbl\">7</span></span></p>"
    );
    let formula = element("Formula", "0", "/Alt (some words)");
    let document = made(&lines(&["words"]), &element("P", &formula, "")).open();
    let (html, _) = written(&document, &bare());
    assert_eq!(
        body_of(&html),
        "<p><span class=\"Formula\" role=\"math\" aria-label=\"some words\">words</span></p>"
    );
    assert_eq!(
        html.warnings,
        [AccessibleHtmlWarning::FormulaUnread { page: 0 }]
    );
    let (html, _, _) = pictured(&made(DRAWN, &element("Formula", "0", "/Alt (Of lines)")).open());
    assert_eq!(
        html,
        "<div class=\"Formula\"><img alt=\"Of lines\" width=\"53\" height=\"40\" src=\"*\"></div>"
    );
}

/// Elements as deep in one another as a structure tree is read, of every kind that is
/// written in a way of its own, are written in a thread's own stack, no deeper than a
/// reader of HTML goes: what is further in is its text.
#[test]
fn a_tree_as_deep_as_one_is_read_is_written() {
    for round in [
        &["Sect"][..],
        &["P", "Span"],
        &["Span"],
        &["Link"],
        &["L", "LI", "LBody"],
        &["L"],
        &["L", "Div"],
        &["TOC", "TOCI"],
        &["Table", "TR", "TD"],
        &["Table", "Div"],
        &["Figure"],
        &["Figure", "P"],
        &["Formula", "Note"],
    ] {
        let mut document = made(&lines(&["in it"]), "");
        // Each an object by itself, for a file is not read as deep.
        let mut inner = "0".to_owned();
        for kind in round.iter().cycle().take(255) {
            inner = document.object(element(kind, &inner, ""));
        }
        document.tree = inner;
        let document = document.open();
        let (html, _) = written(&document, &bare());
        assert!(body_of(&html).contains("in it"), "{round:?}");
        // What groups the items of a list, or the rows of a table, is none in it.
        let is_written = !matches!(round, ["L", "Div"] | ["Table", "Div"]);
        let is_deep = html
            .warnings
            .contains(&AccessibleHtmlWarning::NestedTooDeep);
        assert!(is_deep || !is_written, "{round:?}: {:?}", html.warnings);
    }
}

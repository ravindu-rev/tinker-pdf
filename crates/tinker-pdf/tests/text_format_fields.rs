//! The structured-text writers' version-1 fields, pinned over every committed
//! fixture before any field is added (`docs/design/structured-text.md`, "The
//! format"; ROADMAP row FT-18).
//!
//! Every page of every document of [`SETS`] that opens without a key is read
//! by `Page::text()` and written by `TextWriter` as JSON, XML and HTML, the
//! document's pages one output a format, and each output is read back: the
//! JSON by `text_support`'s strict reader, the XML by `tinker-pdf-xml`'s
//! reader and the HTML by its HTML parser. From what came back, the fields of
//! the design's version-1 table are read, each alone — [`FIELDS`], named
//! `level.key` — and each field's values on a page, in the order the page
//! writes them, are digested: the first 64 bits of their SHA-256, so a change
//! escapes with odds of one in 2^64. The digests are held to the committed
//! `text_format_fields.tsv`, one row a page and a format.
//!
//! Only the version-1 fields are read, so what a later step adds — a key
//! appended to an object, an attribute, an element beside the blocks, a run
//! nested in an HTML span, whose text is read as the span's whole text content
//! — moves no digest, and a step that adds a field and moves one has a bug in
//! it (`what_a_later_step_adds_moves_no_field_and_a_moved_value_is_named`
//! holds the reading to that). HTML writes the fields it pictures a page with
//! and not the others ([`NOT_IN_HTML`]): a page's box as the page's `width`
//! and `height`, a line's box as its `left` and `top` and its size as its
//! `font-size`.
//!
//! The table is written only by [`write_text_format_fields`], run by name in
//! each build whose rows it holds:
//!
//! ```text
//! cargo test -p tinker-pdf --test text_format_fields -- --ignored write_text_format_fields --exact
//! cargo test -p tinker-pdf --features bundled-fonts --test text_format_fields -- --ignored write_text_format_fields --exact
//! cargo test -p tinker-pdf --features fallback-fonts --test text_format_fields -- --ignored write_text_format_fields --exact
//! cargo test -p tinker-pdf --features bundled-fonts,fallback-fonts --test text_format_fields -- --ignored write_text_format_fields --exact
//! ```
//!
//! The committed books are laid out by this engine with the faces its build
//! bundles, so every row is kept per build ([`build`]). A digest that moves is
//! decided by ruling 24: a step that adds a field moves none, so a move it
//! makes is a bug in it; a change to what a version-1 field holds is checked
//! against the format's specification and design, and the table written again
//! by the writer in that change when it is correct, never re-pinned to match.

mod text_support;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use text_support::Json;
use tinker_pdf::{
    Document, PageFrame, Quad, TextBlock, TextChar, TextFormat, TextLine, TextPage, TextWarning,
    TextWriter, WritingMode,
};
use tinker_pdf_xml::html::{self, NodeData};
use tinker_pdf_xml::{Event, Limits, Source};

/// The committed documents whose writers' fields are pinned: each directory,
/// from the repository root, with the extensions read from it — the set
/// `text_logical_order.rs`'s `no_left_to_right_page_moves` reads, `testdata`
/// and the committed books.
const SETS: &[(&str, &[&str])] = &[
    ("testdata", &["pdf"]),
    ("crates/tinker-pdf/tests/epub", &["epub"]),
];

/// The builds whose rows the table must hold: the four the gates test the
/// facade in. A page of one with no row fails as unrecorded; a build of
/// other features with no row at all is passed over and says so.
const RECORDED_BUILDS: [&str; 4] = [
    "default",
    "bundled-fonts",
    "fallback-fonts",
    "bundled-fonts+fallback-fonts",
];

/// The three formats, each by the name its rows carry.
const FORMATS: [(TextFormat, &str); 3] = [
    (TextFormat::Json, "json"),
    (TextFormat::Xml, "xml"),
    (TextFormat::Html, "html"),
];

/// The version-1 fields (`docs/design/structured-text.md`, "The format"), by
/// level, in the table's order: the columns after a row's format.
const FIELDS: [&str; 23] = [
    "document.format",
    "document.version",
    "page.index",
    "page.box",
    "page.rotation",
    "page.blocks",
    "page.warnings",
    "block.bbox",
    "block.lines",
    "line.bbox",
    "line.wmode",
    "line.rtl",
    "line.size",
    "line.text",
    "line.spans",
    "span.font",
    "span.size",
    "span.bbox",
    "span.text",
    "span.chars",
    "char.c",
    "char.quad",
    "char.origin",
];

/// The version-1 fields the HTML view does not write: it pictures the page,
/// and keeps the model in `data-` attributes only as far as the picture needs
/// it. Their cells in an HTML row are `-`.
const NOT_IN_HTML: [&str; 8] = [
    "page.warnings",
    "block.bbox",
    "line.text",
    "span.bbox",
    "span.chars",
    "char.c",
    "char.quad",
    "char.origin",
];

/// The table's column header, the line after its `#` comments.
fn columns() -> String {
    let mut out = String::from("build\tdocument\tpage\tformat");
    for field in FIELDS {
        out.push('\t');
        out.push_str(field);
    }
    out
}

/// The committed table, which [`write_text_format_fields`] writes.
const TABLE: &str = include_str!("text_format_fields.tsv");

/// The table's own path, for the writer.
fn table_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/text_format_fields.tsv")
}

/// The repository's root, which [`SETS`] and the table's documents are read
/// from.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The seven fallback groups, each a feature of the facade's
/// (`docs/design/fallback-faces.md`, FT-02), in the order [`build`] names
/// them.
const GROUPS: [&str; 7] = [
    "fallback-scripts",
    "fallback-scripts-limited",
    "fallback-scripts-historic",
    "fallback-emoji",
    "fallback-math",
    "fallback-music",
    "fallback-symbols",
];

/// This build, by the features that change what a document reads as:
/// `cmap-predefined`, which decodes a predefined CMap's codes; the faces a
/// book is set in, `bundled-fonts`, `cjk-fonts` where the bundled set does not
/// carry it, and the seven fallback groups, `fallback-fonts` where all seven
/// are on; and `hyphenation`, which lays out a book. `default`,
/// `bundled-fonts`, `fallback-fonts` and `bundled-fonts+fallback-fonts` are
/// the gates' four; any other is named by its features.
fn build() -> String {
    let predefined = cfg!(feature = "cmap-predefined");
    let hyphenation = cfg!(feature = "hyphenation");
    let on = [
        cfg!(feature = "fallback-scripts"),
        cfg!(feature = "fallback-scripts-limited"),
        cfg!(feature = "fallback-scripts-historic"),
        cfg!(feature = "fallback-emoji"),
        cfg!(feature = "fallback-math"),
        cfg!(feature = "fallback-music"),
        cfg!(feature = "fallback-symbols"),
    ];
    let mut faces = Vec::new();
    if cfg!(feature = "bundled-fonts") {
        faces.push("bundled-fonts");
    } else if cfg!(feature = "cjk-fonts") {
        faces.push("cjk-fonts");
    }
    if on.iter().all(|on| *on) {
        faces.push("fallback-fonts");
    } else {
        faces.extend(
            GROUPS
                .iter()
                .zip(on)
                .filter(|(_, on)| *on)
                .map(|(group, _)| *group),
        );
    }
    if predefined && !hyphenation {
        return if faces.is_empty() {
            "default".to_owned()
        } else {
            faces.join("+")
        };
    }
    let mut parts = vec![if predefined {
        "cmap-predefined"
    } else {
        "no-default-features"
    }];
    parts.extend(faces);
    if hyphenation {
        parts.push("hyphenation");
    }
    parts.join("+")
}

/// The documents of [`SETS`], each by its path from the repository root with
/// forward slashes, in path order within each set, with its bytes.
fn documents() -> Vec<(String, Vec<u8>)> {
    let root = root();
    let mut out = Vec::new();
    for (dir, extensions) in SETS {
        let entries = std::fs::read_dir(root.join(dir))
            .unwrap_or_else(|e| panic!("{dir}: the committed fixtures are present ({e})"));
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| {
                path.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| extensions.contains(&e))
            })
            .filter_map(|path| path.file_name()?.to_str().map(str::to_owned))
            .collect();
        names.sort();
        for name in names {
            let shown = format!("{dir}/{name}");
            let bytes = std::fs::read(root.join(dir).join(&name))
                .unwrap_or_else(|e| panic!("{shown}: readable ({e})"));
            out.push((shown, bytes));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// One page's fields, as one format wrote them
// ---------------------------------------------------------------------------

/// One page's version-1 fields as one format wrote them and the reader gave
/// them back: each field's values in the order written, one a line, and
/// `None` for a field the format does not write.
struct Fields(Vec<Option<String>>);

impl Fields {
    /// No value yet, in a format that writes the fields `html` says.
    fn new(html: bool) -> Fields {
        Fields(
            FIELDS
                .iter()
                .map(|field| (!(html && NOT_IN_HTML.contains(field))).then(String::new))
                .collect(),
        )
    }

    /// Appends one value of `field`.
    fn push(&mut self, field: &str, value: &str) {
        let at = FIELDS
            .iter()
            .position(|f| *f == field)
            .unwrap_or_else(|| panic!("{field} is a field of the table"));
        if let Some(Some(values)) = self.0.get_mut(at) {
            values.push_str(value);
            values.push('\n');
        }
    }

    /// Each field's digest, in [`FIELDS`]' order: `-` for one the format
    /// does not write.
    fn digests(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|values| match values {
                Some(values) => digest(values),
                None => "-".to_owned(),
            })
            .collect()
    }
}

/// The first 64 bits of `values`' SHA-256, in lowercase hexadecimal.
fn digest(values: &str) -> String {
    tinker_pdf_crypto::sha2::sha256(values.as_bytes())
        .iter()
        .take(8)
        .fold(String::with_capacity(16), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// `text` between quotation marks, with `"`, `\`, the C0 controls and DEL
/// escaped as `\"`, `\\` and `\u{…}`, and every other character as it is: a
/// value's text that depends on no Unicode table, so no toolchain moves it,
/// and that no value's text can part.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// An attribute's value, quoted, or `-` where the element does not carry it.
fn attribute(value: Option<&str>) -> String {
    value.map_or_else(|| "-".to_owned(), quoted)
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// A JSON value as written: a number by its lexeme, a string quoted, an array
/// of them in brackets; `-` for a key the object does not hold.
fn json_value(value: Option<&Json>) -> String {
    fn put(out: &mut String, value: &Json) {
        match value {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Number(lexeme) => out.push_str(lexeme),
            Json::String(s) => out.push_str(&quoted(s)),
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    put(out, item);
                }
                out.push(']');
            }
            Json::Object(members) => {
                out.push('{');
                for (i, (key, item)) in members.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&quoted(key));
                    out.push(':');
                    put(out, item);
                }
                out.push('}');
            }
        }
    }
    let Some(value) = value else {
        return "-".to_owned();
    };
    let mut out = String::new();
    put(&mut out, value);
    out
}

/// The items of an array a key holds, and how many there are as a field's
/// value: `-` where the key is absent, and the value itself where it holds
/// something other than an array.
fn json_items<'a>(object: &'a Json, key: &str) -> (&'a [Json], String) {
    match object.get(key) {
        Some(Json::Array(items)) => (items, items.len().to_string()),
        other => (&[], json_value(other)),
    }
}

/// A warning of a version-1 kind, `unknown-font` with its `name` and
/// `unmapped-code` with its `code`, as a value; `None` for a kind a later
/// version adds.
fn warning(kind: Option<&str>, name: impl Fn(&str) -> String) -> Option<String> {
    match kind? {
        "unknown-font" => Some(format!("unknown-font name={}", name("name"))),
        "unmapped-code" => Some(format!("unmapped-code code={}", name("code"))),
        _ => None,
    }
}

/// The pages of a JSON output, each page's fields read back.
fn read_json(text: &str) -> Result<Vec<Fields>, String> {
    let root = text_support::parse(text)?;
    let format = json_value(root.get("format"));
    let version = json_value(root.get("version"));
    let (pages, _) = json_items(&root, "pages");
    let mut out = Vec::with_capacity(pages.len());
    for page in pages {
        let mut fields = Fields::new(false);
        fields.push("document.format", &format);
        fields.push("document.version", &version);
        fields.push("page.index", &json_value(page.get("index")));
        fields.push("page.box", &json_value(page.get("box")));
        fields.push("page.rotation", &json_value(page.get("rotation")));
        let (blocks, count) = json_items(page, "blocks");
        fields.push("page.blocks", &count);
        let (warnings, _) = json_items(page, "warnings");
        for w in warnings {
            if let Some(value) = warning(w.get("kind").and_then(Json::str), |key| {
                json_value(w.get(key))
            }) {
                fields.push("page.warnings", &value);
            }
        }
        for block in blocks {
            fields.push("block.bbox", &json_value(block.get("bbox")));
            let (lines, count) = json_items(block, "lines");
            fields.push("block.lines", &count);
            for line in lines {
                for (field, key) in [
                    ("line.bbox", "bbox"),
                    ("line.wmode", "wmode"),
                    ("line.rtl", "rtl"),
                    ("line.size", "size"),
                    ("line.text", "text"),
                ] {
                    fields.push(field, &json_value(line.get(key)));
                }
                let (spans, count) = json_items(line, "spans");
                fields.push("line.spans", &count);
                for span in spans {
                    for (field, key) in [
                        ("span.font", "font"),
                        ("span.size", "size"),
                        ("span.bbox", "bbox"),
                        ("span.text", "text"),
                    ] {
                        fields.push(field, &json_value(span.get(key)));
                    }
                    let (chars, count) = json_items(span, "chars");
                    fields.push("span.chars", &count);
                    for c in chars {
                        fields.push("char.c", &json_value(c.get("c")));
                        fields.push("char.quad", &json_value(c.get("quad")));
                        fields.push("char.origin", &json_value(c.get("origin")));
                    }
                }
            }
        }
        out.push(fields);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// XML
// ---------------------------------------------------------------------------

/// What an open element of an XML output is, to the version-1 model: one of
/// its levels, or something else, whose content is read as nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Document,
    Page,
    Block,
    Line,
    Span,
    Char,
    Warning,
    Other,
}

/// The pages of an XML output, each page's fields read back.
fn read_xml(text: &str) -> Result<Vec<Fields>, String> {
    let source = Source::new(text.as_bytes()).map_err(|e| format!("{e:?}"))?;
    let mut out: Vec<Fields> = Vec::new();
    let (mut format, mut version) = ("-".to_owned(), "-".to_owned());
    // The elements open, each with how many of the level under it it holds
    // so far: a page's blocks, a block's lines, a line's spans, a span's
    // characters.
    let mut open: Vec<(Level, usize)> = Vec::new();
    for event in source.reader(&Limits::DEFAULT) {
        match event.map_err(|e| format!("{e:?}"))? {
            Event::Start(element) => {
                let parent = open.last().map(|(level, _)| *level);
                let level = match (parent, element.local()) {
                    (None, "document") => Level::Document,
                    (Some(Level::Document), "page") => Level::Page,
                    (Some(Level::Page), "block") => Level::Block,
                    (Some(Level::Page), "warning") => Level::Warning,
                    (Some(Level::Block), "line") => Level::Line,
                    (Some(Level::Line), "span") => Level::Span,
                    (Some(Level::Span), "char") => Level::Char,
                    _ => Level::Other,
                };
                let value = |key: &str| attribute(element.attribute(None, key));
                let counted = matches!(
                    (parent, level),
                    (Some(Level::Page), Level::Block)
                        | (Some(Level::Block), Level::Line)
                        | (Some(Level::Line), Level::Span)
                        | (Some(Level::Span), Level::Char)
                );
                if counted {
                    if let Some((_, count)) = open.last_mut() {
                        *count += 1;
                    }
                }
                match level {
                    Level::Document => {
                        format = value("format");
                        version = value("version");
                    }
                    Level::Page => {
                        let mut fields = Fields::new(false);
                        fields.push("document.format", &format);
                        fields.push("document.version", &version);
                        fields.push("page.index", &value("index"));
                        fields.push("page.box", &value("box"));
                        fields.push("page.rotation", &value("rotation"));
                        out.push(fields);
                    }
                    _ => {}
                }
                let Some(fields) = out.last_mut() else {
                    open.push((level, 0));
                    continue;
                };
                match level {
                    Level::Block => fields.push("block.bbox", &value("bbox")),
                    Level::Line => {
                        for (field, key) in [
                            ("line.bbox", "bbox"),
                            ("line.wmode", "wmode"),
                            ("line.rtl", "rtl"),
                            ("line.size", "size"),
                            ("line.text", "text"),
                        ] {
                            fields.push(field, &value(key));
                        }
                    }
                    Level::Span => {
                        for (field, key) in [
                            ("span.font", "font"),
                            ("span.size", "size"),
                            ("span.bbox", "bbox"),
                            ("span.text", "text"),
                        ] {
                            fields.push(field, &value(key));
                        }
                    }
                    Level::Char => {
                        fields.push("char.c", &value("c"));
                        fields.push("char.quad", &value("quad"));
                        fields.push("char.origin", &value("origin"));
                    }
                    Level::Warning => {
                        if let Some(w) = warning(element.attribute(None, "kind"), value) {
                            fields.push("page.warnings", &w);
                        }
                    }
                    _ => {}
                }
                open.push((level, 0));
            }
            Event::End(_) => {
                let Some((level, count)) = open.pop() else {
                    return Err("an end tag with nothing open".to_owned());
                };
                let field = match level {
                    Level::Page => "page.blocks",
                    Level::Block => "block.lines",
                    Level::Line => "line.spans",
                    Level::Span => "span.chars",
                    _ => continue,
                };
                if let Some(fields) = out.last_mut() {
                    fields.push(field, &count.to_string());
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// HTML
// ---------------------------------------------------------------------------

/// The element children of `node`, by index, with their elements.
fn children(document: &html::Document, node: usize) -> Vec<(usize, &html::Element)> {
    document
        .node(node)
        .map(|n| {
            n.children
                .iter()
                .filter_map(|at| Some((*at, document.node(*at)?.element()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `element` is a `div` of `class`.
fn div_of(element: &html::Element, class: &str) -> bool {
    element.name == "div"
        && element
            .attribute("class")
            .is_some_and(|c| c.split_ascii_whitespace().any(|token| token == class))
}

/// The first element named `name` in `node`'s subtree, in document order.
fn first_named(document: &html::Document, node: usize, name: &str) -> Option<usize> {
    for (at, element) in children(document, node) {
        if element.name == name {
            return Some(at);
        }
        if let Some(found) = first_named(document, at, name) {
            return Some(found);
        }
    }
    None
}

/// Every text node of `node`'s subtree, in document order, as one string:
/// the node's whole text content.
fn text_content(document: &html::Document, node: usize, out: &mut String) {
    let Some(n) = document.node(node) else {
        return;
    };
    for at in &n.children {
        match document.node(*at).map(|child| &child.data) {
            Some(NodeData::Text(text)) => out.push_str(text),
            Some(NodeData::Element(_)) => text_content(document, *at, out),
            _ => {}
        }
    }
}

/// The value a `style` attribute gives `property`, quoted, or `-` where it
/// gives none.
fn style(element: &html::Element, property: &str) -> String {
    let value = element.attribute("style").and_then(|style| {
        style.split(';').find_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            (name.trim() == property).then(|| value.trim())
        })
    });
    attribute(value)
}

/// The pages of an HTML output, each page's fields read back.
fn read_html(text: &str) -> Result<Vec<Fields>, String> {
    let document = html::parse(text, &Limits::DEFAULT);
    if let Some(stopped) = document.stopped() {
        return Err(format!("the HTML parser stopped: {stopped:?}"));
    }
    let main = first_named(&document, document.root(), "main").ok_or("no main element")?;
    let main_element = document
        .node(main)
        .and_then(html::Node::element)
        .ok_or("main is an element")?;
    let format = attribute(main_element.attribute("data-format"));
    let version = attribute(main_element.attribute("data-version"));
    let mut out = Vec::new();
    for (page_at, page) in children(&document, main) {
        if !div_of(page, "page") {
            continue;
        }
        let mut fields = Fields::new(true);
        fields.push("document.format", &format);
        fields.push("document.version", &version);
        fields.push("page.index", &attribute(page.attribute("data-index")));
        fields.push(
            "page.box",
            &format!("{} {}", style(page, "width"), style(page, "height")),
        );
        fields.push("page.rotation", &attribute(page.attribute("data-rotation")));
        let blocks: Vec<usize> = children(&document, page_at)
            .into_iter()
            .filter(|(_, e)| div_of(e, "block"))
            .map(|(at, _)| at)
            .collect();
        fields.push("page.blocks", &blocks.len().to_string());
        for block in blocks {
            let lines: Vec<(usize, &html::Element)> = children(&document, block)
                .into_iter()
                .filter(|(_, e)| div_of(e, "line"))
                .collect();
            fields.push("block.lines", &lines.len().to_string());
            for (line_at, line) in lines {
                fields.push(
                    "line.bbox",
                    &format!("{} {}", style(line, "left"), style(line, "top")),
                );
                fields.push("line.wmode", &attribute(line.attribute("data-wmode")));
                fields.push("line.rtl", &attribute(line.attribute("data-rtl")));
                fields.push("line.size", &style(line, "font-size"));
                let spans: Vec<(usize, &html::Element)> = children(&document, line_at)
                    .into_iter()
                    .filter(|(_, e)| e.name == "span")
                    .collect();
                fields.push("line.spans", &spans.len().to_string());
                for (span_at, span) in spans {
                    fields.push("span.font", &attribute(span.attribute("data-font")));
                    fields.push("span.size", &attribute(span.attribute("data-size")));
                    let mut text = String::new();
                    text_content(&document, span_at, &mut text);
                    fields.push("span.text", &quoted(&text));
                }
            }
        }
        out.push(fields);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Writing and reading back
// ---------------------------------------------------------------------------

/// `pages` written in `format` by one writer, as one document.
fn write(format: TextFormat, pages: &[(PageFrame, TextPage)]) -> String {
    let mut writer = TextWriter::new(format);
    let mut out = String::new();
    for (frame, page) in pages {
        writer.page(frame, page);
        out.push_str(&writer.take());
    }
    out.push_str(&writer.finish());
    out
}

/// `text`, written in the format `label` names, read back.
fn read_back(label: &str, text: &str) -> Result<Vec<Fields>, String> {
    match label {
        "json" => read_json(text),
        "xml" => read_xml(text),
        _ => read_html(text),
    }
}

/// The digests of `pages` in every format, by page position and format, or
/// what kept a format from reading back.
fn digests_of(
    pages: &[(PageFrame, TextPage)],
) -> Result<BTreeMap<(usize, &'static str), Vec<String>>, String> {
    let mut out = BTreeMap::new();
    for (format, label) in FORMATS {
        let written = write(format, pages);
        let read = read_back(label, &written).map_err(|e| format!("{label}: {e}"))?;
        if read.len() != pages.len() {
            return Err(format!(
                "{label}: {} pages written and {} read back",
                pages.len(),
                read.len()
            ));
        }
        for (at, fields) in read.iter().enumerate() {
            out.insert((at, label), fields.digests());
        }
    }
    Ok(out)
}

/// What a read of the set gave: each page's digests by its document, its
/// index and the format, the documents that did not open, and the documents
/// a format did not read back.
struct Read {
    digests: BTreeMap<(String, u32, String), Vec<String>>,
    documents: usize,
    pages: usize,
    unopened: Vec<String>,
    unread: Vec<String>,
}

/// Every page of every document of the set, read by `Page::text()`, written
/// in each format, read back and digested.
fn read_the_set() -> Read {
    let mut read = Read {
        digests: BTreeMap::new(),
        documents: 0,
        pages: 0,
        unopened: Vec::new(),
        unread: Vec::new(),
    };
    for (name, bytes) in documents() {
        let Ok(doc) = Document::open(bytes) else {
            // An encrypted fixture opens with a key, which is not the
            // question here.
            read.unopened.push(name);
            continue;
        };
        read.documents += 1;
        let pages: Vec<(u32, PageFrame, TextPage)> = doc
            .pages()
            .iter()
            .map(|page| (page.index(), page.text_frame(), page.text()))
            .collect();
        read.pages += pages.len();
        let written: Vec<(PageFrame, TextPage)> = pages
            .iter()
            .map(|(_, frame, text)| (*frame, text.clone()))
            .collect();
        match digests_of(&written) {
            Ok(digests) => {
                for ((at, label), cells) in digests {
                    if let Some((index, _, _)) = pages.get(at) {
                        read.digests
                            .insert((name.clone(), *index, label.to_owned()), cells);
                    }
                }
            }
            Err(problem) => read.unread.push(format!("{name}: {problem}")),
        }
    }
    read
}

// ---------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------

/// One row of the table: a page in one format, each field's digest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Row {
    build: String,
    document: String,
    page: u32,
    format: String,
    digests: Vec<String>,
}

/// The table's rows, in its order, or what is wrong with a line of it.
fn rows(table: &str) -> Result<Vec<Row>, String> {
    let header = columns();
    let mut out = Vec::new();
    let mut seen_columns = false;
    for (at, line) in table.lines().enumerate() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !seen_columns {
            if line != header {
                return Err(format!(
                    "line {}: {line:?} is not the column header",
                    at + 1
                ));
            }
            seen_columns = true;
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [build, document, page, format, digests @ ..] = &fields[..] else {
            return Err(format!("line {}: {line:?} is too short", at + 1));
        };
        if digests.len() != FIELDS.len() {
            return Err(format!(
                "line {}: {} digests where the table has {} fields",
                at + 1,
                digests.len(),
                FIELDS.len()
            ));
        }
        let page = page
            .parse::<u32>()
            .map_err(|_| format!("line {}: {page:?} is not a page index", at + 1))?;
        if !FORMATS.iter().any(|(_, label)| label == format) {
            return Err(format!("line {}: {format:?} is not a format", at + 1));
        }
        for cell in digests {
            let hex = cell.len() == 16
                && cell
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if *cell != "-" && !hex {
                return Err(format!(
                    "line {}: {cell:?} is neither 64 bits of a SHA-256 nor `-`",
                    at + 1
                ));
            }
        }
        out.push(Row {
            build: (*build).to_owned(),
            document: (*document).to_owned(),
            page,
            format: (*format).to_owned(),
            digests: digests.iter().map(|d| (*d).to_owned()).collect(),
        });
    }
    if !seen_columns {
        return Err("the table has no column header".to_owned());
    }
    Ok(out)
}

/// The table's header: what it is and the commands that write it.
const HEADER: &str = "\
# The version-1 fields of the structured-text writers over every committed
# document of text_format_fields.rs's set, each page written as JSON, XML and
# HTML and read back, each field's values on the page digested alone (the
# first 64 bits of their SHA-256, `-` for a field the format does not write),
# by build (docs/design/structured-text.md, \"The format\").
# Written only by these commands, each writing its build's rows and keeping
# the others':
# cargo test -p tinker-pdf --test text_format_fields -- --ignored write_text_format_fields --exact
# cargo test -p tinker-pdf --features bundled-fonts --test text_format_fields -- --ignored write_text_format_fields --exact
# cargo test -p tinker-pdf --features fallback-fonts --test text_format_fields -- --ignored write_text_format_fields --exact
# cargo test -p tinker-pdf --features bundled-fonts,fallback-fonts --test text_format_fields -- --ignored write_text_format_fields --exact
# A digest that moves is decided by ruling 24: a step that adds a field moves
# none; a change to what a version-1 field holds is written again only when it
# is checked correct, never re-pinned to match.
";

/// **The writer**: this build's rows, from a read of the set, written into
/// `text_format_fields.tsv` beside every other build's rows as the table holds
/// them.
#[test]
#[ignore = "the writer: writes text_format_fields.tsv, which is committed"]
fn write_text_format_fields() {
    let build = build();
    let on_disk = std::fs::read_to_string(table_path()).unwrap_or_default();
    let kept = if on_disk.is_empty() {
        Vec::new()
    } else {
        rows(&on_disk).unwrap_or_else(|problem| panic!("text_format_fields.tsv: {problem}"))
    };
    let read = read_the_set();
    assert!(
        read.unread.is_empty(),
        "a format did not read back, so nothing is written:\n{}",
        read.unread.join("\n")
    );
    let mut table: BTreeSet<Row> = kept.into_iter().filter(|row| row.build != build).collect();
    for ((document, page, format), digests) in &read.digests {
        table.insert(Row {
            build: build.clone(),
            document: document.clone(),
            page: *page,
            format: format.clone(),
            digests: digests.clone(),
        });
    }
    let mut out = String::from(HEADER);
    out.push_str(&columns());
    out.push('\n');
    for row in &table {
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}",
            row.build,
            row.document,
            row.page,
            row.format,
            row.digests.join("\t")
        );
    }
    std::fs::write(table_path(), out).expect("the table is written beside this file");
    println!(
        "text-format-fields-writer: RAN {build}: {} documents, {} pages, {} formats written ({} not opened)",
        read.documents,
        read.pages,
        FORMATS.len(),
        read.unopened.len()
    );
}

/// **The version-1 fields of every committed fixture are pinned** (FT-18.2):
/// each page's digests in each format are the ones the table holds for this
/// build, and every row of this build names a page and a format that is read.
/// A moved digest fails naming its document, page, format and field; so does
/// a page of a recorded build with no row, as unrecorded, and an output that
/// does not read back.
#[test]
fn the_version_one_fields_of_every_committed_fixture_are_pinned() {
    let build = build();
    let table = rows(TABLE).unwrap_or_else(|problem| panic!("text_format_fields.tsv: {problem}"));
    let ours: BTreeMap<(String, u32, String), Vec<String>> = table
        .iter()
        .filter(|row| row.build == build)
        .map(|row| {
            (
                (row.document.clone(), row.page, row.format.clone()),
                row.digests.clone(),
            )
        })
        .collect();
    if ours.is_empty() && !RECORDED_BUILDS.contains(&build.as_str()) {
        println!("text-format-fields: SKIPPED, the table holds no digests for the {build} build");
        return;
    }

    let read = read_the_set();
    let mut problems: Vec<String> = read.unread.clone();
    for ((document, page, format), digests) in &read.digests {
        let Some(pinned) = ours.get(&(document.clone(), *page, format.clone())) else {
            problems.push(format!(
                "{document} page {page} {format}: unrecorded (the table holds no row)"
            ));
            continue;
        };
        for ((field, pinned), digest) in FIELDS.iter().zip(pinned).zip(digests) {
            if pinned != digest {
                problems.push(format!(
                    "{document} page {page} {format} {field}: moved, {pinned} pinned and {digest} read"
                ));
            }
        }
    }
    for (document, page, format) in ours.keys() {
        let named = (document.clone(), *page, format.clone());
        if !read.digests.contains_key(&named) {
            problems.push(format!(
                "{document} page {page} {format}: a row of the {build} build names a page that is \
                 not read"
            ));
        }
    }
    println!(
        "text-format-fields: RAN {build}: {} documents, {} pages, {} formats read ({} not opened: {})",
        read.documents,
        read.pages,
        FORMATS.len(),
        read.unopened.len(),
        read.unopened.join(", ")
    );
    assert!(
        problems.is_empty(),
        "{} differences from text_format_fields.tsv in the {build} build; a moved digest is \
         decided by ruling 24 (a step that adds a field moves none, and a change to what a \
         version-1 field holds is written again only when it is checked correct), and an \
         unrecorded one is written by the command in the table's header:\n{}",
        problems.len(),
        problems.join("\n")
    );
    assert!(read.documents > 0, "no document of the set opened");
    assert!(read.pages > 0, "no page of the set was read");
}

/// The committed table is the writer's: its header, its column line, and
/// rows in the writer's order, each page and format of a build at most once,
/// every build a name [`build`] gives, every document of the set, and `-`
/// exactly in the cells of the fields a format does not write.
#[test]
fn the_committed_table_is_the_writers_shape() {
    assert!(
        TABLE.starts_with(HEADER),
        "the table opens with the writer's header"
    );
    let table = rows(TABLE).unwrap_or_else(|problem| panic!("text_format_fields.tsv: {problem}"));
    let key = |row: &Row| {
        (
            row.build.clone(),
            row.document.clone(),
            row.page,
            row.format.clone(),
        )
    };
    for pair in table.windows(2) {
        assert!(
            key(&pair[0]) < key(&pair[1]),
            "{:?} then {:?}: the rows are in the writer's order, each page and format of a build \
             once",
            key(&pair[0]),
            key(&pair[1])
        );
    }
    for row in &table {
        let face = |part: &str| {
            ["bundled-fonts", "cjk-fonts", "fallback-fonts"].contains(&part)
                || GROUPS.contains(&part)
        };
        let parts: Vec<&str> = row.build.split('+').collect();
        let named = row.build == "default"
            || parts.iter().all(|part| face(part))
            || (["cmap-predefined", "no-default-features"].contains(&parts[0])
                && parts[1..]
                    .iter()
                    .all(|part| face(part) || *part == "hyphenation"));
        assert!(named, "{:?}: a build the writer names", key(row));
        assert!(
            SETS.iter()
                .any(|(dir, _)| row.document.starts_with(&format!("{dir}/"))),
            "{:?}: a document of the set",
            key(row)
        );
        for (field, cell) in FIELDS.iter().zip(&row.digests) {
            let written = !(row.format == "html" && NOT_IN_HTML.contains(field));
            assert_eq!(
                *cell != "-",
                written,
                "{:?} {field}: a digest exactly where the format writes the field",
                key(row)
            );
        }
    }
    for build in RECORDED_BUILDS {
        assert!(
            table.iter().any(|row| row.build == build),
            "the table holds the {build} build's rows"
        );
    }
    println!("text-format-fields-table: RAN {} rows", table.len());
}

// ---------------------------------------------------------------------------
// The reading, held to what it is for
// ---------------------------------------------------------------------------

/// A square quad of side `size` with its lower-left corner at `(x, y)`.
fn square(x: f64, y: f64, size: f64) -> Quad {
    Quad {
        ul: (x, y + size),
        ur: (x + size, y + size),
        ll: (x, y),
        lr: (x + size, y),
    }
}

/// A page of two lines, the first in two fonts, and a warning of each
/// version-1 kind: every field holds something.
fn built_page(font: &str, origin: f64) -> TextPage {
    let fonts: [Arc<str>; 2] = [Arc::from(font), Arc::from("Times-Roman")];
    let char_at = |text: &str, x: f64, y: f64, font: usize| TextChar {
        flags: Default::default(),
        inserted: false,
        show: None,
        text: text.to_owned(),
        quad: square(x, y, 10.0),
        size: 10.0,
        origin: (x, y + origin),
        mcid: None,
        stream: 0,
        font: Some(fonts[font].clone()),
        stated: None,
        artifact: false,
        glyph: None,
        lang: None,
    };
    let line = |chars: Vec<TextChar>, y: f64| TextLine {
        text: chars.iter().map(|c| c.text.as_str()).collect(),
        quad: Quad {
            ul: (10.0, y + 10.0),
            ur: (10.0 + 10.0 * chars.len() as f64, y + 10.0),
            ll: (10.0, y),
            lr: (10.0 + 10.0 * chars.len() as f64, y),
        },
        chars,
        wmode: WritingMode::Horizontal,
        rtl: false,
        size: 10.0,
    };
    let first = line(
        vec![
            char_at("H", 10.0, 100.0, 0),
            char_at("e", 20.0, 100.0, 0),
            char_at("l", 30.0, 100.0, 0),
            char_at("l", 40.0, 100.0, 0),
            char_at("o", 50.0, 100.0, 0),
            char_at("!", 60.0, 100.0, 1),
        ],
        100.0,
    );
    let second = line(
        vec![char_at("<", 10.0, 80.0, 1), char_at("&", 20.0, 80.0, 1)],
        80.0,
    );
    TextPage::new(
        vec![TextBlock {
            quad: square(10.0, 80.0, 60.0),
            lines: vec![first, second],
            align: None,
        }],
        BTreeMap::new(),
        Vec::new(),
        vec![
            TextWarning::UnknownFont {
                name: "F\"1".into(),
            },
            TextWarning::UnmappedCode { code: 129 },
        ],
    )
}

/// A built page, alone, written in the format `label` names.
fn written_alone(page: &TextPage, label: &str) -> String {
    let format = FORMATS
        .iter()
        .find(|(_, l)| *l == label)
        .map(|(f, _)| *f)
        .expect("a format");
    let frame = PageFrame {
        index: 0,
        bounds: (0.0, 0.0, 200.0, 200.0),
        rotation: 0,
    };
    write(format, &[(frame, page.clone())])
}

/// The digests of one built page in `format`, with `edit` applied to what
/// the writer wrote before it is read back.
fn digests_edited(page: &TextPage, label: &str, edit: impl Fn(String) -> String) -> Vec<String> {
    let written = edit(written_alone(page, label));
    let read = read_back(label, &written).unwrap_or_else(|e| panic!("{label}: {e}\n{written}"));
    assert_eq!(read.len(), 1, "{label}: one page");
    read[0].digests()
}

/// An edit of what a writer wrote, standing for what a later step adds.
type Edit = fn(String) -> String;

/// The fields of `a` and `b` that differ, by name.
fn moved(a: &[String], b: &[String]) -> Vec<&'static str> {
    FIELDS
        .iter()
        .zip(a.iter().zip(b))
        .filter(|(_, (x, y))| x != y)
        .map(|(field, _)| *field)
        .collect()
}

/// **The reading reads the version-1 fields alone**, so what
/// `docs/design/structured-text.md` adds to each format — a key appended to
/// an object, an attribute, a vector element beside the blocks, a run nested
/// in an HTML span — moves no digest; and a value that changes moves its own
/// field's digest and no other, so a failure names the field.
#[test]
fn what_a_later_step_adds_moves_no_field_and_a_moved_value_is_named() {
    let page = built_page("Helvetica", 0.0);
    let additions: [(&str, Edit); 3] = [
        ("json", |text| {
            text.replace("},{\"c\":", ",\"flags\":[\"bold\"]},{\"c\":")
                .replace(",\"chars\":[", ",\"lang\":\"en\",\"chars\":[")
                .replace(
                    "],\"warnings\":[",
                    "],\"vectors\":[{\"bbox\":[0,0,1,1],\"flags\":[\"rule\"],\"after\":0}],\
                     \"warnings\":[",
                )
        }),
        ("xml", |text| {
            text.replace("<char c=", "<char flags=\"bold\" c=")
                .replace("<span ", "<span xml:lang=\"en\" ")
                .replace("<block ", "<block align=\"left\" ")
                .replace(
                    "</page>",
                    "<vector bbox=\"0 0 1 1\" flags=\"rule\" after=\"0\"/>\n\
                     <warning kind=\"too-many-vector-blocks\" drawn=\"9\"/>\n</page>",
                )
        }),
        ("html", |text| {
            text.replace(
                "<div class=\"block\">",
                "<div class=\"block\" data-align=\"left\">",
            )
            .replacen(
                "\n<div class=\"block\"",
                "\n<div class=\"vector\" data-flags=\"rule\"></div>\n<div class=\"block\"",
                1,
            )
            .replace(
                ">Hello</span>",
                "><span data-flags=\"bold\" lang=\"en\">He</span>llo</span>",
            )
        }),
    ];
    for (label, add) in additions {
        let plain = digests_edited(&page, label, |text| text);
        let added = digests_edited(&page, label, add);
        assert!(
            moved(&plain, &added).is_empty(),
            "{label}: what a later step adds moved {:?}",
            moved(&plain, &added)
        );
        // An edit that adds nothing would pass that by doing nothing.
        let written = written_alone(&page, label);
        assert_ne!(add(written.clone()), written, "{label}: edited");
    }

    let renamed = built_page("Courier", 0.0);
    let shifted = built_page("Helvetica", 2.0);
    for (label, font, origin) in [
        ("json", vec!["span.font"], vec!["char.origin"]),
        ("xml", vec!["span.font"], vec!["char.origin"]),
        ("html", vec!["span.font"], vec![]),
    ] {
        let plain = digests_edited(&page, label, |text| text);
        assert_eq!(
            moved(&plain, &digests_edited(&renamed, label, |text| text)),
            font,
            "{label}: a span's font"
        );
        assert_eq!(
            moved(&plain, &digests_edited(&shifted, label, |text| text)),
            origin,
            "{label}: the characters' origins"
        );
    }

    // Every field this page writes holds a value, so none is pinned empty.
    for (_, label) in FORMATS {
        let read = read_back(label, &written_alone(&page, label)).expect("it reads");
        for (field, values) in FIELDS.iter().zip(&read[0].0) {
            if let Some(values) = values {
                assert!(!values.is_empty(), "{label} {field}: read nothing");
            }
        }
    }
}

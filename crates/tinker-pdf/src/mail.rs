//! A mail as a document: an Internet Message (RFC 5322) and the parts that MIME has its
//! body be (RFC 2045 to 2047), printed as a mail program prints one, with its files the
//! document's.
//!
//! Feature documentation: `docs/features/opening.md`, "A mail opens by name".
//!
//! [`Document::open_mail`](crate::Document::open_mail) is asked for by name. [`message`]
//! reads the bytes into what a message says and the files it carries, and [`coding`]
//! undoes what its parts were written in to be sent. This module makes the markup of the
//! pages ([`Made`]), which the path that lays out a book's chapters lays out, and says
//! which files the document is given (ISO 32000-2 7.11.4).
//!
//! # What is on the pages
//!
//! **A message begins a page**, with the fields that say who wrote it, to whom, when and
//! of what, and the names of its files; and so does one that is in another, as one that
//! was forwarded is. Below them stands its body: a text in a fixed pitch, as
//! [`crate::plain_text`] sets one, markup as a loose HTML file is laid out, and a picture
//! that is there to be seen.
//!
//! **Markup is a document of its own.** What stands before it in the message and behind
//! it is put into its `<body>`, and a second one begins a page, since each would be set
//! by the other's sheet. What is put into it says itself how it is set, more strongly
//! than its sheet does ([`SHEET`]).
//!
//! **Nothing is fetched.** A `cid:` in the markup asks for a part of the message (RFC
//! 2392), and is given it. Any other address is given nothing, whoever opened the
//! message, and the host is not asked: a picture on a server is how the one who sent a
//! message is told that it was read.
//!
//! # What is attached
//!
//! Every part that is a file, but for one that is on a page and does not say that it is
//! attached: its bytes as they were before they were written to be sent, its name, its
//! media type, its dates and what it is described as. **Its name is a name and no
//! path**: what stands before the last `/` or `\` is not taken ([`message::File`]).

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_cos::EmbeddedFile;

use crate::cbz::ArchiveRefusal;
use crate::epub::read::{Resources, Unavailable};
use crate::epub::xhtml::Dom;
use crate::epub::{BookLayout, Limits};
use crate::html_tree::{HtmlNode, HtmlTree};
use crate::plain_text::{self, Typed};
use crate::standalone::TranslationDefect;
use crate::{DocumentLimits, XmlLimits};

use message::{File, Mail, Shown, Text};

mod coding;
mod message;
#[cfg(test)]
mod tests;

pub use message::{MAX_MAIL_NESTING, MAX_MAIL_PARTS};

/// How deep the bars beside a quotation are drawn. One that is quoted deeper has as many.
const MOST_BARS: usize = 8;

/// How much of a line's room the margins of a document of markup take, in points, where
/// its sheet says nothing of them: eight pixels on each side (`ua.css`).
const BODY_MARGINS: f64 = 12.0;

/// How what this module puts on a page is set, whatever sheet the markup has that it is
/// put into: each rule is of one class three times over, which no rule for elements at
/// large is stronger than, and each declaration is `!important`. The first is what
/// everything of ours begins from, as `all: initial` would have it.
const SHEET: &str = "\
.tinker-mail.tinker-mail.tinker-mail {
  display: block !important; position: static !important; float: none !important;
  clear: both !important; visibility: visible !important; opacity: 1 !important;
  width: auto !important; height: auto !important; max-width: none !important;
  margin: 0 !important; padding: 0 !important; border: 0 none #000 !important;
  background: none !important; color: #000 !important;
  font-family: sans-serif !important; font-size: SIZEpt !important;
  font-style: normal !important; font-variant: normal !important;
  font-weight: normal !important; line-height: 1.3 !important;
  letter-spacing: normal !important; word-spacing: normal !important;
  text-align: start !important; text-indent: 0 !important;
  text-transform: none !important; text-decoration: none !important;
  white-space: normal !important; overflow-wrap: anywhere !important;
  hyphens: none !important; orphans: 1 !important; widows: 1 !important;
  direction: ltr !important; unicode-bidi: plaintext !important;
}
.tinker-mail.tinker-mail.tinker-mail.head {
  margin-bottom: 1em !important; padding-bottom: 0.5em !important;
  border-bottom: 0.75pt solid #000 !important;
}
.tinker-mail.tinker-mail.tinker-mail.field {
  margin-left: 2em !important; text-indent: -2em !important;
}
.tinker-mail.tinker-mail.tinker-mail.name {
  display: inline !important; font-weight: bold !important;
  unicode-bidi: normal !important;
}
.tinker-mail.tinker-mail.tinker-mail.part { margin: 1em 0 !important; }
.tinker-mail.tinker-mail.tinker-mail.next { page-break-before: always !important; }
.tinker-mail.tinker-mail.tinker-mail.quoted {
  border-left: 1.5pt solid #888 !important; padding-left: 6pt !important;
}
.tinker-mail.tinker-mail.tinker-mail.text {
  font-family: FACES !important; line-height: 1.2 !important;
  min-height: 1.2em !important; white-space: pre-wrap !important;
}
.tinker-mail.tinker-mail.tinker-mail.picture { max-width: 100% !important; }
";

/// A mail ready to be laid out and to be given its files.
pub(crate) struct Made {
    /// What goes on pages of its own, in order, each with where it is in the mail.
    pub(crate) chapters: Vec<(String, Dom)>,
    /// The sheet that what is put into them is set by.
    pub(crate) sheet: String,
    /// What the pages show of the mail's parts.
    pub(crate) parts: Parts,
    pub(crate) limits: Limits,
    pub(crate) title: Option<String>,
    pub(crate) author: Option<String>,
    /// The files, each to be attached.
    pub(crate) files: Vec<EmbeddedFile>,
    /// What did not arrive as itself, and how much of it.
    pub(crate) defects: Vec<(TranslationDefect, usize)>,
}

/// The parts that pages show, each by the reference to it.
#[derive(Default)]
pub(crate) struct Parts(BTreeMap<String, Vec<u8>>);

impl Resources for Parts {
    fn fetch(
        &mut self,
        _referring: &str,
        reference: &str,
        _limits: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let name = by_id(reference).unwrap_or_else(|| reference.to_owned());
        let part = self.0.get(&name).ok_or(Unavailable::Missing)?;
        Ok((name, part.clone()))
    }
}

/// What [`Parts`] has a part by that a reference in markup names by its *Content-ID*.
fn by_id(reference: &str) -> Option<String> {
    let (scheme, id) = reference.trim().split_at_checked(4)?;
    let is_by_id = scheme.eq_ignore_ascii_case("cid:");
    is_by_id.then(|| format!("cid:{}", message::content_id(id)))
}

/// What it has the picture by that is the file `at`.
fn picture(at: usize) -> String {
    format!("part:{at}")
}

/// Reads a mail and makes the markup of its pages, which are to be of `layout`.
///
/// # Errors
/// [`ArchiveRefusal::NotAMail`] for bytes that do not begin with a field, and
/// [`ArchiveRefusal::TooLarge`] for more than [`MAX_TEXT_CHARACTERS`] of text.
pub(crate) fn made(
    bytes: &[u8],
    layout: &BookLayout,
    held: &DocumentLimits,
) -> Result<Made, ArchiveRefusal> {
    let message = message::read(bytes, held).ok_or(ArchiveRefusal::NotAMail)?;
    let mail = message.mail;
    let mut seen = Seen {
        limits: held.xml,
        ..Seen::default()
    };
    let ids = message.files.iter().filter_map(|file| file.id.as_ref());
    seen.look(&mail, &crate::sort::set(ids.map(|id| format!("cid:{id}"))));

    let mut parts = Parts::default();
    let mut names = BTreeMap::new();
    let mut files: Vec<Option<EmbeddedFile>> = Vec::with_capacity(message.files.len());
    for (at, file) in message.files.into_iter().enumerate() {
        let mut is_on_a_page = false;
        let id = file.id.as_ref().map(|id| format!("cid:{id}"));
        if let Some(id) = id.filter(|id| seen.asked.contains(id) && !parts.0.contains_key(id)) {
            is_on_a_page |= is_drawn_from(&file);
            parts.0.insert(id, file.data.clone());
        }
        if seen.pictures.contains(&at) {
            is_on_a_page |= file.name.is_none();
            parts.0.insert(picture(at), file.data.clone());
        }
        let is_attached = file.is_attached || !is_on_a_page;
        files.push(is_attached.then(|| embedded(file, &mut names)));
    }

    let mut pages = Pages {
        layout,
        trees: seen.trees.into_iter(),
        files: &files,
        done: Vec::new(),
        characters: 0,
        most: held.formats.max_text_characters,
        dropped: 0,
        has_boxes: false,
    };
    pages.mail(&mail)?;
    let mut defects: Vec<_> = message.defects.into_iter().collect();
    if pages.dropped > 0 {
        defects.push((TranslationDefect::ControlDropped, pages.dropped));
    }
    let limits = held.texts(pages.characters);
    let (mut rule, mut faces) = (String::new(), "monospace".to_owned());
    if pages.has_boxes {
        let (name, face) = plain_text::boxes();
        rule = format!("@font-face {{ font-family: \"{name}\"; src: url(\"{name}\"); }}\n");
        faces = format!("\"{name}\", {faces}");
        parts.0.insert(name.to_owned(), face);
    }
    let sheet = SHEET.replace("SIZE", &format!("{:.2}", layout.font_size));
    Ok(Made {
        chapters: pages.done,
        sheet: rule + &sheet.replace("FACES", &faces),
        parts,
        limits,
        title: mail.field("Subject").map(str::to_owned),
        author: mail.field("From").map(str::to_owned),
        files: files.into_iter().flatten().collect(),
        defects,
    })
}

/// Whether a page of markup that asks for the file has it on it: a picture that is drawn,
/// a sheet, a face. What a link leads to is not.
fn is_drawn_from(file: &File) -> bool {
    let is_read = file.mime == "text/css" || file.mime.starts_with("font/");
    is_read || message::is_drawn(&file.data)
}

/// The file as the document has it, filed under a name that none of `names` is.
fn embedded(file: File, names: &mut BTreeMap<String, usize>) -> EmbeddedFile {
    let filename = file.name.unwrap_or_else(|| {
        let ending = ENDINGS.iter().find(|(mime, _)| *mime == file.mime);
        let ending = ending.map_or("bin", |(_, ending)| ending);
        format!("part-{}.{ending}", file.section)
    });
    let mut name = filename.clone();
    // As a folder has two files of a name: `report (2).pdf`.
    while let Some(count) = names.get_mut(&name) {
        *count += 1;
        let (stem, ending) = match filename.rfind('.').filter(|at| *at > 0) {
            Some(at) => filename.split_at(at),
            None => (filename.as_str(), ""),
        };
        name = format!("{stem} ({count}){ending}");
    }
    names.insert(name.clone(), 1);
    EmbeddedFile {
        name,
        filename,
        description: file.description,
        mime_type: Some(file.mime),
        created: file.created,
        modified: file.modified,
        data: file.data,
    }
}

/// What the name of a file that has none ends in, by its media type.
const ENDINGS: [(&str, &str); 16] = [
    ("application/json", "json"),
    ("application/pdf", "pdf"),
    ("application/pgp-signature", "asc"),
    ("application/pkcs7-mime", "p7m"),
    ("application/pkcs7-signature", "p7s"),
    ("application/xml", "xml"),
    ("application/zip", "zip"),
    ("image/gif", "gif"),
    ("image/jpeg", "jpg"),
    ("image/png", "png"),
    ("image/svg+xml", "svg"),
    ("message/delivery-status", "txt"),
    ("message/rfc822", "eml"),
    ("text/calendar", "ics"),
    ("text/csv", "csv"),
    ("text/html", "html"),
];

/// What the pages of a mail are to show, looked through before they are made.
#[derive(Default)]
struct Seen {
    /// Its markup, each document of it read, in their order.
    trees: Vec<HtmlTree>,
    /// The parts that it asks for by their ids.
    asked: BTreeSet<String>,
    /// The files that are shown as pictures without its asking for them.
    pictures: BTreeSet<usize>,
    /// What each document of markup is read under.
    limits: XmlLimits,
}

impl Seen {
    /// Looks through a message and those in it, of whose files `ids` are.
    fn look(&mut self, mail: &Mail, ids: &BTreeSet<String>) {
        for shown in &mail.shown {
            match shown {
                Shown::Markup(markup) => {
                    let tree = HtmlTree::read_within(markup, &self.limits);
                    if !ids.is_empty() {
                        self.ask(&tree, ids);
                    }
                    self.trees.push(tree);
                }
                Shown::Picture(at) => {
                    self.pictures.insert(*at);
                }
                Shown::Message(mail) => self.look(mail, ids),
                Shown::Text(_) => {}
            }
        }
    }

    /// Adds what a document of markup asks for: in its elements' attributes, but for
    /// where a link leads, and in its sheets.
    fn ask(&mut self, tree: &HtmlTree, ids: &BTreeSet<String>) {
        let mut left = Vec::from_iter(tree.root());
        while let Some(node) = left.pop() {
            left.extend(tree.children(node));
            if let Some(text) = tree.text(node) {
                let around = tree.parent(node).and_then(|parent| tree.name(parent));
                if around == Some("style") {
                    self.ask_for(text, ids);
                }
                continue;
            }
            let is_a_link = matches!(tree.name(node), Some("a" | "area"));
            for name in ["src", "srcset", "background", "style", "href"] {
                if let Some(value) = tree.attribute(node, name) {
                    if !(is_a_link && name == "href") {
                        self.ask_for(value, ids);
                    }
                }
            }
        }
    }

    /// Adds each part that a `cid:` in `text` names, up to what a URL has none of.
    fn ask_for(&mut self, text: &str, ids: &BTreeSet<String>) {
        let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ',');
        for word in text.split(ends) {
            let at = word.to_ascii_lowercase().find("cid:");
            let named = at.and_then(|at| by_id(word.get(at..)?));
            self.asked.extend(named.filter(|id| ids.contains(id)));
        }
    }
}

/// The pages of a mail, as their markup is put together.
struct Pages<'m> {
    layout: &'m BookLayout,
    /// Its documents of markup that are not on pages yet.
    trees: std::vec::IntoIter<HtmlTree>,
    /// Its files, where they are attached.
    files: &'m [Option<EmbeddedFile>],
    done: Vec<(String, Dom)>,
    /// How many characters all its texts have.
    characters: usize,
    /// As many as they may.
    most: usize,
    /// How many control characters of them nothing was done for.
    dropped: usize,
    has_boxes: bool,
}

/// What goes on pages of its own: a document of markup, or none, and what of the message
/// stands before it and behind it.
#[derive(Default)]
struct Chapter<'m> {
    before: Vec<Block<'m>>,
    markup: Option<HtmlTree>,
    behind: Vec<Block<'m>>,
}

/// Something that is put on a page.
#[derive(Clone, Copy)]
enum Block<'m> {
    /// What stands at the head of a message.
    Head(&'m Mail),
    Text(&'m Text),
    Picture(usize),
}

impl<'m> Pages<'m> {
    /// Makes the pages of a message, and of those in it where they stand.
    fn mail(&mut self, mail: &'m Mail) -> Result<(), ArchiveRefusal> {
        let mut chapter = Chapter {
            before: vec![Block::Head(mail)],
            ..Chapter::default()
        };
        for shown in &mail.shown {
            let block = match shown {
                Shown::Markup(_) => {
                    if chapter.markup.is_some() {
                        self.end(mail, std::mem::take(&mut chapter))?;
                    }
                    chapter.markup = self.trees.next();
                    continue;
                }
                Shown::Message(inner) => {
                    self.end(mail, std::mem::take(&mut chapter))?;
                    self.mail(inner)?;
                    continue;
                }
                Shown::Text(text) => Block::Text(text),
                Shown::Picture(at) => Block::Picture(*at),
            };
            match chapter.markup {
                Some(_) => chapter.behind.push(block),
                None => chapter.before.push(block),
            }
        }
        self.end(mail, chapter)
    }

    /// Makes the pages of what was put together so far, where that is anything.
    fn end(&mut self, mail: &Mail, chapter: Chapter<'m>) -> Result<(), ArchiveRefusal> {
        let is_nothing = chapter.before.is_empty() && chapter.behind.is_empty();
        if is_nothing && chapter.markup.is_none() {
            return Ok(());
        }
        // Markup that is nothing is an empty document, as where there is none.
        let markup = chapter.markup.and_then(|tree| Some((tree.body()?, tree)));
        let (body, mut tree, margins) = match markup {
            Some((body, tree)) => (body, tree, BODY_MARGINS),
            None => {
                let mut tree = HtmlTree::new();
                let body = tree.body().ok_or(ArchiveRefusal::Damaged)?;
                // It is set by nothing but what is put into it.
                let _ = tree.set_attribute(body, "style", "margin: 0");
                (body, tree, 0.0)
            }
        };
        for (place, blocks) in [(0, chapter.before), (usize::MAX, chapter.behind)] {
            if blocks.is_empty() {
                continue;
            }
            let class = [("class", "tinker-mail")];
            let around = tree.put_element(body, place, "div", &class, None);
            for block in blocks {
                self.block(&mut tree, around, block, margins)?;
            }
        }
        self.done.push((mail.section.clone(), tree.dom()));
        Ok(())
    }

    /// Puts something into a document whose margins take this much of its lines' room.
    fn block(
        &mut self,
        tree: &mut HtmlTree,
        around: HtmlNode,
        block: Block<'m>,
        margins: f64,
    ) -> Result<(), ArchiveRefusal> {
        match block {
            Block::Head(mail) => self.head(tree, around, mail),
            Block::Text(text) => self.text(tree, around, text, margins),
            Block::Picture(at) => {
                let part = ours(tree, around, "div", "part", None);
                let (class, source) = ("tinker-mail picture", picture(at));
                let attributes = [("class", class), ("src", source.as_str()), ("alt", "")];
                tree.put_element(part, usize::MAX, "img", &attributes, None);
                Ok(())
            }
        }
    }

    fn head(
        &mut self,
        tree: &mut HtmlTree,
        around: HtmlNode,
        mail: &Mail,
    ) -> Result<(), ArchiveRefusal> {
        let own = mail
            .files
            .iter()
            .filter_map(|at| self.files.get(*at)?.as_ref());
        let files = own.map(|file| file.filename.as_str()).collect::<Vec<_>>();
        let files = (!files.is_empty()).then(|| ("Attachments", files.join(", ")));
        let fields = mail.fields.iter().chain(&files);
        let mut head = None;
        for (name, said) in fields {
            self.spend(said.chars().count())?;
            let head = *head.get_or_insert_with(|| ours(tree, around, "div", "head", None));
            let line = ours(tree, head, "p", "field", None);
            ours(tree, line, "b", "name", Some(&format!("{name}: ")));
            tree.put_text(line, said);
        }
        Ok(())
    }

    /// Sets a text: each stretch of it beside as many bars as it is quoted deep, and, where
    /// its lines are as they were typed, in the size that has the most of them fit.
    fn text(
        &mut self,
        tree: &mut HtmlTree,
        around: HtmlNode,
        text: &Text,
        margins: f64,
    ) -> Result<(), ArchiveRefusal> {
        let mut size = self.layout.font_size;
        let mut typed = Vec::with_capacity(text.stretches.len());
        for (depth, lines) in &text.stretches {
            let bars = (*depth).min(MOST_BARS);
            let lines = Typed::of(lines, self.most)?;
            self.spend(lines.characters())?;
            self.dropped += lines.dropped();
            self.has_boxes |= lines.has_boxes();
            if !text.is_flowed {
                let (width, height) = self.layout.page;
                size = size.min(lines.size(&BookLayout {
                    page: (width - margins, height),
                    ..*self.layout
                }));
            }
            typed.push((bars, lines));
        }
        let size = format!("font-size: {size:.2}pt !important");
        let part = ours(tree, around, "div", "part", None);
        for (nth, (bars, text)) in typed.iter().enumerate() {
            let mut inside = part;
            for _ in 0..*bars {
                inside = ours(tree, inside, "div", "quoted", None);
            }
            for (at, page) in text.pages().enumerate() {
                // A page of the text's own begins a page, and one that nothing is on is
                // one.
                let blank = [String::new()];
                let blocks = if page.is_empty() { &blank[..] } else { page };
                for (nth, lines) in blocks.iter().enumerate() {
                    let class = match at > 0 && nth == 0 {
                        true => "tinker-mail text next",
                        false => "tinker-mail text",
                    };
                    let attributes = [("class", class), ("style", size.as_str())];
                    tree.put_element(inside, usize::MAX, "div", &attributes, Some(lines));
                }
            }
            // The blank lines that part it from what is quoted otherwise.
            if nth + 1 < typed.len() && text.blank() > 0 {
                self.spend(text.blank())?;
                let attributes = [("class", "tinker-mail text"), ("style", size.as_str())];
                let lines = "\n".repeat(text.blank());
                tree.put_element(inside, usize::MAX, "div", &attributes, Some(&lines));
            }
        }
        Ok(())
    }

    /// Adds to how many characters there are of texts.
    fn spend(&mut self, characters: usize) -> Result<(), ArchiveRefusal> {
        self.characters += characters;
        match self.characters > self.most {
            true => Err(ArchiveRefusal::TooLarge),
            false => Ok(()),
        }
    }
}

/// Puts an element that is set by [`SHEET`]'s rule for `what` behind all that is in
/// `parent`.
fn ours(
    tree: &mut HtmlTree,
    parent: HtmlNode,
    name: &str,
    what: &str,
    text: Option<&str>,
) -> HtmlNode {
    let class = format!("tinker-mail {what}");
    tree.put_element(parent, usize::MAX, name, &[("class", &class)], text)
}

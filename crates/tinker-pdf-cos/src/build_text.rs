//! Annotated content text, read: the operators of a page's content (7.8.2) as
//! they are typed, and in comments what a page has beside them, which is its
//! media box and rotation and the fonts and images its operators name.
//! [`crate::DocumentBuilder::add_content_text`] makes pages of it.
//!
//! Feature documentation: `docs/features/creation.md`, *Pages from text*,
//! which states each directive.
//!
//! A reader passes over what it does not understand in a content stream and
//! mends what it half understands, so a slip of the pen would be a page with
//! something missing and no word of it. Here each is an error naming its line,
//! found before anything of the text reaches the document.

use core::fmt;
use core::ops::Range;
use std::collections::{BTreeMap, BTreeSet};

use crate::build::{box_between, ArchivalRefusal};
use crate::lexer::{is_regular, is_whitespace, Lexer, Token, TokenKind};
use crate::limits::MAX_DICT_ENTRIES;
use crate::object::PdfString;
use crate::operators::{entries, inline_image_close, Takes};
use crate::warn::{WarningKind, WarningSink};

/// What a comment begins with that is a directive.
const MARK: &[u8] = b"%@";

/// The directives, and what each takes.
const DIRECTIVES: [(&str, &str); 6] = [
    ("page", "nothing"),
    (
        "media",
        "four numbers, the corners of a box that has an area",
    ),
    ("rotate", "a multiple of 90"),
    (
        "font",
        "a resource name, and a standard font's name or a file: a string, and after it, where \
         they are wanted, the number of a face in it and /WinAnsiEncoding or /Identity-H",
    ),
    (
        "cjk",
        "a resource name, the font's name, /GB1, /CNS1, /Japan1 or /Korea1, the number of its \
         supplement, and /Serif where it has serifs",
    ),
    ("image", "a resource name and a file, which is a string"),
];

/// The standard fonts (9.6.2.2), by the names a document knows them by.
const STANDARD: [&str; 14] = [
    "Times-Roman",
    "Times-Bold",
    "Times-Italic",
    "Times-BoldItalic",
    "Helvetica",
    "Helvetica-Bold",
    "Helvetica-Oblique",
    "Helvetica-BoldOblique",
    "Courier",
    "Courier-Bold",
    "Courier-Oblique",
    "Courier-BoldOblique",
    "Symbol",
    "ZapfDingbats",
];

/// Why a content text makes no pages, and where in it
/// ([`crate::DocumentBuilder::add_content_text`]).
///
/// Where whoever wrote the text has to look:
///
/// ```
/// use tinker_pdf_cos::{ContentTextError, ContentTextProblem, DocumentBuilder};
///
/// let text = b"%@media 0 0 200 100\n%@page\nq 20 20 160 60 re S\n";
/// let mut builder = DocumentBuilder::new();
/// let Err(error) = builder.add_content_text_with(text, &[]) else {
///     return Err("it was taken".into());
/// };
/// let ContentTextError { line, problem } = &error;
/// assert_eq!(*line, 3); // The page ends there, and its `q` has not.
/// assert_eq!(*problem, ContentTextProblem::NotEnded { operator: "q".to_string() });
/// assert_eq!(format!("line {line}: {problem}"), error.to_string());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ContentTextError {
    /// The line, of which the first is 1. A carriage return, a line feed, and
    /// the one followed by the other each end one (7.2.3).
    pub line: usize,
    /// What is wrong there.
    pub problem: ContentTextProblem,
}

/// What is wrong with a content text. Bytes that are no UTF-8 are named with
/// U+FFFD in their place.
///
/// Which of a text's slips somebody else has to see to, who has the files that it names:
///
/// ```
/// use tinker_pdf_cos::{ContentTextProblem, DocumentBuilder};
///
/// let is_a_file = |problem: &ContentTextProblem| {
///     matches!(problem, ContentTextProblem::File { .. } | ContentTextProblem::Image { .. })
/// };
/// let mut builder = DocumentBuilder::new();
/// let mut slip = |text: &str| {
///     let text = format!("%@media 0 0 200 100\n{text}");
///     builder.add_content_text_with(text.as_bytes(), &[]).err().map(|error| error.problem)
/// };
/// let no_file = slip("%@image /Photo (photo.png)\n/Photo Do").ok_or("it was taken")?;
/// let no_operator = slip("20 20 160 60 box").ok_or("it was taken")?;
/// assert!(is_a_file(&no_file) && !is_a_file(&no_operator));
/// assert_eq!(no_operator, ContentTextProblem::UnknownOperator { operator: "box".to_string() });
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ContentTextProblem {
    /// The text has no page: no `%@page`, and no operator.
    ///
    /// Remedy: begin the text's pages with `%@page`.
    NoPage,
    /// A comment begins with `%@` and then names no directive.
    ///
    /// Remedy: correct the directive's name, or write the comment without the
    /// `@`.
    UnknownDirective {
        /// What it names, which may be nothing.
        name: String,
    },
    /// A directive has other arguments than it takes.
    ///
    /// Remedy: give the directive the arguments that
    /// `docs/features/creation.md` has for it.
    Arguments {
        /// The directive, without its `%@`.
        directive: &'static str,
        /// What it takes, in words.
        takes: &'static str,
    },
    /// A directive says over again what one before it said for the same page.
    ///
    /// Remedy: say it once a page.
    SaidTwice {
        /// The directive, and the resource it is for where it is for one.
        directive: String,
    },
    /// The page has no media box: no `%@media` stands on it or before it.
    ///
    /// Remedy: give the page its size with `%@media` and four numbers.
    NoMediaBox,
    /// What stands there reads only when it is mended, in the way named.
    Mended(WarningKind),
    /// No operator of a page's content has the name (Annex A), and no
    /// compatibility section it could stand in is open (7.8.2).
    ///
    /// Remedy: correct the operator, or put it between `BX` and `EX` where it
    /// is meant for another reader.
    UnknownOperator {
        /// The name.
        operator: String,
    },
    /// An operator has other operands than it takes.
    ///
    /// Remedy: give the operator the operands that ISO 32000-2 Annex A lists
    /// for it.
    Operands {
        /// The operator.
        operator: String,
        /// What it takes, in words.
        takes: &'static str,
    },
    /// The page ends after operands that no operator takes.
    ///
    /// Remedy: end the page with the operator that those operands are for, or
    /// leave them out.
    NoOperator,
    /// An operator ends what nothing began: a `Q` without a `q`, an `ET`
    /// without a `BT`, an `EMC` without a `BMC` or `BDC`, an `EX` without a
    /// `BX`.
    ///
    /// Remedy: write the operator that begins it before, or leave this one out.
    NotBegun {
        /// The operator.
        operator: String,
    },
    /// The page ends, or for a `BT` another begins, before what an operator
    /// began has ended.
    ///
    /// Remedy: write the operator that ends it.
    NotEnded {
        /// The operator.
        operator: String,
    },
    /// An inline image (8.9.7) is not `BI`, pairs of a key and a value, `ID`,
    /// data and `EI`.
    ///
    /// Remedy: write the image as `BI`, its pairs, `ID`, one space, its data
    /// and `EI`.
    InlineImage,
    /// An operator names a resource that no directive gives and the document
    /// does not have.
    ///
    /// Remedy: name the resource with a directive before the page's content.
    UnknownResource {
        /// The resources it would be among (7.8.3, Table 33): `Font`, say.
        category: &'static str,
        /// Its name.
        name: String,
    },
    /// The page has more resources of one kind than a reader takes from one
    /// dictionary.
    ///
    /// Remedy: spread the content over more pages.
    TooManyResources {
        /// The dictionary it would be (7.8.3, Table 33): `Font`, say.
        category: &'static str,
    },
    /// The caller has no such file.
    ///
    /// Remedy: give the path as the text has it from where it lies, or correct
    /// it.
    File {
        /// The file, as the text names it.
        file: String,
        /// What the caller said of it.
        reason: String,
    },
    /// A font no document can be given.
    ///
    /// Remedy: name a TrueType or an OpenType file that is whole, or one of the
    /// standard 14.
    Font {
        /// The font, or the file it would be from, as the text names it.
        font: String,
        /// Why.
        reason: String,
    },
    /// An image no document can be given.
    ///
    /// Remedy: name a picture of a format that a document holds, and that is
    /// whole.
    Image {
        /// The file, as the text names it.
        file: String,
        /// Why.
        reason: String,
    },
    /// The archival profile the document is written under does not admit it.
    Refused(ArchivalRefusal),
}

impl fmt::Display for ContentTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.problem)
    }
}

impl std::error::Error for ContentTextError {}

impl fmt::Display for ContentTextProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentTextProblem::NoPage => f.write_str("the text has no page"),
            ContentTextProblem::UnknownDirective { name } => {
                write!(f, "%@{name} is no directive")
            }
            ContentTextProblem::Arguments { directive, takes } => {
                write!(f, "%@{directive} takes {takes}")
            }
            ContentTextProblem::SaidTwice { directive } => {
                write!(f, "%@{directive} is on this page already")
            }
            ContentTextProblem::NoMediaBox => {
                f.write_str("the page has no media box, which %@media gives it")
            }
            ContentTextProblem::Mended(kind) => {
                write!(f, "this reads only when it is mended ({kind})")
            }
            ContentTextProblem::UnknownOperator { operator } => {
                write!(f, "{operator} is no operator of a page's content")
            }
            ContentTextProblem::Operands { operator, takes } => {
                write!(f, "{operator} takes {takes}")
            }
            ContentTextProblem::NoOperator => {
                f.write_str("the page ends after these operands, and no operator takes them")
            }
            ContentTextProblem::NotBegun { operator } => {
                write!(f, "{operator} ends what nothing began")
            }
            ContentTextProblem::NotEnded { operator } => {
                write!(f, "what {operator} begins here is not ended")
            }
            ContentTextProblem::InlineImage => f.write_str(
                "an inline image is BI, pairs of a key and a value, ID, its data, and EI",
            ),
            ContentTextProblem::UnknownResource { category, name } => {
                write!(f, "/{name} is no {category} resource of this page")
            }
            ContentTextProblem::TooManyResources { category } => write!(
                f,
                "the page has more than the {MAX_DICT_ENTRIES} {category} resources a \
                 dictionary is read to"
            ),
            ContentTextProblem::File { file, reason } => {
                write!(f, "the file {file} cannot be read: {reason}")
            }
            ContentTextProblem::Font { font, reason } => {
                write!(f, "{font} is no font for this document: {reason}")
            }
            ContentTextProblem::Image { file, reason } => {
                write!(f, "{file} is no image for this document: {reason}")
            }
            ContentTextProblem::Refused(refusal) => write!(f, "{refusal}"),
        }
    }
}

/// A problem, and the byte of the text it is at.
pub(crate) type Fault = (usize, ContentTextProblem);

/// The error `fault` is, of `text`.
pub(crate) fn error_in(text: &[u8], (at, problem): Fault) -> ContentTextError {
    let before = text.iter().zip(text.iter().skip(1).map(Some).chain([None]));
    let ends = before.take(at).filter(|(byte, next)| match byte {
        b'\n' => true,
        b'\r' => *next != Some(&b'\n'),
        _ => false,
    });
    ContentTextError {
        line: ends.count() + 1,
        problem,
    }
}

/// The dictionaries of a page's resources that its operators name things in
/// (7.8.3, Table 33).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Category {
    Font,
    XObject,
    ExtGState,
    Shading,
    ColorSpace,
    Pattern,
    Properties,
}

impl Category {
    /// Its key.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Category::Font => "Font",
            Category::XObject => "XObject",
            Category::ExtGState => "ExtGState",
            Category::Shading => "Shading",
            Category::ColorSpace => "ColorSpace",
            Category::Pattern => "Pattern",
            Category::Properties => "Properties",
        }
    }
}

/// Where a font of a text is from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FontSource {
    /// One of the standard 14, by its name.
    Standard(&'static str),
    /// A file.
    File {
        file: String,
        /// Which face of it.
        face: u32,
        /// Whether what is shown in it are its glyphs' numbers, two bytes
        /// each, and not characters of one byte.
        glyphs: bool,
    },
    /// A CJK font a reader has and the document does not.
    Cjk {
        name: String,
        ordering: String,
        supplement: u32,
        serifs: bool,
    },
}

/// What a directive says of the page it stands on, and of those after it until
/// another says it anew.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Directive {
    /// The media box: its lower-left corner, and its upper-right.
    Media([f64; 4]),
    /// The degrees the page is turned by.
    Rotate(i64),
    /// The font a resource name stands for.
    Font(Vec<u8>, FontSource),
    /// The file whose image a resource name stands for.
    Image(Vec<u8>, String),
}

/// What an operator begins, and another ends.
#[derive(Clone, Copy)]
enum Scope {
    /// `q` to `Q` (8.4.2).
    Saved,
    /// `BT` to `ET` (9.4.1).
    Text,
    /// `BMC` or `BDC` to `EMC` (14.6.1).
    Marked,
    /// `BX` to `EX` (7.8.2).
    Compatibility,
}

/// A page of a text; or what stands before its first `%@page`, which is one
/// where an operator is in it.
#[derive(Debug, Default)]
pub(crate) struct Section {
    /// Whether it is a page.
    pub(crate) page: bool,
    /// Where the page begins: its `%@page`, or its first operator.
    pub(crate) at: usize,
    /// What its directives say, and where each is.
    pub(crate) directives: Vec<(usize, Directive)>,
    /// The resources its operators name, and where each is named first.
    pub(crate) names: BTreeMap<(Category, Vec<u8>), usize>,
    /// Its content: the text without the directives.
    pub(crate) content: Vec<u8>,
}

/// The pages `text` is, each with what its directives say and its content.
pub(crate) fn read(text: &[u8]) -> Result<Vec<Section>, Fault> {
    let from = match text.strip_prefix(b"\xEF\xBB\xBF") {
        Some(_) => 3,
        None => 0,
    };
    Reader {
        text,
        lexer: Lexer::at(text, from as u64),
        sink: WarningSink::new(),
        sections: Vec::new(),
        section: Section::default(),
        from,
        cuts: Vec::new(),
        said: BTreeSet::new(),
        operands: Vec::new(),
        begun: Default::default(),
        image: None,
    }
    .read()
}

/// A text part way read.
struct Reader<'a> {
    text: &'a [u8],
    lexer: Lexer<'a>,
    sink: WarningSink,
    sections: Vec<Section>,
    /// The section being read, where its text begins, and the directives cut
    /// out of that.
    section: Section,
    from: usize,
    cuts: Vec<Range<usize>>,
    /// The directives of the section, each with the resource it is for.
    said: BTreeSet<(&'static str, Vec<u8>)>,
    /// The operands no operator has come after yet.
    operands: Vec<Token>,
    /// The operators whose end has not come yet, by what they begin, and where
    /// each is. A marked-content sequence may overlap a save (14.6.1), so each
    /// kind ends its own.
    begun: [Vec<(&'a [u8], usize)>; 4],
    /// Where the inline image is that is being read.
    image: Option<usize>,
}

impl<'a> Reader<'a> {
    fn read(mut self) -> Result<Vec<Section>, Fault> {
        loop {
            let token = self.token()?;
            match token.kind {
                TokenKind::Eof => break,
                TokenKind::Unknown => {
                    let at = place(token.start);
                    let name = self.spelled(&token);
                    self.operator(name, at)?;
                }
                _ => self.operands.push(token),
            }
        }
        self.end(self.text.len())?;
        if !self.sections.iter().any(|section| section.page) {
            return Err((self.text.len(), ContentTextProblem::NoPage));
        }
        Ok(self.sections)
    }

    /// The bytes `token` is spelled with.
    fn spelled(&self, token: &Token) -> &'a [u8] {
        let span = place(token.start)..place(token.end);
        self.text.get(span).unwrap_or_default()
    }

    /// The next token, with the directives before it read.
    fn token(&mut self) -> Result<Token, Fault> {
        let mut at = place(self.lexer.offset());
        let token = self.lexer.next_token(&mut self.sink);
        while let Some(comment) = comment_in(self.text, at..place(token.start)) {
            at = comment.end;
            let text = self.text.get(comment.clone()).unwrap_or_default();
            if text.starts_with(MARK) {
                self.directive(comment)?;
            }
        }
        mended(&self.sink)?;
        Ok(token)
    }

    /// Reads the directive `comment` is.
    fn directive(&mut self, comment: Range<usize>) -> Result<(), Fault> {
        let at = comment.start;
        // The directive is the whole of what is lexed, so that nothing of it
        // runs on past its line.
        let line = self.text.get(..comment.end).unwrap_or(self.text);
        let rest = line.get(at + MARK.len()..).unwrap_or_default();
        let length = rest.iter().take_while(|byte| is_regular(**byte)).count();
        let (name, _) = rest.split_at(length);
        let known = DIRECTIVES
            .iter()
            .find(|(known, _)| known.as_bytes() == name);
        let Some((directive, takes)) = known.copied() else {
            let name = words(name);
            return Err((at, ContentTextProblem::UnknownDirective { name }));
        };

        let mut lexer = Lexer::at(line, (at + MARK.len() + length) as u64);
        let mut sink = WarningSink::new();
        let mut arguments = Vec::new();
        loop {
            let token = lexer.next_token(&mut sink);
            if token.is_eof() {
                break;
            }
            arguments.push(token.kind);
        }
        mended(&sink)?;
        let unlike = || (at, ContentTextProblem::Arguments { directive, takes });

        if directive == "page" {
            if !arguments.is_empty() {
                return Err(unlike());
            }
            if let Some(image) = self.image {
                return Err((image, ContentTextProblem::InlineImage));
            }
            self.end(at)?;
            self.section.page = true;
            self.section.at = at;
            self.from = comment.end;
            return Ok(());
        }
        let said = match (directive, arguments.as_slice()) {
            ("media", arguments) => corners(arguments).map(Directive::Media),
            ("rotate", [TokenKind::Int(degrees)]) if degrees % 90 == 0 => {
                Some(Directive::Rotate(*degrees))
            }
            ("font", [TokenKind::Name(resource), TokenKind::Name(font)]) => {
                let standard = STANDARD.iter().find(|name| name.as_bytes() == font);
                let Some(standard) = standard else {
                    let font = words(font);
                    let reason = "it is none of the 14 standard fonts, and a file is named in a \
                                  string"
                        .to_owned();
                    return Err((at, ContentTextProblem::Font { font, reason }));
                };
                let font = FontSource::Standard(standard);
                Some(Directive::Font(resource.clone(), font))
            }
            ("font", [TokenKind::Name(resource), TokenKind::String(file), rest @ ..]) => {
                font_file(file, rest).map(|font| Directive::Font(resource.clone(), font))
            }
            ("cjk", [TokenKind::Name(resource), rest @ ..]) => {
                cjk_font(rest).map(|font| Directive::Font(resource.clone(), font))
            }
            ("image", [TokenKind::Name(resource), TokenKind::String(file)]) => {
                file_name(file).map(|file| Directive::Image(resource.clone(), file))
            }
            _ => None,
        };
        let said = said.ok_or_else(unlike)?;

        // What a page can be told once: a name stands for one font, whichever
        // directive says which.
        let (kind, resource) = match &said {
            Directive::Media(_) => ("media", None),
            Directive::Rotate(_) => ("rotate", None),
            Directive::Font(resource, _) => ("font", Some(resource)),
            Directive::Image(resource, _) => ("image", Some(resource)),
        };
        let once = (kind, resource.cloned().unwrap_or_default());
        if !self.said.insert(once) {
            let directive = match resource {
                Some(resource) => format!("{directive} /{}", words(resource)),
                None => directive.to_owned(),
            };
            return Err((at, ContentTextProblem::SaidTwice { directive }));
        }
        self.section.directives.push((at, said));
        self.cuts.push(comment);
        Ok(())
    }

    /// Reads the operator `name`, whose operands are those since the last.
    fn operator(&mut self, name: &'a [u8], at: usize) -> Result<(), Fault> {
        if !self.section.page {
            self.section.page = true;
            self.section.at = at;
        }
        let operands = std::mem::take(&mut self.operands);
        let unlike = |takes| {
            let operator = words(name);
            (at, ContentTextProblem::Operands { operator, takes })
        };
        if name == b"BI" {
            if !operands.is_empty() {
                return Err(unlike(Takes::Nothing.words()));
            }
            return self.inline_image(at);
        }
        let Some(takes) = Takes::of(name) else {
            // 7.8.2: what is between `BX` and `EX` may be of a later version
            // than whoever reads it knows, and is passed over if it is.
            if !self.begun(Scope::Compatibility).is_empty() {
                return Ok(());
            }
            let operator = words(name);
            return Err((at, ContentTextProblem::UnknownOperator { operator }));
        };
        if !takes.admits(&operands) {
            return Err(unlike(takes.words()));
        }
        self.names_of(name, &operands, at);

        let (scope, ends) = match name {
            b"q" => (Scope::Saved, false),
            b"BT" => (Scope::Text, false),
            b"BMC" | b"BDC" => (Scope::Marked, false),
            b"BX" => (Scope::Compatibility, false),
            b"Q" => (Scope::Saved, true),
            b"ET" => (Scope::Text, true),
            b"EMC" => (Scope::Marked, true),
            b"EX" => (Scope::Compatibility, true),
            _ => return Ok(()),
        };
        let begun = self.begun(scope);
        if ends {
            let operator = words(name);
            let ended = begun.pop().map(|_| ());
            return ended.ok_or((at, ContentTextProblem::NotBegun { operator }));
        }
        // 9.4.1: a text object does not begin inside another.
        if let (Scope::Text, Some((_, first))) = (scope, begun.first()) {
            return Err(not_ended(name, *first));
        }
        begun.push((name, at));
        Ok(())
    }

    /// The operators that have begun a `scope` that has not ended.
    fn begun(&mut self, scope: Scope) -> &mut Vec<(&'a [u8], usize)> {
        let [saved, text, marked, compatibility] = &mut self.begun;
        match scope {
            Scope::Saved => saved,
            Scope::Text => text,
            Scope::Marked => marked,
            Scope::Compatibility => compatibility,
        }
    }

    /// Keeps the resource the operator `name` names among its `operands`.
    fn names_of(&mut self, name: &[u8], operands: &[Token], at: usize) {
        let (category, operand) = match name {
            b"Tf" => (Category::Font, operands.first()),
            b"Do" => (Category::XObject, operands.first()),
            b"gs" => (Category::ExtGState, operands.first()),
            b"sh" => (Category::Shading, operands.first()),
            b"CS" | b"cs" => (Category::ColorSpace, operands.first()),
            b"SCN" | b"scn" => (Category::Pattern, operands.last()),
            b"BDC" | b"DP" => (Category::Properties, operands.get(1)),
            _ => return,
        };
        if let Some(TokenKind::Name(resource)) = operand.map(|operand| &operand.kind) {
            // 8.6.8: these name families of colour spaces, and no resource.
            let family = matches!(
                resource.as_slice(),
                b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern"
            );
            if category != Category::ColorSpace || !family {
                self.name(category, resource, at);
            }
        }
    }

    fn name(&mut self, category: Category, resource: &[u8], at: usize) {
        let named = (category, resource.to_vec());
        self.section.names.entry(named).or_insert(at);
    }

    /// Reads the rest of the inline image whose `BI` is at `at` (8.9.7).
    fn inline_image(&mut self, at: usize) -> Result<(), Fault> {
        let unlike = (at, ContentTextProblem::InlineImage);
        let from = place(self.lexer.offset());
        self.image = Some(at);
        let mut tokens = Vec::new();
        loop {
            let token = self.token()?;
            match token.kind {
                TokenKind::Unknown if self.spelled(&token) == b"ID" => break,
                TokenKind::Unknown | TokenKind::Eof => return Err(unlike),
                _ => tokens.push(token),
            }
        }
        self.image = None;
        let Some(dictionary) = entries(&tokens) else {
            return Err(unlike);
        };
        for (key, value) in dictionary {
            let ([value], b"CS" | b"ColorSpace") = (value, key) else {
                continue;
            };
            if let TokenKind::Name(space) = &value.kind {
                // Table 91's abbreviations with the names they are for.
                let family = matches!(
                    space.as_slice(),
                    b"DeviceGray" | b"G" | b"DeviceRGB" | b"RGB" | b"DeviceCMYK" | b"CMYK"
                );
                if !family {
                    self.name(Category::ColorSpace, space, at);
                }
            }
        }
        // As whoever draws the page finds the end, which an `EI` before the
        // data would be too.
        let rest = self.text.get(from..).unwrap_or_default();
        let end = inline_image_close(rest).map(|end| (from + end) as u64);
        match end.filter(|end| *end > self.lexer.offset()) {
            Some(end) => {
                self.lexer.seek(end);
                Ok(())
            }
            None => Err(unlike),
        }
    }

    /// Ends the section being read before `at`, and begins another.
    fn end(&mut self, at: usize) -> Result<(), Fault> {
        if let Some(operand) = self.operands.first() {
            return Err((place(operand.start), ContentTextProblem::NoOperator));
        }
        let left = self.begun.iter().filter_map(|begun| begun.first());
        if let Some((name, first)) = left.min_by_key(|(_, at)| *at) {
            return Err(not_ended(name, *first));
        }
        let mut content = Vec::new();
        for cut in self.cuts.drain(..) {
            content.extend_from_slice(self.text.get(self.from..cut.start).unwrap_or_default());
            self.from = cut.end;
        }
        content.extend_from_slice(self.text.get(self.from..at).unwrap_or_default());
        self.section.content = trimmed(&content).to_vec();
        self.sections.push(std::mem::take(&mut self.section));
        self.said.clear();
        Ok(())
    }
}

/// The error of the first thing `sink` was told was mended.
fn mended(sink: &WarningSink) -> Result<(), Fault> {
    match sink.warnings().first() {
        Some(warning) => Err((
            place(warning.offset),
            ContentTextProblem::Mended(warning.kind),
        )),
        None => Ok(()),
    }
}

fn not_ended(name: &[u8], at: usize) -> Fault {
    let operator = words(name);
    (at, ContentTextProblem::NotEnded { operator })
}

/// The first comment in `gap`, the white space between two tokens: from its
/// `%` to the end of its line (7.2.4).
fn comment_in(text: &[u8], gap: Range<usize>) -> Option<Range<usize>> {
    let space = text.get(gap.clone())?;
    let from = space.iter().position(|byte| *byte == b'%')?;
    let line = space.get(from..)?;
    let ends = line.iter().position(|byte| matches!(byte, b'\r' | b'\n'));
    let length = ends.unwrap_or(line.len());
    let start = gap.start + from;
    Some(start..start + length)
}

/// `text` without the white space at its ends.
fn trimmed(text: &[u8]) -> &[u8] {
    let inked = |byte: &u8| !is_whitespace(*byte);
    let from = text.iter().position(inked).unwrap_or(text.len());
    let to = text.iter().rposition(inked).map_or(from, |last| last + 1);
    text.get(from..to).unwrap_or_default()
}

/// A media box's corners, the lower left first (7.9.5).
fn corners(arguments: &[TokenKind]) -> Option<[f64; 4]> {
    let [x0, y0, x1, y1] = arguments else {
        return None;
    };
    let number = |argument: &TokenKind| match argument {
        TokenKind::Int(number) => Some(*number as f64),
        TokenKind::Real(number) => Some(*number),
        _ => None,
    };
    box_between([number(x0)?, number(y0)?, number(x1)?, number(y1)?])
}

/// The font of a file, by what is said after its name.
fn font_file(file: &PdfString, rest: &[TokenKind]) -> Option<FontSource> {
    let (face, rest) = match rest {
        [TokenKind::Int(face), rest @ ..] => (u32::try_from(*face).ok()?, rest),
        rest => (0, rest),
    };
    let glyphs = match rest {
        [] => false,
        [TokenKind::Name(encoding)] if encoding == b"WinAnsiEncoding" => false,
        [TokenKind::Name(encoding)] if encoding == b"Identity-H" => true,
        _ => return None,
    };
    let file = file_name(file)?;
    Some(FontSource::File { file, face, glyphs })
}

/// A CJK font, by what is said after the resource it is for.
fn cjk_font(arguments: &[TokenKind]) -> Option<FontSource> {
    let [TokenKind::Name(name), TokenKind::Name(ordering), TokenKind::Int(supplement), rest @ ..] =
        arguments
    else {
        return None;
    };
    let serifs = match rest {
        [] => false,
        [TokenKind::Name(serifs)] if serifs == b"Serif" => true,
        _ => return None,
    };
    let collections: [&[u8]; 4] = [b"GB1", b"CNS1", b"Japan1", b"Korea1"];
    collections
        .contains(&ordering.as_slice())
        .then_some(FontSource::Cjk {
            name: String::from_utf8(name.clone()).ok()?,
            ordering: String::from_utf8(ordering.clone()).ok()?,
            supplement: u32::try_from(*supplement).ok()?,
            serifs,
        })
}

/// The name of a file, which is UTF-8.
fn file_name(name: &PdfString) -> Option<String> {
    String::from_utf8(name.bytes.clone()).ok()
}

/// `bytes` as a message has them.
fn words(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// An offset into the text as an index of it.
fn place(at: u64) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

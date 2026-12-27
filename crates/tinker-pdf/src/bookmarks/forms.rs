//! Entries of an outline written as text and read from it ([`export`],
//! [`import`]), in both forms.

use std::fmt::{self, Write as _};

use tinker_pdf_content::serialize::json_string;
use tinker_pdf_cos::limits;

use crate::json::{self, Json, Value};
use crate::{DestKind, OutlineEntry, OutlineStyle, Target};

/// The version of the JSON object an outline is written as. It changes when a key
/// changes meaning or goes away; a new key does not change it.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, ImportDefect, OutlineFormat, OUTLINE_FORMAT_VERSION};
/// let text = |version: u32| {
///     format!(r#"{{"format":"tinker-pdf/outline","version":{version},"items":[]}}"#)
/// };
/// let read = |version: u32| bookmarks::import(&text(version), OutlineFormat::Json);
/// assert_eq!(read(OUTLINE_FORMAT_VERSION), Ok(vec![]));
/// let newer = read(OUTLINE_FORMAT_VERSION + 1).map_err(|error| error.defect);
/// assert_eq!(newer, Err(ImportDefect::Version));
/// ```
pub const OUTLINE_FORMAT_VERSION: u32 = 1;

/// What the JSON object says it is.
const FORMAT: &str = "tinker-pdf/outline";

/// The text form of an outline ([`export`], [`import`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutlineFormat {
    /// JSON (RFC 8259): one object of `format`, which is `tinker-pdf/outline`,
    /// `version` and `items`, an entry a line.
    ///
    /// An entry has its `title`, and what it says beside:
    ///
    /// - where it goes, one of `page`, counted from 0, `name`, and `uri`. A page
    ///   has a `view`, which is `Fit` where it is left out: `XYZ` with `left`,
    ///   `top` and `zoom`, `FitH` and `FitBH` with `top`, `FitV` and `FitBV` with
    ///   `left`, `FitR` with `left`, `bottom`, `right` and `top`, or `Fit` or
    ///   `FitB`. A number is `null`, or left out, for what a reader leaves as it
    ///   is; `FitR` has all of its. A name is bytes, each that is no printing
    ///   character of ASCII, and `%`, as `%` and two digits;
    /// - `color`, three numbers from 0 to 1, and `italic` and `bold`, `true`;
    /// - `items`, the entries under it, and `open`, `true` where they are shown.
    Json,
    /// Lines to be read and written by hand: an entry a line, further in than the
    /// one it is under. Here with ` → ` for each tab:
    ///
    /// ```text
    /// Preface → page 3
    /// Part one → bold → open
    ///   Beginnings → page 7 XYZ 72 640 null
    ///   Elsewhere → uri https://example.org/ → color 0 0 1
    /// Index → name index
    /// ```
    ///
    /// A line is the title and then what a tab each is before: `page` with its
    /// number, counted from 1, and its view; `name`, `uri`, `color`, `italic`,
    /// `bold` and `open`, each with what the JSON form has under that key, one
    /// after another. A title that is empty, begins or ends with a space, begins
    /// with a quotation mark or `{`, or has a control character in it is written
    /// as a string of JSON.
    ///
    /// What is read may be written more freely: the word `page` may be left out,
    /// and numbers at the end of a view that are `null`; tabs or any number of
    /// spaces are further in, as long as entries under the same one begin alike;
    /// and a line with nothing on it is none.
    Text,
}

impl OutlineFormat {
    /// The form `text` is in: JSON where it begins with a `{`, after any space, and
    /// lines otherwise, which [`export`] begins none of with one.
    ///
    /// ```
    /// # use tinker_pdf::bookmarks::{self, OutlineFormat};
    /// // Whatever somebody has kept an outline as.
    /// let read = |text: &str| bookmarks::import(text, OutlineFormat::of(text));
    /// let lines = read("Rivers\tpage 3\n")?;
    /// assert_eq!(OutlineFormat::of("Rivers\tpage 3\n"), OutlineFormat::Text);
    /// let object = bookmarks::export(&lines, OutlineFormat::Json);
    /// assert_eq!(OutlineFormat::of(&object), OutlineFormat::Json);
    /// assert_eq!(read(&object)?, lines);
    /// # Ok::<(), tinker_pdf::bookmarks::ImportError>(())
    /// ```
    #[must_use]
    pub fn of(text: &str) -> OutlineFormat {
        let begins = text.strip_prefix('\u{FEFF}').unwrap_or(text).trim_start();
        match begins.starts_with('{') {
            true => OutlineFormat::Json,
            false => OutlineFormat::Text,
        }
    }
}

/// Why a text is no outline ([`import`]).
///
/// ```
/// # use tinker_pdf::bookmarks::{self, ImportDefect, ImportError, OutlineFormat};
/// // What somebody is told whose third line is no entry.
/// let typed = "Rivers\tpage 3\nLakes\tpage 9\nSeas\tpage zero\n";
/// let ImportError { line, defect } =
///     bookmarks::import(typed, OutlineFormat::Text).err().ok_or("it reads")?;
/// assert_eq!((line, defect), (3, ImportDefect::Value("page".to_string())));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportError {
    /// The line it is none on, counted from 1.
    pub line: u32,
    /// What is wrong there.
    pub defect: ImportDefect,
}

/// What is wrong on a line that is no part of an outline ([`ImportError`]).
///
/// ```
/// # use tinker_pdf::bookmarks::{self, ImportDefect, OutlineFormat};
/// let wrong = |typed: &str| {
///     bookmarks::import(typed, OutlineFormat::Text).err().map(|error| error.defect)
/// };
/// assert_eq!(wrong("Rivers\tpage 3\turi https://example.com/\n"), Some(ImportDefect::TwoTargets));
/// assert_eq!(wrong("Rivers\tbold\tbold\n"), Some(ImportDefect::Twice("bold".to_string())));
/// let further_out = "Rivers\n    Long ones\n  Short ones\n";
/// assert_eq!(wrong(further_out), Some(ImportDefect::Indentation));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportDefect {
    /// It is no JSON, or a title is no string of JSON: what was to be there.
    ///
    /// Remedy: write on that line what the form asks for there.
    Syntax(String),
    /// The object is not of `format` `tinker-pdf/outline`.
    ///
    /// Remedy: give what `bookmarks` wrote, or state the `format`.
    NotAnOutline,
    /// The object is of another version than [`OUTLINE_FORMAT_VERSION`].
    ///
    /// Remedy: write the outline out again with this version of the engine.
    Version,
    /// An entry has no title.
    ///
    /// Remedy: give the entry a title.
    NoTitle,
    /// The key of an entry, or the word a field of a line begins with, is none
    /// there is, or none that goes with the others: `left` beside a `view` of
    /// `Fit`.
    ///
    /// Remedy: correct the word, or leave it out.
    Unknown(String),
    /// What is under the key, or after the word, is not what is to be there: a
    /// colour outside its range, a page before the first, a URI that is none.
    ///
    /// Remedy: give a value of the kind that is asked for.
    Value(String),
    /// The key, or the word, is there twice.
    ///
    /// Remedy: say it once.
    Twice(String),
    /// The entry goes to two places.
    ///
    /// Remedy: give the entry one target.
    TwoTargets,
    /// The line is less far in than the one before and as far as none that is
    /// over that.
    ///
    /// Remedy: indent the line as far as the entries that it stands beside.
    Indentation,
    /// It is deeper in the outline than [`Document::outline`] reads.
    ///
    /// [`Document::outline`]: crate::Document::outline
    ///
    /// Remedy: write the outline with fewer levels.
    TooDeep,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.defect {
            ImportDefect::Syntax(what) => write!(f, "{what} was to be there"),
            ImportDefect::NotAnOutline => write!(f, "it is no object of the format {FORMAT}"),
            ImportDefect::Version => {
                write!(f, "it is no version {OUTLINE_FORMAT_VERSION} of an outline")
            }
            ImportDefect::NoTitle => f.write_str("an entry has no title"),
            ImportDefect::Unknown(key) => write!(f, "there is no `{key}` here"),
            ImportDefect::Value(key) => write!(f, "`{key}` cannot be that"),
            ImportDefect::Twice(key) => write!(f, "`{key}` is there twice"),
            ImportDefect::TwoTargets => f.write_str("the entry goes to two places"),
            ImportDefect::Indentation => f.write_str("it is as far in as no entry over it"),
            ImportDefect::TooDeep => f.write_str("it is deeper than an outline goes"),
        }
    }
}

impl std::error::Error for ImportError {}

/// `entries` as text in `format`, which [`import`] reads as the same entries.
///
/// A space in a URI is `%20` in them, and a number that is none, which no outline
/// is written with, one a reader leaves as it is.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::{DestKind, OutlineEntry, OutlineStyle, Target};
/// let long = OutlineEntry {
///     title: "Long ones".to_string(),
///     target: Some(Target::Page { index: 6, view: DestKind::Fit }),
///     ..OutlineEntry::default()
/// };
/// let rivers = OutlineEntry {
///     title: "Rivers".to_string(),
///     style: OutlineStyle { bold: true, ..OutlineStyle::default() },
///     children: vec![long],
///     ..OutlineEntry::default()
/// };
/// let text = bookmarks::export(&[rivers], OutlineFormat::Text);
/// assert_eq!(text, "Rivers\tbold\n  Long ones\tpage 7\n");
/// ```
#[must_use]
pub fn export(entries: &[OutlineEntry], format: OutlineFormat) -> String {
    let mut out = String::new();
    if format == OutlineFormat::Json {
        let _ = write!(
            out,
            "{{\"format\":\"{FORMAT}\",\"version\":{OUTLINE_FORMAT_VERSION},\"items\":["
        );
    }
    let mut levels = vec![entries.iter()];
    let mut is_first = true;
    while let Some(level) = levels.last_mut() {
        let next = level.next();
        let under = levels.len() - 1;
        match (next, format) {
            (Some(entry), OutlineFormat::Json) => {
                out.push_str(if is_first { "\n" } else { ",\n" });
                json_entry(&mut out, entry);
                is_first = !entry.children.is_empty();
                out.push_str(if is_first { ",\"items\":[" } else { "}" });
            }
            (Some(entry), OutlineFormat::Text) => {
                for _ in 0..under {
                    out.push_str("  ");
                }
                line(&mut out, entry);
            }
            (None, OutlineFormat::Json) => {
                out.push_str(if under > 0 { "\n]}" } else { "\n]}\n" });
                is_first = false;
            }
            (None, OutlineFormat::Text) => {}
        }
        match next {
            Some(entry) if !entry.children.is_empty() => levels.push(entry.children.iter()),
            Some(_) => {}
            None => {
                levels.pop();
            }
        }
    }
    out
}

/// The entries that `text` is of, written in `format`, as
/// [`DocumentEditor::set_outline`] takes them.
///
/// A byte order mark at the beginning says nothing, and a line may end as a
/// Windows editor ends one.
///
/// [`DocumentEditor::set_outline`]: crate::DocumentEditor::set_outline
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::{DestKind, Target};
/// let typed = "Rivers\t3\n  Long ones\tpage 7 XYZ 72 640\nElsewhere\turi https://example.com/\n";
/// let entries = bookmarks::import(typed, OutlineFormat::Text)?;
/// // Pages are counted from 1 where people write them, and from 0 here.
/// assert_eq!(entries[0].target, Some(Target::Page { index: 2, view: DestKind::Fit }));
/// let view = DestKind::Xyz { left: Some(72.0), top: Some(640.0), zoom: None };
/// assert_eq!(entries[0].children[0].target, Some(Target::Page { index: 6, view }));
/// # Ok::<(), tinker_pdf::bookmarks::ImportError>(())
/// ```
///
/// # Errors
///
/// [`ImportError`] on the first thing met that is no part of an outline in the
/// format, with its line. Nothing of the text is passed over.
pub fn import(text: &str, format: OutlineFormat) -> Result<Vec<OutlineEntry>, ImportError> {
    match format {
        OutlineFormat::Json => from_json(text),
        OutlineFormat::Text => from_lines(text),
    }
}

// ---------------------------------------------------------------------------
// Both forms
// ---------------------------------------------------------------------------

/// A view by its name, and its numbers by theirs, in the order a destination has
/// them (12.3.2.2, Table 149).
struct View {
    name: &'static str,
    numbers: &'static [&'static str],
}

const VIEWS: [View; 8] = [
    View {
        name: "XYZ",
        numbers: &["left", "top", "zoom"],
    },
    View {
        name: "Fit",
        numbers: &[],
    },
    View {
        name: "FitH",
        numbers: &["top"],
    },
    View {
        name: "FitV",
        numbers: &["left"],
    },
    View {
        name: "FitR",
        numbers: &["left", "bottom", "right", "top"],
    },
    View {
        name: "FitB",
        numbers: &[],
    },
    View {
        name: "FitBH",
        numbers: &["top"],
    },
    View {
        name: "FitBV",
        numbers: &["left"],
    },
];

/// The name of `view`, and its numbers in the order [`VIEWS`] has them.
fn told_view(view: &DestKind) -> (&'static str, [Option<f64>; 4]) {
    match *view {
        DestKind::Xyz { left, top, zoom } => ("XYZ", [left, top, zoom, None]),
        DestKind::Fit => ("Fit", [None; 4]),
        DestKind::FitH { top } => ("FitH", [top, None, None, None]),
        DestKind::FitV { left } => ("FitV", [left, None, None, None]),
        DestKind::FitR {
            left,
            bottom,
            right,
            top,
        } => ("FitR", [Some(left), Some(bottom), Some(right), Some(top)]),
        DestKind::FitB => ("FitB", [None; 4]),
        DestKind::FitBH { top } => ("FitBH", [top, None, None, None]),
        DestKind::FitBV { left } => ("FitBV", [left, None, None, None]),
    }
}

/// The view of the name and the numbers, where they are one.
fn view_of(name: &str, numbers: [Option<f64>; 4]) -> Option<DestKind> {
    let [first, second, third, fourth] = numbers;
    Some(match name {
        "XYZ" => DestKind::Xyz {
            left: first,
            top: second,
            // One of 0 leaves it as it is, and that is what one says.
            zoom: third.filter(|zoom| *zoom != 0.0),
        },
        "Fit" => DestKind::Fit,
        "FitH" => DestKind::FitH { top: first },
        "FitV" => DestKind::FitV { left: first },
        "FitR" => DestKind::FitR {
            left: first?,
            bottom: second?,
            right: third?,
            top: fourth?,
        },
        "FitB" => DestKind::FitB,
        "FitBH" => DestKind::FitBH { top: first },
        "FitBV" => DestKind::FitBV { left: first },
        _ => return None,
    })
}

/// The names of the numbers a view of the name has.
fn numbers_of(name: &str) -> Option<&'static [&'static str]> {
    let view = VIEWS.iter().find(|view| view.name == name);
    view.map(|view| view.numbers)
}

fn number(out: &mut String, value: Option<f64>) {
    match value.filter(|value| value.is_finite()) {
        Some(value) => {
            let _ = write!(out, "{value}");
        }
        None => out.push_str("null"),
    }
}

/// The bytes of a name in characters a line can have.
fn percent_encoded(name: &[u8]) -> String {
    let mut text = String::with_capacity(name.len());
    for byte in name {
        match byte {
            b'%' => text.push_str("%25"),
            b'!'..=b'~' => text.push(char::from(*byte)),
            _ => {
                let _ = write!(text, "%{byte:02X}");
            }
        }
    }
    text
}

/// The bytes that `text` is of: a `%` and two digits is one, and every other
/// character those of its UTF-8. `None` for a `%` without the two, and for no
/// bytes.
pub(crate) fn percent_decoded(text: &str) -> Option<Vec<u8>> {
    let mut parts = text.split('%');
    let mut name = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (digits, rest) = part.split_at_checked(2)?;
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        name.push(u8::from_str_radix(digits, 16).ok()?);
        name.extend_from_slice(rest.as_bytes());
    }
    Some(name).filter(|name| !name.is_empty())
}

/// A URI in characters a line can have: a space, and a character no URI can be
/// written with, as the octets it is written as.
fn on_a_line(uri: &str) -> String {
    let mut text = String::with_capacity(uri.len());
    for c in uri.chars() {
        match c {
            ' ' => text.push_str("%20"),
            c if c.is_control() => {
                for octet in c.encode_utf8(&mut [0; 4]).bytes() {
                    let _ = write!(text, "%{octet:02X}");
                }
            }
            c => text.push(c),
        }
    }
    text
}

/// What is read of an entry, before it is one.
#[derive(Default)]
struct Read {
    title: Option<String>,
    target: Option<Target>,
    style: OutlineStyle,
    open: bool,
}

impl Read {
    /// Has it go to `target`, unless it goes somewhere.
    fn goes_to(&mut self, target: Target) -> Result<(), ImportDefect> {
        match self.target.replace(target) {
            None => Ok(()),
            Some(_) => Err(ImportDefect::TwoTargets),
        }
    }

    /// Has it go to the URI or the name `text` is of.
    fn goes_by(&mut self, key: &str, text: &str) -> Result<(), ImportDefect> {
        let target = match key {
            "uri" => {
                let uri = tinker_pdf_cos::dest::uri_of(text);
                uri.map(|_| Target::Uri(on_a_line(text.trim_matches(' '))))
            }
            _ => percent_decoded(text).map(Target::Named),
        };
        self.goes_to(target.ok_or(ImportDefect::Value(key.to_owned()))?)
    }

    /// Has it be in the colour of `components`.
    fn is_colored(&mut self, components: &[Option<f64>]) -> Result<(), ImportDefect> {
        let wrong = || ImportDefect::Value("color".to_owned());
        let [Some(red), Some(green), Some(blue)] = *components else {
            return Err(wrong());
        };
        self.style.color = Some([red, green, blue]);
        match self.style.is_writable() {
            true => Ok(()),
            false => Err(wrong()),
        }
    }

    fn entry(self) -> Result<OutlineEntry, ImportDefect> {
        Ok(OutlineEntry {
            title: self.title.ok_or(ImportDefect::NoTitle)?,
            target: self.target,
            style: self.style,
            open: self.open,
            children: Vec::new(),
        })
    }
}

/// The page of the number, counted from `first`.
fn page_of(number: f64, first: f64) -> Option<u32> {
    let page = number - first;
    let is_one = page >= 0.0 && page <= f64::from(u32::MAX) && page.fract() == 0.0;
    is_one.then_some(page as u32)
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// Writes `entry` but for what is under it and the brace after it.
fn json_entry(out: &mut String, entry: &OutlineEntry) {
    out.push_str("{\"title\":");
    json_string(out, &entry.title);
    match &entry.target {
        Some(Target::Page { index, view }) => {
            let (name, numbers) = told_view(view);
            let _ = write!(out, ",\"page\":{index},\"view\":\"{name}\"");
            let keys = numbers_of(name).unwrap_or_default();
            for (key, value) in keys.iter().zip(numbers) {
                let _ = write!(out, ",\"{key}\":");
                number(out, value);
            }
        }
        Some(Target::Named(name)) => {
            out.push_str(",\"name\":");
            json_string(out, &percent_encoded(name));
        }
        Some(Target::Uri(uri)) => {
            out.push_str(",\"uri\":");
            json_string(out, uri);
        }
        _ => {}
    }
    if let Some([red, green, blue]) = entry.style.color {
        out.push_str(",\"color\":[");
        for (at, component) in [red, green, blue].into_iter().enumerate() {
            out.push_str(if at > 0 { "," } else { "" });
            number(out, Some(component));
        }
        out.push(']');
    }
    for (key, is_so) in [
        ("italic", entry.style.italic),
        ("bold", entry.style.bold),
        ("open", entry.open),
    ] {
        if is_so {
            let _ = write!(out, ",\"{key}\":true");
        }
    }
}

/// One of `defect` on `line`.
fn wrong(line: u32, defect: ImportDefect) -> ImportError {
    ImportError { line, defect }
}

fn from_json(text: &str) -> Result<Vec<OutlineEntry>, ImportError> {
    // An entry is an object in the list of the one it is under.
    let depth = (limits::MAX_NEST_DEPTH + 1) * 2 + 2;
    let read = json::read(text, depth).map_err(|no| {
        let defect = match no.defect {
            json::Defect::TooDeep => ImportDefect::TooDeep,
            json::Defect::Expected(what) => ImportDefect::Syntax(what.to_owned()),
        };
        wrong(no.line, defect)
    })?;
    let Value::Object(members) = read.value else {
        return Err(wrong(read.line, ImportDefect::NotAnOutline));
    };
    let says = |(key, value): &(String, Json)| {
        key == "format" && matches!(&value.value, Value::Text(format) if format == FORMAT)
    };
    if !members.iter().any(says) {
        return Err(wrong(read.line, ImportDefect::NotAnOutline));
    }
    let mut version = None;
    let mut items = None;
    let mut met = Met::default();
    for (key, value) in members {
        met.meet(&key).map_err(|defect| wrong(value.line, defect))?;
        match (key.as_str(), value.value) {
            ("format", Value::Text(_)) => {}
            ("version", Value::Number(number)) => version = Some(number.value),
            ("items", Value::List(list)) => items = Some(list),
            ("format" | "version" | "items", _) => {
                return Err(wrong(value.line, ImportDefect::Value(key)));
            }
            _ => return Err(wrong(value.line, ImportDefect::Unknown(key))),
        }
    }
    if version != Some(f64::from(OUTLINE_FORMAT_VERSION)) {
        return Err(wrong(read.line, ImportDefect::Version));
    }
    let nothing = || wrong(read.line, ImportDefect::Value("items".to_owned()));
    entries_of(items.ok_or_else(nothing)?)
}

/// The keys of an object met so far. One that is none there is ends the reading,
/// and so does one met twice, so they are few.
#[derive(Default)]
struct Met(Vec<String>);

impl Met {
    fn meet(&mut self, key: &str) -> Result<(), ImportDefect> {
        if self.0.iter().any(|met| met == key) {
            return Err(ImportDefect::Twice(key.to_owned()));
        }
        self.0.push(key.to_owned());
        Ok(())
    }
}

/// The entries that the objects of a list are.
fn entries_of(items: Vec<Json>) -> Result<Vec<OutlineEntry>, ImportError> {
    let mut entries = Vec::new();
    let mut waiting = items.into_iter();
    // The entries in hand, each under the one before it.
    let mut open: Vec<InHand> = Vec::new();
    loop {
        let Some(last) = open.last_mut() else {
            match waiting.next() {
                Some(item) => open.push(InHand::of(item)?),
                None => return Ok(entries),
            }
            continue;
        };
        if let Some(item) = last.waiting.next() {
            open.push(InHand::of(item)?);
        } else if let Some((key, value)) = last.left.next() {
            last.says(key, value)?;
        } else if let Some(read) = open.pop() {
            let entry = read.entry()?;
            match open.last_mut() {
                Some(over) => over.under.push(entry),
                None => entries.push(entry),
            }
        }
    }
}

/// An entry whose object is being read.
struct InHand {
    /// The line the object begins on, and the members of it that are not read.
    line: u32,
    left: std::vec::IntoIter<(String, Json)>,
    met: Met,
    entry: Read,
    /// The page it goes to, how that is seen, and the numbers of the view, each with
    /// the line it is on.
    page: Option<(u32, u32)>,
    view: Option<(String, u32)>,
    numbers: Vec<(String, Option<f64>, u32)>,
    /// The entries under it, and the objects of those that are not read.
    under: Vec<OutlineEntry>,
    waiting: std::vec::IntoIter<Json>,
}

impl InHand {
    fn of(Json { line, value }: Json) -> Result<InHand, ImportError> {
        let Value::Object(members) = value else {
            return Err(wrong(line, ImportDefect::Value("items".to_owned())));
        };
        Ok(InHand {
            line,
            left: members.into_iter(),
            met: Met::default(),
            entry: Read::default(),
            page: None,
            view: None,
            numbers: Vec::new(),
            under: Vec::new(),
            waiting: Vec::new().into_iter(),
        })
    }

    /// Reads a member of the object.
    fn says(&mut self, key: String, Json { line, value }: Json) -> Result<(), ImportError> {
        let no = || wrong(line, ImportDefect::Value(key.clone()));
        let on_it = |defect| wrong(line, defect);
        self.met.meet(&key).map_err(on_it)?;
        match key.as_str() {
            "title" => self.entry.title = Some(value.text().ok_or_else(no)?),
            "page" => {
                let number = value.number().flatten();
                let index = number.and_then(|number| page_of(number, 0.0));
                self.page = Some((index.ok_or_else(no)?, line));
            }
            "view" => self.view = Some((value.text().ok_or_else(no)?, line)),
            "left" | "top" | "zoom" | "bottom" | "right" => {
                let number = value.number().ok_or_else(no)?;
                self.numbers.push((key, number, line));
            }
            "name" | "uri" => {
                let text = value.text().ok_or_else(no)?;
                self.entry.goes_by(&key, &text).map_err(on_it)?;
            }
            "color" => {
                let Value::List(list) = value else {
                    return Err(no());
                };
                let components = list.into_iter().map(|component| component.value.number());
                let components: Option<Vec<Option<f64>>> = components.collect();
                let components = components.ok_or_else(no)?;
                self.entry.is_colored(&components).map_err(on_it)?;
            }
            "italic" | "bold" | "open" => {
                let Value::Bool(is_so) = value else {
                    return Err(no());
                };
                match key.as_str() {
                    "italic" => self.entry.style.italic = is_so,
                    "bold" => self.entry.style.bold = is_so,
                    _ => self.entry.open = is_so,
                }
            }
            "items" => {
                let Value::List(list) = value else {
                    return Err(no());
                };
                self.waiting = list.into_iter();
            }
            _ => return Err(wrong(line, ImportDefect::Unknown(key))),
        }
        Ok(())
    }

    /// The entry, once everything is read.
    fn entry(mut self) -> Result<OutlineEntry, ImportError> {
        match self.page {
            Some((index, line)) => {
                let (name, on) = self.view.unwrap_or(("Fit".to_owned(), line));
                let no = |key: &str| wrong(on, ImportDefect::Value(key.to_owned()));
                let keys = numbers_of(&name).ok_or_else(|| no("view"))?;
                let mut of_view = [None; 4];
                for (key, number, line) in self.numbers {
                    let place = keys.iter().position(|of_view| *of_view == key);
                    let slot = place.and_then(|place| of_view.get_mut(place));
                    let slot = slot.ok_or_else(|| wrong(line, ImportDefect::Unknown(key)))?;
                    *slot = number;
                }
                let view = view_of(&name, of_view).ok_or_else(|| no("view"))?;
                let gone = self.entry.goes_to(Target::Page { index, view });
                gone.map_err(|defect| wrong(line, defect))?;
            }
            // What is said of a page is said of one there is.
            None => {
                let view = self.view.map(|(_, line)| ("view".to_owned(), line));
                let numbers = self.numbers.into_iter();
                let numbers = numbers.map(|(key, _, line)| (key, line));
                if let Some((key, line)) = view.into_iter().chain(numbers).next() {
                    return Err(wrong(line, ImportDefect::Unknown(key)));
                }
            }
        }
        let entry = self
            .entry
            .entry()
            .map_err(|defect| wrong(self.line, defect))?;
        Ok(OutlineEntry {
            children: self.under,
            ..entry
        })
    }
}

impl Value {
    fn text(self) -> Option<String> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The number, or `null` as none.
    fn number(self) -> Option<Option<f64>> {
        match self {
            Value::Number(number) if number.value.is_finite() => Some(Some(number.value)),
            Value::Null => Some(None),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------

/// Whether a line can have `title` as it is.
fn is_plain(title: &str) -> bool {
    !title.is_empty()
        && !title.starts_with([' ', '"', '{', '\u{FEFF}'])
        && !title.ends_with(' ')
        && !title.contains(char::is_control)
}

/// Writes what is on the line of `entry`, and ends it.
fn line(out: &mut String, entry: &OutlineEntry) {
    match is_plain(&entry.title) {
        true => out.push_str(&entry.title),
        false => json_string(out, &entry.title),
    }
    match &entry.target {
        Some(Target::Page { index, view }) => {
            let (name, numbers) = told_view(view);
            let _ = write!(out, "\tpage {}", u64::from(*index) + 1);
            if *view != DestKind::Fit {
                let _ = write!(out, " {name}");
            }
            let keys = numbers_of(name).unwrap_or_default();
            for (_, value) in keys.iter().zip(numbers) {
                out.push(' ');
                number(out, value);
            }
        }
        Some(Target::Named(name)) => {
            let _ = write!(out, "\tname {}", percent_encoded(name));
        }
        Some(Target::Uri(uri)) => {
            let _ = write!(out, "\turi {}", on_a_line(uri));
        }
        _ => {}
    }
    if let Some(color) = entry.style.color {
        out.push_str("\tcolor");
        for component in color {
            out.push(' ');
            number(out, Some(component));
        }
    }
    for (word, is_so) in [
        ("italic", entry.style.italic),
        ("bold", entry.style.bold),
        ("open", entry.open),
    ] {
        if is_so {
            out.push('\t');
            out.push_str(word);
        }
    }
    out.push('\n');
}

fn from_lines(text: &str) -> Result<Vec<OutlineEntry>, ImportError> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut top = Vec::new();
    // The entry before and those it is under, the first of them outermost, each
    // with how far in its line is and what is under it so far.
    let mut over: Vec<(&str, OutlineEntry)> = Vec::new();
    for (number, whole) in (1u32..).zip(text.lines()) {
        let said = whole.trim_start_matches([' ', '\t']);
        if said.is_empty() {
            continue;
        }
        let entry = entry_of(said).map_err(|defect| wrong(number, defect))?;
        let far = whole.strip_suffix(said).unwrap_or_default();
        let is_under = over
            .last()
            .is_none_or(|(before, _)| far.len() > before.len() && far.starts_with(before));
        if !is_under {
            let beside = over.iter().position(|(before, _)| *before == far);
            let beside = beside.ok_or_else(|| wrong(number, ImportDefect::Indentation))?;
            while over.len() > beside {
                end_last(&mut over, &mut top);
            }
        }
        if over.len() > limits::MAX_NEST_DEPTH as usize {
            return Err(wrong(number, ImportDefect::TooDeep));
        }
        over.push((far, entry));
    }
    while !over.is_empty() {
        end_last(&mut over, &mut top);
    }
    Ok(top)
}

/// Puts the last of `over`, with nothing more under it, under the one before it or
/// at the top.
fn end_last(over: &mut Vec<(&str, OutlineEntry)>, top: &mut Vec<OutlineEntry>) {
    if let Some((_, entry)) = over.pop() {
        match over.last_mut() {
            Some((_, above)) => above.children.push(entry),
            None => top.push(entry),
        }
    }
}

/// The entry of a line, but for how far in it is.
fn entry_of(said: &str) -> Result<OutlineEntry, ImportDefect> {
    let syntax = |what: &str| ImportDefect::Syntax(what.to_owned());
    let (title, fields) = match said.starts_with('"') {
        true => {
            let (title, rest) = json::quoted(said).map_err(syntax)?;
            let rest = rest.trim_start_matches(' ');
            if !rest.is_empty() && !rest.starts_with('\t') {
                return Err(syntax("a tab after the title"));
            }
            (title, rest)
        }
        false => {
            let (title, rest) = said.split_at(said.find('\t').unwrap_or(said.len()));
            (title.trim_end_matches(' ').to_owned(), rest)
        }
    };
    let mut entry = Read {
        title: Some(title),
        ..Read::default()
    };
    let mut met = Met::default();
    for field in fields.split('\t') {
        let field = field.trim_matches(' ');
        let (word, rest) = field.split_once(' ').unwrap_or((field, ""));
        if word.is_empty() {
            continue;
        }
        let is_number = word.bytes().all(|byte| byte.is_ascii_digit());
        let (word, rest) = match is_number {
            true => ("page", field),
            false => (word, rest.trim_start_matches(' ')),
        };
        met.meet(word)?;
        let no = || ImportDefect::Value(word.to_owned());
        match word {
            "page" => entry.goes_to(on_page(rest).ok_or_else(no)?)?,
            "name" | "uri" => entry.goes_by(word, rest)?,
            "color" => entry.is_colored(&numbers(rest).ok_or_else(no)?)?,
            "italic" | "bold" | "open" if !rest.is_empty() => return Err(no()),
            "italic" => entry.style.italic = true,
            "bold" => entry.style.bold = true,
            "open" => entry.open = true,
            _ => return Err(ImportDefect::Unknown(word.to_owned())),
        }
    }
    entry.entry()
}

/// The numbers one after another in `text`, `null` as none.
fn numbers(text: &str) -> Option<Vec<Option<f64>>> {
    let words = text.split(' ').filter(|word| !word.is_empty());
    let number = |word: &str| match word {
        "null" => Some(None),
        _ => word
            .parse()
            .ok()
            .filter(|number: &f64| number.is_finite())
            .map(Some),
    };
    words.map(number).collect()
}

/// The page `text` begins with the number of, seen as what is after it says.
fn on_page(text: &str) -> Option<Target> {
    let (page, view) = text.split_once(' ').unwrap_or((text, ""));
    let index = page_of(page.parse().ok()?, 1.0)?;
    let view = view.trim_start_matches(' ');
    let (name, rest) = view.split_once(' ').unwrap_or((view, ""));
    let name = if name.is_empty() { "Fit" } else { name };
    let given = numbers(rest)?;
    if given.len() > numbers_of(name)?.len() {
        return None;
    }
    let mut of_view = [None; 4];
    for (slot, number) in of_view.iter_mut().zip(given) {
        *slot = number;
    }
    let view = view_of(name, of_view)?;
    Some(Target::Page { index, view })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn entry(title: &str) -> OutlineEntry {
        OutlineEntry {
            title: title.to_owned(),
            ..OutlineEntry::default()
        }
    }

    fn on(index: u32, view: DestKind) -> Option<Target> {
        Some(Target::Page { index, view })
    }

    /// Entries with every kind of place, each part of a style, and titles that a
    /// line cannot have as they are.
    fn sample() -> Vec<OutlineEntry> {
        let named = |title: &str, name: &[u8]| OutlineEntry {
            target: Some(Target::Named(name.to_vec())),
            ..entry(title)
        };
        let views = [
            DestKind::Fit,
            DestKind::FitB,
            DestKind::FitH { top: Some(700.0) },
            DestKind::FitH { top: None },
            DestKind::FitV { left: Some(-0.5) },
            DestKind::FitBH { top: Some(1.0) },
            DestKind::FitBV { left: None },
            DestKind::FitR {
                left: 1.0,
                bottom: 2.0,
                right: 30.25,
                top: 40.0,
            },
            DestKind::Xyz {
                left: Some(72.0),
                top: Some(640.125),
                zoom: None,
            },
            DestKind::Xyz {
                left: None,
                top: None,
                zoom: Some(1.5),
            },
        ];
        let views = (0u32..).zip(views).map(|(index, view)| OutlineEntry {
            target: on(index, view),
            ..entry(&format!("view {index}"))
        });
        vec![
            OutlineEntry {
                style: OutlineStyle {
                    bold: true,
                    ..OutlineStyle::default()
                },
                open: true,
                children: views.collect(),
                ..entry("Part one")
            },
            OutlineEntry {
                target: Some(Target::Uri("https://example.org/a?b=\u{fc}".to_owned())),
                style: OutlineStyle {
                    color: Some([0.0, 0.25, 1.0]),
                    italic: true,
                    bold: false,
                },
                children: vec![OutlineEntry {
                    children: vec![entry("\"quoted\""), entry("")],
                    ..named(" padded ", b"index")
                }],
                ..entry("Elsewhere")
            },
            named("tab\tand\nline", b"50% \xff"),
        ]
    }

    const JSON: &str = r#"{"format":"tinker-pdf/outline","version":1,"items":[
{"title":"Part one","bold":true,"open":true,"items":[
{"title":"view 0","page":0,"view":"Fit"},
{"title":"view 1","page":1,"view":"FitB"},
{"title":"view 2","page":2,"view":"FitH","top":700},
{"title":"view 3","page":3,"view":"FitH","top":null},
{"title":"view 4","page":4,"view":"FitV","left":-0.5},
{"title":"view 5","page":5,"view":"FitBH","top":1},
{"title":"view 6","page":6,"view":"FitBV","left":null},
{"title":"view 7","page":7,"view":"FitR","left":1,"bottom":2,"right":30.25,"top":40},
{"title":"view 8","page":8,"view":"XYZ","left":72,"top":640.125,"zoom":null},
{"title":"view 9","page":9,"view":"XYZ","left":null,"top":null,"zoom":1.5}
]},
{"title":"Elsewhere","uri":"https://example.org/a?b=\u{fc}","color":[0,0.25,1],"italic":true,"items":[
{"title":" padded ","name":"index","items":[
{"title":"\"quoted\""},
{"title":""}
]}
]},
{"title":"tab\tand\nline","name":"50%25%20%FF"}
]}
"#;

    const LINES: &str = "Part one\tbold\topen
  view 0\tpage 1
  view 1\tpage 2 FitB
  view 2\tpage 3 FitH 700
  view 3\tpage 4 FitH null
  view 4\tpage 5 FitV -0.5
  view 5\tpage 6 FitBH 1
  view 6\tpage 7 FitBV null
  view 7\tpage 8 FitR 1 2 30.25 40
  view 8\tpage 9 XYZ 72 640.125 null
  view 9\tpage 10 XYZ null null 1.5
Elsewhere\turi https://example.org/a?b=\u{fc}\tcolor 0 0.25 1\titalic
  \" padded \"\tname index
    \"\\\"quoted\\\"\"
    \"\"
\"tab\\tand\\nline\"\tname 50%25%20%FF
";

    #[test]
    fn an_outline_is_written_as_the_forms_say() {
        let json = JSON.replace("\\u{fc}", "\u{fc}");
        assert_eq!(export(&sample(), OutlineFormat::Json), json);
        assert_eq!(export(&sample(), OutlineFormat::Text), LINES);
        assert_eq!(import(&json, OutlineFormat::Json), Ok(sample()));
        assert_eq!(import(LINES, OutlineFormat::Text), Ok(sample()));

        let empty = "{\"format\":\"tinker-pdf/outline\",\"version\":1,\"items\":[\n]}\n";
        assert_eq!(export(&[], OutlineFormat::Json), empty);
        assert_eq!(export(&[], OutlineFormat::Text), "");
        assert_eq!(import(empty, OutlineFormat::Json), Ok(Vec::new()));
        assert_eq!(import("", OutlineFormat::Text), Ok(Vec::new()));
    }

    /// Which form a text is in is seen from how it begins.
    #[test]
    fn a_text_is_known_by_its_beginning() {
        for format in [OutlineFormat::Json, OutlineFormat::Text] {
            for entries in [sample(), vec![entry("{1} Sets")]] {
                let text = export(&entries, format);
                assert_eq!(OutlineFormat::of(&text), format, "{text}");
                assert_eq!(import(&text, format), Ok(entries));
            }
        }
        for (text, format) in [
            ("", OutlineFormat::Text),
            ("[]", OutlineFormat::Text),
            ("\u{FEFF}\r\n {}", OutlineFormat::Json),
        ] {
            assert_eq!(OutlineFormat::of(text), format, "{text}");
        }
    }

    /// A line that a person wrote says what the one the form has does.
    #[test]
    fn a_line_may_be_written_freely() {
        let text = "\u{FEFF}\r\n\tOne  \t 3 \r\n\t\t two\tpage 4 XYZ 72\r\n \t \r\n\
                    \t\t \"th\\u0072ee\" \topen\t\titalic\r\n\tFour\tname  caf\u{e9} %20x\n\
                    \tFive\t12  FitR 1 2  3 4\n\tsix \"6\"\turi https://a.example/b c";
        let at = |left| DestKind::Xyz {
            left,
            top: None,
            zoom: None,
        };
        let expected = vec![
            OutlineEntry {
                target: on(2, DestKind::Fit),
                children: vec![
                    OutlineEntry {
                        target: on(3, at(Some(72.0))),
                        ..entry("two")
                    },
                    OutlineEntry {
                        style: OutlineStyle {
                            italic: true,
                            ..OutlineStyle::default()
                        },
                        open: true,
                        ..entry("three")
                    },
                ],
                ..entry("One")
            },
            OutlineEntry {
                target: Some(Target::Named("caf\u{e9}  x".as_bytes().to_vec())),
                ..entry("Four")
            },
            OutlineEntry {
                target: on(
                    11,
                    DestKind::FitR {
                        left: 1.0,
                        bottom: 2.0,
                        right: 3.0,
                        top: 4.0,
                    },
                ),
                ..entry("Five")
            },
            OutlineEntry {
                target: Some(Target::Uri("https://a.example/b%20c".to_owned())),
                ..entry("six \"6\"")
            },
        ];
        assert_eq!(import(text, OutlineFormat::Text), Ok(expected));

        let last = format!("last\tpage {}", u64::from(u32::MAX) + 1);
        let read = import(&last, OutlineFormat::Text).expect("there is such a page");
        assert_eq!(read[0].target, on(u32::MAX, DestKind::Fit));
        assert_eq!(export(&read, OutlineFormat::Text).trim_end(), last);
    }

    /// Nothing that is no part of an outline is passed over, and where it stands is
    /// told.
    #[test]
    fn what_is_no_outline_is_told_with_its_line() {
        let syntax = |what: &str| ImportDefect::Syntax(what.to_owned());
        let value = |key: &str| ImportDefect::Value(key.to_owned());
        let unknown = |key: &str| ImportDefect::Unknown(key.to_owned());
        let twice = |key: &str| ImportDefect::Twice(key.to_owned());
        for (text, line, defect) in [
            ("a\n    b\n  c", 3, ImportDefect::Indentation),
            ("  a\nb", 2, ImportDefect::Indentation),
            ("a\n\tb\n  c", 3, ImportDefect::Indentation),
            ("a\tpage 0", 1, value("page")),
            ("a\t0", 1, value("page")),
            ("a\tpage", 1, value("page")),
            ("a\tpage 1.5", 1, value("page")),
            ("a\tpage -1", 1, value("page")),
            ("a\tpage 4294967297", 1, value("page")),
            ("a\tpage 1 Fitz", 1, value("page")),
            ("a\tpage 1 Fit 3", 1, value("page")),
            ("a\tpage 1 FitR 1 2 3", 1, value("page")),
            ("a\tpage 1 XYZ left", 1, value("page")),
            ("a\tpage 1 XYZ inf", 1, value("page")),
            ("a\n\n\nb\tcolour 1 0 0", 4, unknown("colour")),
            ("a\tcolor 1 0", 1, value("color")),
            ("a\tcolor 1 0 0 0", 1, value("color")),
            ("a\tcolor 1 0 1.5", 1, value("color")),
            ("a\tcolor null 0 0", 1, value("color")),
            ("a\tcolor red", 1, value("color")),
            ("a\tbold\tbold", 1, twice("bold")),
            ("a\t1\tpage 1", 1, twice("page")),
            ("a\tbold yes", 1, value("bold")),
            ("a\t1\turi x:y", 1, ImportDefect::TwoTargets),
            ("a\turi", 1, value("uri")),
            ("a\turi x:\u{7}", 1, value("uri")),
            ("a\tname", 1, value("name")),
            ("a\tname 5%", 1, value("name")),
            ("a\tname %+1", 1, value("name")),
            ("\"a", 1, syntax("the quotation mark after a string")),
            ("\"a\" b", 1, syntax("a tab after the title")),
            ("\"\\q\"", 1, syntax("an escape there is")),
        ] {
            let told = Err(ImportError { line, defect });
            assert_eq!(import(text, OutlineFormat::Text), told, "{text}");
        }

        let of = |items: &str| {
            format!("{{\"format\":\"tinker-pdf/outline\",\n\"version\":1,\"items\":[\n{items}]}}")
        };
        for (text, line, defect) in [
            ("[]".to_owned(), 1, ImportDefect::NotAnOutline),
            ("{\"items\":[]}".to_owned(), 1, ImportDefect::NotAnOutline),
            (
                of("").replace("outline", "tables"),
                1,
                ImportDefect::NotAnOutline,
            ),
            (of("").replace(":1", ":2"), 1, ImportDefect::Version),
            (
                of("").replace("\"version\":1,", ""),
                1,
                ImportDefect::Version,
            ),
            (of("").replace(":1", ":\"1\""), 2, value("version")),
            (of("").replace("items", "entries"), 2, unknown("entries")),
            (of("").replace("[\n]", "{}"), 2, value("items")),
            (of("").replace(",\"items\":[\n]", ""), 1, value("items")),
            (of("}"), 3, syntax("a value")),
            (of("1"), 3, value("items")),
            (of("{}"), 3, ImportDefect::NoTitle),
            (of("{\"title\":null}"), 3, value("title")),
            (of("{\"title\":\"a\",\n\"title\":\"b\"}"), 4, twice("title")),
            (
                of("{\"title\":\"a\",\"colour\":[1,0,0]}"),
                3,
                unknown("colour"),
            ),
            (
                of("{\"title\":\"a\",\"color\":[1,0,\"0\"]}"),
                3,
                value("color"),
            ),
            (
                of("{\"title\":\"a\",\"color\":[1,0,-1]}"),
                3,
                value("color"),
            ),
            (of("{\"title\":\"a\",\"bold\":1}"), 3, value("bold")),
            (of("{\"title\":\"a\",\"page\":-1}"), 3, value("page")),
            (of("{\"title\":\"a\",\"page\":0.5}"), 3, value("page")),
            (of("{\"title\":\"a\",\"page\":1e99}"), 3, value("page")),
            (of("{\"title\":\"a\",\"page\":null}"), 3, value("page")),
            (
                of("{\"title\":\"a\",\"page\":0,\"view\":\"fit\"}"),
                3,
                value("view"),
            ),
            (of("{\"title\":\"a\",\"view\":\"Fit\"}"), 3, unknown("view")),
            (of("{\"title\":\"a\",\"top\":9}"), 3, unknown("top")),
            (
                of("{\"title\":\"a\",\"page\":0,\"top\":9}"),
                3,
                unknown("top"),
            ),
            (
                of("{\"title\":\"a\",\"page\":0,\"view\":\"FitR\",\"top\":9}"),
                3,
                value("view"),
            ),
            (
                of("{\"title\":\"a\",\"page\":0,\"view\":\"FitH\",\"top\":1e999}"),
                3,
                value("top"),
            ),
            (
                of("{\"title\":\"a\",\"uri\":\"x:y\",\"name\":\"b\"}"),
                3,
                ImportDefect::TwoTargets,
            ),
            (of("{\"title\":\"a\",\"uri\":\" \"}"), 3, value("uri")),
            (
                of("{\"title\":\"a\",\"items\":[\n{}]}"),
                4,
                ImportDefect::NoTitle,
            ),
        ] {
            let told = Err(ImportError { line, defect });
            assert_eq!(import(&text, OutlineFormat::Json), told, "{text}");
        }
    }

    /// Entries as deep as an outline is read are read, and none deeper.
    #[test]
    fn an_outline_goes_as_deep_as_one_is_read() {
        let deep = |levels: usize| {
            let mut entries = Vec::new();
            for _ in 0..levels {
                entries = vec![OutlineEntry {
                    style: OutlineStyle {
                        color: Some([1.0; 3]),
                        ..OutlineStyle::default()
                    },
                    children: entries,
                    ..entry("a")
                }];
            }
            entries
        };
        let most = limits::MAX_NEST_DEPTH as usize + 1;
        for format in [OutlineFormat::Json, OutlineFormat::Text] {
            let all = deep(most);
            assert_eq!(import(&export(&all, format), format), Ok(all));
            let read = import(&export(&deep(most + 1), format), format);
            let defect = read.map_err(|no| no.defect);
            assert_eq!(defect, Err(ImportDefect::TooDeep), "{format:?}");
        }
    }

    fn a_view() -> impl Strategy<Value = DestKind> {
        let number = || prop_oneof![Just(None), (-1e6..1e6f64).prop_map(Some)];
        prop_oneof![
            (number(), number(), number()).prop_map(|(left, top, zoom)| DestKind::Xyz {
                left,
                top,
                zoom: zoom.filter(|zoom| *zoom != 0.0),
            }),
            Just(DestKind::Fit),
            Just(DestKind::FitB),
            number().prop_map(|top| DestKind::FitH { top }),
            number().prop_map(|top| DestKind::FitBH { top }),
            number().prop_map(|left| DestKind::FitV { left }),
            number().prop_map(|left| DestKind::FitBV { left }),
            (any::<[i16; 4]>()).prop_map(|corners| {
                let [left, bottom, right, top] = corners.map(|at| f64::from(at) / 8.0);
                DestKind::FitR {
                    left,
                    bottom,
                    right,
                    top,
                }
            }),
        ]
    }

    fn a_target() -> impl Strategy<Value = Option<Target>> {
        prop_oneof![
            Just(None),
            (any::<u32>(), a_view()).prop_map(|(index, view)| on(index, view)),
            proptest::collection::vec(any::<u8>(), 1..9).prop_map(|name| Some(Target::Named(name))),
            "[a-z]{1,4}:[!-~]{0,9}".prop_map(|uri| Some(Target::Uri(uri))),
        ]
    }

    fn some_entries() -> impl Strategy<Value = Vec<OutlineEntry>> {
        let style = (
            proptest::option::of([0.0..=1.0f64, 0.0..=1.0, 0.0..=1.0]),
            any::<[bool; 3]>(),
        );
        let one = (any::<String>(), a_target(), style);
        let one = one.prop_map(
            |(title, target, (color, [italic, bold, open]))| OutlineEntry {
                target,
                style: OutlineStyle {
                    color,
                    italic,
                    bold,
                },
                open,
                ..entry(&title)
            },
        );
        let one = one.boxed();
        let leaf = proptest::collection::vec(one.clone(), 0..4);
        leaf.prop_recursive(4, 24, 4, move |under| {
            let one = (one.clone(), under);
            let one = one.prop_map(|(above, children)| OutlineEntry { children, ..above });
            proptest::collection::vec(one, 1..4)
        })
    }

    proptest! {
        /// What is imported is what was exported, whatever the entries are.
        #[test]
        fn an_outline_comes_back_from_its_text(entries in some_entries()) {
            for format in [OutlineFormat::Json, OutlineFormat::Text] {
                let text = export(&entries, format);
                prop_assert_eq!(import(&text, format), Ok(entries.clone()), "{}", text);
            }
        }

        /// No text makes the reader do anything but answer.
        #[test]
        fn any_text_is_an_outline_or_told_of(text in "[ \t\n\"\\\\{}\\[\\]:,a-z0-9%-]{0,60}") {
            let _ = import(&text, OutlineFormat::Json);
            if let Ok(entries) = import(&text, OutlineFormat::Text) {
                let again = export(&entries, OutlineFormat::Text);
                prop_assert_eq!(import(&again, OutlineFormat::Text), Ok(entries));
            }
        }
    }
}

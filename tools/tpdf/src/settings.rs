//! `tpdf bookmarks`, `tpdf labels` and `tpdf metadata`: what a document says of the
//! whole of it beside its pages, each read by `get` and written by `set`.
//!
//! Wrappers over the facade (ruling 11): the outline through [`tinker_pdf::bookmarks`]
//! and [`DocumentEditor::set_outline`], the page labels through
//! [`Document::page_label_ranges`] and [`DocumentEditor::set_page_labels`], and what
//! `metadata` is of through the reader and the setter of each. A `set` saves as every
//! writing command saves (`writing`'s documentation).
//!
//! What a `get` prints is what its `set` is given: the outline as a file of text or of
//! JSON, a range of labels as `--label` has it, and a line of `metadata` under the name
//! of the flag that writes it.
//!
//! None writes less than it was asked for: an outline that goes to a page the file does
//! not have is refused, and so are labels that leave out its first page. What an outline
//! says that its text does not, and that a packet of XMP is not changed with the entries
//! it repeats, is said.

use std::collections::BTreeMap;
use std::io::Write as _;

use tinker_pdf::bookmarks::{
    self, GenerateOptions, Generated, HeadingSource, OutlineFormat, Unwritten,
};
use tinker_pdf::{
    Date, Document, DocumentEditor, LabelStyle, MarkInfo, MetadataSync, ObjectPathError,
    OutlineEntry, PageArrangement, PageLabelError, PageLabelRange, PageMode, Target, TextFormat,
    Trapped, WriteOptions,
};

use crate::annots::is_given;
use crate::attachments::dated;
use crate::writing::{
    check, date, needs_out, only_input, open_input, pages, plural, read, rewrite, save_to, takes,
    takes_only,
};
use crate::{run, sound, Options};

/// What `metadata` is of, by the name each is printed under, which is the name of its
/// flag and what `--clear` calls it, and where the document has it.
const KEYS: [(&str, &str); 16] = [
    ("title", "/Info/Title"),
    ("author", "/Info/Author"),
    ("subject", "/Info/Subject"),
    ("keywords", "/Info/Keywords"),
    ("creator", "/Info/Creator"),
    ("producer", "/Info/Producer"),
    ("created", "/Info/CreationDate"),
    ("modified", "/Info/ModDate"),
    ("trapped", "/Info/Trapped"),
    ("language", "/Root/Lang"),
    ("page-mode", "/Root/PageMode"),
    ("page-layout", "/Root/PageLayout"),
    ("marked", "/Root/MarkInfo/Marked"),
    ("user-properties", "/Root/MarkInfo/UserProperties"),
    ("suspects", "/Root/MarkInfo/Suspects"),
    ("xmp", "/Root/Metadata"),
];

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Settings {
    /// `--bookmarks FILE`: the outline that is written.
    bookmarks: Option<String>,
    /// `--levels N`, with `--headings`.
    levels: Option<u8>,
    /// `--label PAGE=LABEL`, once for each range.
    labels: Vec<PageLabelRange>,
    /// The flags of `metadata set` that give a text, a language's tag and the file of a
    /// packet of XMP among them, by their names in [`KEYS`].
    texts: BTreeMap<&'static str, String>,
    /// `--created DATE` and `--modified DATE`.
    created: Option<Date>,
    modified: Option<Date>,
    /// `--trapped true|false|unknown`.
    trapped: Option<Trapped>,
    /// `--page-mode MODE` and `--page-layout LAYOUT`.
    mode: Option<PageMode>,
    arrangement: Option<PageArrangement>,
    /// `--marked`, `--user-properties` and `--suspects`, each `true` or `false`.
    marks: MarkInfo,
    /// `--clear LIST`: what is taken out, by the names in [`KEYS`].
    clear: Vec<&'static str>,
}

/// The flags of `metadata set`, those of [`KEYS`] and the one that takes them out.
const METADATA: [&str; 17] = [
    "--title",
    "--author",
    "--subject",
    "--keywords",
    "--creator",
    "--producer",
    "--created",
    "--modified",
    "--trapped",
    "--language",
    "--page-mode",
    "--page-layout",
    "--marked",
    "--user-properties",
    "--suspects",
    "--xmp",
    "--clear",
];

impl Settings {
    /// Reads `flag` if it is one of these, `value` being what gives the argument after it.
    /// Returns whether it is.
    pub(crate) fn take(
        &mut self,
        command: &str,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--bookmarks" => self.bookmarks = Some(value()?),
            // Whether it was given is read from the flags there were.
            "--headings" => {}
            "--levels" => {
                let what = "a number of levels, from 1 to 6";
                let levels = |raw: &str| raw.parse().ok().filter(|levels| (1..=6).contains(levels));
                self.levels = Some(read(flag, &value()?, what, levels)?);
            }
            "--label" => {
                let what = "`PAGE=LABEL`, a page's number and what it is called, with its number \
                            last as {1}, {i}, {I}, {a} or {A}";
                self.labels.push(read(flag, &value()?, what, range)?);
            }
            "--created" | "--modified" => {
                let what = "a date `YYYY-MM-DD`, or a date and a time `YYYY-MM-DDThh:mm:ss`, with \
                            its zone or without, `Z` or `+hh:mm`";
                let date = Some(read(flag, &value()?, what, zoned)?);
                match flag {
                    "--created" => self.created = date,
                    _ => self.modified = date,
                }
            }
            "--trapped" => {
                let trapped = |raw: &str| match raw {
                    "true" => Some(Trapped::True),
                    "false" => Some(Trapped::False),
                    "unknown" => Some(Trapped::Unknown),
                    _ => None,
                };
                let what = "`true`, `false` or `unknown`";
                self.trapped = Some(read(flag, &value()?, what, trapped)?);
            }
            "--page-mode" => {
                let names = PageMode::ALL.map(PageMode::name).join(", ");
                let what = format!("one of {names}");
                self.mode = Some(read(flag, &value()?, &what, PageMode::from_name)?);
            }
            "--page-layout" => {
                let names = PageArrangement::ALL.map(PageArrangement::name).join(", ");
                let what = format!("one of {names}");
                let layout = read(flag, &value()?, &what, PageArrangement::from_name)?;
                self.arrangement = Some(layout);
            }
            "--marked" | "--user-properties" | "--suspects" => {
                let is_so = read(flag, &value()?, "`true` or `false`", |raw| raw.parse().ok())?;
                match flag {
                    "--marked" => self.marks.marked = Some(is_so),
                    "--suspects" => self.marks.suspects = Some(is_so),
                    _ => self.marks.user_properties = Some(is_so),
                }
            }
            "--clear" => {
                for name in value()?.split(',') {
                    let known = KEYS.iter().find(|(key, _)| *key == name.trim());
                    let (key, _) = known.ok_or_else(|| {
                        let names = KEYS.map(|(key, _)| key).join(", ");
                        format!("`--clear {name}`: what can be cleared is {names}")
                    })?;
                    self.clear.push(key);
                }
            }
            // Asked for of `get`, and given to `set`.
            "--xmp" if command == "metadata get" => {}
            _ => {
                let known = KEYS
                    .iter()
                    .find(|(key, _)| flag.strip_prefix("--") == Some(key));
                match known {
                    Some((key, _)) => self.texts.insert(key, value()?),
                    None => return Ok(false),
                };
            }
        }
        Ok(true)
    }
}

/// `text`, with what would change how the rest of a line reads as its escape.
fn shown(text: &str) -> String {
    let turns = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let escaped = text.chars().map(|c| match c.is_control() || turns(c) {
        true => c.escape_default().to_string(),
        false => c.to_string(),
    });
    escaped.collect()
}

// ---------------------------------------------------------------------------
// The outline
// ---------------------------------------------------------------------------

/// The outline a command is of, and what is to be said of it.
struct Asked {
    entries: Vec<OutlineEntry>,
    said: Vec<String>,
}

/// Refuses `--levels` where no headings are asked for that it would count.
fn levels_are_of_headings(options: &Options) -> Result<(), String> {
    match options.settings.levels.is_some() && !is_given(options, "--headings") {
        true => Err("--levels is how many levels of --headings there are".to_string()),
        false => Ok(()),
    }
}

/// The outline of `doc`, or with `--headings` the one its headings make.
fn outline_of(options: &Options, doc: &Document) -> Result<Asked, String> {
    levels_are_of_headings(options)?;
    if !is_given(options, "--headings") {
        let has = bookmarks::of(doc);
        let said = has.left_out.iter().map(|out| {
            let what = match &out.what {
                Unwritten::NoPage => "it goes to a page there is not".to_string(),
                Unwritten::Nowhere => "it goes nowhere".to_string(),
                Unwritten::Action(kind) => format!("its action {}", kind.escape_ascii()),
                Unwritten::Entry(key) => format!("its /{}", key.escape_ascii()),
                what => format!("{what:?}"),
            };
            format!("not of the entry {:?}: {what}", out.title)
        });
        return Ok(Asked {
            said: said.collect(),
            entries: has.entries,
        });
    }
    let usual = GenerateOptions::default();
    let how = GenerateOptions {
        levels: options.settings.levels.unwrap_or(usual.levels),
        ..usual
    };
    let made = bookmarks::generate(doc, &how);
    Ok(Asked {
        said: vec![from_headings(&made)],
        entries: made.entries,
    })
}

/// Where the headings of an outline are from: the tags of the document, or how its text
/// looks.
fn from_headings(made: &Generated) -> String {
    let all = made.headings.len();
    let inferred = made.headings.iter();
    let inferred = inferred.filter(|heading| heading.source == HeadingSource::Inferred);
    let inferred = inferred.count();
    let headings = plural(all, "heading", "headings");
    match inferred {
        0 => format!("{headings}, as the document's tags have them"),
        _ if inferred == all => format!("{headings}, inferred from how large and bold text is"),
        _ => format!(
            "{headings}, {inferred} of them inferred from how large and bold text is and the \
             others as the document's tags have them"
        ),
    }
}

/// `tpdf bookmarks get <file.pdf> [--json] [--headings [--levels N]]`: the outline of a
/// file in a form [`set_bookmarks`] reads. What that does not say of it is on standard
/// error.
pub(crate) fn bookmarks(options: &Options) -> Result<(), String> {
    const COMMAND: &str = "bookmarks get";
    let own = ["--json", "--headings", "--levels", "--quiet", "--password"];
    takes_only(options, COMMAND, &own)?;
    if options.files.len() > 1 {
        let files = options.files.len();
        return Err(format!(
            "{COMMAND} prints the outline of one file and was given {files}"
        ));
    }
    run(options, |options, path, doc| {
        let (text, said) = outline_text(options, doc)?;
        sound()?;
        if !options.quiet {
            for line in said {
                eprintln!("{path}: {line}");
            }
        }
        let mut out = std::io::stdout().lock();
        let written = out.write_all(text.as_bytes());
        written.map_err(|e| format!("writing the outline: {e}"))
    })
}

/// What `bookmarks get` prints, and what it says beside.
fn outline_text(options: &Options, doc: &Document) -> Result<(String, Vec<String>), String> {
    let format = match options.format {
        Some(TextFormat::Json) => OutlineFormat::Json,
        _ => OutlineFormat::Text,
    };
    let outline = outline_of(options, doc)?;
    Ok((bookmarks::export(&outline.entries, format), outline.said))
}

/// `tpdf bookmarks set <file.pdf> --bookmarks FILE | --headings [--levels N] | --remove
/// --out FILE`: the outline a file has, made the one FILE is, the one the headings of the
/// document make, or none.
pub(crate) fn set_bookmarks(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "bookmarks set";
    let asked = &options.settings;
    let own = ["--bookmarks", "--headings", "--levels", "--remove"];
    takes(options, COMMAND, &own)?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let ways = [&own[..2], &own[3..]].concat();
    if ways.iter().filter(|way| is_given(options, way)).count() != 1 {
        return Err(format!(
            "{COMMAND} needs one of --bookmarks FILE, --headings and --remove"
        ));
    }
    levels_are_of_headings(options)?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "changing its outline")?;

    let outline = match &asked.bookmarks {
        Some(file) => {
            let text = std::fs::read(file).map_err(|e| format!("reading {file}: {e}"))?;
            let text = String::from_utf8(text).map_err(|_| format!("{file} is not UTF-8"))?;
            let entries = bookmarks::import(&text, OutlineFormat::of(&text));
            Asked {
                entries: entries.map_err(|e| format!("{file}: {e}"))?,
                said: Vec::new(),
            }
        }
        None if is_given(options, "--headings") => outline_of(options, &doc)?,
        None => Asked {
            entries: Vec::new(),
            said: Vec::new(),
        },
    };
    let mut count = 0usize;
    let mut left: Vec<&OutlineEntry> = outline.entries.iter().collect();
    while let Some(entry) = left.pop() {
        count += 1;
        left.extend(&entry.children);
        if let Some(Target::Page { index, .. }) = entry.target {
            if index >= doc.page_count() {
                return Err(format!(
                    "{:?} goes to page {}, and {path} has {}",
                    entry.title,
                    u64::from(index) + 1,
                    pages(doc.page_count())
                ));
            }
        }
    }
    if !editor.set_outline(&outline.entries) {
        return Err(format!("{path}: an outline cannot be written to it"));
    }
    let entries = plural(count, "entry", "entries");
    let mut lines = vec![match count {
        0 => format!("  {path}: no outline"),
        _ => format!("  {path}: an outline of {entries}"),
    }];
    lines.extend(outline.said.iter().map(|line| format!("  {line}")));
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

// ---------------------------------------------------------------------------
// The labels of pages
// ---------------------------------------------------------------------------

/// The styles of a number, by what stands for one in a label, as `{page}` has them in
/// the text of a header.
const STYLES: [(&str, LabelStyle); 5] = [
    ("1", LabelStyle::Decimal),
    ("i", LabelStyle::RomanLower),
    ("I", LabelStyle::RomanUpper),
    ("a", LabelStyle::LettersLower),
    ("A", LabelStyle::LettersUpper),
];

/// The range that `PAGE=LABEL` is: from the page of that number on, counted from 1, each
/// is called what stands before the number, `{{` and `}}` for a brace, and its number, if
/// the label ends with one: a style, and where its count begins otherwise than from 1,
/// where, `{i:5}`.
fn range(raw: &str) -> Option<PageLabelRange> {
    let (page, label) = raw.split_once('=')?;
    let page = page.trim().parse::<u64>().ok()?.checked_sub(1)?;
    let mut range = PageLabelRange {
        first_page: u32::try_from(page).ok()?,
        style: LabelStyle::None,
        prefix: None,
        start: 1,
    };
    let mut prefix = String::new();
    let mut left = label;
    while let Some(at) = left.find(['{', '}']) {
        let (plain, rest) = left.split_at(at);
        prefix.push_str(plain);
        let doubled = [("{{", '{'), ("}}", '}')].into_iter();
        let mut doubled = doubled.filter_map(|(two, one)| Some((rest.strip_prefix(two)?, one)));
        if let Some((rest, brace)) = doubled.next() {
            prefix.push(brace);
            left = rest;
            continue;
        }
        let number = rest.strip_prefix('{')?.strip_suffix('}')?;
        let (style, start) = number.split_once(':').unwrap_or((number, "1"));
        let known = STYLES.iter().find(|(name, _)| *name == style);
        range.style = known.map(|(_, style)| *style)?;
        range.start = start.parse().ok().filter(|start| *start > 0)?;
        left = "";
    }
    prefix.push_str(left);
    range.prefix = Some(prefix).filter(|prefix| !prefix.is_empty());
    Some(range)
}

/// A range as [`range`] reads it.
fn labelled(range: &PageLabelRange) -> String {
    let prefix = range.prefix.as_deref().unwrap_or_default();
    let prefix = shown(prefix).replace('{', "{{").replace('}', "}}");
    let style = STYLES.iter().find(|(_, style)| *style == range.style);
    let number = match (style, range.start) {
        (None, _) => String::new(),
        (Some((style, _)), 1) => format!("{{{style}}}"),
        (Some((style, _)), start) => format!("{{{style}:{start}}}"),
    };
    format!("{}={prefix}{number}", u64::from(range.first_page) + 1)
}

/// `tpdf labels get <file.pdf>...`: a line for each range of a file's labels, as `--label`
/// has it.
pub(crate) fn labels(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    takes_only(options, "labels get", &["--quiet", "--password"])?;
    let lines = label_lines(path, doc);
    sound()?;
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

/// What `labels get` prints.
fn label_lines(path: &str, doc: &Document) -> Vec<String> {
    let ranges = doc.page_label_ranges();
    let mut lines = vec![match ranges.len() {
        0 => format!("{path}: no labels"),
        count => format!(
            "{path}: {}",
            plural(count, "range of labels", "ranges of labels")
        ),
    }];
    lines.extend(ranges.iter().map(|range| format!("  {}", labelled(range))));
    lines
}

/// `tpdf labels set <file.pdf> --label PAGE=LABEL... | --remove --out FILE`: what the pages
/// of a file are called, or that they are called nothing.
pub(crate) fn set_labels(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "labels set";
    takes(options, COMMAND, &["--label", "--remove"])?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let ranges = &options.settings.labels;
    if ranges.is_empty() != is_given(options, "--remove") {
        return Err(format!(
            "{COMMAND} needs --label PAGE=LABEL for each range of labels, or --remove for none"
        ));
    }
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "changing its labels")?;
    editor
        .set_page_labels(ranges)
        .map_err(|error| match error {
            PageLabelError::NoFirstPage => "no --label is of page 1: where the first pages are to \
                                        have none, it is `--label 1=`"
                .to_string(),
            PageLabelError::PastLastPage {
                first_page,
                pages: count,
            } => {
                let page = u64::from(first_page) + 1;
                format!("{path} has {}, so there is no page {page}", pages(count))
            }
            error => format!("{path}: {error}"),
        })?;
    let mut lines = vec![match ranges.len() {
        0 => format!("  {path}: no labels"),
        count => format!(
            "  {path}: {}",
            plural(count, "range of labels", "ranges of labels")
        ),
    }];
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

// ---------------------------------------------------------------------------
// The metadata
// ---------------------------------------------------------------------------

/// The date `raw` is: as `--date` has it, and with a time a zone, as [`dated`] writes it.
fn zoned(raw: &str) -> Option<Date> {
    let (at, offset) = match raw.strip_suffix('Z') {
        Some(at) => (at, Some(0)),
        None => match raw.rfind(['+', '-']).map(|sign| raw.split_at(sign)) {
            Some((at, zone)) if at.contains('T') => {
                let (hours, minutes) = zone.get(1..)?.split_once(':')?;
                let two = |raw: &str| -> Option<i32> {
                    let is_two = raw.len() == 2 && raw.bytes().all(|digit| digit.is_ascii_digit());
                    is_two.then(|| raw.parse().ok()).flatten()
                };
                let minutes = two(hours).filter(|hours| *hours < 24)? * 60
                    + two(minutes).filter(|minutes| *minutes < 60)?;
                let sign = if zone.starts_with('-') { -1 } else { 1 };
                (at, Some(sign * minutes))
            }
            _ => (raw, None),
        },
    };
    let is_whole = offset.is_none() || at.contains('T');
    date(at).filter(|_| is_whole).map(|date| Date {
        utc_offset_minutes: offset,
        ..date
    })
}

/// `tpdf metadata get <file.pdf>... [--xmp]`: a line for each thing of [`KEYS`] a file
/// says, or its packet of XMP as it is.
pub(crate) fn metadata(options: &Options) -> Result<(), String> {
    const COMMAND: &str = "metadata get";
    takes_only(options, COMMAND, &["--xmp", "--quiet", "--password"])?;
    if !is_given(options, "--xmp") {
        return run(options, |_, path, doc| {
            let lines = metadata_lines(path, doc);
            sound()?;
            for line in lines {
                println!("{line}");
            }
            Ok(())
        });
    }
    if options.files.len() > 1 {
        let files = options.files.len();
        return Err(format!(
            "{COMMAND} --xmp prints the packet of one file and was given {files}"
        ));
    }
    run(options, |_, path, doc| {
        let packet = doc.xmp_metadata();
        sound()?;
        let packet = packet.ok_or_else(|| format!("{path} has no XMP metadata"))?;
        let mut out = std::io::stdout().lock();
        let written = out.write_all(&packet);
        written.map_err(|e| format!("writing the packet: {e}"))
    })
}

/// What `metadata get` prints. A date that is none is as the file has it.
fn metadata_lines(path: &str, doc: &Document) -> Vec<String> {
    let info = doc.metadata();
    let date = |read: Option<Date>, raw: &Option<String>| match read {
        Some(date) => Some(dated(&date)),
        None => raw.clone(),
    };
    let trapped = info.trapped.map(|trapped| match trapped {
        Trapped::True => "true",
        Trapped::False => "false",
        Trapped::Unknown => "unknown",
    });
    let marks = doc.mark_info();
    let mark = |mark: Option<bool>| mark.map(|mark| mark.to_string());
    let packet = doc.xmp_metadata();
    let said = [
        info.title.clone(),
        info.author.clone(),
        info.subject.clone(),
        info.keywords.clone(),
        info.creator.clone(),
        info.producer.clone(),
        date(info.created(), &info.creation_date),
        date(info.modified(), &info.modification_date),
        trapped.map(str::to_string),
        doc.language(),
        doc.page_mode().map(|mode| mode.name().to_string()),
        doc.page_layout().map(|layout| layout.name().to_string()),
        mark(marks.marked),
        mark(marks.user_properties),
        mark(marks.suspects),
        packet.map(|packet| format!("{} bytes, printed with --xmp", packet.len())),
    ];
    let said = KEYS.iter().zip(said);
    let said = said.filter_map(|((name, _), said)| Some(format!("  {name:15} {}", shown(&said?))));
    let mut lines: Vec<String> = said.map(|line| line.trim_end().to_string()).collect();
    lines.insert(0, path.to_string());
    lines
}

/// `tpdf metadata set <file.pdf> --title TEXT ... --clear LIST --out FILE`: each thing of
/// [`KEYS`] that a flag gives as the flag has it, and those that `--clear` names taken
/// out.
///
/// The entries of the information dictionary and a packet of XMP say much of the same,
/// and neither is changed with the other ([`MetadataSync`]): where one that is changed
/// has the other beside it, that is said.
pub(crate) fn set_metadata(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "metadata set";
    let asked = &options.settings;
    takes(options, COMMAND, &METADATA)?;
    let out = needs_out(options, COMMAND, "FILE")?;
    if !METADATA.iter().any(|flag| is_given(options, flag)) {
        let names = KEYS.map(|(key, _)| format!("--{key}")).join(", ");
        return Err(format!(
            "{COMMAND} needs something to set, {names}; or --clear LIST"
        ));
    }
    let twice = |name: &&&str| is_given(options, &format!("--{name}"));
    if let Some(name) = asked.clear.iter().find(twice) {
        return Err(format!("choose one of --{name} and --clear {name}"));
    }
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    // What was said before is in no object that nothing names.
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "changing its metadata")?;

    let mut given = Vec::new();
    // Whether one half of the metadata was changed, and has the other beside it.
    let (mut info, mut packet) = (false, false);
    for name in &asked.clear {
        let taken = cleared(&mut editor, name).map_err(|e| format!("{path}: {name}: {e}"))?;
        given.push(match taken {
            true => format!("no {name}"),
            false => format!("no {name}, as before"),
        });
    }
    let beside = |sync: MetadataSync| sync == MetadataSync::OtherHalfUnchanged;
    for (name, text) in &asked.texts {
        let sync = match *name {
            "title" => editor.set_title(text),
            "author" => editor.set_author(text),
            "subject" => editor.set_subject(text),
            "keywords" => editor.set_keywords(text),
            "creator" => editor.set_creator(text),
            "producer" => editor.set_producer(text),
            "language" => {
                if !editor.set_language(Some(text)) {
                    return Err(format!(
                        "`--language {text}` is no tag of a language, such as `en` or `pt-BR`"
                    ));
                }
                given.push(format!("{name} {text}"));
                continue;
            }
            _ => {
                let data = std::fs::read(text).map_err(|e| format!("reading {text}: {e}"))?;
                let sync = editor.set_xmp_metadata(&data);
                let sync = sync.ok_or_else(|| format!("{path}: it has no catalog"))?;
                packet |= beside(sync);
                given.push(format!("{name} {text}"));
                continue;
            }
        };
        info |= beside(sync);
        given.push(format!("{name} {}", shown(text)));
    }
    for (name, date) in [("created", asked.created), ("modified", asked.modified)] {
        let Some(date) = date else {
            continue;
        };
        let sync = match name {
            "created" => editor.set_creation_date(date),
            _ => editor.set_modification_date(date),
        };
        let sync = sync.ok_or_else(|| format!("{} is no date of a file's", dated(&date)))?;
        info |= beside(sync);
        given.push(format!("{name} {}", dated(&date)));
    }
    if let Some(trapped) = asked.trapped {
        info |= beside(editor.set_trapped(trapped));
        given.push(format!("trapped {trapped:?}").to_lowercase());
    }
    let mut is_set = true;
    if let Some(mode) = asked.mode {
        is_set &= editor.set_page_mode(Some(mode));
        given.push(format!("page-mode {}", mode.name()));
    }
    if let Some(arrangement) = asked.arrangement {
        is_set &= editor.set_page_layout(Some(arrangement));
        given.push(format!("page-layout {}", arrangement.name()));
    }
    if asked.marks != MarkInfo::default() {
        let had = doc.mark_info();
        let is_cleared = |name| asked.clear.contains(&name);
        let now = |name, given: Option<bool>, had: Option<bool>| {
            given.or(had.filter(|_| !is_cleared(name)))
        };
        let marks = MarkInfo {
            marked: now("marked", asked.marks.marked, had.marked),
            user_properties: now(
                "user-properties",
                asked.marks.user_properties,
                had.user_properties,
            ),
            suspects: now("suspects", asked.marks.suspects, had.suspects),
        };
        is_set &= editor.set_mark_info(&marks);
        for (name, mark) in [
            ("marked", asked.marks.marked),
            ("user-properties", asked.marks.user_properties),
            ("suspects", asked.marks.suspects),
        ] {
            given.extend(mark.map(|mark| format!("{name} {mark}")));
        }
    }
    if !is_set {
        return Err(format!("{path}: it has no catalog"));
    }

    let mut lines = vec![format!("  {path}:")];
    lines.extend(given.iter().map(|given| format!("    {given}")));
    if info && !asked.texts.contains_key("xmp") {
        lines.push(
            "  its XMP metadata is as it was and may say otherwise: --xmp FILE writes another, \
             and --clear xmp takes it out"
                .to_string(),
        );
    }
    if packet {
        lines.push(
            "  its other metadata, title, author and the rest, is not read from --xmp and may \
             say otherwise"
                .to_string(),
        );
    }
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// Takes what [`KEYS`] calls `name` out of the document. Returns whether it was there.
fn cleared(editor: &mut DocumentEditor, name: &str) -> Result<bool, ObjectPathError> {
    let mut paths: Vec<String> = Vec::new();
    for (key, path) in KEYS {
        if key == name {
            paths.push(path.to_string());
            // An information dictionary is read where the catalog has it too.
            if path.starts_with("/Info/") {
                paths.push(format!("/Root{path}"));
            }
        }
    }
    let mut was_there = false;
    for path in paths {
        match editor.remove_entry(&path) {
            Ok(_) => was_there = true,
            Err(ObjectPathError::Missing { .. } | ObjectPathError::NothingInside { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(was_there)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::{fixture, held, reopen, scratch, write};
    use crate::written_support::authored;
    use tinker_pdf::{Destination, OutlineItem, OutlineStyle};

    fn parsed(command: &str, args: &[&str]) -> Result<Options, String> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        Options::of(command, &args)
    }

    fn options(command: &str, args: &[&str]) -> Options {
        parsed(command, args).expect("the arguments parse")
    }

    /// The entries `outline` is of, but for whether each is open.
    fn told(outline: &[OutlineItem]) -> Vec<(String, OutlineStyle, usize)> {
        let mut told = Vec::new();
        for item in outline {
            told.push((item.title.clone(), item.style, item.children.len()));
            told.extend(self::told(&item.children));
        }
        told
    }

    /// What `bookmarks get` prints of a file, `bookmarks set` writes into it: the outline
    /// of a fixture comes back as it was, in both forms, and changed as the text is.
    #[test]
    fn bookmarks_are_printed_and_set() {
        let dir = scratch("settings-bookmarks");
        let input = fixture("outline-3level.pdf");
        let has = reopen(&input, None).outline();
        assert!(!has.is_empty());
        for (args, name) in [(&[][..], "outline.txt"), (&["--json"][..], "outline.json")] {
            let args = [&[input.as_str()], args].concat();
            let get = options("bookmarks get", &args);
            let (text, said) = outline_text(&get, &reopen(&input, None)).expect("it reads");
            assert_eq!(said, Vec::<String>::new());
            let file = write(&dir, name, text.as_bytes());
            let out = format!("{dir}/{name}.pdf");
            let args = [&input, "--bookmarks", &file, "--out", &out];
            let lines = set_bookmarks(&options("bookmarks set", &args)).expect("it writes");
            let count = told(&has).len();
            assert_eq!(
                lines[0],
                format!("  {input}: an outline of {count} entries")
            );
            held("bookmarks set", (&input, None), &out, None);
            assert_eq!(reopen(&out, None).outline(), has, "{name}");
        }

        // A file that has none gets the one that is written by hand.
        let bare = fixture("simple-text.pdf");
        let file = write(
            &dir,
            "new.txt",
            b"One\tpage 1\tbold\topen\n  Two\tcolor 1 0 0\n",
        );
        let out = format!("{dir}/new.pdf");
        let args = [&bare, "--bookmarks", &file, "--out", &out];
        set_bookmarks(&options("bookmarks set", &args)).expect("it writes");
        held("bookmarks set", (&bare, None), &out, None);
        let outline = reopen(&out, None).outline();
        let [one] = &outline[..] else {
            panic!("{outline:?}");
        };
        assert!(one.open && one.style.bold);
        let Some(Destination::Explicit { page_index, .. }) = &one.destination else {
            panic!("{one:?}");
        };
        assert_eq!(
            (*page_index, one.children[0].title.as_str()),
            (Some(0), "Two")
        );
        assert_eq!(one.children[0].style.color, Some([1.0, 0.0, 0.0]));

        let gone = format!("{dir}/gone.pdf");
        let args = [&out, "--remove", "--out", &gone];
        let lines = set_bookmarks(&options("bookmarks set", &args)).expect("it writes");
        assert_eq!(lines[0], format!("  {out}: no outline"));
        held("bookmarks set --remove", (&out, None), &gone, None);
        assert_eq!(reopen(&gone, None).outline(), Vec::new());
    }

    /// What cannot be written as it is asked for is refused, and no file is made.
    #[test]
    fn bookmarks_that_cannot_be_set_are_refused() {
        let dir = scratch("settings-refused");
        let input = fixture("simple-text.pdf");
        let out = format!("{dir}/out.pdf");
        let slip = write(&dir, "slip.txt", b"One\n\tTwo\tcolour 1 0 0\n");
        let past = write(&dir, "past.txt", b"One\n\tTwo\tpage 9\n");
        let bytes = write(&dir, "bytes.txt", b"\xFF\xFE");
        for (args, why) in [
            (
                vec!["--bookmarks", &slip],
                "line 2: there is no `colour` here",
            ),
            (vec!["--bookmarks", &past], "\"Two\" goes to page 9"),
            (vec!["--bookmarks", &bytes], "is not UTF-8"),
            (
                vec!["--bookmarks", &past, "--remove"],
                "needs one of --bookmarks FILE",
            ),
            (vec![], "needs one of --bookmarks FILE"),
            (vec!["--remove", "--levels", "2"], "--levels"),
            (vec!["--remove", "--label", "1=a"], "takes no --label"),
        ] {
            let args = [vec![input.as_str(), "--out", &out], args].concat();
            let refused = set_bookmarks(&options("bookmarks set", &args));
            let refused = refused.expect_err("it is refused");
            assert!(refused.contains(why), "{refused}");
        }
        assert!(!std::path::Path::new(&out).exists());
        for args in [["a.pdf", "--levels", "7"], ["a.pdf", "--levels", "0"]] {
            assert!(parsed("bookmarks set", &args).is_err());
        }
    }

    /// The outline of a document's headings is printed and written with where they are
    /// from.
    #[test]
    fn an_outline_is_made_of_the_headings() {
        let dir = scratch("settings-headings");
        let input = fixture("formats/book.epub");
        let out = format!("{dir}/book.pdf");
        let convert = crate::writing::convert(&options("convert", &[&input, "--out", &out]));
        convert.expect("it converts");
        let book = std::fs::read(&out).expect("it is there");
        let book = authored("a converted book", book);
        let get = options("bookmarks get", &[&out, "--headings"]);
        let (text, said) = outline_text(&get, &book).expect("it reads");
        assert!(!text.is_empty());
        assert!(
            said[0].ends_with("as the document's tags have them"),
            "{said:?}"
        );

        let made = format!("{dir}/made.pdf");
        let args = [&out, "--headings", "--levels", "1", "--out", &made];
        let lines = set_bookmarks(&options("bookmarks set", &args)).expect("it writes");
        assert!(
            lines[1].ends_with("as the document's tags have them"),
            "{lines:?}"
        );
        held("bookmarks set --headings", (&out, None), &made, None);
        let outline = reopen(&made, None).outline();
        assert!(!outline.is_empty());
        assert!(outline.iter().all(|item| item.children.is_empty()));
    }

    /// The labels that are set are the ones that are printed, and those the pages have.
    #[test]
    fn labels_are_set_and_printed() {
        let dir = scratch("settings-labels");
        let input = fixture("outline-3level.pdf");
        let count = reopen(&input, None).page_count();
        assert!(count >= 3, "a fixture of several pages");
        assert_eq!(
            label_lines(&input, &reopen(&input, None)),
            [format!("{input}: no labels")]
        );
        let out = format!("{dir}/labelled.pdf");
        let args = [
            &input,
            "--label",
            "1={i}",
            "--label",
            "2=A-{{}}{1:7}",
            "--label",
            "3=Cover",
            "--out",
            &out,
        ];
        let lines = set_labels(&options("labels set", &args)).expect("it writes");
        assert_eq!(lines[0], format!("  {input}: 3 ranges of labels"));
        held("labels set", (&input, None), &out, None);
        let doc = reopen(&out, None);
        assert_eq!(doc.page_labels()[..3], ["i", "A-{}7", "Cover"]);
        let expected = [
            format!("{out}: 3 ranges of labels"),
            "  1={i}".to_string(),
            "  2=A-{{}}{1:7}".to_string(),
            "  3=Cover".to_string(),
        ];
        assert_eq!(label_lines(&out, &doc), expected);

        let gone = format!("{dir}/gone.pdf");
        let args = [&out, "--remove", "--out", &gone];
        set_labels(&options("labels set", &args)).expect("it writes");
        held("labels set --remove", (&out, None), &gone, None);
        assert!(reopen(&gone, None).page_labels().is_empty());

        let past = format!("{}={{1}}", count + 1);
        for (args, why) in [
            (vec!["--label", "2={1}"], "no --label is of page 1"),
            (
                vec!["--label", "1={1}", "--label", &past],
                "so there is no page",
            ),
            (
                vec!["--label", "1={1}", "--remove"],
                "needs --label PAGE=LABEL",
            ),
            (vec![], "needs --label PAGE=LABEL"),
        ] {
            let args = [vec![input.as_str(), "--out", "no.pdf"], args].concat();
            let refused = set_labels(&options("labels set", &args)).expect_err("it is refused");
            assert!(refused.contains(why), "{refused}");
        }
    }

    /// A range is read as it is written, and nothing else is one.
    #[test]
    fn a_range_of_labels_is_read_as_it_is_written() {
        for (raw, prefix, style, start) in [
            ("1={1}", "", LabelStyle::Decimal, 1),
            ("4294967296={i}", "", LabelStyle::RomanLower, 1),
            ("12=A-{I:4}", "A-", LabelStyle::RomanUpper, 4),
            ("12=a=b {a}", "a=b ", LabelStyle::LettersLower, 1),
            (
                "12={{{{1}}{A:4294967295}",
                "{{1}",
                LabelStyle::LettersUpper,
                u32::MAX,
            ),
            ("12=", "", LabelStyle::None, 1),
            ("12=Cover }}", "Cover }", LabelStyle::None, 1),
        ] {
            let read = range(raw).expect(raw);
            let prefix = Some(prefix.to_string()).filter(|prefix| !prefix.is_empty());
            assert_eq!(
                (&read.prefix, read.style, read.start),
                (&prefix, style, start)
            );
            assert_eq!(labelled(&read), raw);
        }
        for raw in [
            "",
            "1",
            "={1}",
            "0={1}",
            "a={1}",
            "-1={1}",
            "1={2}",
            "1={}",
            "1={1",
            "1=1}",
            "1={1}a",
            "1={i:0}",
            "1={i:}",
            "1={i:-1}",
            "1={1}{1}",
            "4294967297={1}",
        ] {
            assert_eq!(range(raw), None, "{raw}");
        }
    }

    /// Every key is written, printed under its name and taken out again.
    #[test]
    fn metadata_is_set_printed_and_cleared() {
        let dir = scratch("settings-metadata");
        let input = fixture("form-fields.pdf");
        let packet = b"<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x/>";
        let packet = write(&dir, "packet.xml", packet);
        let out = format!("{dir}/said.pdf");
        let given = [
            ("title", "A title \u{4e2d}"),
            ("author", "An author"),
            ("subject", "A subject"),
            ("keywords", "one, two"),
            ("creator", "A creator"),
            ("producer", "A producer"),
            ("created", "2024-02-29T10:20:30+05:30"),
            ("modified", "2025-12-31T23:59:59Z"),
            ("trapped", "unknown"),
            ("language", "pt-BR"),
            ("page-mode", "UseThumbs"),
            ("page-layout", "TwoPageRight"),
            ("marked", "false"),
            ("user-properties", "false"),
            ("suspects", "true"),
            ("xmp", &packet),
        ];
        let flags: Vec<String> = given.iter().map(|(name, _)| format!("--{name}")).collect();
        let mut args = vec![input.as_str(), "--out", &out];
        for (flag, (_, value)) in flags.iter().zip(&given) {
            args.extend([flag.as_str(), value]);
        }
        let lines = set_metadata(&options("metadata set", &args)).expect("it writes");
        assert!(
            lines.iter().any(|line| line == "    language pt-BR"),
            "{lines:?}"
        );
        held("metadata set", (&input, None), &out, None);

        let doc = reopen(&out, None);
        let printed = metadata_lines(&out, &doc);
        assert_eq!(printed.len(), 1 + given.len());
        for ((name, value), line) in given.iter().zip(&printed[1..]) {
            let value = match *name {
                "xmp" => "54 bytes, printed with --xmp",
                _ => value,
            };
            assert_eq!(line, &format!("  {name:15} {value}"));
        }
        assert_eq!(doc.metadata().title.as_deref(), Some("A title \u{4e2d}"));
        assert_eq!(doc.language().as_deref(), Some("pt-BR"));
        assert_eq!(doc.page_mode(), Some(PageMode::UseThumbs));
        assert_eq!(doc.page_layout(), Some(PageArrangement::TwoPageRight));
        assert_eq!(doc.mark_info().suspects, Some(true));
        assert_eq!(doc.xmp_metadata(), std::fs::read(&packet).ok());

        // One of a dictionary changed leaves the others in it.
        let one = format!("{dir}/one.pdf");
        let args = [&out, "--suspects", "false", "--title", "", "--out", &one];
        let lines = set_metadata(&options("metadata set", &args)).expect("it writes");
        assert!(lines
            .iter()
            .any(|line| line.contains("its XMP metadata is as it was")));
        held("metadata set", (&out, None), &one, None);
        let marks = MarkInfo {
            marked: Some(false),
            user_properties: Some(false),
            suspects: Some(false),
        };
        assert_eq!(reopen(&one, None).mark_info(), marks);
        assert_eq!(reopen(&one, None).metadata().title.as_deref(), Some(""));

        let gone = format!("{dir}/gone.pdf");
        let all = KEYS.map(|(key, _)| key).join(",");
        let args = [&out, "--clear", &all, "--out", &gone];
        let lines = set_metadata(&options("metadata set", &args)).expect("it writes");
        assert!(
            !lines.iter().any(|line| line.contains("as before")),
            "{lines:?}"
        );
        held("metadata set --clear", (&out, None), &gone, None);
        let said = metadata_lines(&gone, &reopen(&gone, None));
        assert_eq!(said, std::slice::from_ref(&gone));
        let bytes = std::fs::read(&gone).expect("it is there");
        assert!(!bytes.windows(9).any(|bytes| bytes == b"An author"));
    }

    #[test]
    fn metadata_that_is_none_is_refused() {
        for args in [
            ["a.pdf", "--created", "2024-02-30T10:00+1:00"],
            ["a.pdf", "--created", "2024-02-28Z"],
            ["a.pdf", "--modified", "yesterday"],
            ["a.pdf", "--trapped", "maybe"],
            ["a.pdf", "--page-mode", "outlines"],
            ["a.pdf", "--page-layout", "UseNone"],
            ["a.pdf", "--marked", "yes"],
            ["a.pdf", "--clear", "title,date"],
        ] {
            assert!(parsed("metadata set", &args).is_err(), "{args:?}");
        }
        let input = fixture("simple-text.pdf");
        for (args, why) in [
            (
                vec!["--language", "Portuguese (Brazil)"],
                "is no tag of a language",
            ),
            (
                vec!["--title", "a", "--clear", "title"],
                "choose one of --title",
            ),
            (vec![], "needs something to set"),
            (vec!["--headings"], "takes no --headings"),
        ] {
            let args = [vec![input.as_str(), "--out", "no.pdf"], args].concat();
            let refused = set_metadata(&options("metadata set", &args));
            let refused = refused.expect_err("it is refused");
            assert!(refused.contains(why), "{refused}");
        }
        assert_eq!(shown("a\u{202e}b\nc"), "a\\u{202e}b\\nc");
    }
}

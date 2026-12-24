//! `tpdf attachments`: the files a document carries, listed, added, taken out of it and
//! written out of it.
//!
//! Wrappers over the facade (ruling 11). A document has files of its own, each filed under
//! a name (7.11.4), and `attachments add` and `attachments remove` are of those:
//! [`DocumentEditor::attach_file`], [`DocumentEditor::replace_attached_file`] and
//! [`DocumentEditor::detach_files`], saved as every writing command saves (`writing`'s
//! documentation). An annotation attaches others to a place on its page (12.5.6.15), and
//! `attachments list` and `attachments extract` are of both; `annots remove` takes one of
//! these out with its annotation.
//!
//! `list` reads no file, and prints what the document says of each. `extract` hands over the
//! bytes there are, and says so where they are not those the document's checksum is of. The
//! names it writes them under are its own ([`safe`]): what a document calls a file is any
//! text at all, and leads neither out of the directory nor over a file that is in it. With
//! `--folders` the files of a portfolio (12.3.5) are under the folders they are in, by the
//! paths that [`portfolio::paths`] makes of those.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;

use tinker_pdf::portfolio::{self, PortfolioFile};
use tinker_pdf::{
    AnnotationPayload, Attachment, Date, Detached, Document, FileChecksum, ObjRef, WriteOptions,
};

use crate::annots::{each, is_asked, is_given, place};
use crate::writing::{
    attach_as, check, needs_out, only_input, open_input, plural, rewrite, save_to, takes,
    write_pages,
};
use crate::Options;

/// The flags that say which files are meant: one of the document's own by its name, or
/// those of annotations by where they are.
const WHICH: [&str; 4] = ["--name", "--page", "--pages", "--number"];

/// A file the document has, by what has it.
struct Held {
    /// How a line begins that is about it: its name, or the annotation that attaches it.
    by: String,
    filename: Option<String>,
    /// The names of the folders it is in, the first the one that the others are in.
    folders: Vec<String>,
    description: Option<String>,
    /// Its bytes, where the document names any.
    stream: Option<ObjRef>,
}

impl Held {
    /// The file as a portfolio has one, so far as it says where it goes.
    fn placed(&self) -> PortfolioFile {
        let filename = self.filename.clone().unwrap_or_default();
        PortfolioFile {
            folder: None,
            path: self.folders.clone(),
            name: filename.clone(),
            details: Vec::new(),
            file: Attachment {
                name: filename.clone(),
                filename,
                description: None,
                stream: self.stream,
                size: None,
            },
        }
    }
}

/// The files the flags ask for: the document's own, and those that annotations of the pages
/// `of` attach; every one, where none of [`WHICH`] is given.
fn asked(options: &Options, doc: &Document, of: &[u32]) -> Result<Vec<Held>, String> {
    let placed = WHICH[1..].iter().any(|flag| is_given(options, flag));
    match options.name.as_deref() {
        Some(_) if placed => Err(
            "--name is of a file of the document's own, and --page, --pages and --number of \
             the ones that annotations attach: give the one or the others"
                .to_string(),
        ),
        Some(name) => Ok(own(doc, Some(name))),
        None if placed => attached(options, doc, of),
        None => {
            let mut files = own(doc, None);
            files.append(&mut attached(options, doc, of)?);
            Ok(files)
        }
    }
}

/// The document's own files, or the ones that are filed under `name`.
fn own(doc: &Document, name: Option<&str>) -> Vec<Held> {
    let files = doc.portfolio_files().into_iter();
    let files = files.filter(|file| name.is_none_or(|name| name == file.file.name));
    files
        .map(|PortfolioFile { file, path, .. }| Held {
            by: format!("{:?}", file.name),
            filename: Some(file.filename),
            folders: path,
            description: file.description,
            stream: file.stream,
        })
        .collect()
}

/// The files that the annotations of the pages `of` attach which the flags ask for.
fn attached(options: &Options, doc: &Document, of: &[u32]) -> Result<Vec<Held>, String> {
    let mut files = Vec::new();
    for &index in of {
        let Some(page) = doc.page(index) else {
            continue;
        };
        let read = |first| Ok(page.annotations_from(first));
        each(read, |at, annotation| {
            let AnnotationPayload::FileAttachment { file, .. } = &annotation.payload else {
                return Ok(());
            };
            if is_asked(options, at, annotation) {
                let file = file.as_ref();
                files.push(Held {
                    by: place(index, at),
                    filename: file.and_then(|file| file.name.clone()),
                    folders: Vec::new(),
                    description: file.and_then(|file| file.description.clone()),
                    stream: file.and_then(|file| file.embedded),
                });
            }
            Ok(())
        })?;
        crate::sound()?;
    }
    Ok(files)
}

/// `tpdf attachments list <file.pdf>...`: a line for each file the flags ask for.
pub(crate) fn list(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    for line in list_lines(options, path, doc)? {
        println!("{line}");
    }
    Ok(())
}

/// What `attachments list` prints, built rather than printed so it can be asserted on.
fn list_lines(options: &Options, path: &str, doc: &Document) -> Result<Vec<String>, String> {
    let files = asked(options, doc, &options.pages(doc))?;
    let mut lines = vec![format!("{path}: {}", counted(files.len()))];
    lines.extend(files.iter().map(|file| described(doc, file)));
    Ok(lines)
}

fn counted(files: usize) -> String {
    match files {
        0 => "no files".to_string(),
        files => plural(files, "file", "files"),
    }
}

/// A line of `attachments list`: what has the file, and what is said of it.
fn described(doc: &Document, file: &Held) -> String {
    let (name, description) = (file.filename.as_deref(), file.description.as_deref());
    let said = said_of(doc, name, None, file.stream, description);
    format!("  {}: {said}", file.by)
}

/// What a line says of a file: the name that the document has for it, its type, which is
/// `mime` where something other than the file states one, its size and its dates, and its
/// description.
pub(crate) fn said_of(
    doc: &Document,
    name: Option<&str>,
    mime: Option<&str>,
    stream: Option<ObjRef>,
    description: Option<&str>,
) -> String {
    let named = name.map(|name| format!("{name:?}"));
    let mut said = named.unwrap_or_else(|| "a file of no name".to_string());
    let info = stream.and_then(|r| doc.embedded_file_info(r));
    let own = info.as_ref().and_then(|info| info.mime_type.as_deref());
    let mime = mime.or(own);
    said.extend(mime.map(|mime| format!(", {}", mime.escape_debug())));
    match info {
        None => said.push_str(", which the document does not carry"),
        Some(info) => {
            said.extend(info.size.map(|size| format!(", {size} bytes")));
            said.extend(info.created.map(|date| format!(", made {}", dated(&date))));
            let modified = info.modified;
            said.extend(modified.map(|date| format!(", changed {}", dated(&date))));
        }
    }
    said.extend(description.map(|description| format!(": {description:?}")));
    said
}

/// A date as ISO 8601 writes one, with its zone where it has one.
pub(crate) fn dated(date: &Date) -> String {
    let Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
        utc_offset_minutes,
    } = date;
    let zone = utc_offset_minutes.map_or_else(String::new, |offset| match offset {
        0 => "Z".to_string(),
        _ => {
            let sign = if offset < 0 { '-' } else { '+' };
            let (hours, minutes) = (offset.unsigned_abs() / 60, offset.unsigned_abs() % 60);
            format!("{sign}{hours:02}:{minutes:02}")
        }
    });
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{zone}")
}

/// `tpdf attachments add <file.pdf> --attach FILE [--name NAME] [--mime TYPE]
/// [--description TEXT] [--replace] --out FILE`: `attach`, which with `--replace` puts the
/// file in the place of the one of its name.
pub(crate) fn add(options: &Options) -> Result<Vec<String>, String> {
    let own = ["--attach", "--name", "--mime", "--description", "--replace"];
    attach_as(options, "attachments add", &own)
}

/// `tpdf attachments remove <file.pdf> --name NAME | --all --out FILE`: the document's own
/// files that have the name, or every one of them, taken out.
///
/// One that something else in the document has too, such as an annotation, is no longer among
/// the document's files and still in it, which its line says.
pub(crate) fn remove(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "attachments remove";
    takes(options, COMMAND, &["--name", "--all"])?;
    let out = needs_out(options, COMMAND, "FILE")?;
    if is_given(options, "--all") == options.name.is_some() {
        return Err(format!(
            "{COMMAND} needs which file to take out: --name NAME, or --all for every one"
        ));
    }
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "taking files out of it")?;

    let names: BTreeSet<String> = match &options.name {
        Some(name) => [name.clone()].into(),
        None => doc.attachments().into_iter().map(|f| f.name).collect(),
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let went = editor
        .detach_files(&names)
        .map_err(|e| format!("{path}: {e}"))?;
    let mut lines = vec![format!("  {path}: {} removed", counted(names.len()))];
    lines.extend(names.iter().zip(&went).map(|(name, went)| match went {
        Detached::Deleted => format!("  removed {name:?}"),
        Detached::HeldElsewhere => {
            format!("  removed {name:?}, which something else in the document still has")
        }
    }));
    if options.name.is_none() {
        let of: Vec<u32> = (0..doc.page_count()).collect();
        let left = attached(options, &doc, &of)?;
        let left = left.iter().filter(|file| file.stream.is_some()).count();
        if left > 0 {
            let files = plural(left, "file", "files");
            lines.push(format!(
                "  left {files} that annotations attach: `tpdf annots remove` takes those out"
            ));
        }
    }
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// `tpdf attachments extract <file.pdf> --out DIR [--folders] [--name NAME | --page N |
/// --pages LIST [--number LIST]]`: the files the flags ask for, each written into the
/// directory under a name of its own, and with `--folders` in a directory there for each
/// folder that a portfolio has it in.
///
/// One the document does not carry, or cannot be read, is named with why, and is an error
/// where it is the one that `--name` asks for. A file that is already in the directory is
/// never written over nor a folder that is there written into, and then nothing is written.
pub(crate) fn extract(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "attachments extract";
    let own = [&WHICH[..], &["--folders", "--out", "--quiet", "--password"]].concat();
    if let Some(flag) = options
        .given
        .iter()
        .find(|flag| !own.contains(&flag.as_str()))
    {
        return Err(format!("{COMMAND} takes no {flag}"));
    }
    let out = needs_out(options, COMMAND, "DIR")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let of = write_pages(options, doc.page_count(), path)?;
    let files = asked(options, &doc, &of)?;
    if let (Some(name), []) = (&options.name, files.as_slice()) {
        return Err(format!("{path}: no file is attached as {name:?}"));
    }
    if files.is_empty() {
        return Ok(vec![format!("{path}: no files")]);
    }

    let named: Vec<String> = if is_given(options, "--folders") {
        portfolio::paths(&files.iter().map(Held::placed).collect::<Vec<_>>())
    } else {
        let mut names = Names::default();
        let files = files.iter();
        files
            .map(|file| names.of(file.filename.as_deref()))
            .collect()
    };
    // What is made in the directory: a file, or the folder that everything of a path is in.
    let firsts = named.iter().map(|path| path.split('/').next());
    room_for(out, firsts.flatten())?;
    let mut lines = Vec::new();
    let mut written = 0;
    for (file, place) in files.iter().zip(&named) {
        crate::sound()?;
        let to = format!("{out}/{place}");
        let read = file.stream.map(|r| doc.embedded_file_data(r));
        let read = match read {
            Some(Ok(read)) => read,
            missing => {
                let why = missing.and_then(Result::err).map_or_else(
                    || "the document does not carry it".to_string(),
                    |e| e.to_string(),
                );
                if options.name.is_some() {
                    return Err(format!("{path}: {}: {why}", file.by));
                }
                lines.push(format!("  {}: not written, {why}", file.by));
                continue;
            }
        };
        if let Some((folders, _)) = place.rsplit_once('/') {
            let folders = format!("{out}/{folders}");
            std::fs::create_dir_all(&folders).map_err(|e| format!("creating {folders}: {e}"))?;
        }
        let wrote = write_new(&to, &read.data, read.checksum)?;
        written += 1;
        lines.push(format!("  {}: {wrote}", file.by));
    }
    lines.insert(0, format!("{path}: {} written to {out}", counted(written)));
    Ok(lines)
}

/// Makes the directory `out`, where nothing of `names` is in it yet.
pub(crate) fn room_for<'a>(out: &str, names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut paths = names.map(|name| format!("{out}/{name}"));
    if let Some(there) = paths.find(|path| std::fs::symlink_metadata(path).is_ok()) {
        return Err(format!(
            "{there} is there already, and nothing is written over: give another --out DIR"
        ));
    }
    std::fs::create_dir_all(out).map_err(|e| format!("creating {out}: {e}"))
}

/// Writes `data` to `to`, which nothing is at yet, and gives what a line says of that:
/// whether the bytes are those its checksum is of, too.
pub(crate) fn write_new(to: &str, data: &[u8], checksum: FileChecksum) -> Result<String, String> {
    let mut open = std::fs::OpenOptions::new();
    open.write(true)
        .create_new(true)
        .open(to)
        .and_then(|mut to| to.write_all(data))
        .map_err(|e| format!("writing {to}: {e}"))?;
    let sound = match checksum {
        FileChecksum::Differs => ", which are not those its checksum is of",
        _ => "",
    };
    Ok(format!("wrote {to} ({} bytes){sound}", data.len()))
}

/// The names a directory's new files have, each of one file.
#[derive(Default)]
pub(crate) struct Names {
    /// The names there are, as a file system that does not tell case apart compares them.
    taken: BTreeSet<String>,
    /// The number the last file of a name was given.
    last: HashMap<String, u32>,
}

impl Names {
    /// A name for a file that a document calls `name`: [`safe`], and with a number before
    /// its extension where another file has that.
    pub(crate) fn of(&mut self, name: Option<&str>) -> String {
        let name = safe(name.unwrap_or_default());
        if self.taken.insert(name.to_lowercase()) {
            return name;
        }
        let (stem, extension) = parts(&name);
        let last = self.last.entry(name.to_lowercase()).or_insert(1);
        loop {
            *last += 1;
            let numbered = format!("{stem}-{last}{extension}");
            if self.taken.insert(numbered.to_lowercase()) {
                return numbered;
            }
        }
    }
}

/// `name` taken apart before the dot of its extension.
fn parts(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 16 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// The most bytes of a name, a number that [`Names`] gives it aside: file systems take 255.
const MOST: usize = 200;

/// The devices that Windows opens for a file of the name, whatever its extension.
const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

/// A name that a file can have in a directory of any system, from what a document calls it,
/// which may be a path (7.11.2) and may be anything: its last part, with `_` for each
/// character that some system's names cannot have and each that changes how the rest of the
/// line reads, and not the name of a device, nor nothing, nor nothing but dots.
fn safe(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let is_unfit = |c: char| {
        c.is_control()
            || "<>:\"|?*".contains(c)
            || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    let clean: String = last
        .chars()
        .map(|c| if is_unfit(c) { '_' } else { c })
        .collect();
    let mut clean = clean.trim().trim_end_matches(['.', ' ']).to_string();
    if clean.len() > MOST {
        let (stem, extension) = parts(&clean);
        let end = (0..=MOST - extension.len()).rev();
        let end = end.into_iter().find(|end| stem.is_char_boundary(*end));
        clean = format!("{}{extension}", &stem[..end.unwrap_or_default()]);
    }
    let device = clean.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let is_port = |device: &str| {
        let number = device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"));
        number.is_some_and(|n| n.chars().count() == 1 && n != "0")
    };
    if clean.is_empty() {
        "attachment".to_string()
    } else if DEVICES.contains(&device.as_str()) || is_port(&device) {
        format!("_{clean}")
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::{fixture, held, parse, reopen, scratch, write};
    use crate::written_support::authored;
    use std::path::Path;
    use tinker_pdf::portfolio::{Portfolio, PortfolioFolder};
    use tinker_pdf::{DocumentBuilder, EmbeddedFile, Object, PdfString};

    /// What `attachments list` prints of the one file that `args` name.
    fn listed(args: &[&str]) -> Vec<String> {
        let options = parse(args);
        let path = options.files.first().expect("a file");
        list_lines(&options, path, &reopen(path, None)).expect("it lists")
    }

    /// The files of the document at `path` as the facade reads them: each one's name, its
    /// file name and its bytes, the document's own and then those of its first page.
    fn read(path: &str) -> Vec<(String, String, Vec<u8>)> {
        let doc = reopen(path, None);
        let bytes = |stream: Option<ObjRef>| {
            let file = doc.embedded_file_data(stream.expect("a stream"));
            let file = file.expect("read");
            assert_eq!(file.checksum, FileChecksum::Matches);
            file.data
        };
        let own = doc.attachments().into_iter();
        let mut files: Vec<_> = own
            .map(|file| (file.name, file.filename, bytes(file.stream)))
            .collect();
        for annotation in doc.page(0).expect("a page").annotations() {
            if let AnnotationPayload::FileAttachment { file, .. } = annotation.payload {
                let file = file.expect("a file");
                let name = file.name.expect("a name");
                files.push((String::new(), name, bytes(file.embedded)));
            }
        }
        files
    }

    /// The names of the files that are in `dir`, in order.
    fn entries(dir: &str) -> Vec<String> {
        let entries = std::fs::read_dir(dir).expect("a directory");
        let mut names: Vec<String> = entries
            .map(|entry| entry.expect("an entry").file_name().into_string())
            .map(|name| name.expect("a name in Unicode"))
            .collect();
        names.sort();
        names
    }

    /// Every file of the fixture is on a line, the document's own and the one that an
    /// annotation attaches, or the ones that are asked for.
    #[test]
    fn list_prints_what_the_document_says_of_its_files() {
        let path = fixture("annotations.pdf");
        let readings = "  \"readings\": \"readings.csv\", text/csv, 32 bytes, \
                        made 2026-03-01T08:00:00Z, changed 2026-03-01T08:30:00Z: \
                        \"The level at each hour\"";
        let remarks = "  \"remarks\": \"remarks.txt\", text/plain, 27 bytes";
        let bank = "  annotation 9 on page 1: \"bank.txt\", text/plain, 28 bytes";
        let head = |files: &str| format!("{path}: {files}");
        assert_eq!(
            listed(&[&path]),
            [head("3 files").as_str(), readings, remarks, bank]
        );
        let one = head("1 file");
        assert_eq!(listed(&[&path, "--name", "remarks"]), [&one, remarks]);
        assert_eq!(listed(&[&path, "--page", "1"]), [&one, bank]);
        assert_eq!(listed(&[&path, "--number", "8-9"]), [&one, bank]);
        for none in [["--page", "2"], ["--number", "3"], ["--name", "bank"]] {
            assert_eq!(listed(&[&path, none[0], none[1]]), [head("no files")]);
        }
        let plain = fixture("simple-text.pdf");
        assert_eq!(listed(&[&plain]), [format!("{plain}: no files")]);

        let both = parse(&[&path, "--name", "remarks", "--page", "1"]);
        let refused = list_lines(&both, &path, &reopen(&path, None));
        assert!(refused.is_err_and(|why| why.starts_with("--name is of a file")));
    }

    /// Each date is as the document states it, with the zone it states.
    #[test]
    fn a_date_keeps_its_zone() {
        let date = |utc_offset_minutes| Date {
            year: 2024,
            month: 5,
            day: 2,
            hour: 9,
            minute: 30,
            second: 7,
            utc_offset_minutes,
        };
        for (zone, said) in [
            (None, "2024-05-02T09:30:07"),
            (Some(0), "2024-05-02T09:30:07Z"),
            (Some(330), "2024-05-02T09:30:07+05:30"),
            (Some(-210), "2024-05-02T09:30:07-03:30"),
        ] {
            assert_eq!(dated(&date(zone)), said);
        }
    }

    /// A file is added, put in the place of another and taken out, and each time the file
    /// that is written says so to the facade and to the strict validator.
    #[test]
    fn a_file_is_added_replaced_and_removed() {
        let dir = scratch("attachments-edit");
        let source = fixture("annotations.pdf");
        let [readings, remarks, bank]: [(String, String, Vec<u8>); 3] =
            read(&source).try_into().expect("three files");

        let notes = write(&dir, "notes.txt", b"Read at noon.");
        let added = format!("{dir}/added.pdf");
        let args = [
            &source, "--attach", &notes, "--name", "at noon", "--out", &added,
        ];
        let lines = add(&parse(&args)).expect("added");
        let said = format!("  {source}: {notes} attached as `at noon` (13 bytes)");
        assert_eq!(lines[0], said);
        held("the file with one more", (&source, None), &added, None);
        let noon = (
            "at noon".into(),
            "notes.txt".into(),
            b"Read at noon.".to_vec(),
        );
        let all = [
            noon.clone(),
            readings.clone(),
            remarks.clone(),
            bank.clone(),
        ];
        assert_eq!(read(&added), all);

        // What no flag says stays as it was, but for the dates of the bytes that went.
        let newer = write(&dir, "newer.csv", b"0,1.9\n");
        let replaced = format!("{dir}/replaced.pdf");
        let args = [
            &added,
            "--attach",
            &newer,
            "--name",
            "readings",
            "--replace",
            "--out",
            &replaced,
        ];
        let lines = add(&parse(&args)).expect("replaced");
        let said = format!("  {added}: {newer} put in place of `readings` (6 bytes)");
        assert_eq!(lines[0], said);
        held("the file with another", (&added, None), &replaced, None);
        let newer = ("readings".into(), "newer.csv".into(), b"0,1.9\n".to_vec());
        assert_eq!(
            read(&replaced),
            [noon, newer, remarks.clone(), bank.clone()]
        );
        assert_eq!(
            listed(&[&replaced, "--name", "readings"])[1],
            "  \"readings\": \"newer.csv\", text/csv, 6 bytes: \"The level at each hour\""
        );

        let out = format!("{dir}/removed.pdf");
        let args = [&source, "--name", "readings", "--out", &out];
        let lines = remove(&parse(&args)).expect("removed");
        let said = [
            format!("  {source}: 1 file removed"),
            "  removed \"readings\"".into(),
        ];
        assert_eq!(lines[..2], said);
        assert!(lines[2].starts_with(&format!("wrote {out} (")), "{lines:?}");
        held("the file without it", (&source, None), &out, None);
        assert_eq!(read(&out), [remarks, bank.clone()]);
        let bytes = std::fs::read(&out).expect("the file");
        assert!(!bytes.windows(12).any(|window| window == b"readings.csv"));

        let out = format!("{dir}/none.pdf");
        let lines = remove(&parse(&[&source, "--all", "--out", &out])).expect("removed");
        assert_eq!(
            lines[..4],
            [
                format!("  {source}: 2 files removed"),
                "  removed \"readings\"".to_string(),
                "  removed \"remarks\"".to_string(),
                "  left 1 file that annotations attach: `tpdf annots remove` takes those out"
                    .to_string(),
            ]
        );
        held("the file with none of its own", (&source, None), &out, None);
        assert_eq!(read(&out), [bank]);
    }

    /// What is asked for is written out byte for byte, under the name the document has for
    /// it, and over nothing that is there.
    #[test]
    fn files_are_extracted_as_the_facade_reads_them() {
        let dir = scratch("attachments-extract");
        let source = fixture("annotations.pdf");
        let files = read(&source);
        let out = format!("{dir}/all/of/them");
        let lines = extract(&parse(&[&source, "--out", &out])).expect("written");
        assert_eq!(
            lines,
            [
                format!("{source}: 3 files written to {out}"),
                format!("  \"readings\": wrote {out}/readings.csv (32 bytes)"),
                format!("  \"remarks\": wrote {out}/remarks.txt (27 bytes)"),
                format!("  annotation 9 on page 1: wrote {out}/bank.txt (28 bytes)"),
            ]
        );
        assert_eq!(entries(&out), ["bank.txt", "readings.csv", "remarks.txt"]);
        for (_, name, data) in &files {
            let written = std::fs::read(format!("{out}/{name}")).expect("written");
            assert_eq!(&written, data, "{name}");
        }

        for (flags, name) in [
            (["--name", "remarks"], "remarks.txt"),
            (["--page", "1"], "bank.txt"),
        ] {
            let out = format!("{dir}/{name}");
            let args = [&source, flags[0], flags[1], "--out", &out];
            extract(&parse(&args)).expect("written");
            assert_eq!(entries(&out), [name]);
        }

        write(&out, "remarks.txt", b"my own");
        std::fs::remove_file(format!("{out}/bank.txt")).expect("removed");
        let refused = extract(&parse(&[&source, "--out", &out]));
        // The first that is in the way.
        assert_eq!(
            refused,
            Err(format!(
                "{out}/readings.csv is there already, and nothing is written over: give another \
                 --out DIR"
            ))
        );
        assert_eq!(entries(&out), ["readings.csv", "remarks.txt"]);
        let mine = std::fs::read(format!("{out}/remarks.txt")).expect("mine");
        assert_eq!(mine, b"my own");

        // Nothing to write makes no directory.
        let none = format!("{dir}/none");
        let plain = fixture("simple-text.pdf");
        let lines = extract(&parse(&[&plain, "--out", &none]));
        assert_eq!(lines, Ok(vec![format!("{plain}: no files")]));
        assert!(!Path::new(&none).exists());
    }

    /// Bytes that are not those the checksum is of are written out, and said to be.
    #[test]
    fn a_damaged_file_is_extracted_and_said_to_be() {
        let dir = scratch("attachments-damaged");
        let mut bytes = std::fs::read(fixture("annotations.pdf")).expect("the fixture");
        let whole = read(&fixture("annotations.pdf"))[1].2.clone();
        let at = bytes
            .windows(whole.len())
            .position(|window| window == whole);
        let at = at.expect("the file is in the bytes");
        bytes[at] ^= 1;
        let damaged = write(&dir, "damaged.pdf", &bytes);
        let out = format!("{dir}/out");
        let lines = extract(&parse(&[&damaged, "--out", &out])).expect("written");
        assert_eq!(
            lines[2],
            format!(
                "  \"remarks\": wrote {out}/remarks.txt (27 bytes), which are not those its \
                 checksum is of"
            )
        );
        assert!(lines[1].ends_with("(32 bytes)") && lines[3].ends_with("(28 bytes)"));
        let written = std::fs::read(format!("{out}/remarks.txt")).expect("written");
        assert_eq!(written, bytes[at..at + whole.len()]);
    }

    /// Whatever a document calls its files, each is written into the directory, under a
    /// name of its own.
    #[test]
    fn no_name_leads_out_of_the_directory() {
        let dir = scratch("attachments-names");
        let mut builder = DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |_| {});
        let plain = authored("one page", builder.finish());
        let mut editor = plain.editor();
        let long = "x".repeat(300);
        let names = [
            ("../../up.txt", "up.txt"),
            ("/etc/up.txt", "up-2.txt"),
            ("C:\\temp\\UP.TXT", "UP-3.TXT"),
            ("up-2.txt", "up-2-2.txt"),
            ("..", "attachment"),
            ("", "attachment-2"),
            ("a/", "attachment-3"),
            ("nul.txt", "_nul.txt"),
            ("Com1", "_Com1"),
            ("console", "console"),
            ("a\u{202E}gpj.exe", "a_gpj.exe"),
            ("line\nend?", "line_end_"),
            (".profile", ".profile"),
            ("\u{e9}t\u{e9}. ", "\u{e9}t\u{e9}"),
            (long.as_str(), &long[..MOST]),
        ];
        for (at, (name, _)) in names.iter().enumerate() {
            let file = EmbeddedFile {
                name: format!("{at:02}"),
                filename: name.to_string(),
                data: name.as_bytes().to_vec(),
                ..EmbeddedFile::default()
            };
            editor.attach_file(&file).expect("attached");
        }
        let bytes = editor.save(&WriteOptions::default());
        authored("a document of odd names", bytes.clone());
        let path = write(&dir, "odd.pdf", &bytes);
        let out = format!("{dir}/in/here");
        extract(&parse(&[&path, "--out", &out])).expect("written");
        let mut expected: Vec<&str> = names.iter().map(|(_, own)| *own).collect();
        expected.sort_unstable();
        assert_eq!(entries(&out), expected);
        for (name, own) in names {
            let written = std::fs::read(format!("{out}/{own}")).expect("written");
            assert_eq!(written, name.as_bytes(), "{own}");
        }
        assert_eq!(entries(&dir), ["in", "odd.pdf"]);
        assert_eq!(entries(&format!("{dir}/in")), ["here"]);
    }

    /// Every file that is in `dir`, by its path from there, with its bytes.
    fn tree(dir: &str) -> Vec<(String, Vec<u8>)> {
        let mut files = Vec::new();
        let mut left = vec![String::new()];
        while let Some(at) = left.pop() {
            for name in entries(&format!("{dir}{at}")) {
                let path = format!("{at}/{name}");
                match std::fs::read(format!("{dir}{path}")) {
                    Ok(bytes) => files.push((path[1..].to_string(), bytes)),
                    Err(_) => left.push(path),
                }
            }
        }
        files.sort();
        files
    }

    /// The files of a portfolio go under the folders they are in, whatever those are
    /// called, and a folder that is there already is left alone.
    #[test]
    fn a_portfolio_is_extracted_into_its_folders() {
        let dir = scratch("attachments-folders");
        let mut builder = DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |_| {});
        let plain = authored("one page", builder.finish());
        let mut editor = plain.editor();
        let folder = |id: u32, name: &str, folders| PortfolioFolder {
            id: Some(id),
            folders,
            ..PortfolioFolder::new(name)
        };
        let inner = vec![folder(3, "2024", Vec::new())];
        let folders = vec![folder(1, "Tides", inner), folder(2, "Letters", Vec::new())];
        let portfolio = Portfolio {
            folders: Some(folder(0, "All", folders)),
            ..Portfolio::default()
        };
        editor.set_portfolio(Some(&portfolio)).expect("it is one");
        for (id, name) in [(0, "a.txt"), (1, "a.txt"), (2, "b.txt"), (3, "a.txt")] {
            let file = EmbeddedFile {
                name: PortfolioFolder::file_name(id, name),
                filename: name.to_string(),
                data: format!("{name} in {id}").into_bytes(),
                ..EmbeddedFile::default()
            };
            editor.attach_file(&file).expect("attached");
        }
        let bytes = editor.save(&WriteOptions::default());
        let document = authored("a portfolio", bytes.clone());
        let path = write(&dir, "portfolio.pdf", &bytes);
        let out = format!("{dir}/in/here");
        let lines = extract(&parse(&[&path, "--folders", "--out", &out])).expect("written");
        assert_eq!(
            lines,
            [
                format!("{path}: 4 files written to {out}"),
                format!("  \"<0>a.txt\": wrote {out}/a.txt (10 bytes)"),
                format!("  \"<1>a.txt\": wrote {out}/Tides/a.txt (10 bytes)"),
                format!("  \"<2>b.txt\": wrote {out}/Letters/b.txt (10 bytes)"),
                format!("  \"<3>a.txt\": wrote {out}/Tides/2024/a.txt (10 bytes)"),
            ]
        );
        let at = |path: &str, bytes: &str| (path.to_string(), bytes.as_bytes().to_vec());
        assert_eq!(
            tree(&out),
            [
                at("Letters/b.txt", "b.txt in 2"),
                at("Tides/2024/a.txt", "a.txt in 3"),
                at("Tides/a.txt", "a.txt in 1"),
                at("a.txt", "a.txt in 0"),
            ]
        );
        // One of them, and all of them beside each other.
        let one = format!("{dir}/one");
        let args = [&path, "--folders", "--name", "<3>a.txt", "--out", &one];
        extract(&parse(&args)).expect("written");
        assert_eq!(tree(&one), [at("Tides/2024/a.txt", "a.txt in 3")]);
        let flat = format!("{dir}/flat");
        extract(&parse(&[&path, "--out", &flat])).expect("written");
        assert_eq!(entries(&flat), ["a-2.txt", "a-3.txt", "a.txt", "b.txt"]);

        // A folder that is there is not written into.
        std::fs::remove_file(format!("{out}/a.txt")).expect("removed");
        let before = tree(&out);
        let refused = extract(&parse(&[&path, "--folders", "--out", &out]));
        assert_eq!(
            refused,
            Err(format!(
                "{out}/Tides is there already, and nothing is written over: give another --out DIR"
            ))
        );
        assert_eq!(tree(&out), before);

        // Names that no writer gives a folder.
        let mut editor = document.editor();
        for (folder, name) in [
            ("Child", &b"../../up"[..]),
            ("Child/Child", b".."),
            ("Child/Next", b"/etc"),
        ] {
            let path = format!("/Root/Collection/Folders/{folder}/Name");
            let name = Object::String(PdfString::literal(name.to_vec()));
            editor.set_entry(&path, name).expect("it has one");
        }
        let bytes = editor.save(&WriteOptions::default());
        let path = write(&dir, "hostile.pdf", &bytes);
        let out = format!("{dir}/in/there");
        extract(&parse(&[&path, "--folders", "--out", &out])).expect("written");
        assert_eq!(
            tree(&out),
            [
                at("_.._up/a.txt", "a.txt in 1"),
                at("_.._up/folder/a.txt", "a.txt in 3"),
                at("_etc/b.txt", "b.txt in 2"),
                at("a.txt", "a.txt in 0"),
            ]
        );
        assert_eq!(entries(&format!("{dir}/in")), ["here", "there"]);
        assert_eq!(
            entries(&dir),
            ["flat", "hostile.pdf", "in", "one", "portfolio.pdf"]
        );
    }

    /// Nothing is written on a guess, nor for a flag that would be ignored.
    #[test]
    fn what_cannot_be_told_is_refused() {
        let dir = scratch("attachments-refused");
        let (source, out) = (fixture("annotations.pdf"), format!("{dir}/out"));
        let notes = write(&dir, "notes.txt", b"Read at noon.");
        type Command = fn(&Options) -> Result<Vec<String>, String>;
        let which = "attachments remove needs which file to take out: --name NAME, or --all for \
                     every one";
        let missing = |name: &str| format!("{source}: no file is attached as {name:?}");
        let refusals: [(Command, &[&str], String); 11] = [
            (remove, &["--out", &out], which.into()),
            (
                remove,
                &["--all", "--name", "readings", "--out", &out],
                which.into(),
            ),
            (
                remove,
                &["--all"],
                "attachments remove needs --out FILE".into(),
            ),
            (remove, &["--name", "bank", "--out", &out], missing("bank")),
            (
                remove,
                &["--page", "1", "--out", &out],
                "attachments remove takes no --page".into(),
            ),
            (extract, &["--name", "bank", "--out", &out], missing("bank")),
            (extract, &[], "attachments extract needs --out DIR".into()),
            (
                extract,
                &["--font-policy", "keep", "--out", &out],
                "attachments extract takes no --font-policy".into(),
            ),
            (
                extract,
                &["--page", "3", "--out", &out],
                format!("{source} has 2 pages, so there is no page 3"),
            ),
            (
                add,
                &["--attach", &notes, "--name", "readings", "--out", &out],
                format!("{source}: a file is already attached as \"readings\""),
            ),
            (
                add,
                &["--attach", &notes, "--replace", "--out", &out],
                missing("notes.txt"),
            ),
        ];
        for (command, flags, why) in refusals {
            let args = [&[source.as_str()], flags].concat();
            assert_eq!(command(&parse(&args)), Err(why), "{flags:?}");
        }
        assert_eq!(entries(&dir), ["notes.txt"], "nothing was written");
        // `attach` puts nothing in the place of anything.
        let args = [&source, "--attach", &notes, "--replace", "--out", &out];
        let refused = crate::writing::attach(&parse(&args));
        assert_eq!(refused, Err("attach takes no --replace".to_string()));
    }

    /// A file that is only named is listed, and there is nothing of it to write.
    #[test]
    fn a_file_the_document_does_not_carry_is_said_to_be_missing() {
        let dir = scratch("attachments-outside");
        let file = "%PDF-1.7\n%\u{e2}\u{e3}\u{cf}\u{d3}\n\
            1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles \
            << /Names [(a) << /Type /Filespec /F (a.txt) >> (b) << /F (b.txt) \
            /EF << /F 4 0 R >> >>] >> >> >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>\nendobj\n\
            4 0 obj\n<< /Type /EmbeddedFile /Length 1 >>\nstream\nb\nendstream\nendobj\n\
            trailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let path = write(&dir, "outside.pdf", file.as_bytes());
        assert_eq!(
            listed(&[&path])[1..],
            [
                "  \"a\": \"a.txt\", which the document does not carry",
                "  \"b\": \"b.txt\"",
            ]
        );
        let out = format!("{dir}/out");
        let lines = extract(&parse(&[&path, "--out", &out])).expect("the other is written");
        assert_eq!(
            lines,
            [
                format!("{path}: 1 file written to {out}"),
                "  \"a\": not written, the document does not carry it".to_string(),
                format!("  \"b\": wrote {out}/b.txt (1 bytes)"),
            ]
        );
        let refused = extract(&parse(&[&path, "--name", "a", "--out", &dir]));
        let why = format!("{path}: \"a\": the document does not carry it");
        assert_eq!(refused, Err(why));
    }
}

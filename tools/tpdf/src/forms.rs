//! `tpdf forms list`, `forms detect`, `forms export`, `forms fill` and `forms reset`: what the
//! fields of a form are, where one without any leaves room for them, what those of its copies
//! have, and the fields given values and given back those they began with.
//!
//! Wrappers over the facade (ruling 11), and most of them over [`form_batch`]. `list` says
//! of each field what there is to know of it, for a person or in one of the texts
//! [`form_batch::export`] writes. `detect` says of each place that a page leaves to be filled
//! in what [`tinker_pdf::Page::detected_fields`] does, or makes fields of them by
//! [`create_fields`]. `export` gathers what copies of a form have into a table,
//! and `fill` makes such copies: one with the values the command line has or a file of form
//! data, and all else that an FDF file says of the form ([`FdfFile`]), or one for each row of a
//! table, each in a file of its own or all of them in one document. `reset` performs what a
//! button of a form does it by, [`Action::ResetForm`]. The two that write a document save as
//! every writing command does (`writing`'s documentation) and set
//! [`WriteOptions::garbage_collect`]: what a field showed before is not left in the file.
//!
//! None gives less than it was asked for. A field that is not there, or refuses what it is
//! given, is told of, and nothing of that copy is written; the other rows of a table are, each
//! under its own number, but where they are to be one document. Nor is there a table short of
//! a copy that cannot be read.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fmt::Display;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tinker_pdf::form_actions::{ActionTarget, Applied, FieldSelection, Performed};
use tinker_pdf::form_batch::{self, fill_each, join, ExportFormat, Filled, FormTable};
use tinker_pdf::form_data::{
    read_xfdf, AppliedFdf, FdfEntry, FdfField, FdfFile, FdfMatch, FieldData, FormData,
    FormDataError,
};
use tinker_pdf::form_detect::{create_fields, DetectedField, DetectedKind};
use tinker_pdf::{
    field_flags, Action, Document, DocumentEditor, Field, FieldValue, FillRejection, HostResources,
    MergeOptions, OutlineMode, ResourceName, ResourceProvider, SkippedWidget, TextFormat,
    WriteOptions,
};

use crate::annots::{self, is_given};
use crate::writing::{
    check, collected, merged_lines, needs_out, only_input, open_input, pages, plural, rewrite,
    save_to, stem, takes, takes_only, write_pages,
};
use crate::{open, run, sound, Options, Reads};

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Forms {
    /// `--data FILE`: what `fill` puts in, a copy or a table of them.
    data: Option<String>,
    /// `--data-password`: what opens that file, or the one that `annots import` is given.
    pub(crate) data_password: Option<String>,
    /// `--pages-from DIR`: where the files are that the pages of that file are in.
    pages_from: Option<String>,
    /// `--field`, once for each: `NAME=VALUE` with `fill`, `NAME` with `reset`.
    fields: Vec<String>,
}

impl Forms {
    /// Reads `flag` if it is one of these, `value` being what gives the argument after it.
    /// Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--data" => self.data = Some(value()?),
            "--data-password" => self.data_password = Some(value()?),
            "--pages-from" => self.pages_from = Some(value()?),
            "--field" => self.fields.push(value()?),
            // Whether one was given is read from the flags there were.
            "--join" | "--calculate" | "--csv" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// `tpdf forms list <file.pdf>... [--csv | --json | --xml]`: every field of a form, with its
/// type, its value, its flags and what there is to choose, for a person or as the text of
/// [`form_batch::export`].
pub(crate) fn list(options: &Options) -> Result<(), String> {
    const COMMAND: &str = "forms list";
    const FORMATS: [(&str, ExportFormat); 3] = [
        ("--csv", ExportFormat::Csv),
        ("--json", ExportFormat::Json),
        ("--xml", ExportFormat::Xml),
    ];
    let formats = FORMATS.map(|(flag, _)| flag);
    takes_only(
        options,
        COMMAND,
        &[&formats[..], &["--quiet", "--password"]].concat(),
    )?;
    let mut asked = FORMATS.iter().filter(|(flag, _)| is_given(options, flag));
    let Some((flag, format)) = asked.next() else {
        return run(options, |_, path, doc| {
            let lines = listed(path, doc);
            sound()?;
            for line in lines {
                println!("{line}");
            }
            Ok(())
        });
    };
    if asked.next().is_some() {
        return Err("choose one of --csv, --json and --xml".to_string());
    }
    match &options.files[..] {
        [path] => print(&described(options, path, *format)?),
        files => Err(format!(
            "{COMMAND} {flag} prints the fields of one form and was given {}",
            files.len()
        )),
    }
}

/// The fields of the form at `path` in `format`.
fn described(options: &Options, path: &str, format: ExportFormat) -> Result<String, String> {
    let text = form_batch::export(&read(options, path)?, format);
    text.map_err(|no| format!("{path}: {no}"))
}

/// What `list` prints for a person: a line for each field, and under it one for each option of
/// a choice field and each state that a button turns on.
fn listed(path: &str, doc: &Document) -> Vec<String> {
    let fields = doc.form_fields();
    let mut lines = vec![match fields.len() {
        0 => format!("{path}: no form fields"),
        count => format!("{path}: {}", plural(count, "field", "fields")),
    }];
    for field in &fields {
        let kind = format!("{:?}", field.kind).to_lowercase();
        let mut line = format!("  {}: {kind}", field.name);
        let flags = flags_of(field);
        if !flags.is_empty() {
            line.push_str(&format!(" [{}]", flags.join(", ")));
        }
        if let Some(length) = field.max_len {
            line.push_str(&format!(", of at most {length} characters"));
        }
        let (value, default) = (field.exported_value(), field.exported_default());
        if value != FieldValue::None {
            line.push_str(&format!(" = {}", said(&value)));
        }
        if default != value && default != FieldValue::None {
            line.push_str(&format!(", reset to {}", said(&default)));
        }
        lines.push(line);
        let choices = form_batch::choices(doc, field).into_iter();
        lines.extend(choices.map(|choice| match choice.export {
            Some(export) => format!("    {:?}, exported as {export:?}", choice.text),
            None => format!("    {:?}", choice.text),
        }));
    }
    lines
}

/// The names of the flags of `field`, a flag there is no name for by its place, but for the
/// one that says what is said already: of which type it is.
fn flags_of(field: &Field) -> Vec<String> {
    let of_types = field_flags::RADIO | field_flags::PUSH_BUTTON | field_flags::COMBO;
    let mut left = match field.kind {
        tinker_pdf::FieldKind::Text | tinker_pdf::FieldKind::Unknown => field.flags,
        _ => field.flags & !of_types,
    };
    let mut flags = Vec::new();
    for (name, flag) in field_flags::named(field.kind) {
        if left & flag != 0 {
            flags.push(name.to_owned());
            left &= !flag;
        }
    }
    let places = (1..=32).filter(|place| left >> (place - 1) & 1 == 1);
    flags.extend(places.map(|place| place.to_string()));
    flags
}

/// `value` as a person reads it.
fn said(value: &FieldValue) -> String {
    match value {
        FieldValue::Many(texts) if texts.is_empty() => "nothing selected".to_owned(),
        FieldValue::Many(texts) => {
            let texts: Vec<String> = texts.iter().map(|text| format!("{text:?}")).collect();
            texts.join(" and ")
        }
        one => format!("{:?}", one.as_text()),
    }
}

/// What the command that looks for the places of a flat form is called, and which of its flags
/// say on which pages.
const DETECT: &str = "forms detect";
const PAGES: [&str; 2] = ["--page", "--pages"];

/// `tpdf forms detect <flat.pdf>... [--page N | --pages LIST]`: the places that are there to be
/// filled in and have no field, each by the name that one would have; or, with `--out FILE`, the
/// one form it is given with a field made of each.
pub(crate) fn detect(options: &Options) -> Result<(), String> {
    if is_given(options, "--out") {
        return crate::writing::print(options, with_fields(options));
    }
    takes_only(
        options,
        DETECT,
        &[&PAGES[..], &["--quiet", "--password"]].concat(),
    )?;
    run(options, |options, path, doc| {
        for line in detected(options, path, doc)? {
            println!("{line}");
        }
        Ok(())
    })
}

/// What `detect` prints: a line for each place of the pages asked for, and one for each page
/// that was not read, or not whole, with the facade's reason.
fn detected(options: &Options, path: &str, doc: &Document) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let mut count = 0;
    for index in options.pages(doc) {
        let Some(page) = doc.page(index) else {
            continue;
        };
        let found = page.detected_fields();
        sound()?;
        count += found.fields.len();
        let fields = found.fields.iter();
        lines.extend(fields.map(|field| format!("  {}", place(&field.name, index, field))));
        let unread = found.warnings.iter();
        lines.extend(unread.map(|why| format!("  page {}: {why}", index + 1)));
    }
    let count = match count {
        0 => "no places to fill in".to_owned(),
        count => plural(count, "place to fill in", "places to fill in"),
    };
    lines.insert(0, format!("{path}: {count}"));
    Ok(lines)
}

/// `first_name: text on page 1 at 72,640,300,660: "First name"`, what a line says of a place
/// whose field is called `name`, or would be.
fn place(name: &str, page: u32, field: &DetectedField) -> String {
    let kind = match field.kind {
        DetectedKind::Text { multiline: true } => "text of several lines".to_owned(),
        DetectedKind::Text { .. } => "text".to_owned(),
        DetectedKind::Comb { cells } => format!("text of {cells} cells"),
        DetectedKind::CheckBox => "checkbox".to_owned(),
        other => format!("{other:?}"),
    };
    let (x0, y0, x1, y1) = field.rect;
    // Hundredths, and no zero below zero.
    let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|edge| (edge * 100.0).round() / 100.0 + 0.0);
    let page = page + 1;
    let mut line = format!("{name}: {kind} on page {page} at {x0},{y0},{x1},{y1}");
    if field.rotation != 0 {
        line.push_str(&format!(", turned {} degrees", field.rotation));
    }
    let label = field.label.iter();
    line.extend(label.map(|label| format!(": {label:?}")));
    line
}

/// `tpdf forms detect <flat.pdf> --out FILE [--page N | --pages LIST]`: the form with a field
/// made of each of its places, by the name that is free.
fn with_fields(options: &Options) -> Result<Vec<String>, String> {
    takes(options, DETECT, &PAGES)?;
    let out = needs_out(options, DETECT, "FILE")?;
    let path = only_input(options, DETECT)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let write = rewrite();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "making fields in it")?;
    let mut count = 0;
    let mut lines = Vec::new();
    for index in write_pages(options, doc.page_count(), path)? {
        let Some(page) = doc.page(index) else {
            continue;
        };
        let found = page.detected_fields();
        let made = create_fields(&mut editor, index, &found.fields)
            .map_err(|no| format!("{path}: page {}: {no}", index + 1))?;
        count += made.len();
        let made = made.iter().zip(&found.fields);
        lines.extend(made.map(|(is, field)| format!("    {}", place(&is.name, index, field))));
        let unread = found.warnings.iter();
        lines.extend(unread.map(|why| format!("    page {}: {why}", index + 1)));
    }
    let count = plural(count, "field is", "fields are");
    lines.insert(0, format!("  {path}: {count} made"));
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// `tpdf forms export <copy.pdf>... [--json]`: what the fields of copies of a form have, as the
/// table `forms fill --data` reads: a column for each field and a row for each copy.
pub(crate) fn export(options: &Options) -> Result<(), String> {
    takes_only(
        options,
        "forms export",
        &["--json", "--quiet", "--password"],
    )?;
    print(&gathered(options)?)
}

/// The table of what the copies have.
fn gathered(options: &Options) -> Result<String, String> {
    let mut table = FormTable::default();
    let mut unread = Vec::new();
    for path in &options.files {
        // One that is no copy is named, and so is every other there is.
        match read(options, path) {
            Ok(copy) if copy.form_fields().is_empty() => {
                unread.push(format!("{path} has no form fields"));
            }
            Ok(copy) if unread.is_empty() && !table.push_copy(&copy) => {
                return Err(format!("{path}: the table has no room for more"));
            }
            Ok(_) => {}
            Err(no) => unread.push(no),
        }
    }
    if !unread.is_empty() {
        let count = plural(unread.len(), "file is", "files are");
        return Err(format!(
            "{count} no copy of a form:\n  {}",
            unread.join("\n  ")
        ));
    }
    match options.format {
        Some(TextFormat::Json) => table.to_json().map_err(|no| no.to_string()),
        _ => Ok(table.to_csv()),
    }
}

/// The document at `path`, read whole: what a command is given of it is all there is of it.
fn read(options: &Options, path: &str) -> Result<Document, String> {
    let password = options.password.as_deref();
    let (doc, _) = open(path, Reads::Whole, password, None, options.metric_matching)?;
    Ok(doc)
}

fn print(text: &str) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    let written = out.write_all(text.as_bytes());
    written.map_err(|e| format!("writing the fields: {e}"))
}

/// What `fill` puts into a form.
enum Values {
    /// The values of one copy.
    Copy(FormData),
    /// An FDF file, which has those of one copy and may say more of it.
    File(Box<FdfFile>),
    /// Those of a copy for each row.
    Rows(FormTable),
}

/// The files of a directory, for the pages that an FDF file has in them.
struct Folder(PathBuf);

impl ResourceProvider for Folder {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        // Nothing is asked of a server.
        let ResourceName::Beside(path) = name else {
            return None;
        };
        let path = self.0.join(path);
        path.is_file().then(|| std::fs::read(path).ok())?
    }
}

/// What there is to say of an FDF file and of no other, by the flags that say it.
const OF_A_FILE: [&str; 2] = ["--data-password", "--pages-from"];

/// The values of `file`, by what its name ends in.
fn values_in(options: &Options, file: &str) -> Result<Values, String> {
    let ending = Path::new(file).extension().unwrap_or_default();
    let ending = ending.to_string_lossy().to_lowercase();
    if !["csv", "json", "fdf", "xfdf"].contains(&ending.as_str()) {
        return Err(format!(
            "`--data {file}`: a table is a .csv or a .json file, and the data of one copy an \
             .fdf or an .xfdf file"
        ));
    }
    let of_a_file = OF_A_FILE.iter().find(|flag| is_given(options, flag));
    if let Some(flag) = of_a_file.filter(|_| ending != "fdf") {
        return Err(format!("{file}: {flag} is for an .fdf file"));
    }
    let bytes = std::fs::read(file).map_err(|e| format!("reading {file}: {e}"))?;
    let is_none = |why: &dyn Display| format!("{file}: {why}");
    let table = |read: fn(&str) -> Result<FormTable, form_batch::ImportError>| {
        let text = std::str::from_utf8(&bytes).map_err(|_| format!("{file} is not UTF-8"))?;
        read(text).map(Values::Rows).map_err(|no| is_none(&no))
    };
    let data = match ending.as_str() {
        "csv" => return table(FormTable::from_csv),
        "json" => return table(FormTable::from_json),
        "fdf" => {
            let file = match &options.forms.data_password {
                Some(password) => FdfFile::read_with_password(&bytes, password),
                None => FdfFile::read(&bytes),
            };
            file.map(|file| Values::File(Box::new(file)))
        }
        _ => read_xfdf(&bytes).map(Values::Copy),
    };
    data.map_err(|no: FormDataError| is_none(&no))
}

/// What each `--field NAME=VALUE` gives, and where a name is there several times all that it
/// is given, for a list box that takes several.
fn values_of(fields: &[String]) -> Result<FormData, String> {
    let mut given: Vec<(&str, Vec<String>)> = Vec::new();
    for field in fields {
        let (name, value) = field
            .split_once('=')
            .ok_or_else(|| format!("`--field {field}` is not `NAME=VALUE`"))?;
        match given.iter_mut().find(|(there, _)| *there == name) {
            Some((_, values)) => values.push(value.to_owned()),
            None => given.push((name, vec![value.to_owned()])),
        }
    }
    let fields = given.into_iter().map(|(name, mut values)| FieldData {
        name: name.to_owned(),
        value: match values.pop() {
            Some(only) if values.is_empty() => FieldValue::Text(only),
            last => FieldValue::Many(values.into_iter().chain(last).collect()),
        },
    });
    Ok(FormData {
        fields: fields.collect(),
        ..FormData::default()
    })
}

/// A form that is filled in, and where what comes of it goes.
struct Job<'a> {
    options: &'a Options,
    path: &'a str,
    form: &'a Document,
    out: &'a str,
    write: WriteOptions,
}

/// `tpdf forms fill <form.pdf> --out FILE --field NAME=VALUE... | --data FILE [--data-password
/// PASSWORD] [--pages-from DIR] [--calculate]`: the form with those values; and of a table, a form
/// for each row in the directory `--out`, `<stem>-NNNN.pdf` by the number of the row, or with
/// `--join` a document of all of them.
pub(crate) fn fill(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "forms fill";
    const JOINING: [&str; 2] = ["--renaming", "--outline"];
    let own = [
        "--data",
        "--data-password",
        "--pages-from",
        "--field",
        "--join",
        "--calculate",
    ];
    takes(options, COMMAND, &[&own[..], &JOINING].concat())?;
    let is_joined = is_given(options, "--join");
    if let Some(flag) = JOINING.iter().find(|flag| is_given(options, flag)) {
        if !is_joined {
            return Err(format!(
                "{flag} says how copies are joined, and needs --join"
            ));
        }
    }
    if options.forms.data.is_none() {
        if options.forms.data_password.is_some() {
            return Err("--data-password opens what --data names".to_string());
        }
        if options.forms.pages_from.is_some() {
            return Err("--pages-from has pages for what --data names".to_string());
        }
    }
    if let Some(dir) = &options.forms.pages_from {
        if !Path::new(dir).is_dir() {
            return Err(format!("--pages-from {dir}: there is no such directory"));
        }
    }
    let values = match (&options.forms.data, &options.forms.fields[..]) {
        (Some(file), []) => values_in(options, file)?,
        (None, fields @ [_, ..]) => Values::Copy(values_of(fields)?),
        (Some(_), _) => return Err("choose one of --field and --data".to_string()),
        (None, []) => {
            return Err(format!(
                "{COMMAND} needs what is filled in, --field NAME=VALUE or --data FILE"
            ))
        }
    };
    let what = match (&values, is_joined) {
        (Values::Rows(_), false) => "DIR",
        (Values::Rows(_), true) | (Values::Copy(_) | Values::File(_), false) => "FILE",
        (Values::Copy(_) | Values::File(_), true) => {
            return Err("--join is of the rows of a table, and there is one copy".to_string())
        }
    };
    let out = needs_out(options, COMMAND, what)?;
    let path = only_input(options, COMMAND)?;
    let form = open_input(path, options)?;
    let write = WriteOptions {
        // What every copy has, a face or a picture, is written once.
        deduplicate_streams: is_joined,
        ..collected()
    };
    let inputs = [(path, form.is_encrypted())];
    check(&form.editor(), &write, &inputs, "filling it in")?;
    let job = Job {
        options,
        path,
        form: &form,
        out,
        write,
    };
    match values {
        Values::Copy(data) => job.copy(&data),
        Values::File(file) => job.whole(&file),
        Values::Rows(table) if table.is_empty() => Err("there is no row to fill in".to_string()),
        Values::Rows(table) if is_joined => job.joined(&table),
        Values::Rows(table) => job.each(&table),
    }
}

impl Job<'_> {
    /// One copy, with `data`.
    fn copy(&self, data: &FormData) -> Result<Vec<String>, String> {
        let path = self.path;
        let filled = self.finished(form_batch::fill(self.form, data));
        let (mut filled, said) = filled.map_err(|no| format!("{path}: {no}"))?;
        let count = plural(data.fields.len(), "field", "fields");
        let mut lines = vec![format!("  {path}: {count} filled in")];
        let left = data.warnings.iter().map(ToString::to_string);
        lines.extend(left.chain(said).map(|line| format!("    {line}")));
        lines.extend(self.save(&mut filled.editor, self.out)?);
        Ok(lines)
    }

    /// One copy, with all that `file` says of the form.
    fn whole(&self, file: &FdfFile) -> Result<Vec<String>, String> {
        let path = self.path;
        let filled = match &self.options.forms.pages_from {
            Some(dir) => {
                let mut files = HostResources::new(Arc::new(Folder(dir.into())));
                form_batch::fill_file_with(self.form, file, &mut files)
            }
            None => form_batch::fill_file(self.form, file),
        };
        let (mut editor, done) = filled.map_err(|no| format!("{path}: {no}"))?;
        let said = finished(self.options, &mut editor, &done.skipped);
        let said = said.map_err(|no| format!("{path}: {no}"))?;
        let count = plural(done.filled.len(), "field", "fields");
        let mut lines = vec![format!("  {path}: {count} filled in")];
        let left = file.data.warnings.iter().map(ToString::to_string);
        let left = left.chain(beside(file, &done, self.form));
        let data = self.options.forms.data.as_deref().unwrap_or("the file");
        let (first, more) = annots::became(&done.annotations, data);
        let of_pages = std::iter::once(first).chain(more);
        let of_pages = of_pages.filter(|_| !done.annotations.is_empty());
        lines.extend(
            left.chain(of_pages)
                .chain(said)
                .map(|line| format!("    {line}")),
        );
        lines.extend(self.save(&mut editor, self.out)?);
        Ok(lines)
    }

    /// A file for each row of `table`.
    fn each(&self, table: &FormTable) -> Result<Vec<String>, String> {
        let mut lines = vec![self.of(table)];
        let (mut written, mut refused) = (0, Vec::new());
        for (at, filled) in fill_each(self.form, table).enumerate() {
            match self.finished(filled) {
                Ok((mut filled, said)) => {
                    if written == 0 {
                        let out = self.out;
                        std::fs::create_dir_all(out).map_err(|e| format!("creating {out}: {e}"))?;
                    }
                    let file = format!("{}/{}.pdf", self.out, self.called(at));
                    lines.extend(
                        said.iter()
                            .map(|line| format!("    row {}: {line}", at + 1)),
                    );
                    lines.extend(self.save(&mut filled.editor, &file)?);
                    written += 1;
                }
                Err(no) => refused.push(format!("  row {}: {no}", at + 1)),
            }
        }
        match refused.is_empty() {
            true => Ok(lines),
            false => Err(self.refused(written, &refused)),
        }
    }

    /// One document of the copies for all the rows of `table`.
    fn joined(&self, table: &FormTable) -> Result<Vec<String>, String> {
        let (mut said, mut refused) = (Vec::new(), Vec::new());
        let copies = fill_each(self.form, table).enumerate();
        let copies = copies.filter_map(|(at, filled)| match self.finished(filled) {
            // One that is not joined to the others goes no further, but its row is looked at.
            Ok(_) if !refused.is_empty() => None,
            Ok((mut filled, lines)) => {
                filled.name = self.called(at);
                said.push(lines);
                Some(filled)
            }
            Err(no) => {
                refused.push(format!("  row {}: {no}", at + 1));
                None
            }
        });
        let options = MergeOptions {
            renaming: self.options.renaming,
            outline: match self.options.per_document {
                // The first is called what its copy is.
                true => OutlineMode::PerDocument {
                    first: String::new(),
                },
                false => OutlineMode::Joined,
            },
        };
        let joined = join(copies, options);
        if !refused.is_empty() {
            return Err(self.refused(0, &refused));
        }
        let mut joined = joined.map_err(|no| format!("{}: {no}", self.path))?;
        let of_each = said.into_iter().zip(&joined.copies).enumerate();
        let of_each = of_each.map(|(at, (said, copy))| {
            let place = format!("page {}", copy.pages.start + 1);
            let first = match copy.pages.len() {
                1 => place,
                count => format!("{}, from {place}", pages(count)),
            };
            let first = format!("  row {}: {first}", at + 1);
            let said = said.into_iter().map(|line| format!("    {line}"));
            std::iter::once(first).chain(said).collect()
        });
        let mut lines = vec![self.of(table)];
        lines.extend(merged_lines(of_each.collect(), &joined.merged));
        lines.extend(self.save(&mut joined.editor, self.out)?);
        Ok(lines)
    }

    /// The form, and how many rows there are for it.
    fn of(&self, table: &FormTable) -> String {
        format!("  {}: {}", self.path, plural(table.len(), "row", "rows"))
    }

    /// What the copy for the row at `at` is called, as a file and among the others.
    fn called(&self, at: usize) -> String {
        format!("{}-{:04}", stem(self.path), at + 1)
    }

    fn save(&self, editor: &mut DocumentEditor, out: &str) -> Result<Vec<String>, String> {
        save_to(self.options, editor, out, self.write.clone())
    }

    /// `filled` with what its form works out worked out where that is asked for, and what
    /// there is to say of it.
    fn finished(
        &self,
        filled: Result<Filled, FillRejection>,
    ) -> Result<(Filled, Vec<String>), String> {
        let mut filled = filled.map_err(|no| no.to_string())?;
        let said = finished(self.options, &mut filled.editor, &filled.skipped)?;
        Ok((filled, said))
    }

    /// That the rows `refused` were, where so many others are `written`.
    fn refused(&self, written: usize, refused: &[String]) -> String {
        let written = match written {
            0 => "nothing is written".to_string(),
            count => format!("{} written", plural(count, "is", "are")),
        };
        let count = plural(refused.len(), "row is refused", "rows are refused");
        format!(
            "{}: {count}, and {written}:\n{}",
            self.path,
            refused.join("\n")
        )
    }
}

/// What there is to say of `file`, which was put into `form` with what is `done`, beside the
/// values: what it says to whoever has sent the form, whether it is for another, what pages it
/// has for the form, what of it the form has no place for, what the document does from now on
/// that the file says, and what is in the file for a program to use and not for the form.
fn beside(file: &FdfFile, done: &AppliedFdf, form: &Document) -> Vec<String> {
    let mut lines = Vec::new();
    let status = file.status.iter();
    lines.extend(status.map(|status| format!("the file says {status:?}")));
    if file.is_for(form) == FdfMatch::Other {
        lines.push("the file is for another document".to_string());
    }
    let missing = done.missing.iter();
    lines.extend(missing.map(|name| format!("{name}: there is no such field")));
    lines.extend(done.unfit.iter().map(ToString::to_string));
    lines.extend(done.unplaced.iter().map(ToString::to_string));

    let mut count = |count: usize, one: &str, many: &str| {
        if count > 0 {
            lines.push(plural(count, one, many));
        }
    };
    count(done.pages.len(), "page is added", "pages are added");
    // Those on the pages by what they are called there.
    let own = file.fields.iter();
    let own = own.map(|field| (Cow::Borrowed(&*field.name), field));
    let mut fields: Vec<(Cow<'_, str>, &FdfField)> = own.collect();
    for page in &done.pages {
        let templates = file.pages.get(page.index).map(|page| &page.templates);
        for added in &page.templates {
            let template = templates.and_then(|templates| templates.get(added.index));
            let of_it = template.into_iter().flat_map(|template| &template.fields);
            fields.extend(of_it.map(|field| (added.field_name(&field.name).into(), field)));
        }
    }
    let missing = done.missing.iter().map(String::as_str);
    let missing: BTreeSet<&str> = missing.collect();
    let unfit = done.unfit.iter();
    let unfit: HashSet<(&str, FdfEntry)> = unfit.map(|it| (&*it.field, it.entry)).collect();
    let acting = fields.iter().filter(|(name, field)| {
        let has = |entry| !unfit.contains(&(&**name, entry));
        let on_events = field.events.iter().any(|events| !events.is_empty());
        let acts = field.action.is_some() && has(FdfEntry::Action);
        (acts || on_events && has(FdfEntry::Events)) && !missing.contains(&**name)
    });
    let acting: BTreeSet<&str> = acting.map(|(name, _)| &**name).collect();
    count(
        acting.len(),
        "field has actions from the file",
        "fields have actions from the file",
    );
    let scripts = &file.scripts;
    count(
        scripts.document.len(),
        "script from the file is run whenever the document is opened",
        "scripts from the file are run whenever the document is opened",
    );
    let of_the_import = [&scripts.before, &scripts.after, &scripts.after_permissions];
    count(
        of_the_import.into_iter().flatten().count(),
        "script that is for the import is not run",
        "scripts that are for the import are not run",
    );
    let files = fields.iter().filter_map(|(_, field)| field.file.as_ref());
    let files = files.chain(&file.document).chain(&file.embedded);
    count(
        files.filter(|file| file.data.is_some()).count(),
        "file that is within the file is not used",
        "files that are within the file are not used",
    );
    if file.differences.is_some() {
        lines.push("the updates to a document that are in the file are not made".to_string());
    }
    lines
}

/// `tpdf forms reset <file.pdf> --out FILE [--field NAME...] [--exclude] [--calculate]`: the
/// fields named, or all but those, or every one, with the values they began with.
pub(crate) fn reset(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "forms reset";
    takes(options, COMMAND, &["--field", "--exclude", "--calculate"])?;
    let named = options.forms.fields.iter().cloned();
    let named: Vec<ActionTarget> = named.map(ActionTarget::Field).collect();
    let fields = match (named.is_empty(), options.exclude) {
        (true, false) => FieldSelection::All,
        (true, true) => return Err("--exclude leaves out what --field names".to_string()),
        (false, false) => FieldSelection::Only(named),
        (false, true) => FieldSelection::AllBut(named),
    };
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let write = collected();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "resetting it")?;
    let done = match editor.perform(Action::ResetForm(fields)) {
        Performed::Applied(done) => done,
        _ => Applied::default(),
    };
    let missing = done.missing.iter().filter_map(|target| match target {
        ActionTarget::Field(name) => Some(format!("`{name}`")),
        _ => None,
    });
    let missing: Vec<String> = missing.collect();
    if !missing.is_empty() {
        return Err(format!(
            "{path}: there is no field {}",
            missing.join(" and no ")
        ));
    }
    let said =
        finished(options, &mut editor, &done.skipped).map_err(|no| format!("{path}: {no}"))?;
    let count = plural(done.changed.len(), "field has", "fields have");
    let mut lines = vec![format!("  {path}: {count} another value")];
    lines.extend(said.iter().map(|line| format!("    {line}")));
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// Works out what the form of `editor` works out, where `--calculate` asks for it, and says
/// how much that was and which of its widgets, with those `skipped` before, could not be
/// drawn with what they are to show.
fn finished(
    options: &Options,
    editor: &mut DocumentEditor,
    skipped: &[SkippedWidget],
) -> Result<Vec<String>, String> {
    let mut skipped = skipped.to_vec();
    let mut lines = Vec::new();
    if is_given(options, "--calculate") {
        let done = editor.recalculate().map_err(|no| no.to_string())?;
        skipped.extend(done.skipped);
        lines.push(format!(
            "{} worked out",
            plural(done.changed.len(), "field is", "fields are")
        ));
        let again = done.cascades_cut.iter();
        lines.extend(again.map(|name| {
            format!("{name} has what another field's script gave it, and not its own")
        }));
    }
    let mut seen = BTreeSet::new();
    skipped.retain(|skipped| seen.insert(skipped.widget));
    let skipped = skipped.iter();
    lines.extend(skipped.map(|skipped| format!("widget {skipped}, so it shows what it did")));
    Ok(lines)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::writing::tests::{fixture, held, parse, reopen, scratch, write};
    use crate::written_support::rewritten;
    use tinker_pdf::write::{save, SaveOptions};
    use tinker_pdf::{Renaming, WriteMode};

    /// Three copies of the form fixture, as a table of either kind.
    const CSV: &str = "name,agree,colour,notes\r\n\
                       Ada,true,red,\"Before noon, or after\"\r\n\
                       Charles,false,,\r\n\
                       Grace,On,blue,\r\n";
    const JSON: &str = r#"[
        {"name": "Ada", "agree": true, "colour": "red", "notes": "Before noon, or after"},
        {"name": "Charles", "agree": false},
        {"name": "Grace", "agree": "On", "colour": "blue"}
    ]"#;

    /// What is said of the one widget of the form fixture that lies nowhere.
    const LEFT: &str = "widget 7 0 R: no usable /Rect (12.5.2), so it shows what it did";

    /// What `editor` is as the facade saves it for these commands.
    fn saved(editor: &mut DocumentEditor, deduplicate_streams: bool) -> Vec<u8> {
        let write = WriteOptions {
            mode: WriteMode::Rewrite,
            garbage_collect: true,
            deduplicate_streams,
            ..WriteOptions::default()
        };
        let options = SaveOptions {
            write,
            ..SaveOptions::default()
        };
        save(editor, &options).bytes
    }

    /// `testdata/form-fields.pdf` with values, as a file of its own, `name` in `dir`.
    fn filled(dir: &str, name: &str, values: &[(&str, &str)]) -> String {
        let source = fixture("form-fields.pdf");
        let mut editor = reopen(&source, None).editor();
        for (field, value) in values {
            editor.fill_field(field, value).expect(field);
        }
        let bytes = saved(&mut editor, false);
        let before = std::fs::read(&source).expect("the fixture");
        rewritten("the form, filled in", before, &bytes);
        write(dir, name, &bytes)
    }

    /// What the field `name` of the file at `path` has.
    fn value(path: &str, name: &str) -> FieldValue {
        let fields = reopen(path, None).form_fields();
        let field = fields.into_iter().find(|field| field.name == name);
        field.unwrap_or_else(|| panic!("{name}")).value
    }

    fn text(text: &str) -> FieldValue {
        FieldValue::Text(text.to_owned())
    }

    /// Every field of the fixtures is on a line, with all that there is to know of it, and the
    /// three formats are the facade's own.
    #[test]
    fn list_prints_the_facades_fields() {
        let dir = scratch("forms-list");
        let path = filled(&dir, "filled.pdf", &[("name", "Ada"), ("colour", "blue")]);
        let doc = reopen(&path, None);
        assert_eq!(
            listed(&path, &doc),
            [
                &format!("{path}: 4 fields"),
                "  name: text, of at most 32 characters = \"Ada\"",
                "  agree: checkbox",
                "    \"On\"",
                "  colour: radio = \"blue\"",
                "    \"red\"",
                "    \"blue\"",
                "  notes: text, of at most 64 characters",
            ]
        );
        let options = parse(&[&path]);
        for format in [ExportFormat::Csv, ExportFormat::Json, ExportFormat::Xml] {
            let text = described(&options, &path, format).expect("it is written");
            assert_eq!(Ok(text), form_batch::export(&doc, format));
        }

        let plain = fixture("annotations.pdf");
        let lines = listed(&plain, &reopen(&plain, None));
        assert_eq!(lines, [format!("{plain}: no form fields")]);

        // What the fixture has none of: flags, defaults, options, and several selected.
        let widget = "/Type /Annot /Subtype /Widget /F 4";
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R 6 0 R] >> >>"
                .to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Resources << >> \
             /Annots [4 0 R 5 0 R 6 0 R] >>"
                .to_owned(),
            format!(
                "<< {widget} /FT /Tx /T (net) /Ff 134217731 /Rect [0 0 40 9] /V (40) /DV (10) >>"
            ),
            format!(
                "<< {widget} /FT /Ch /Ff 2097152 /T (days) /Rect [50 0 90 40] \
                 /Opt [[(mon) (Monday)] (Friday)] /V [(Monday) (Friday)] /DV (Monday) >>"
            ),
            format!("<< {widget} /FT /Btn /Ff 65536 /T (send) /Rect [0 50 40 59] >>"),
        ];
        let bodies = bodies.map(String::into_bytes);
        let path = write(&dir, "flags.pdf", &crate::tests::file_of(&bodies));
        assert_eq!(
            listed(&path, &reopen(&path, None))[1..],
            [
                "  net: text [ReadOnly, Required, 28] = \"40\", reset to \"10\"",
                "  days: listbox [MultiSelect] = \"mon\" and \"Friday\", reset to \"mon\"",
                "    \"Monday\", exported as \"mon\"",
                "    \"Friday\"",
                "  send: pushbutton",
            ]
        );
    }

    /// The PDFs of `testdata/`.
    fn fixtures() -> Vec<String> {
        let files = std::fs::read_dir(fixture("")).expect("the fixtures");
        let files = files.map(|file| file.expect("a file").file_name().into_string());
        let files = files.map(|name| name.expect("a name"));
        let mut names: Vec<String> = files.filter(|name| name.ends_with(".pdf")).collect();
        names.sort();
        names.iter().map(|name| fixture(name)).collect()
    }

    /// AN-25.5: `detect` prints what the facade finds on each page of each fixture, and of a
    /// flat form, that this test draws, each place it has; and with `--out` the form is written
    /// as the facade makes fields of them.
    #[test]
    fn forms_detect_prints_what_the_facade_finds() {
        let fixtures = fixtures();
        assert!(fixtures.len() > 4, "{fixtures:?}");
        let passwords = [
            ("encrypted-aes256.pdf", "open-sesame"),
            ("permissions-noprint.pdf", "user"),
        ];
        for path in &fixtures {
            let mut locked = passwords.iter().filter(|(name, _)| path.ends_with(name));
            let doc = reopen(path, locked.next().map(|(_, password)| *password));
            let lines = detected(&parse(&[path]), path, &doc).expect("it is read");
            let mut found = Vec::new();
            for index in 0..doc.page_count() {
                let page = doc.page(index).expect("a page").detected_fields();
                assert!(page.warnings.is_empty(), "{path}: {:?}", page.warnings);
                found.extend(page.fields.into_iter().map(|field| (index + 1, field)));
            }
            assert_eq!(lines.len(), found.len() + 1, "{lines:?}");
            for (line, (page, field)) in lines[1..].iter().zip(&found) {
                let name = format!("  {}: ", field.name);
                assert!(line.starts_with(&name), "{line}: {field:?}");
                assert!(line.contains(&format!(" on page {page} at ")), "{line}");
            }
        }

        let dir = scratch("forms-detect");
        let content = "BT /F 10 Tf 20 164 Td (First name) Tj 0 -40 Td (Notes:) Tj \
                       0 -40 Td (Post code) Tj 0 -40 Td (I agree) Tj ET \
                       90 160 120 16 re 90 100 120 40 re 90 80 80 16 re \
                       110 80 m 110 96 l 130 80 m 130 96 l 150 80 m 150 96 l \
                       90 42 10 10 re S";
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 5 0 R \
             /Resources << /Font << /F 4 0 R >> >> >>"
                .to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Rotate 90 /Contents 5 0 R \
             /Resources << /Font << /F 4 0 R >> >> >>"
                .to_owned(),
        ];
        let bodies = bodies.map(String::into_bytes);
        let path = write(&dir, "flat.pdf", &crate::tests::file_of(&bodies));
        let doc = reopen(&path, None);
        let first = [
            "first_name: text on page 1 at 90.5,160.5,209.5,175.5: \"First name\"",
            "notes: text of several lines on page 1 at 90.5,100.5,209.5,139.5: \"Notes\"",
            "post_code: text of 4 cells on page 1 at 90,80.5,170,95.5: \"Post code\"",
            "i_agree: checkbox on page 1 at 90.5,42.5,99.5,51.5: \"I agree\"",
        ];
        let read = |args: &[&str]| {
            let options = parse(&[&[path.as_str()], args].concat());
            detected(&options, &path, &doc).expect("it is read")
        };
        let lines = read(&["--page", "1"]);
        assert_eq!(lines[0], format!("{path}: 4 places to fill in"));
        assert_eq!(lines[1..], first.map(|line| format!("  {line}")));
        assert_eq!(read(&[]).len(), 9);

        for (args, count) in [(&[][..], 8), (&["--pages", "1"], 4)] {
            let out = format!("{dir}/out.pdf");
            let options = parse(&[&[path.as_str(), "--out", &out], args].concat());
            let lines = with_fields(&options).expect("fields are made");
            assert_eq!(lines[0], format!("  {path}: {count} fields are made"));
            assert_eq!(lines[1..5], first.map(|line| format!("    {line}")));

            let mut editor = doc.editor();
            let mut names = Vec::new();
            for index in 0..count / 4 {
                let found = doc.page(index).expect("a page").detected_fields().fields;
                let made = create_fields(&mut editor, index, &found).expect("a field of each");
                names.extend(made.into_iter().map(|made| made.name));
            }
            let options = SaveOptions {
                write: rewrite(),
                ..SaveOptions::default()
            };
            let written = std::fs::read(&out).expect("the file");
            assert!(written == save(&mut editor, &options).bytes, "{args:?}");
            held("a flat form with fields", (&path, None), &out, None);
            let reopened = reopen(&out, None);
            let fields = reopened.form_fields().into_iter().map(|field| field.name);
            assert_eq!(fields.collect::<Vec<_>>(), names, "{args:?}");
            for (line, name) in lines[1..].iter().zip(&names) {
                assert!(line.starts_with(&format!("    {name}: ")), "{line}");
            }
            // Nothing is left to be found on a page that has them.
            let again = parse(&[&out, "--page", "1"]);
            let again = detected(&again, &out, &reopened).expect("it is read");
            assert_eq!(again, [format!("{out}: no places to fill in")]);
        }

        // More lines than are read.
        let mut lines = "0 0 m 9 9 l S ".repeat(16_400);
        lines.push_str("20 20 90 16 re S");
        let fine = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{lines}\nendstream", lines.len()),
        ];
        let full = write(
            &dir,
            "full.pdf",
            &crate::tests::file_of(&fine.map(String::into_bytes)),
        );
        let says = "page 1: it draws more than is read, so no places were looked for";
        let options = parse(&[&full]);
        assert_eq!(
            detected(&options, &full, &reopen(&full, None)).expect("it is read"),
            [format!("{full}: no places to fill in"), format!("  {says}")]
        );
        let out = format!("{dir}/full-out.pdf");
        let lines = with_fields(&parse(&[&full, "--out", &out])).expect("it is written");
        assert_eq!(
            lines[..2],
            [
                format!("  {full}: 0 fields are made"),
                format!("    {says}")
            ]
        );
    }

    /// What the copies have is a row each of the facade's table, which `fill` makes the same
    /// copies of; a file that is no copy is named, and there is no table without it.
    #[test]
    fn export_prints_the_facades_table() {
        let dir = scratch("forms-export");
        let source = fixture("form-fields.pdf");
        let copies = [
            filled(
                &dir,
                "one.pdf",
                &[("name", "Ada"), ("notes", "Before noon, or after")],
            ),
            filled(&dir, "two.pdf", &[("agree", "On"), ("colour", "red")]),
            source.clone(),
        ];
        let mut table = FormTable::default();
        for copy in &copies {
            assert!(table.push_copy(&reopen(copy, None)));
        }
        let copies: Vec<&str> = copies.iter().map(String::as_str).collect();
        let csv = gathered(&parse(&copies)).expect("a table");
        assert_eq!(csv, table.to_csv());
        assert_eq!(
            csv,
            "name,agree,colour,notes\r\n\
             Ada,,Off,\"Before noon, or after\"\r\n\
             ,On,red,\r\n\
             ,,Off,\r\n"
        );
        let json = gathered(&parse(&[&copies[..], &["--json"]].concat())).expect("a table");
        assert_eq!(Ok(&json), table.to_json().as_ref());

        for (name, text) in [("rows.csv", csv), ("rows.json", json)] {
            let rows = write(&dir, name, text.as_bytes());
            let out = format!("{dir}/of-{name}");
            fill(&parse(&[&source, "--data", &rows, "--out", &out])).expect("they are filled in");
            for (at, copy) in copies.iter().enumerate() {
                let again = format!("{out}/form-fields-000{}.pdf", at + 1);
                for field in table.columns() {
                    assert_eq!(value(&again, field), value(copy, field), "{again}, {field}");
                }
            }
        }

        let (plain, none) = (fixture("annotations.pdf"), format!("{dir}/none.pdf"));
        let refused = gathered(&parse(&[copies[0], &plain, copies[1], &none]));
        let refused = refused.expect_err("two are no copies");
        let expected = format!("2 files are no copy of a form:\n  {plain} has no form fields\n");
        assert!(refused.starts_with(&expected), "{refused}");
        assert!(refused.contains(&none), "{refused}");
    }

    /// A program is given the fields of one form in one format.
    #[test]
    fn a_listing_for_a_program_is_of_one_form() {
        let path = fixture("form-fields.pdf");
        for (args, refused) in [
            (
                &["--csv", "--json"][..],
                "choose one of --csv, --json and --xml",
            ),
            (&["--html"], "forms list takes no --html"),
            (
                &["--csv", &path],
                "forms list --csv prints the fields of one form and was given 2",
            ),
        ] {
            let args = [&[path.as_str()], args].concat();
            assert_eq!(
                list(&parse(&args)).err().as_deref(),
                Some(refused),
                "{args:?}"
            );
        }
        let refused = export(&parse(&[&path, "--xml"]));
        assert_eq!(refused, Err("forms export takes no --xml".to_owned()));
    }

    /// **`fill` writes what the facade does**, byte for byte: a copy with the values of its
    /// flags or of a file of form data, one for each row of a table, and one document of
    /// them all under either way of naming and of joining outlines.
    #[test]
    fn fill_writes_what_the_facade_does() {
        let dir = scratch("forms-fill");
        let source = fixture("form-fields.pdf");
        let form = reopen(&source, None);
        let fields = ["name=Ada", "agree=On", "colour=blue"];
        let data = values_of(&fields.map(str::to_owned)).expect("the values");
        let fdf = write(&dir, "one.fdf", &data.to_fdf());
        let xfdf = data.to_xfdf().expect("it can be written");
        let xfdf = write(&dir, "one.XFDF", xfdf.as_bytes());
        let out = format!("{dir}/out.pdf");
        let given: Vec<&str> = fields
            .iter()
            .flat_map(|field| ["--field", *field])
            .collect();
        for args in [&given[..], &["--data", &fdf], &["--data", &xfdf]] {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            let lines = fill(&parse(&args)).expect("it is filled in");
            let mut filled = form_batch::fill(&form, &data).expect("it is filled in");
            let written = std::fs::read(&out).expect("the output");
            assert!(written == saved(&mut filled.editor, false), "{args:?}");
            held("the form, filled in", (&source, None), &out, None);
            assert_eq!(value(&out, "name"), text("Ada"));
            let said = [
                format!("  {source}: 3 fields filled in"),
                format!("    {LEFT}"),
                format!("wrote {out} (1 page, {} bytes)", written.len()),
            ];
            assert_eq!(lines[..3], said);
        }

        let tables = [("rows.csv", CSV), ("rows.json", JSON)];
        let tables = tables.map(|(name, table)| write(&dir, name, table.as_bytes()));
        let table = FormTable::from_csv(CSV).expect("a table");
        for (at, rows) in tables.iter().enumerate() {
            let out = format!("{dir}/of-{at}");
            let args = [&source, "--data", rows, "--out", &out];
            let lines = fill(&parse(&args)).expect("they are filled in");
            assert_eq!(lines[0], format!("  {source}: 3 rows"));
            for (row, filled) in fill_each(&form, &table).enumerate() {
                let file = format!("{out}/form-fields-000{}.pdf", row + 1);
                let mut filled = filled.expect("it is filled in");
                let written = std::fs::read(&file).expect(&file);
                assert!(written == saved(&mut filled.editor, false), "{file}");
                held(&file, (&source, None), &file, None);
                assert_eq!(value(&file, "name"), text(["Ada", "Charles", "Grace"][row]));
                assert!(lines.contains(&format!("    row {}: {LEFT}", row + 1)));
            }
            assert_eq!(std::fs::read_dir(&out).expect("the directory").count(), 3);
        }

        for (args, renaming, per_document, second) in [
            (&[][..], Renaming::Numbered, false, "name_2"),
            (
                &["--renaming", "named", "--outline", "per-document"],
                Renaming::Named,
                true,
                "form-fields-0002_name",
            ),
        ] {
            let args = [&[source.as_str(), "--data", &tables[0], "--join"], args].concat();
            let args = [&args[..], &["--out", &out]].concat();
            let lines = fill(&parse(&args)).expect("they are joined");
            let copies = fill_each(&form, &table).enumerate().map(|(row, filled)| {
                let mut filled = filled.expect("it is filled in");
                filled.name = format!("form-fields-000{}", row + 1);
                filled
            });
            let outline = match per_document {
                true => OutlineMode::PerDocument {
                    first: "form-fields-0001".to_owned(),
                },
                false => OutlineMode::Joined,
            };
            let joined = join(copies, MergeOptions { renaming, outline });
            let mut joined = joined.expect("they are joined");
            let written = std::fs::read(&out).expect("the output");
            assert!(written == saved(&mut joined.editor, true), "{args:?}");
            held("three copies of the form", (&source, None), &out, None);
            assert_eq!(reopen(&out, None).page_count(), 3);
            assert_eq!(value(&out, second), text("Charles"));
            assert_eq!(
                lines[1..3],
                ["  row 1: page 1".to_owned(), format!("    {LEFT}")]
            );
            let renamed = lines.iter().any(|line| line.contains(second));
            assert!(renamed, "{lines:?}");
        }
    }

    /// All that an FDF file says of the form is put into it, as the facade does it, and what
    /// is for another place or for none is told.
    #[test]
    fn fill_puts_in_all_that_an_fdf_file_says() {
        let dir = scratch("forms-fill-whole");
        let source = fixture("form-fields.pdf");
        let action = "<< /S /Named /N /NextPage >>";
        let fdf = format!(
            "%FDF-1.2\n1 0 obj\n<< /FDF << /ID [(no) (one)] /Status (Received) /Thanks (you) \
             /Annots [<< /Subtype /Square /Page 0 /Rect [9 9 30 30] /A {action} >> \
             << /Subtype /Link /Page 0 /Rect [0 0 9 9] >>] \
             /F << /F (form.pdf) /EF << /F 2 0 R >> >> /Differences 2 0 R \
             /EmbeddedFDFs [(more.fdf) << /F (all.fdf) /EF << /F 2 0 R >> >>] \
             /JavaScript << /Before (a) /After (b) /Doc [(new) (var added;)] >> /Fields [\
             << /T (name) /V (Ada) /SetFf 1 /A {action} >> << /T (agree) /V /On /Opt [(On)] >> \
             << /T (nobody) /Ff 1 /A {action} >>] >> >>\nendobj\n\
             2 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj\n\
             trailer\n<< /Root 1 0 R >>\n%%EOF"
        );
        let data = write(&dir, "whole.fdf", fdf.as_bytes());
        let out = format!("{dir}/out.pdf");
        let args = [&source, "--data", &data, "--out", &out];
        let lines = fill(&parse(&args)).expect("it is filled in");
        let written = std::fs::read(&out).expect("the output");
        assert_eq!(
            lines,
            [
                &format!("  {source}: 2 fields filled in"),
                "    Thanks is not read",
                "    part of Annots cannot be read",
                "    the file says \"Received\"",
                "    the file is for another document",
                "    nobody: there is no such field",
                "    agree: it has no place for options",
                "    1 field has actions from the file",
                "    1 script from the file is run whenever the document is opened",
                "    2 scripts that are for the import are not run",
                "    2 files that are within the file are not used",
                "    the updates to a document that are in the file are not made",
                "    1 annotation added",
                "      left 1 annotation of subtypes that an FDF file may have none of: 1 Link",
                &format!("      1 annotation has actions from {data}"),
                &format!("    {LEFT}"),
                &format!("wrote {out} (1 page, {} bytes)", written.len()),
                "  fonts: nothing embedded to cut",
            ]
        );
        let file = FdfFile::read(fdf.as_bytes()).expect("it is one");
        let form = reopen(&source, None);
        let (mut editor, _) = form_batch::fill_file(&form, &file).expect("it is filled in");
        assert!(written == saved(&mut editor, false));
        held("the form, with all of it", (&source, None), &out, None);
        let name = reopen(&out, None).form_fields().swap_remove(0);
        assert_eq!((name.value, name.flags), (text("Ada"), 1));

        let of_nobody = fdf.replace("(nobody) /Ff 1", "(nobody) /V (x)");
        let data = write(&dir, "nobody.fdf", of_nobody.as_bytes());
        let out = format!("{dir}/none.pdf");
        let refused = fill(&parse(&[&source, "--data", &data, "--out", &out]));
        let no = format!("{source}: nobody: no such field");
        assert_eq!(refused.err(), Some(no));
        assert!(!Path::new(&out).exists());
    }

    /// The path of a form in `dir` that has a button `go`, and a template `ROW` of a text field
    /// `item` and another `count`.
    fn with_rows(dir: &str) -> String {
        let widget = "/Type /Annot /Subtype /Widget /F 4";
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R /Names << /Templates << /Names [(ROW) 4 0 R] >> >> \
             /AcroForm << /Fields [5 0 R 6 0 R 7 0 R] /DA (/Helv 0 Tf 0 g) \
             /DR << /Font << /Helv 8 0 R >> >> >> >>"
                .to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Resources << >> \
             /Annots [5 0 R] >>"
                .to_owned(),
            "<< /Type /Template /MediaBox [0 0 99 99] /Resources << >> /Annots [6 0 R 7 0 R] >>"
                .to_owned(),
            format!("<< {widget} /FT /Btn /Ff 65536 /T (go) /Rect [0 0 40 9] >>"),
            format!("<< {widget} /FT /Tx /T (item) /Rect [0 10 40 19] >>"),
            format!("<< {widget} /FT /Tx /T (count) /Rect [0 20 40 29] >>"),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_owned(),
        ];
        let bodies = bodies.map(String::into_bytes);
        write(dir, "rows.pdf", &crate::tests::file_of(&bodies))
    }

    /// The pages that an FDF file has for the form are added to it, with what the file says of
    /// the fields on them; and a page that a button is to look like is told of where it is not
    /// there.
    #[test]
    fn fill_adds_the_pages_of_an_fdf_file() {
        let dir = scratch("forms-fill-pages");
        let source = with_rows(&dir);
        let action = "<< /S /Named /N /NextPage >>";
        let row = "/TRef << /Name (ROW) >>";
        let fdf = format!(
            "%FDF-1.3\n1 0 obj\n<< /FDF << /Pages [\
             << /Templates [<< {row} /Fields [<< /T (item) /V (Pen) /A {action} >> \
             << /T (none) /Ff 1 /A {action} >>] >>] >> \
             << /Templates [<< {row} /Rename false /Fields [<< /T (count) /V (7) /A {action} \
             >>] >>] >>] /Fields [<< /T (go) /APRef << /N << /Name (GO) >> >> >>] >> >>\nendobj\n\
             trailer\n<< /Root 1 0 R >>\n%%EOF"
        );
        let data = write(&dir, "rows.fdf", fdf.as_bytes());
        let out = format!("{dir}/out.pdf");
        let args = [&source, "--data", &data, "--out", &out];
        let lines = fill(&parse(&args)).expect("it is filled in");
        assert_eq!(
            lines[..5],
            [
                &format!("  {source}: 2 fields filled in"),
                "    P2.ROW_0.none: there is no such field",
                "    go: its look, the page `GO`, is not in the document",
                "    2 pages are added",
                "    2 fields have actions from the file",
            ]
        );
        let written = format!("wrote {out} (3 pages, ");
        assert!(lines[5].starts_with(&written), "{lines:?}");
        held("the form, with pages", (&source, None), &out, None);
        assert_eq!(value(&out, "P2.ROW_0.item"), text("Pen"));
        assert_eq!(value(&out, "count"), text("7"));

        let of_none = fdf.replace("(ROW)", "(COLUMN)");
        let data = write(&dir, "none.fdf", of_none.as_bytes());
        let out = format!("{dir}/none.pdf");
        let refused = fill(&parse(&[&source, "--data", &data, "--out", &out]));
        let no = "page 1 of the file: the template `COLUMN` is not in the document";
        assert_eq!(refused.err(), Some(format!("{source}: {no}")));
        assert!(!Path::new(&out).exists());
    }

    /// The pages that an FDF file has for the form in other files are brought in from the
    /// directory that `--pages-from` names, and from nowhere else.
    #[test]
    fn fill_brings_in_the_pages_of_other_files() {
        let dir = scratch("forms-fill-pages-from");
        let source = fixture("form-fields.pdf");
        let files = format!("{dir}/files/of rows");
        std::fs::create_dir_all(&files).expect("a directory");
        with_rows(&files);
        with_rows(&dir);
        let from = |place: &str| {
            let fdf = format!(
                "%FDF-1.3\n1 0 obj\n<< /FDF << /Pages [<< /Templates [<< /TRef << /Name (ROW) \
                 /F ({place}) >> /Fields [<< /T (item) /V (Pen) >>] >>] >>] >> >>\nendobj\n\
                 trailer\n<< /Root 1 0 R >>\n%%EOF"
            );
            write(&dir, "rows.fdf", fdf.as_bytes())
        };
        let data = from("of rows/rows.pdf");
        let out = format!("{dir}/out.pdf");
        let args = [&source, "--data", &data, "--out", &out];
        let from_there = ["--pages-from", &format!("{dir}/files")];
        let lines = fill(&parse(&[&args[..], &from_there].concat())).expect("it is filled in");
        let first = format!("  {source}: 1 field filled in");
        assert_eq!(lines[..2], [&first, "    1 page is added"]);
        held(
            "the form, with a page of another file",
            (&source, None),
            &out,
            None,
        );
        assert_eq!(value(&out, "P2.ROW_0.item"), text("Pen"));

        std::fs::remove_file(&out).expect("it is there");
        let no = |args: &[&str]| fill(&parse(args)).expect_err("it is refused");
        let told = |file: &str, why: &str| {
            format!("{source}: page 1 of the file: the template `ROW` is in `{file}`, {why}")
        };
        let is_nowhere = "which is not at hand";
        assert_eq!(no(&args), told("of rows/rows.pdf", is_nowhere));
        let climbing = "../rows.pdf";
        from(climbing);
        let args = [&args[..], &from_there].concat();
        assert_eq!(no(&args), told(climbing, is_nowhere));
        from("of rows");
        assert_eq!(no(&args), told("of rows", is_nowhere));
        write(&files, "none.pdf", b"no document");
        from("of rows/none.pdf");
        let is_none = "which is no PDF document that can be read";
        assert_eq!(no(&args), told("of rows/none.pdf", is_none));
        assert!(!Path::new(&out).exists());
    }

    /// The path of an FDF file that is encrypted, whose password is `open-sesame`.
    pub(crate) fn encrypted() -> String {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
        format!("{root}fuzz/corpus/form_data/encrypted.fdf")
    }

    /// An FDF file that is encrypted fills the form in with its password, which is not the
    /// form's.
    #[test]
    fn fill_opens_a_file_with_its_password() {
        let dir = scratch("forms-fill-encrypted");
        let source = fixture("form-fields.pdf");
        let (data, out) = (encrypted(), format!("{dir}/out.pdf"));
        let password = ["--data-password", "open-sesame"];
        let args = [&source, "--data", &data, password[0], password[1]];
        let lines = fill(&parse(&[&args[..], &["--out", &out]].concat()));
        let lines = lines.expect("it is filled in");
        let first = format!("  {source}: 1 field filled in");
        assert_eq!(
            lines[..3],
            [
                &first,
                "    the file says \"Thank you\"",
                "    go: there is no such field"
            ]
        );
        held(
            "the form, from an encrypted file",
            (&source, None),
            &out,
            None,
        );
        let name = reopen(&out, None).form_fields().swap_remove(0);
        assert_eq!((name.value, name.flags), (text("Ada"), 1));
    }

    /// A list box is given each of several, and a field that is worked out is where that is
    /// asked for.
    #[test]
    fn several_are_selected_and_totals_are_worked_out() {
        let dir = scratch("forms-calculate");
        let widget = "/Type /Annot /Subtype /Widget /F 4";
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 7 0 R 8 0 R] \
             /CO [7 0 R] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 4 0 R >> >> >> >>"
                .to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Resources << >> \
             /Annots [5 0 R 6 0 R 7 0 R 8 0 R] >>"
                .to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_owned(),
            format!("<< {widget} /FT /Tx /T (net) /Rect [0 0 40 9] /DV (10) >>"),
            format!("<< {widget} /FT /Tx /T (tax) /Rect [0 10 40 19] /DV (2) >>"),
            format!(
                "<< {widget} /FT /Tx /T (total) /Rect [0 20 40 29] /AA << /C << /S /JavaScript \
                 /JS (AFSimple_Calculate(\"SUM\", new Array(\"net\", \"tax\"));) >> >> >>"
            ),
            format!(
                "<< {widget} /FT /Ch /Ff 2097152 /T (days) /Rect [50 0 90 40] \
                 /Opt [(Monday) (Tuesday) (Friday)] >>"
            ),
        ];
        let bodies = bodies.map(String::into_bytes);
        let source = write(&dir, "total.pdf", &crate::tests::file_of(&bodies));
        let out = format!("{dir}/out.pdf");
        let days = ["--field", "days=Monday", "--field", "days=Friday"];
        let several = FieldValue::Many(vec!["Monday".to_owned(), "Friday".to_owned()]);
        for (calculate, total, first) in [
            (&[][..], FieldValue::None, 1),
            (&["--calculate"], text("42"), 2),
        ] {
            let args = [
                &source, "--field", "net=40", "--field", "tax=2", "--out", &out,
            ];
            let args = [&args[..], &days, calculate].concat();
            let lines = fill(&parse(&args)).expect("it is filled in");
            assert_eq!(value(&out, "days"), several);
            assert_eq!(value(&out, "total"), total);
            assert!(lines[first].starts_with("wrote "), "{lines:?}");
            assert_eq!(lines[0], format!("  {source}: 3 fields filled in"));
            held("a form with its total", (&source, None), &out, None);
        }
        // What the fields began with is worked out as anything else is.
        let again = format!("{dir}/again.pdf");
        let lines = reset(&parse(&[&out, "--calculate", "--out", &again]));
        let lines = lines.expect("it is reset");
        assert_eq!(value(&again, "total"), text("12"));
        assert_eq!(
            lines[..2],
            [
                format!("  {out}: 3 fields have another value"),
                "    1 field is worked out".to_owned()
            ]
        );
    }

    /// **`reset` writes what the facade does**, byte for byte: the fields named, all but
    /// those, and every one.
    #[test]
    fn reset_writes_what_the_facade_does() {
        let dir = scratch("forms-reset");
        let values = [("name", "Ada"), ("notes", "Before noon"), ("agree", "On")];
        let source = filled(&dir, "filled.pdf", &values);
        let named = |names: &[&str]| -> Vec<ActionTarget> {
            let names = names.iter().map(|name| (*name).to_owned());
            names.map(ActionTarget::Field).collect()
        };
        let out = format!("{dir}/out.pdf");
        for (args, fields, count, values) in [
            (&[][..], FieldSelection::All, "3 fields have", [None; 2]),
            (
                &["--field", "name", "--field", "colour"],
                FieldSelection::Only(named(&["name", "colour"])),
                "1 field has",
                [None, Some("Before noon")],
            ),
            (
                &["--exclude", "--field", "name"],
                FieldSelection::AllBut(named(&["name"])),
                "2 fields have",
                [Some("Ada"), None],
            ),
        ] {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            let lines = reset(&parse(&args)).expect("it is reset");
            let mut editor = reopen(&source, None).editor();
            editor.reset_fields(&fields);
            let written = std::fs::read(&out).expect("the output");
            assert!(written == saved(&mut editor, false), "{args:?}");
            held("the form, reset", (&source, None), &out, None);
            assert_eq!(lines[0], format!("  {source}: {count} another value"));
            for (name, has) in ["name", "notes"].into_iter().zip(values) {
                assert_eq!(
                    value(&out, name),
                    has.map_or(FieldValue::None, text),
                    "{args:?}"
                );
            }
        }
    }

    /// A row that is refused is named, and is not written; those beside it are, but where
    /// all of them are to be one document.
    #[test]
    fn a_row_that_is_refused_is_named() {
        let dir = scratch("forms-refused-row");
        let source = fixture("form-fields.pdf");
        let rows = "name,agree\nAda,true\nCharles,perhaps\nGrace,false\n";
        let rows = write(&dir, "rows.csv", rows.as_bytes());
        let out = format!("{dir}/out");
        let args = [&source, "--data", &rows, "--out", &out];
        let refused = "row 2: agree: the field does not accept that value";
        assert_eq!(
            fill(&parse(&args)).expect_err("a row is refused"),
            format!("{source}: 1 row is refused, and 2 are written:\n  {refused}")
        );
        let written = std::fs::read_dir(&out).expect("the directory");
        let written = written.map(|file| file.expect("a file").file_name());
        let written: BTreeSet<_> = written.collect();
        let of = |row| format!("form-fields-000{row}.pdf").into();
        assert_eq!(written, BTreeSet::from([of(1), of(3)]));

        let one = format!("{dir}/out.pdf");
        let args = [&source, "--join", "--data", &rows, "--out", &one];
        assert_eq!(
            fill(&parse(&args)).expect_err("a row is refused"),
            format!("{source}: 1 row is refused, and nothing is written:\n  {refused}")
        );
        assert!(!Path::new(&one).exists());
    }

    /// Nothing is written where the flags say nothing, or two things, or what the form has
    /// not, nor over a file that is encrypted.
    #[test]
    fn nothing_is_written_of_what_is_refused() {
        let dir = scratch("forms-refused");
        let source = fixture("form-fields.pdf");
        let out = format!("{dir}/out");
        let table = write(&dir, "rows.csv", CSV.as_bytes());
        let short = write(&dir, "short.csv", b"name,agree\nAda\n");
        let empty = write(&dir, "empty.csv", b"name,agree\n");
        let latin = write(&dir, "latin.csv", b"name\n\xe9\n");
        let other = write(&dir, "rows.txt", CSV.as_bytes());
        let absent = format!("{dir}/absent.json");
        let locked = encrypted();
        type Command = fn(&Options) -> Result<Vec<String>, String>;
        for (command, args, says) in [
            (
                fill as Command,
                &[][..],
                "forms fill needs what is filled in, --field NAME=VALUE or --data FILE".to_owned(),
            ),
            (
                fill,
                &["--field", "name=Ada", "--data", &table],
                "choose one of --field and --data".to_owned(),
            ),
            (
                fill,
                &["--field", "name"],
                "`--field name` is not `NAME=VALUE`".to_owned(),
            ),
            (
                fill,
                &["--field", "age=36"],
                format!("{source}: age: no such field"),
            ),
            (
                fill,
                &["--field", "name=Ada", "--join"],
                "--join is of the rows of a table, and there is one copy".to_owned(),
            ),
            (
                fill,
                &["--data", &table, "--renaming", "named"],
                "--renaming says how copies are joined, and needs --join".to_owned(),
            ),
            (
                fill,
                &["--data", &short],
                format!("{short}: line 2: a row of 1 values, where there are 2 columns"),
            ),
            (
                fill,
                &["--data", &empty],
                "there is no row to fill in".to_owned(),
            ),
            (fill, &["--data", &latin], format!("{latin} is not UTF-8")),
            (fill, &["--data", &absent], format!("reading {absent}: ")),
            (
                fill,
                &["--data", &other],
                format!("`--data {other}`: a table is a .csv or a .json file"),
            ),
            (
                fill,
                &["--data", &locked],
                format!("{locked}: the FDF is encrypted and needs its password"),
            ),
            (
                fill,
                &["--data", &locked, "--data-password", "sesame"],
                format!("{locked}: the password does not open the FDF"),
            ),
            (
                fill,
                &["--data", &table, "--data-password", "sesame"],
                format!("{table}: --data-password is for an .fdf file"),
            ),
            (
                fill,
                &["--field", "name=Ada", "--data-password", "sesame"],
                "--data-password opens what --data names".to_owned(),
            ),
            (
                fill,
                &["--data", &table, "--pages-from", &dir],
                format!("{table}: --pages-from is for an .fdf file"),
            ),
            (
                fill,
                &["--field", "name=Ada", "--pages-from", &dir],
                "--pages-from has pages for what --data names".to_owned(),
            ),
            (
                fill,
                &["--data", &locked, "--pages-from", &absent],
                format!("--pages-from {absent}: there is no such directory"),
            ),
            (
                fill,
                &["--field", "name=Ada", "--pages", "1"],
                "forms fill takes no --pages".to_owned(),
            ),
            (
                reset,
                &["--exclude"],
                "--exclude leaves out what --field names".to_owned(),
            ),
            (
                reset,
                &["--field", "name", "--field", "age", "--field", "sex"],
                format!("{source}: there is no field `age` and no `sex`"),
            ),
            (
                reset,
                &["--data", &table],
                "forms reset takes no --data".to_owned(),
            ),
            (
                with_fields,
                &["--field", "name"],
                "forms detect takes no --field".to_owned(),
            ),
            (
                with_fields,
                &["--pages", "1,1"],
                format!("{source}: page 1 is named twice in --pages"),
            ),
            (
                with_fields,
                &[source.as_str()],
                "forms detect rewrites one file and was given 2".to_owned(),
            ),
        ] {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            let error = command(&parse(&args)).expect_err("it is refused");
            assert!(error.starts_with(&says), "{error}");
        }
        let locked = fixture("encrypted-aes256.pdf");
        let args = [&locked, "--password", "open-sesame", "--out", &out];
        for (command, args) in [
            (
                fill as Command,
                [&args[..], &["--field", "name=Ada"]].concat(),
            ),
            (reset, args.to_vec()),
            (with_fields, args.to_vec()),
        ] {
            let error = command(&parse(&args)).expect_err("it would be written open");
            assert!(error.contains(&locked), "{error}");
        }
        assert!(!Path::new(&out).exists());
    }
}

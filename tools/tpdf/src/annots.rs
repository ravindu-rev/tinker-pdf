//! `tpdf annots`: what a document is marked up with, listed, taken out, and
//! exchanged with another copy of the document.
//!
//! Wrappers over the facade (ruling 11). `annots list` prints a line for each
//! annotation of [`tinker_pdf::Page::annotation_list`], and of what comes after
//! those that one listing reads, and `annots remove` is
//! [`annotate::remove_from`], saved as every
//! writing command saves (`writing`'s documentation). It sets
//! [`WriteOptions::garbage_collect`], the option that removal documents as its
//! other half: a rewrite keeps objects nothing reaches unless asked otherwise,
//! so without it the appearance a comment came with would still be there for
//! anyone who scans the file. `annots export` writes the FDF file that
//! [`export_annotations`] makes, and `annots import` is [`import_annotations`] of
//! one, saved as a removal is: what takes the place of another leaves what that had.
//!
//! All but `import` take the same flags for which annotations are meant —
//! `--page` or `--pages`, `--number`, their numbers on their page, and
//! `--subtype` — so what one lists is what another is asked for. An annotation is
//! known by its page and its number there, counted from 1 as `grep` counts it,
//! since one that its page holds in place has no object number.
//!
//! `annots remove` takes out nothing on a guess: with no flag that says which it
//! is refused, as `sanitise` is, and so is a number the page does not have, a
//! number without its page where there are several, a subtype that no edition of
//! ISO 32000 defines and the file has none of, and a form's widget, which is its
//! field's. A widget that is asked for only as one of a page's annotations is
//! left and counted. `annots export` does the same with all that no FDF file may
//! have, links among it; and that an annotation is gone since the revision of
//! `--since`, which no such file can say, it prints.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use tinker_pdf::annotate;
use tinker_pdf::form_data::{
    export_annotations, import_annotations, read_fdf, read_fdf_annotations,
    read_fdf_annotations_with_password, AnnotationExport, AnnotationImport, AnnotationRefusal,
    FdfFile, FormDataError, ImportOutcome, ImportedAnnotation, KnownAnnotations,
};
use tinker_pdf::pagination::PageSet;
use tinker_pdf::{
    Action, Annotation, AnnotationFlags, AnnotationKind, AnnotationList, AnnotationPayload,
    Destination, Document, DocumentEditor, Link, ObjRef, RevisionError,
};

use crate::writing::{
    are_one, check, collected, listed, needs_out, only_input, open_input, pages, plural, save_to,
    takes, takes_only, write_pages,
};
use crate::{page_list, revision, revisions, Options};

/// The flags that say which annotations are meant, but for the one that is every one.
pub(crate) const PICKED: [&str; 4] = ["--page", "--pages", "--number", "--subtype"];

/// The flags of `annots remove` that say which it takes out.
const WHICH: [&str; 5] = ["--page", "--pages", "--number", "--subtype", "--all"];

/// The flags that `annots export` and `annots import` have to themselves, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flags {
    /// `--since N`, for `export`: the revision, from 1, that is asked what is new.
    since: Option<u32>,
    /// `--page-map LIST`, for `import`: which pages of the document those of the data are.
    page_map: Option<Vec<Mapped>>,
}

/// An item of `--page-map`: pages of the data, and the page of the document that the first of
/// them is, from 0, those after it being the ones after that.
#[derive(Clone, Copy, Debug)]
struct Mapped {
    from: PageSet,
    onto: u32,
}

impl Flags {
    /// Reads `flag` if it is one of these, `value` being what gives the argument after it.
    /// Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--since" => self.since = Some(revision(flag, &value()?)?),
            "--page-map" => self.page_map = Some(page_map(flag, &value()?)?),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// What `flag` was given, `3:1,5-7:2,9-last:5`.
fn page_map(flag: &str, raw: &str) -> Result<Vec<Mapped>, String> {
    let items = raw.split(',').map(|item| {
        let refused = |why: &str| format!("`{flag} {raw}`: `{}` {why}", item.trim());
        let (from, onto) = item
            .split_once(':')
            .ok_or_else(|| refused("is not pages of the data, a colon and a page"))?;
        let list = page_list(flag, from)?;
        // The data does not say how many pages its document has. So none is counted from the
        // end, and a range to the last is of all there may be.
        let from = list.run(u32::MAX);
        let from = from.filter(|from| list.run(u32::MAX - 1) == Some(*from));
        let from = from.filter(|from| from.of(u32::MAX).next().is_some());
        let from = from.ok_or_else(|| {
            refused(
                "does not begin with pages counted from the first: the data does not say which \
                 is the last",
            )
        })?;
        let onto = onto.trim().parse::<u32>();
        let onto = onto.map_err(|_| refused("does not end with the number of a page"))?;
        let onto = onto.checked_sub(1).ok_or("pages are numbered from 1")?;
        Ok(Mapped { from, onto })
    });
    items.collect()
}

/// `tpdf annots list <file.pdf>...`: a line for each annotation of the pages
/// asked for that the other flags ask for.
pub(crate) fn list(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    for line in list_lines(options, path, doc)? {
        println!("{line}");
    }
    Ok(())
}

/// What `annots list` prints, built rather than printed so it can be asserted on.
pub(crate) fn list_lines(
    options: &Options,
    path: &str,
    doc: &Document,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for index in options.pages(doc) {
        let Some(page) = doc.page(index) else {
            continue;
        };
        // Where the links of the page go, in the order of its list; one with no
        // rectangle is on the list alone.
        let mut links = page.links().into_iter().peekable();
        let read = |first| Ok(page.annotations_from(first));
        each(read, |at, annotation| {
            let link = links.next_if(|link| is_of(link, annotation));
            if is_asked(options, at, annotation) {
                let mut line = format!("  {}", named(index, at, annotation));
                line.push_str(&described(annotation));
                if let Some(action) = link.and_then(|link| link.target) {
                    line.push_str(&leads(&action));
                }
                lines.push(line);
            }
            Ok(())
        })?;
        crate::sound()?;
    }
    let count = match lines.len() {
        0 => "no annotations".to_string(),
        count => plural(count, "annotation", "annotations"),
    };
    lines.insert(0, format!("{path}: {count}"));
    Ok(lines)
}

/// Has `say` each annotation of a page and its place in the page's list, as many at a time
/// as the library reads: `read` gives those from a place on. Returns how many there are.
pub(crate) fn each(
    read: impl Fn(usize) -> Result<AnnotationList, String>,
    mut say: impl FnMut(usize, &Annotation) -> Result<(), String>,
) -> Result<usize, String> {
    let mut at = 0;
    loop {
        let list = read(at)?;
        for annotation in &list.annotations {
            say(at, annotation)?;
            at += 1;
        }
        if list.dropped == 0 || list.annotations.is_empty() {
            return Ok(at);
        }
    }
}

/// Whether `--number` and `--subtype` ask for the annotation at the place `at`
/// of its page's list: every one of them, where neither is given.
pub(crate) fn is_asked(options: &Options, at: usize, annotation: &Annotation) -> bool {
    let kind = annotation.kind.as_name();
    let subtypes = options.subtypes.as_ref();
    is_numbered(options, at) && subtypes.is_none_or(|names| names.iter().any(|name| name == kind))
}

/// Whether `--number` asks for the place `at` of a page's list, as it does for every one
/// where it is not given.
pub(crate) fn is_numbered(options: &Options, at: usize) -> bool {
    options.annotations_asked.as_ref().is_none_or(|ranges| {
        let has = |(first, last): &(u32, u32)| (*first as usize..=*last as usize).contains(&at);
        ranges.iter().any(has)
    })
}

/// `annotation 3 on page 1`, where a line says one is.
pub(crate) fn place(page: u32, at: usize) -> String {
    format!("annotation {} on page {}", at + 1, page + 1)
}

/// `annotation 3 on page 1: Text (12 0 R)`, what a line says one is.
pub(crate) fn named(page: u32, at: usize, annotation: &Annotation) -> String {
    let kind = subtype(&annotation.kind);
    let object = annotation
        .reference
        .map_or_else(|| "held in the page".to_string(), object);
    format!("{}: {kind} ({object})", place(page, at))
}

/// What a line calls a subtype.
fn subtype(kind: &AnnotationKind) -> String {
    match kind {
        AnnotationKind::Unnamed => "of no subtype".to_string(),
        AnnotationKind::Unreadable => "no dictionary".to_string(),
        // A name is any bytes but a null (7.3.5).
        kind => kind.as_name().escape_debug().to_string(),
    }
}

fn object(r: ObjRef) -> String {
    format!("{} {} R", r.num, r.gen)
}

/// One of Table 165's flags.
type Flag = fn(AnnotationFlags) -> bool;

/// Table 165's flags, by the name a line has for each.
const FLAGS: [(Flag, &str); 10] = [
    (AnnotationFlags::invisible, "invisible"),
    (AnnotationFlags::hidden, "hidden"),
    (AnnotationFlags::print, "print"),
    (AnnotationFlags::no_zoom, "no-zoom"),
    (AnnotationFlags::no_rotate, "no-rotate"),
    (AnnotationFlags::no_view, "no-view"),
    (AnnotationFlags::read_only, "read-only"),
    (AnnotationFlags::locked, "locked"),
    (AnnotationFlags::toggle_no_view, "toggle-no-view"),
    (AnnotationFlags::locked_contents, "locked-contents"),
];

/// The rest of a line: where the annotation is, its flags, what it is to the others of
/// its page, and what it says.
fn described(annotation: &Annotation) -> String {
    if annotation.kind == AnnotationKind::Unreadable {
        return String::new();
    }
    let (x0, y0, x1, y1) = annotation.rect;
    let mut line = format!(" at {x0},{y0},{x1},{y1}");
    let set = FLAGS.iter().filter(|(is_set, _)| is_set(annotation.flags));
    let flags: Vec<&str> = set.map(|(_, name)| *name).collect();
    if !flags.is_empty() {
        line.push_str(&format!(" [{}]", flags.join(", ")));
    }
    if let Some(answered) = annotation.in_reply_to {
        let grouped = annotation.reply_type.as_deref() == Some("Group");
        let how = if grouped { "grouped with" } else { "answers" };
        line.push_str(&format!(", {how} {}", object(answered)));
    }
    if let Some(window) = annotation.popup {
        line.push_str(&format!(", window {}", object(window)));
    }
    let parent = annotation.parent.map(object);
    match annotation.kind {
        // What a window says is what its parent does.
        AnnotationKind::Popup => {
            line.extend(parent.map(|parent| format!(", window of {parent}")));
            return line;
        }
        // Its title is its field's name, and its parent a field it is a part of.
        AnnotationKind::Widget => {
            let name = annotation.title.as_ref();
            line.extend(name.map(|name| format!(", field {name:?}")));
            line.extend(parent.map(|parent| format!(", of field {parent}")));
        }
        _ => {
            let author = annotation.title.as_ref();
            line.extend(author.map(|author| format!(", by {author:?}")));
        }
    }
    if let Some(subject) = &annotation.subject {
        line.push_str(&format!(", about {subject:?}"));
    }
    if let AnnotationPayload::FileAttachment { file, .. } = &annotation.payload {
        if let Some(name) = file.as_ref().and_then(|file| file.name.as_ref()) {
            line.push_str(&format!(", file {name:?}"));
        }
    }
    // What stands where the mark of a redaction is, once that is applied.
    if let AnnotationPayload::Redact { overlay_text, .. } = &annotation.payload {
        let words = overlay_text.as_ref();
        line.extend(words.map(|words| format!(", to say {words:?}")));
    }
    if let Some(contents) = &annotation.contents {
        line.push_str(&format!(": {contents:?}"));
    }
    if annotation.incomplete {
        line.push_str(" (not read whole)");
    }
    line
}

/// Whether `link`, as the page's links have it, is `annotation`, as its list does.
fn is_of(link: &Link, annotation: &Annotation) -> bool {
    let rect = (link.rect.x0, link.rect.y0, link.rect.x1, link.rect.y1);
    annotation.kind == AnnotationKind::Link
        && (link.reference, rect) == (annotation.reference, annotation.rect)
}

/// Where a link goes, or what it does.
fn leads(action: &Action) -> String {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let file = |file: &Option<Vec<u8>>| text(file.as_deref().unwrap_or_default());
    match action {
        Action::GoTo(Destination::Explicit { page_index, .. }) => match page_index {
            Some(page) => format!(", to page {}", page + 1),
            None => ", to no page of the document".to_string(),
        },
        Action::GoTo(Destination::Named(name)) => format!(", to {:?}", text(name)),
        Action::GoTo(Destination::Uri(uri)) => format!(", to {:?}", text(uri)),
        Action::GoToR { file: of, .. } => format!(", to the document {:?}", file(of)),
        Action::Uri(uri) => format!(", to {:?}", text(uri)),
        Action::Launch { file: of } => format!(", opens {:?}", file(of)),
        Action::Named(name) => format!(", does {:?}", text(name)),
        other => {
            let subtype = text(other.subtype());
            format!(", has a {} action", subtype.escape_debug())
        }
    }
}

/// `tpdf annots remove <file.pdf> [--page N | --pages LIST] [--number LIST]
/// [--subtype LIST] [--all] --out FILE`: the annotations the flags name taken out, and
/// with each what is there only for it.
pub(crate) fn remove(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "annots remove";
    takes(options, COMMAND, &WHICH)?;
    let out = needs_out(options, COMMAND, "FILE")?;
    if !WHICH.iter().any(|flag| is_given(options, flag)) {
        return Err(format!(
            "{COMMAND} needs which to take out: --page or --pages, --number, --subtype, \
             or --all for every one"
        ));
    }
    if is_given(options, "--all") && are_picked(options) {
        return Err("--all is every annotation: give it without --number or --subtype".into());
    }
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let write = collected();
    check(
        &editor,
        &write,
        &[(path, doc.is_encrypted())],
        "taking annotations out of it",
    )?;
    let of = write_pages(options, doc.page_count(), path)?;
    numbers_are_of_one(options, path, &of, doc.page_count())?;

    let mut taken = Taken {
        unseen: options.subtypes.clone().unwrap_or_default(),
        ..Taken::default()
    };
    for page in of {
        taken
            .ask(options, &editor, page)
            .map_err(|refused| format!("{path}: {refused}"))?;
    }
    subtypes_are_known(path, &taken.unseen)?;
    taken
        .take(&mut editor)
        .map_err(|refused| format!("{path}: {refused}"))?;

    let with = match taken.gone.saturating_sub(taken.asked) {
        0 => String::new(),
        more => format!(", and {more} that went with them"),
    };
    let removed = plural(taken.asked, "annotation", "annotations");
    let mut lines = vec![format!("  {path}: {removed} removed{with}")];
    lines.append(&mut taken.lines);
    if taken.widgets > 0 {
        let left = plural(taken.widgets, "widget", "widgets");
        lines.push(format!("  left {left}, each its form field's"));
    }
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// An annotation that the flags of [`PICKED`] name.
pub(crate) struct Picked {
    pub(crate) page: u32,
    /// Its place in the list of the page.
    pub(crate) at: usize,
    /// What a line calls it.
    pub(crate) named: String,
}

/// The annotations of the document at `path` that the flags of [`PICKED`] name, or `None` where
/// none of the flags is given.
pub(crate) fn picked(
    options: &Options,
    path: &str,
    editor: &DocumentEditor,
) -> Result<Option<Vec<Picked>>, String> {
    if !PICKED.iter().any(|flag| is_given(options, flag)) {
        return Ok(None);
    }
    let count = editor.page_count();
    let of = write_pages(options, count, path)?;
    numbers_are_of_one(options, path, &of, count)?;
    let mut picked = Vec::new();
    let mut unseen = options.subtypes.clone().unwrap_or_default();
    for page in of {
        let listed = each(read(editor, path, page), |at, annotation| {
            unseen.retain(|name| name != annotation.kind.as_name());
            if is_asked(options, at, annotation) {
                let named = named(page, at, annotation);
                picked.push(Picked { page, at, named });
            }
            Ok(())
        })?;
        numbers_are_there(options, page, listed).map_err(|e| format!("{path}: {e}"))?;
    }
    subtypes_are_known(path, &unseen)?;
    Ok(Some(picked))
}

/// Reads for [`each`] the annotations of a page of the document at `path`.
fn read<'e>(
    editor: &'e DocumentEditor,
    path: &'e str,
    page: u32,
) -> impl Fn(usize) -> Result<AnnotationList, String> + 'e {
    move |first| {
        annotate::on_page_from(editor, page, first)
            .ok_or_else(|| format!("{path}: page {} could not be read", page + 1))
    }
}

/// Refuses `--number` where the annotations asked for are those of any number of pages but one,
/// of the document at `path`, which has `count`: a number is one's on its page.
fn numbers_are_of_one(options: &Options, path: &str, of: &[u32], count: u32) -> Result<(), String> {
    match options.annotations_asked.is_some() && of.len() != 1 {
        true => Err(format!(
            "{path} has {}, and --number counts those of one: say which with --page",
            pages(count)
        )),
        false => Ok(()),
    }
}

/// Refuses a number that `--number` has and no annotation of page `page`, which lists `listed`.
fn numbers_are_there(options: &Options, page: u32, listed: usize) -> Result<(), String> {
    let numbers = options.annotations_asked.iter().flatten();
    match numbers.max_by_key(|(_, last)| last) {
        Some((_, last)) if *last as usize >= listed => {
            let has = plural(listed, "annotation", "annotations");
            let (page, number) = (page + 1, last + 1);
            Err(format!(
                "page {page} has {has}, so there is no annotation {number}"
            ))
        }
        _ => Ok(()),
    }
}

/// Refuses a subtype that no annotation asked for in the document at `path` is of, those being
/// `unseen`, and that no edition of ISO 32000 defines.
fn subtypes_are_known(path: &str, unseen: &[String]) -> Result<(), String> {
    let undefined = |name: &&String| !AnnotationKind::from_name(name.as_bytes()).is_covered();
    match unseen.iter().find(undefined) {
        Some(name) => Err(format!(
            "{path} has no {name} annotation, and ISO 32000 defines none"
        )),
        None => Ok(()),
    }
}

pub(crate) fn is_given(options: &Options, flag: &str) -> bool {
    options.given.iter().any(|given| given == flag)
}

/// Whether the flags ask for some of a page's annotations rather than all of them.
fn are_picked(options: &Options) -> bool {
    options.annotations_asked.is_some() || options.subtypes.is_some()
}

/// What `annots remove` takes out.
#[derive(Default)]
struct Taken {
    /// The places of each page's list that the flags ask for, and what a line calls each
    /// of the page's annotations.
    which: BTreeMap<u32, Vec<usize>>,
    names: BTreeMap<u32, Vec<String>>,
    /// How many annotations those are, and how many went.
    asked: usize,
    gone: usize,
    /// How many widgets were left.
    widgets: usize,
    /// Of `--subtype`'s names, those no annotation has been of.
    unseen: Vec<String>,
    /// A line for each that went.
    lines: Vec<String>,
}

impl Taken {
    /// Reads which annotations of page `page` the flags ask for.
    fn ask(&mut self, options: &Options, editor: &DocumentEditor, page: u32) -> Result<(), String> {
        let mut which = Vec::new();
        let mut names = Vec::new();
        let read = |first| {
            annotate::on_page_from(editor, page, first)
                .ok_or_else(|| format!("page {} could not be read", page + 1))
        };
        let listed = each(read, |at, annotation| {
            self.unseen.retain(|name| name != annotation.kind.as_name());
            let named = named(page, at, annotation);
            let is_widget = annotation.kind == AnnotationKind::Widget;
            match is_asked(options, at, annotation) {
                true if is_widget && are_picked(options) => {
                    return Err(format!("{named} is its form field's, and goes with that"));
                }
                true if is_widget => self.widgets += 1,
                true => which.push(at),
                false => {}
            }
            names.push(named);
            Ok(())
        })?;
        numbers_are_there(options, page, listed)?;
        self.asked += which.len();
        if !which.is_empty() {
            self.which.insert(page, which);
            self.names.insert(page, names);
        }
        Ok(())
    }

    /// Takes those out, and what goes with them.
    fn take(&mut self, editor: &mut DocumentEditor) -> Result<(), String> {
        let gone = annotate::remove_from(editor, &self.which).map_err(|e| e.to_string())?;
        for (page, went) in gone {
            let asked = self.which.get(&page).map_or(&[][..], Vec::as_slice);
            let names = self.names.get(&page).map_or(&[][..], Vec::as_slice);
            self.gone += went.len();
            for at in went {
                let asked = asked.binary_search(&at).is_ok();
                let how = if asked { "removed" } else { "removed with it" };
                let named = names.get(at).map_or("", String::as_str);
                self.lines.push(format!("  {how} {named}"));
            }
        }
        Ok(())
    }
}

/// `tpdf annots export <file.pdf> [--page N | --pages LIST] [--number LIST] [--subtype LIST]
/// [--since N] --out FILE`: the annotations that the flags name as an FDF file, and with
/// `--since` those of them that are not as that revision has them.
pub(crate) fn export(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "annots export";
    let own = ["--since", "--out", "--quiet", "--password"];
    takes_only(options, COMMAND, &[&PICKED[..], &own].concat())?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let ending = Path::new(out).extension().unwrap_or_default();
    if ending.eq_ignore_ascii_case("xfdf") {
        return Err(format!(
            "`--out {out}`: {COMMAND} writes FDF, and an .xfdf file is something else"
        ));
    }
    let path = only_input(options, COMMAND)?;
    if are_one(path, out) {
        return Err(format!(
            "`--out {out}` is the document itself, and would be written over"
        ));
    }
    let doc = open_input(path, options)?;
    let editor = doc.editor();
    let picked = picked(options, path, &editor)?;
    let places = picked.as_ref().map(|picked| {
        let mut places: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for one in picked {
            places.entry(one.page).or_default().push(one.at);
        }
        places
    });
    let since = options.annots.since;
    let exported = export_annotations(&editor, &AnnotationExport { places, since });
    let exported = exported.map_err(|error| match (&error, since) {
        (FormDataError::NoSuchRevision, Some(number)) => {
            revisions::refused(&RevisionError::NoSuchRevision, path, number, &doc)
        }
        _ => format!("{path}: {error}"),
    })?;
    // One that is asked for by itself is not left out. The data has one that is listed twice.
    let left = exported.left.iter();
    let mut lost = left.filter(|left| left.why != AnnotationRefusal::Listed);
    if let Some(left) = lost.next().filter(|_| are_picked(options)) {
        let page = left.page.unwrap_or_default();
        let is_it = |one: &&Picked| (one.page, one.at) == (page, left.index);
        let named = picked.iter().flatten().find(is_it);
        let named = named.map_or_else(|| place(page, left.index), |one| one.named.clone());
        return Err(format!("{path}: {named}: {}", left.why));
    }

    let count = plural(exported.data.len(), "annotation", "annotations");
    let how = match since {
        Some(number) => format!(", new or changed since revision {number}"),
        None => String::new(),
    };
    let mut lines = vec![format!("  {path}: {count} exported{how}")];
    lines.extend(left_out(exported.left.iter().map(|left| {
        let by = place(left.page.unwrap_or_default(), left.index);
        (by, &left.kind, left.why)
    })));
    let cut = exported.cut.iter().map(|(page, at)| {
        let by = place(*page, *at);
        format!("{by}: something that it leads to is not in the data")
    });
    lines.extend(lacking(&cut.collect::<Vec<_>>()));
    if let Some(number) = since {
        lines.extend(gone(options, path, &doc, number, &exported.removed)?);
    }
    let file = exported.data.to_fdf();
    std::fs::write(out, &file).map_err(|e| format!("writing {out}: {e}"))?;
    lines.push(format!("wrote {out} ({} bytes)", file.len()));
    Ok(lines)
}

/// What is said of the annotations that are gone since revision `number` of `doc`, the document at
/// `path`, which `removed` has by the pages and the places that they had: of those on the pages
/// and of the subtypes that the flags name, for the data does not say it. The numbers that
/// `--number` has are those of annotations that are there.
fn gone(
    options: &Options,
    path: &str,
    doc: &Document,
    number: u32,
    removed: &BTreeMap<u32, Vec<usize>>,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    if removed.is_empty() || options.annotations_asked.is_some() {
        return Ok(lines);
    }
    let was = doc.at_revision(number);
    let was = was.map_err(|error| revisions::refused(&error, path, number, doc))?;
    let was = was.editor();
    // A page may have another number now.
    let (before, now) = (was.page_refs(), doc.editor().page_refs());
    let of = write_pages(options, doc.page_count(), path)?;
    let of: BTreeSet<&ObjRef> = of
        .iter()
        .filter_map(|page| now.get(*page as usize))
        .collect();
    let is_there = |page: &u32| {
        before
            .get(*page as usize)
            .is_some_and(|own| of.contains(own))
    };
    for (page, places) in removed {
        if options.listed.is_some() && !is_there(page) {
            continue;
        }
        let (mut which, mut names) = (Vec::new(), Vec::new());
        each(read(&was, path, *page), |at, annotation| {
            if places.binary_search(&at).is_ok() && is_asked(options, at, annotation) {
                which.push(at);
                names.push(format!("    {}", named(*page, at, annotation)));
            }
            Ok(())
        })?;
        if !which.is_empty() {
            lines.push(format!(
                "  gone since revision {number} from page {0}, which the data cannot say: `tpdf \
                 annots remove --page {0} --number {1}` takes them out of a file that has them",
                page + 1,
                numbers(&which)
            ));
            lines.append(&mut names);
        }
    }
    Ok(lines)
}

/// `3-5,9`, the places `at` of a page's list as `--number` takes them.
fn numbers(at: &[usize]) -> String {
    let runs = at.chunk_by(|one, next| one + 1 == *next);
    let runs = runs.filter_map(|run| {
        let (first, last) = (run.first()? + 1, run.last()? + 1);
        Some(match first == last {
            true => format!("{first}"),
            false => format!("{first}-{last}"),
        })
    });
    runs.collect::<Vec<_>>().join(",")
}

/// What is said of annotations that did not go along, each by what a line calls it, its subtype
/// and why not: how many there are of each subtype that no FDF file may have, and the others.
fn left_out<'k>(
    left: impl Iterator<Item = (String, &'k AnnotationKind, AnnotationRefusal)>,
) -> Vec<String> {
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut others = Vec::new();
    for (by, kind, why) in left {
        match (why, kind) {
            (AnnotationRefusal::Subtype, kind) => *kinds.entry(subtype(kind)).or_default() += 1,
            (why, AnnotationKind::Unreadable) => others.push(format!("{by}: {why}")),
            (why, kind) => others.push(format!("{by}: {}: {why}", subtype(kind))),
        }
    }
    let left = |count| plural(count, "annotation", "annotations");
    let mut lines = Vec::new();
    if !kinds.is_empty() {
        let count = left(kinds.values().sum());
        let kinds = kinds.iter().map(|(kind, count)| format!("{count} {kind}"));
        lines.push(format!(
            "  left {count} of subtypes that an FDF file may have none of: {}",
            kinds.collect::<Vec<_>>().join(", ")
        ));
    }
    if !others.is_empty() {
        lines.push(format!("  left {}:", left(others.len())));
        lines.extend(listed(&others));
    }
    lines
}

/// What is said of annotations that went along without something they had, a line for each in
/// `lines`.
fn lacking(lines: &[String]) -> Vec<String> {
    match lines.is_empty() {
        true => Vec::new(),
        false => [vec!["  not all that they were:".to_owned()], listed(lines)].concat(),
    }
}

/// What became of the annotations of `file` that a document was given: how many it has of them,
/// and the lines on those that stay out, those that lack something and those that do something
/// there from now on.
pub(crate) fn became(imported: &[ImportedAnnotation], file: &str) -> (String, Vec<String>) {
    let (mut added, mut replaced, mut kept) = (0, 0, 0);
    let (mut left, mut lack) = (Vec::new(), Vec::new());
    for one in imported {
        let mut by = match one.index {
            Some(index) => format!("annotation {} of {file}", index + 1),
            None => format!("a window of {file}"),
        };
        by.extend(one.page.map(|page| format!(", on page {}", page + 1)));
        if one.is_unnamed {
            lack.push(format!("{by}: its name, which something else there has"));
        }
        if let Some(name) = &one.unanswered {
            lack.push(format!("{by}: what it answers is not there, {name:?}"));
        }
        if one.is_cut {
            lack.push(format!("{by}: something that it leads to is not there"));
        }
        match one.outcome {
            ImportOutcome::Added => added += 1,
            ImportOutcome::Replaced => replaced += 1,
            ImportOutcome::Refused(why) => left.push((by, &one.kind, why)),
            _ => kept += 1,
        }
    }
    let added = plural(added, "annotation", "annotations");
    let mut first = format!("{added} added");
    if replaced > 0 {
        first.push_str(&format!(", {replaced} replaced"));
    }
    if kept > 0 {
        first.push_str(&format!(", {kept} there already"));
    }
    let mut lines = left_out(left.into_iter());
    lines.extend(lacking(&lack));
    let acting = imported.iter().filter(|one| one.acts).count();
    if acting > 0 {
        let acting = plural(acting, "annotation has", "annotations have");
        lines.push(format!("  {acting} actions from {file}"));
    }
    (first, lines)
}

/// `tpdf annots import <file.pdf> <data.fdf> [--page-map LIST] [--replace] [--data-password
/// PASSWORD] --out FILE`: the annotations of an FDF file put into the document, each on its page
/// after those that this has. One that the page has already is left as it is there, or with
/// `--replace` made that of the data.
pub(crate) fn import(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "annots import";
    takes(
        options,
        COMMAND,
        &["--page-map", "--replace", "--data-password"],
    )?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let [path, file] = &options.files[..] else {
        return Err(format!(
            "{COMMAND} takes a document and a file of data, and was given {}",
            plural(options.files.len(), "file", "files")
        ));
    };
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let write = collected();
    let inputs = [(path.as_str(), doc.is_encrypted())];
    check(&editor, &write, &inputs, "putting annotations into it")?;
    let bytes = std::fs::read(file).map_err(|e| format!("reading {file}: {e}"))?;
    let password = options.forms.data_password.as_deref();
    let data = match password {
        Some(password) => read_fdf_annotations_with_password(&bytes, password),
        None => read_fdf_annotations(&bytes),
    };
    let data = data.map_err(|no| format!("{file}: {no}"))?;
    let how = AnnotationImport {
        known: match options.replace {
            true => KnownAnnotations::Replace,
            false => KnownAnnotations::Keep,
        },
        pages: mapped(options, path, doc.page_count())?,
    };
    let imported = import_annotations(&mut editor, &data, &how);
    let imported = imported.map_err(|no| format!("{path}: {no}"))?;

    let (first, said) = became(&imported, file);
    let mut lines = vec![format!("  {path}: {first}")];
    lines.extend(said);
    let values = match password {
        Some(password) => FdfFile::read_with_password(&bytes, password).map(|file| file.data),
        None => read_fdf(&bytes),
    };
    let fields = values.map_or(0, |values| values.fields.len());
    if fields > 0 {
        let fields = plural(fields, "field", "fields");
        lines.push(format!(
            "  {file} has the values of {fields} too: `tpdf forms fill` puts those in"
        ));
    }
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// Which page of the document at `path`, which has `count`, each page of the data is, both from
/// 0, as `--page-map` has it; or `None` where that is not given.
fn mapped(options: &Options, path: &str, count: u32) -> Result<Option<BTreeMap<u32, u32>>, String> {
    let Some(map) = &options.annots.page_map else {
        return Ok(None);
    };
    let has = |none: String| format!("{path} has {}, so there is no page {none}", pages(count));
    let mut found = BTreeMap::new();
    for Mapped { from, onto } in map {
        if *onto >= count {
            return Err(has((onto + 1).to_string()));
        }
        let mut of = from.of(u32::MAX);
        for (onto, page) in (*onto..count).zip(of.by_ref()) {
            if found.insert(page, onto).is_some() {
                let page = page + 1;
                return Err(format!("--page-map has page {page} of the data twice"));
            }
        }
        // A range to the last page ends where the document does.
        if let (Some(_), Some(page)) = (from.last, of.next()) {
            return Err(has(format!("for page {} of the data", page + 1)));
        }
    }
    Ok(Some(found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::tests::{looks, saved};
    use crate::forms::tests::encrypted;
    use crate::writing::encrypt;
    use crate::writing::tests::{fixture, held, objects, parse, reopen, scratch, write};
    use crate::written_support::{authored, rewritten};
    use tinker_pdf::{DocumentBuilder, EmbeddedFile, LadderLevel, WriteMode, WriteOptions};

    /// What `annots list` prints of the one file that `args` name.
    fn listed(args: &[&str]) -> Vec<String> {
        let options = parse(args);
        let path = options.files.first().expect("a file");
        list_lines(&options, path, &reopen(path, None)).expect("it lists")
    }

    /// Every object of the file at `path`, written out.
    fn spelled(path: &str) -> String {
        let doc = reopen(path, None);
        let mut out = String::new();
        for (_, object) in objects(&doc) {
            crate::write_object(doc.cos(), &object, 0, &mut out);
        }
        out
    }

    /// The error `annots remove` answers `args` with.
    fn refused(args: &[&str]) -> String {
        remove(&parse(args)).expect_err("it is refused")
    }

    /// `testdata/annotations.pdf` is what `testdata/annotations.py` says it is: it opens
    /// on trust, holds to the strict validator, and says of its annotations and of its
    /// files what the tests over it take it to.
    #[test]
    fn the_committed_fixture_is_the_document_these_tests_assume() {
        let path = fixture("annotations.pdf");
        let bytes = std::fs::read(&path).expect("the fixture");
        authored("the annotation fixture", &bytes);
        let doc = reopen(&path, None);
        assert_eq!(doc.cos().ladder_level(), LadderLevel::Trust);
        assert!(doc.warnings().is_empty(), "{:?}", doc.warnings());
        let files = doc.attachments();
        let named: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(named, ["readings", "remarks"]);
    }

    /// Every annotation of the fixtures is on a line, said as the facade says it.
    #[test]
    fn list_prints_the_facades_annotations() {
        let path = fixture("annotations.pdf");
        assert_eq!(
            listed(&[&path]),
            [
                format!("{path}: 12 annotations").as_str(),
                "  annotation 1 on page 1: Link (9 0 R) at 20,158,170,176 [print], to page 2",
                "  annotation 2 on page 1: Highlight (10 0 R) at 20,132,180,148 [print], \
                 by \"Ada\": \"Which day was this?\"",
                "  annotation 3 on page 1: Text (12 0 R) at 250,160,270,180 \
                 [print, no-zoom, no-rotate], window 14 0 R, by \"Ada\", about \"Readings\": \
                 \"Check these against the table.\"",
                "  annotation 4 on page 1: Popup (14 0 R) at 180,95,290,155 \
                 [print, no-zoom, no-rotate], window of 12 0 R",
                "  annotation 5 on page 1: Text (15 0 R) at 250,160,270,180 \
                 [hidden, print, no-zoom, no-rotate], answers 12 0 R, by \"Ben\": \
                 \"They agree.\"",
                "  annotation 6 on page 1: Stamp (16 0 R) at 20,20,100,50 [print], by \"Ada\"",
                "  annotation 7 on page 1: Square (18 0 R) at 120,20,160,50",
                "  annotation 8 on page 1: Circle (20 0 R) at 180,20,220,50 [print, no-view]",
                "  annotation 9 on page 1: FileAttachment (22 0 R) at 250,25,264,45 \
                 [print, no-zoom, no-rotate], by \"Ben\", file \"bank.txt\": \
                 \"Where it was read.\"",
                "  annotation 10 on page 1: Underline (held in the page) at 20,106,120,122 \
                 [print], by \"Ben\"",
                "  annotation 1 on page 2: Line (24 0 R) at 35,84,205,100 [print], \
                 by \"Ada\": \"It rose all day.\"",
                "  annotation 2 on page 2: Link (25 0 R) at 20,158,130,176 [print], \
                 to \"https://example.org/levels\"",
            ]
        );

        let path = fixture("form-fields.pdf");
        assert_eq!(
            listed(&[&path])[..3],
            [
                format!("{path}: 5 annotations").as_str(),
                "  annotation 1 on page 1: Widget (6 0 R) at 20,140,280,160 [print], \
                 of field 5 0 R",
                "  annotation 2 on page 1: Widget (8 0 R) at 20,105,40,125 [print], \
                 field \"agree\"",
            ]
        );
        for name in ["annotations.pdf", "form-fields.pdf", "simple-text.pdf"] {
            let path = fixture(name);
            let doc = reopen(&path, None);
            let pages = (0..doc.page_count()).filter_map(|index| doc.page(index));
            let count: usize = pages.map(|page| page.annotations().len()).sum();
            assert_eq!(listed(&[&path]).len(), count + 1, "{name}");
        }
        let path = fixture("simple-text.pdf");
        assert_eq!(listed(&[&path]), [format!("{path}: no annotations")]);
    }

    /// A line says what its annotation has, whatever it is: each of its flags, what it is
    /// grouped with, and what a link does.
    #[test]
    fn a_line_says_what_an_annotation_has() {
        let link = |does: &str| format!("<< /Subtype /Link /Rect [0 0 9 9] {does} >>");
        let cases = [
            (
                "<< /Subtype /Square /Rect [9 9 0 0.5] /F 1023 >>".to_string(),
                "Square (held in the page) at 0,0.5,9,9 [invisible, hidden, print, no-zoom, \
                 no-rotate, no-view, read-only, locked, toggle-no-view, locked-contents]",
            ),
            (
                "<< /Subtype /Caret /Rect [0 0 9 9] /IRT 4 0 R /RT /Group >>".to_string(),
                "Caret (held in the page) at 0,0,9,9, grouped with 4 0 R",
            ),
            (
                link("/Dest (chapter \\(1\\))"),
                "Link (held in the page) at 0,0,9,9, to \"chapter (1)\"",
            ),
            (
                link("/A << /S /GoTo /D [9 0 R /Fit] >>"),
                "Link (held in the page) at 0,0,9,9, to no page of the document",
            ),
            (
                link("/A << /S /GoToR /F (other.pdf) /D [0 /Fit] >>"),
                "Link (held in the page) at 0,0,9,9, to the document \"other.pdf\"",
            ),
            (
                link("/A << /S /Launch /F (set up.exe) >>"),
                "Link (held in the page) at 0,0,9,9, opens \"set up.exe\"",
            ),
            (
                link("/A << /S /Named /N /NextPage >>"),
                "Link (held in the page) at 0,0,9,9, does \"NextPage\"",
            ),
            (
                link("/A << /S /JavaScript /JS (1) >>"),
                "Link (held in the page) at 0,0,9,9, has a JavaScript action",
            ),
            (link(""), "Link (held in the page) at 0,0,9,9"),
            (
                "<< /Subtype /Odd#0A /Rect [0 0 9 9] >>".to_string(),
                "Odd\\n (held in the page) at 0,0,9,9",
            ),
            (
                "<< /Rect [0 0 9 9] >>".to_string(),
                "of no subtype (held in the page) at 0,0,9,9",
            ),
            ("99 0 R".to_string(), "no dictionary (99 0 R)"),
            (
                "4 0 R".to_string(),
                "Highlight (4 0 R) at 0,0,9,9, by \"A \\\"B\\\"\"",
            ),
            (
                "<< /Subtype /Redact /Rect [0 0 9 9] /T (A) /OverlayText (\\(b\\)\\(6\\)) \
                 /DA (/Helv 0 Tf) >>"
                    .to_string(),
                "Redact (held in the page) at 0,0,9,9, by \"A\", to say \"(b)(6)\"",
            ),
        ];
        let list: Vec<&str> = cases.iter().map(|(entry, _)| entry.as_str()).collect();
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> \
                 /Annots [{}] >>",
                list.join(" ")
            ),
            "<< /Subtype /Highlight /Rect [0 0 9 9] /T (A \"B\") >>".to_string(),
        ];
        let bodies: Vec<Vec<u8>> = bodies.into_iter().map(String::into_bytes).collect();
        let dir = scratch("annots-lines");
        let path = write(&dir, "every.pdf", &crate::tests::file_of(&bodies));
        let lines = listed(&[&path]);
        assert_eq!(lines[0], format!("{path}: 14 annotations"));
        for (at, (line, (entry, says))) in lines[1..].iter().zip(&cases).enumerate() {
            let number = at + 1;
            assert_eq!(
                *line,
                format!("  annotation {number} on page 1: {says}"),
                "{entry}"
            );
        }
    }

    /// The flags narrow the list, and past the end of a document there is nothing.
    #[test]
    fn list_lists_what_the_flags_ask_for() {
        let path = fixture("annotations.pdf");
        for (flags, asked) in [
            (&["--page", "2"][..], &["1 on page 2", "2 on page 2"][..]),
            (&["--pages", "2-9", "--subtype", "Line"], &["1 on page 2"]),
            (
                &["--page", "1", "--number", "9-20,2"],
                &["2 on page 1", "9 on page 1", "10 on page 1"],
            ),
            (
                &["--subtype", "Link, Popup"],
                &["1 on page 1", "4 on page 1", "2 on page 2"],
            ),
            (&["--subtype", "link"], &[]),
        ] {
            let mut args = vec![path.as_str()];
            args.extend(flags);
            let lines = listed(&args);
            let numbers = lines.iter().skip(1).map(|line| {
                let line = line.strip_prefix("  annotation ").expect(line);
                line.split_once(':').expect(line).0
            });
            assert_eq!(numbers.collect::<Vec<_>>(), asked, "{flags:?}");
        }
    }

    /// Each selection's output is the facade's own for the annotations it names, byte for
    /// byte, and a valid file.
    #[test]
    fn remove_writes_what_the_facade_does() {
        let dir = scratch("annots-remove");
        let source = fixture("annotations.pdf");
        let (every, both) = (&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9][..], &[0, 1][..]);
        for (at, (flags, taken, said)) in [
            (
                &["--page", "1", "--number", "3"][..],
                &[(0, &[2][..])][..],
                "1 annotation removed, and 2 that went with them",
            ),
            (
                &["--page", "1", "--number", "5,9-10"],
                &[(0, &[4, 8, 9])],
                "3 annotations removed",
            ),
            (
                &["--subtype", "Link,Ink"],
                &[(0, &[0]), (1, &[1])],
                "2 annotations removed",
            ),
            (&["--pages", "2"], &[(1, both)], "2 annotations removed"),
            (
                &["--all"],
                &[(0, every), (1, both)],
                "12 annotations removed",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let out = format!("{dir}/{at}.pdf");
            let mut args = vec![source.as_str(), "--out", &out];
            args.extend(flags);
            let lines = remove(&parse(&args)).expect("they are removed");
            assert_eq!(lines[0], format!("  {source}: {said}"), "{lines:?}");

            let mut editor = reopen(&source, None).editor();
            let taken = taken.iter().map(|(page, which)| (*page, which.to_vec()));
            annotate::remove_from(&mut editor, &taken.collect()).expect("they are there");
            assert!(
                std::fs::read(&out).expect("the output") == saved(&mut editor),
                "{flags:?}"
            );
            held("the file without them", (&source, None), &out, None);
        }
    }

    /// What went is named, and is nowhere in the file: not a reply, nor a look, nor a file
    /// that was attached.
    #[test]
    fn what_is_removed_is_not_in_the_file() {
        let dir = scratch("annots-gone");
        let source = fixture("annotations.pdf");
        let out = format!("{dir}/out.pdf");
        let args = [&source, "--page", "1", "--number", "3,9", "--out", &out];
        let lines = remove(&parse(&args)).expect("they are removed");
        assert_eq!(
            lines[1..5],
            [
                "  removed annotation 3 on page 1: Text (12 0 R)",
                "  removed with it annotation 4 on page 1: Popup (14 0 R)",
                "  removed with it annotation 5 on page 1: Text (15 0 R)",
                "  removed annotation 9 on page 1: FileAttachment (22 0 R)",
            ]
        );
        assert_eq!(lines[5].split(' ').next(), Some("wrote"), "{lines:?}");
        let (before, after) = (spelled(&source), spelled(&out));
        for (gone, kept) in [("They agree.", "Which day"), ("bank.txt", "remarks.txt")] {
            assert!(before.contains(gone) && !after.contains(gone), "{gone}");
            assert!(after.contains(kept), "{kept}");
        }
        let forms = |objects: &str| objects.matches("/Subtype /Form").count();
        assert_eq!((forms(&before), forms(&after)), (6, 4));
    }

    /// Nothing is taken out on a guess, and nothing is written then.
    #[test]
    fn remove_refuses_what_it_cannot_tell() {
        let dir = scratch("annots-refused");
        let out = format!("{dir}/out.pdf");
        let (marked, form) = (fixture("annotations.pdf"), fixture("form-fields.pdf"));
        for (path, flags, why) in [
            (
                &marked,
                &[][..],
                "annots remove needs which to take out: --page or --pages, --number, \
                 --subtype, or --all for every one"
                    .to_string(),
            ),
            (
                &marked,
                &["--all", "--subtype", "Text"],
                "--all is every annotation: give it without --number or --subtype".to_string(),
            ),
            (
                &marked,
                &["--number", "3"],
                format!(
                    "{marked} has 2 pages, and --number counts those of one: say which \
                     with --page"
                ),
            ),
            (
                &marked,
                &["--page", "1", "--number", "2,8-11"],
                format!("{marked}: page 1 has 10 annotations, so there is no annotation 11"),
            ),
            (
                &marked,
                &["--page", "3"],
                format!("{marked} has 2 pages, so there is no page 3"),
            ),
            (
                &marked,
                &["--subtype", "Text,highlight"],
                format!("{marked} has no highlight annotation, and ISO 32000 defines none"),
            ),
            (
                &marked,
                &["--all", "--pages", "1", "--object", "9"],
                "annots remove takes no --object".to_string(),
            ),
            (
                &form,
                &["--number", "2"],
                format!(
                    "{form}: annotation 2 on page 1: Widget (8 0 R) is its form field's, and \
                     goes with that"
                ),
            ),
            (
                &form,
                &["--subtype", "Widget"],
                format!(
                    "{form}: annotation 1 on page 1: Widget (6 0 R) is its form field's, and \
                     goes with that"
                ),
            ),
        ] {
            let mut args = vec![path.as_str(), "--out", &out];
            args.extend(flags);
            assert_eq!(refused(&args), why, "{flags:?}");
        }
        assert_eq!(
            refused(&[&marked, "--all"]),
            "annots remove needs --out FILE"
        );
        assert!(!Path::new(&out).exists(), "nothing is written");

        for (flags, why) in [
            (["--number", "0"], "annotations are numbered from 1"),
            (
                ["--number", "1,x"],
                "`--number 1,x`: `x` is not an annotation or a range",
            ),
            (["--subtype", "Text,"], "`--subtype Text,` names no subtype"),
        ] {
            let args: Vec<String> = flags.iter().map(|flag| (*flag).to_string()).collect();
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    /// A form keeps its widgets when a page is rid of its annotations, and it is said.
    #[test]
    fn the_widgets_of_a_form_are_left() {
        let dir = scratch("annots-form");
        let (form, out) = (fixture("form-fields.pdf"), format!("{dir}/out.pdf"));
        let lines = remove(&parse(&[&form, "--all", "--out", &out])).expect("it is written");
        assert_eq!(
            lines[..2],
            [
                format!("  {form}: 0 annotations removed"),
                "  left 5 widgets, each its form field's".to_string(),
            ]
        );
        held("the form", (&form, None), &out, None);
        assert_eq!(listed(&[&out]).len(), 6, "the form's widgets are there");
    }

    /// A page with more annotations than the library reads at a time is listed whole, and
    /// rid of any of them.
    #[test]
    fn a_page_of_thousands_is_listed_and_rid_of_them() {
        let one = "<</Type/Annot/Subtype/Square/Rect[0 0 9 9]>>";
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> \
                 /Annots [{}] >>",
                one.repeat(4100)
            ),
        ];
        let bodies: Vec<Vec<u8>> = bodies.into_iter().map(String::into_bytes).collect();
        let dir = scratch("annots-thousands");
        let many = write(&dir, "many.pdf", &crate::tests::file_of(&bodies));
        let out = format!("{dir}/out.pdf");

        let lines = listed(&[&many]);
        assert_eq!(lines[0], format!("{many}: 4100 annotations"));
        assert_eq!(
            lines[4100],
            "  annotation 4100 on page 1: Square (held in the page) at 0,0,9,9"
        );
        assert_eq!(
            refused(&[&many, "--number", "4099,4101", "--out", &out]),
            format!("{many}: page 1 has 4100 annotations, so there is no annotation 4101")
        );
        for (flags, taken) in [
            (&["--all"][..], 4100),
            (&["--subtype", "Square"], 4100),
            (&["--number", "2,4000-4100"], 102),
        ] {
            let mut args = vec![many.as_str(), "--out", &out];
            args.extend(flags);
            let lines = remove(&parse(&args)).expect("they are removed");
            assert_eq!(lines[0], format!("  {many}: {taken} annotations removed"));
            held("the page without them", (&many, None), &out, None);
            assert_eq!(listed(&[&out]).len(), 4101 - taken, "{flags:?}");
        }
    }

    /// What a command says before the line about the file that it wrote.
    fn before(lines: Vec<String>) -> Vec<String> {
        let mut lines = lines.into_iter();
        lines
            .by_ref()
            .take_while(|line| !line.starts_with("wrote "))
            .collect()
    }

    /// What each annotation of `path` is but for the links, page by page: all that the facade
    /// says of it, another of its page being said by its place among them and any other object by
    /// what is in it.
    fn told(path: &str) -> Vec<Vec<String>> {
        let doc = reopen(path, None);
        let pages = (0..doc.page_count()).map(|page| {
            let mut list = doc.page(page).expect("a page").annotations();
            list.retain(|one| one.kind != AnnotationKind::Link);
            let own: Vec<Option<ObjRef>> = list.iter().map(|one| one.reference).collect();
            let said = |of: ObjRef| match own.iter().position(|own| *own == Some(of)) {
                Some(at) => format!("the annotation {at}"),
                None => format!("{:?}", doc.cos().stream_decoded(of).ok()),
            };
            let told = list.into_iter().map(|mut one| {
                one.reference = None;
                let text = format!("{one:?}");
                let mut parts = text.split("ObjRef { num: ");
                let mut told = parts.next().unwrap_or_default().to_owned();
                for part in parts {
                    let (num, rest) = part.split_once(", gen: 0 }").expect("a reference");
                    told.push_str(&said(ObjRef::new(num.parse().expect("a number"), 0)));
                    told.push_str(rest);
                }
                told
            });
            told.collect()
        });
        pages.collect()
    }

    /// A document of `count` pages, each of which says its number.
    fn plain(count: usize) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for number in 1..=count {
            builder.add_page(300.0, 400.0, |page| {
                page.text(b"F0", 12.0, 20.0, 370.0, &format!("Page {number}"));
            });
        }
        let bytes = builder.finish();
        authored("pages that say their numbers", &bytes);
        bytes
    }

    /// Puts on the first two pages of `editor` one annotation of each kind that can be made and
    /// that an FDF file may have, but for a sound, which has to be one of the document's. Returns
    /// how many there are.
    fn mark_up(editor: &mut DocumentEditor) -> usize {
        let quad = |y: f64| [[20.0, y + 12.0, 90.0, y + 12.0, 20.0, y, 90.0, y]];
        let words = "/Helv 10 Tf 0 0 1 rg";
        let file = EmbeddedFile {
            filename: "a.txt".into(),
            data: b"what is attached".to_vec(),
            ..EmbeddedFile::default()
        };
        let file = annotate::embed(editor, &file).expect("it is embedded");

        let mut count = 0;
        let mut put = |page: u32, one: Annotation| {
            count += 1;
            annotate::add(editor, page, &one).expect("it is put there")
        };
        let mut note = Annotation::text((20.0, 330.0, 40.0, 350.0), "Is this so?");
        note.title = Some("Ada".into());
        note.colour = Some(vec![1.0, 0.8, 0.0]);
        let note = put(0, note);
        put(
            0,
            Annotation::popup_window(note, (200.0, 300.0, 290.0, 360.0)),
        );
        let answer = put(0, Annotation::reply(note, "It is."));
        put(0, Annotation::reply(answer, "Then so be it."));
        put(0, Annotation::highlight(&quad(300.0)));
        put(0, Annotation::underline(&quad(280.0)));
        put(0, Annotation::squiggly(&quad(260.0)));
        put(0, Annotation::strike_out(&quad(240.0)));
        put(0, Annotation::redact(&quad(220.0)));
        put(0, Annotation::redact_rect((100.0, 220.0, 190.0, 232.0)));
        put(0, Annotation::caret((100.0, 300.0, 110.0, 312.0)));
        put(0, Annotation::stamp((20.0, 20.0, 120.0, 60.0), "Approved"));
        put(
            0,
            Annotation::file_attachment((130.0, 20.0, 144.0, 40.0), file),
        );
        put(1, Annotation::line((20.0, 300.0), (120.0, 330.0)));
        put(1, Annotation::square((20.0, 240.0, 80.0, 280.0)));
        put(1, Annotation::circle((90.0, 240.0, 150.0, 280.0)));
        let corners = |x: f64| [(x, 180.0), (x + 60.0, 180.0), (x + 30.0, 220.0)];
        put(1, Annotation::polygon(&corners(20.0)));
        put(1, Annotation::polyline(&corners(100.0)));
        put(1, Annotation::ink(&[corners(180.0).to_vec()]));
        put(
            1,
            Annotation::free_text((20.0, 120.0, 120.0, 150.0), "In a box", words),
        );
        put(
            1,
            Annotation::typewriter((130.0, 120.0, 230.0, 150.0), "Typed", words),
        );
        let line = [(20.0, 60.0), (40.0, 90.0)];
        put(
            1,
            Annotation::callout((40.0, 80.0, 140.0, 110.0), "There", words, &line),
        );
        count
    }

    /// The kinds of the fixture's annotations but for its links.
    const OTHERS: &str = "Highlight,Text,Popup,Stamp,Square,Circle,FileAttachment,Underline,Line";

    /// **What one copy of a document is marked up with another is given**, through a file of it:
    /// an annotation of each kind that can be made, and those of the fixture but for its links.
    /// Each command writes what the facade does, byte for byte, and in the end the two say the
    /// same of their annotations and look the same.
    #[test]
    fn one_copy_is_given_what_another_is_marked_up_with() {
        let dir = scratch("annots-exchange");
        let clean = write(&dir, "clean.pdf", &plain(2));
        let mut editor = reopen(&clean, None).editor();
        let count = mark_up(&mut editor);
        let marked = saved(&mut editor);
        rewritten("the document, marked up", plain(2), &marked[..]);
        let marked = write(&dir, "marked.pdf", &marked);
        let (source, bare) = (fixture("annotations.pdf"), format!("{dir}/bare.pdf"));
        remove(&parse(&[&source, "--subtype", OTHERS, "--out", &bare])).expect("they go");

        let (data, out) = (format!("{dir}/data.fdf"), format!("{dir}/out.pdf"));
        let links = "  left 2 annotations of subtypes that an FDF file may have none of: 2 Link";
        for (from, to, count, left) in [
            (&marked, &clean, count, &[][..]),
            (&source, &bare, 10, &[links]),
        ] {
            let lines = export(&parse(&[from, "--out", &data])).expect("they are exported");
            let file = std::fs::read(&data).expect("the data");
            let exported =
                export_annotations(&reopen(from, None).editor(), &AnnotationExport::default());
            let exported = exported.expect("they are exported").data;
            assert!(file == exported.to_fdf(), "{from}");
            let wrote = format!("wrote {data} ({} bytes)", file.len());
            assert_eq!(lines.last(), Some(&wrote));
            let lines = before(lines);
            assert_eq!(lines[0], format!("  {from}: {count} annotations exported"));
            assert_eq!(lines[1..], *left);

            let lines = import(&parse(&[to, &data, "--out", &out])).expect("they are imported");
            let mut editor = reopen(to, None).editor();
            import_annotations(&mut editor, &exported, &AnnotationImport::default())
                .expect("they are imported");
            assert!(std::fs::read(&out).expect("the output") == saved(&mut editor));
            assert_eq!(
                before(lines),
                [format!("  {to}: {count} annotations added")]
            );
            held("the copy, marked up as the other", (to, None), &out, None);
            assert_eq!(told(&out), told(from));
            let [it, other, before] = [&out, from, to].map(|path| looks(&reopen(path, None)));
            assert!(it == other && it != before, "{from}");

            // It has them now, and they are not put there a second time.
            let again = format!("{dir}/again.pdf");
            for (flags, said) in [(&[][..], "there already"), (&["--replace"], "replaced")] {
                let args = [&[&out, &data, "--out", &again][..], flags].concat();
                let lines = import(&parse(&args)).expect("they are imported");
                assert_eq!(
                    lines[0],
                    format!("  {out}: 0 annotations added, {count} {said}")
                );
                held("the copy, given them again", (&out, None), &again, None);
                assert_eq!(told(&again), told(from), "{flags:?}");
            }
        }
    }

    /// **What became of the annotations since a revision** is what `--since` has, and what the
    /// data cannot say is printed. An older copy that is rid of what is gone, and with `--replace`
    /// given the rest, has the annotations as they are.
    #[test]
    fn an_older_copy_is_brought_up_to_date() {
        let dir = scratch("annots-since");
        let older = fixture("annotations.pdf");
        let mut editor = reopen(&older, None).editor();
        let note = Annotation::text((20.0, 20.0, 40.0, 40.0), "And then?");
        annotate::add(&mut editor, 1, &note).expect("it is put there");
        let square = annotate::reference_of(&mut editor, 0, 6).expect("the square");
        let mut changed = annotate::read(&editor, square).expect("it is read");
        changed.contents = Some("In here.".into());
        annotate::update(&mut editor, square, &changed).expect("it is changed");
        let gone = BTreeMap::from([(0, vec![2, 8, 9]), (1, vec![0])]);
        annotate::remove_from(&mut editor, &gone).expect("they go");
        let update = WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        };
        let newer = write(&dir, "newer.pdf", &editor.save(&update));
        held("the newer copy", (&older, None), &newer, None);

        let data = format!("{dir}/data.fdf");
        let lines = export(&parse(&[&newer, "--since", "1", "--out", &data]));
        let lines = lines.expect("they are exported");
        let gone = |page: u32, which: &str| {
            format!(
                "  gone since revision 1 from page {page}, which the data cannot say: `tpdf annots \
                 remove --page {page} --number {which}` takes them out of a file that has them"
            )
        };
        assert_eq!(
            before(lines),
            [
                format!("  {newer}: 2 annotations exported, new or changed since revision 1"),
                gone(1, "3,5,9-10"),
                "    annotation 3 on page 1: Text (12 0 R)".into(),
                "    annotation 5 on page 1: Text (15 0 R)".into(),
                "    annotation 9 on page 1: FileAttachment (22 0 R)".into(),
                "    annotation 10 on page 1: Underline (held in the page)".into(),
                gone(2, "1"),
                "    annotation 1 on page 2: Line (24 0 R)".into(),
            ]
        );

        let steps = ["one", "two", "out"].map(|name| format!("{dir}/{name}.pdf"));
        let [one, two, out] = &steps;
        for (from, page, which, to) in [(&older, "1", "3,5,9-10", one), (one, "2", "1", two)] {
            let args = [from, "--page", page, "--number", which, "--out", to];
            remove(&parse(&args)).expect("they go");
        }
        let lines = import(&parse(&[two, &data, "--replace", "--out", out]));
        let lines = lines.expect("they are imported");
        assert_eq!(lines[0], format!("  {two}: 1 annotation added, 1 replaced"));
        held(
            "the older copy, brought up to date",
            (&older, None),
            out,
            None,
        );
        assert_eq!(told(out), told(&newer));

        // Of those that are asked for, and of nothing since the last revision.
        for (flags, count, gone) in [
            (
                &["--subtype", "Text"][..],
                1,
                &["3 on page 1", "5 on page 1"][..],
            ),
            (&["--page", "2"], 1, &["1 on page 2"]),
            (&["--page", "1", "--number", "1-4"], 1, &[]),
            (&["--since", "2"], 0, &[]),
        ] {
            assert_eq!(
                since_the_first(&newer, flags, &data),
                (count, gone.join(" ")),
                "{flags:?}"
            );
        }

        // A page that was put elsewhere is asked for where it is now, and one that is gone took
        // its annotations with it.
        for (edit, flags, count, gone) in [
            (
                (|editor| editor.move_page(1, 0)) as fn(&mut DocumentEditor) -> bool,
                &["--page", "1"][..],
                1,
                "1 on page 2",
            ),
            (
                |editor| editor.delete_page(1),
                &["--subtype", "Line"],
                0,
                "1 on page 2",
            ),
            (
                |editor| editor.delete_page(0),
                &["--page", "1"],
                1,
                "1 on page 2",
            ),
        ] {
            let mut editor = reopen(&newer, None).editor();
            assert!(edit(&mut editor));
            let moved = write(&dir, "moved.pdf", &editor.save(&update));
            held("the copy without a page", (&newer, None), &moved, None);
            assert_eq!(
                since_the_first(&moved, flags, &data),
                (count, gone.into()),
                "{flags:?}"
            );
        }
    }

    /// How many annotations of the document at `path` the flags export since its first revision,
    /// and where those were that are said to be gone.
    fn since_the_first(path: &str, flags: &[&str], data: &str) -> (usize, String) {
        let args = [&[path, "--since", "1", "--out", data][..], flags].concat();
        let lines = export(&parse(&args)).expect("they are exported");
        let read = read_fdf_annotations(&std::fs::read(data).expect("the data"));
        let gone = lines
            .iter()
            .filter_map(|line| line.strip_prefix("    annotation "));
        let gone = gone
            .filter_map(|line| line.split_once(':'))
            .map(|(place, _)| place);
        let gone: Vec<&str> = gone.collect();
        (read.expect("it is read").len(), gone.join(" "))
    }

    /// **The pages of the data are those of the document that `--page-map` says they are**, and
    /// what is on any other is left out.
    #[test]
    fn the_pages_of_the_data_are_mapped() {
        let dir = scratch("annots-pages");
        let mut editor = Document::open(plain(9)).expect("it opens").editor();
        for page in 0..9 {
            let note = Annotation::text((20.0, 20.0, 40.0, 40.0), &format!("{}", page + 1));
            annotate::add(&mut editor, page, &note).expect("it is put there");
        }
        let marked = write(&dir, "marked.pdf", &saved(&mut editor));
        let (data, out) = (format!("{dir}/data.fdf"), format!("{dir}/out.pdf"));
        export(&parse(&[&marked, "--out", &data])).expect("they are exported");
        let other = write(&dir, "other.pdf", &plain(6));
        for (map, put) in [
            ("3:1", ["3", "", "", "", "", ""]),
            ("3:1,5-7:2,9-last:5", ["3", "5", "6", "7", "9", ""]),
            ("1-last:4", ["", "", "", "1", "2", "3"]),
            ("odd 1-5 : 2", ["", "1", "3", "5", "", ""]),
            ("even:1, 1:5", ["2", "4", "6", "8", "1", ""]),
            ("9:6,2:6", ["", "", "", "", "", "29"]),
            ("", ["1", "2", "3", "4", "5", "6"]),
        ] {
            let mut args = vec![other.as_str(), &data, "--out", &out];
            if !map.is_empty() {
                args.extend(["--page-map", map]);
            }
            let lines = import(&parse(&args)).expect("they are imported");
            held("the pages, marked up", (&other, None), &out, None);
            let doc = reopen(&out, None);
            let says = (0..6).map(|page| {
                let list = doc.page(page).expect("a page").annotations();
                let says = list.into_iter().filter_map(|one| one.contents);
                says.collect::<String>()
            });
            assert_eq!(says.collect::<Vec<_>>(), put, "{map}");
            let count: usize = put.iter().map(|says| says.len()).sum();
            let added = plural(count, "annotation", "annotations");
            assert_eq!(lines[0], format!("  {other}: {added} added"), "{map}");
            let left = plural(9 - count, "annotation", "annotations");
            assert_eq!(lines[1], format!("  left {left}:"), "{map}");
            let why = match map {
                "" => "the document has no such page",
                _ => "the page it is on goes nowhere",
            };
            let lines = before(lines);
            let left = &lines[2..];
            assert_eq!(left.len(), 9 - count, "{map}");
            assert!(left.iter().all(|line| line.ends_with(why)), "{lines:#?}");
            if map.is_empty() {
                assert_eq!(
                    left[0],
                    format!("    annotation 7 of {data}, on page 7: Text: {why}")
                );
            }
        }
    }

    /// A page of `list`, whose other objects are `more`, from the fourth on.
    fn page_of(list: &str, more: &[&str]) -> Vec<u8> {
        let mut bodies = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> \
                 /Annots [{list}] >>"
            ),
        ];
        bodies.extend(more.iter().map(|body| (*body).to_owned()));
        let bodies: Vec<Vec<u8>> = bodies.into_iter().map(String::into_bytes).collect();
        crate::tests::file_of(&bodies)
    }

    /// What does not go along is told, and so is what an annotation goes without: those of a
    /// subtype that no FDF file may have by how many there are, and any other by itself, but no
    /// more of them than a person reads.
    #[test]
    fn what_does_not_go_along_is_told() {
        let dir = scratch("annots-left");
        let (data, out) = (format!("{dir}/data.fdf"), format!("{dir}/out.pdf"));
        let form = fixture("form-fields.pdf");
        let lines = export(&parse(&[&form, "--out", &data])).expect("it is written");
        assert_eq!(
            lines[..2],
            [
                format!("  {form}: 0 annotations exported"),
                "  left 5 annotations of subtypes that an FDF file may have none of: 5 Widget"
                    .into(),
            ]
        );

        let link = "<< /Subtype /Link /Rect [0 0 9 9] >>";
        let list = format!(
            "{link} 4 0 R 4 0 R 99 0 R << /Subtype /Popup /Rect [0 0 9 9] >> \
             << /Rect [0 0 9 9] >> {link} << /Subtype /Square /Rect [0 0 9 9] \
             /AA << /E << /S /Hide /T 5 0 R >> >> >> 5 0 R"
        );
        let more = [
            "<< /Subtype /Highlight /Rect [0 0 9 9] >>",
            "<< /Subtype /Link /Rect [0 0 9 9] >>",
        ];
        let path = write(&dir, "every.pdf", &page_of(&list, &more));
        let lines = export(&parse(&[&path, "--out", &data])).expect("it is written");
        assert_eq!(
            before(lines),
            [
                format!("  {path}: 2 annotations exported").as_str(),
                "  left 4 annotations of subtypes that an FDF file may have none of: 3 Link, \
                 1 of no subtype",
                "  left 3 annotations:",
                "    annotation 3 on page 1: Highlight: it is listed before",
                "    annotation 4 on page 1: it is no dictionary",
                "    annotation 5 on page 1: Popup: it is a window of no annotation that goes \
                 along",
                "  not all that they were:",
                "    annotation 8 on page 1: something that it leads to is not in the data",
            ]
        );

        let named = "<< /Subtype /Link /Rect [0 0 9 9] /NM (a) >>";
        let to = write(&dir, "to.pdf", &page_of("4 0 R", &[named]));
        let list = [
            "<< /Subtype /Text /Page 0 /Rect [0 0 9 9] /NM (a) >>",
            "<< /Subtype /Text /Page 0 /Rect [0 0 9 9] /IRT (b) >>",
            "<< /Subtype /Stamp /Page 0 /Rect [0 0 9 9] /A << /S /GoTo /D [7 /Fit] >> >>",
            "<< /Subtype /Screen /Page 0 /Rect [0 0 9 9] >>",
            "<< /Subtype /Ink /Rect [0 0 9 9] >>",
        ];
        let beyond = "<< /Subtype /Caret /Page 1 /Rect [0 0 9 9] >>".repeat(22);
        let fdf = format!(
            "%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [<< /T (name) /V (Ada) >>] \
             /Annots [{}{beyond}] >> >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n",
            list.concat()
        );
        let data = write(&dir, "theirs.fdf", fdf.as_bytes());
        let lines = import(&parse(&[&to, &data, "--out", &out])).expect("they are imported");
        held("the page, marked up", (&to, None), &out, None);
        let mut said = vec![
            format!("  {to}: 3 annotations added"),
            "  left 1 annotation of subtypes that an FDF file may have none of: 1 Screen".into(),
            "  left 23 annotations:".into(),
            format!("    annotation 5 of {data}: Ink: the file does not say which page it is on"),
        ];
        said.extend((6..=24).map(|number| {
            format!(
                "    annotation {number} of {data}, on page 2: Caret: the document has no such page"
            )
        }));
        said.extend([
            "    ... and 3 more".into(),
            "  not all that they were:".into(),
            format!(
                "    annotation 1 of {data}, on page 1: its name, which something else there has"
            ),
            format!("    annotation 2 of {data}, on page 1: what it answers is not there, \"b\""),
            format!(
                "    annotation 3 of {data}, on page 1: something that it leads to is not there"
            ),
            format!("  1 annotation has actions from {data}"),
            format!("  {data} has the values of 1 field too: `tpdf forms fill` puts those in"),
        ]);
        assert_eq!(before(lines), said);
    }

    /// An encrypted document's annotations are exported once its password opens it, in the clear,
    /// and none are put into it by a file that is not encrypted.
    #[test]
    fn the_annotations_of_an_encrypted_document_are_exported() {
        let dir = scratch("annots-locked");
        let source = fixture("annotations.pdf");
        let (locked, entropy) = (
            format!("{dir}/locked.pdf"),
            write(&dir, "entropy", &[7; 48]),
        );
        let args = [
            &source,
            "--user-password",
            "open",
            "--entropy",
            &entropy,
            "--out",
            &locked,
        ];
        encrypt(&parse(&args)).expect("it is encrypted");
        let (data, bare, out) = (
            format!("{dir}/data.fdf"),
            format!("{dir}/bare.pdf"),
            format!("{dir}/out.pdf"),
        );
        let args = [&locked, "--password", "open", "--out", &data];
        export(&parse(&args)).expect("they are exported");
        remove(&parse(&[&source, "--subtype", OTHERS, "--out", &bare])).expect("they go");
        import(&parse(&[&bare, &data, "--out", &out])).expect("they are imported");
        assert_eq!(told(&out), told(&source));

        let refused = import(&parse(&[
            &locked,
            &data,
            "--password",
            "open",
            "--out",
            &out,
        ]));
        let why = refused.expect_err("it is refused");
        let decrypted = format!("{locked} is encrypted, and a rewrite would write it decrypted");
        assert!(why.starts_with(&decrypted), "{why}");
    }

    /// The annotations of a file that is encrypted are put in with its password, which is not the
    /// document's.
    #[test]
    fn the_annotations_of_an_encrypted_file_are_put_in_with_its_password() {
        let dir = scratch("annots-encrypted-data");
        let clean = write(&dir, "clean.pdf", &plain(1));
        let (data, out) = (encrypted(), format!("{dir}/out.pdf"));
        let args = [&clean[..], &data, "--out", &out];
        for (password, why) in [
            (
                &[][..],
                format!("{data}: the FDF is encrypted and needs its password"),
            ),
            (
                &["--data-password", "sesame"],
                format!("{data}: the password does not open the FDF"),
            ),
        ] {
            let args = [&args[..], password].concat();
            assert_eq!(import(&parse(&args)).err(), Some(why));
        }
        assert!(!Path::new(&out).exists(), "nothing is written");

        let args = [&args[..], &["--data-password", "open-sesame"]].concat();
        let lines = import(&parse(&args)).expect("they are imported");
        let values =
            format!("  {data} has the values of 2 fields too: `tpdf forms fill` puts those in");
        assert_eq!(
            before(lines),
            [format!("  {clean}: 1 annotation added"), values]
        );
        let after = reopen(&out, None);
        let [square] = &after.page(0).expect("its page").annotations()[..] else {
            panic!("one annotation");
        };
        assert_eq!(
            (&square.kind, square.contents.as_deref()),
            (&AnnotationKind::Square, Some("Ada"))
        );
    }

    /// Nothing is written of what is refused: what no FDF file may have, where it is asked for by
    /// itself, a page or a revision that is not there, and pages that are not to be told.
    #[test]
    fn the_exchange_refuses_what_it_cannot_do() {
        let dir = scratch("annots-exchange-refused");
        let (marked, form) = (fixture("annotations.pdf"), fixture("form-fields.pdf"));
        let (data, out) = (format!("{dir}/data.fdf"), format!("{dir}/out"));
        export(&parse(&[&marked, "--out", &data])).expect("they are exported");
        let no_kind = "an FDF file may have none of its kind";
        for (path, flags, why) in [
            (
                &marked,
                &["--page", "1", "--number", "1"][..],
                format!("{marked}: annotation 1 on page 1: Link (9 0 R): {no_kind}"),
            ),
            (
                &marked,
                &["--subtype", "Popup"],
                format!(
                    "{marked}: annotation 4 on page 1: Popup (14 0 R): it is a window of no \
                     annotation that goes along"
                ),
            ),
            (
                &form,
                &["--subtype", "Widget"],
                format!("{form}: annotation 1 on page 1: Widget (6 0 R): {no_kind}"),
            ),
            (
                &marked,
                &["--number", "3"],
                format!(
                    "{marked} has 2 pages, and --number counts those of one: say which with --page"
                ),
            ),
            (
                &marked,
                &["--since", "2"],
                format!("{marked} has 1 revision, so there is no revision 2"),
            ),
            (&marked, &["--all"], "annots export takes no --all".into()),
            (
                &marked,
                &["--page-map", "1:1"],
                "annots export takes no --page-map".into(),
            ),
        ] {
            let args = [&[path, "--out", &out][..], flags].concat();
            assert_eq!(export(&parse(&args)).err(), Some(why), "{flags:?}");
        }
        for (args, why) in [
            (
                &[&marked[..]][..],
                "annots export needs --out FILE".to_string(),
            ),
            (
                &[&marked, "--out", "a.XFDF"],
                "`--out a.XFDF`: annots export writes FDF, and an .xfdf file is something else"
                    .into(),
            ),
            (
                &[&data, "--out", &data],
                format!("`--out {data}` is the document itself, and would be written over"),
            ),
        ] {
            assert_eq!(export(&parse(args)).err(), Some(why));
        }

        let six = write(&dir, "six.pdf", &plain(6));
        for (args, why) in [
            (
                &[&six[..], &data][..],
                "annots import needs --out FILE".to_string(),
            ),
            (
                &[&six, "--out", &out],
                "annots import takes a document and a file of data, and was given 1 file".into(),
            ),
            (
                &[&six, &data, &data, "--out", &out],
                "annots import takes a document and a file of data, and was given 3 files".into(),
            ),
            (
                &[&six, &marked, "--out", &out],
                format!("{marked}: the file has no /FDF dictionary"),
            ),
            (
                &[&six, &six, "--page", "1", "--out", &out],
                "annots import takes no --page".into(),
            ),
            (
                &[&six, &data, "--page-map", "1:7", "--out", &out],
                format!("{six} has 6 pages, so there is no page 7"),
            ),
            (
                &[&six, &data, "--page-map", "5-7:5", "--out", &out],
                format!("{six} has 6 pages, so there is no page for page 7 of the data"),
            ),
            (
                &[&six, &data, "--page-map", "3:1,2-4:2", "--out", &out],
                "--page-map has page 3 of the data twice".into(),
            ),
        ] {
            assert_eq!(import(&parse(args)).err(), Some(why), "{args:?}");
        }
        assert!(!Path::new(&out).exists(), "nothing is written");

        let last = "does not begin with pages counted from the first: the data does not say which \
                    is the last";
        for (flag, value, why) in [
            ("--since", "0", "revisions are numbered from 1".to_string()),
            (
                "--since",
                "x",
                "`--since x` is not a revision's number".into(),
            ),
            (
                "--page-map",
                "3:1,3",
                "`--page-map 3:1,3`: `3` is not pages of the data, a colon and a page".into(),
            ),
            (
                "--page-map",
                "3:x",
                "`--page-map 3:x`: `3:x` does not end with the number of a page".into(),
            ),
            ("--page-map", "3:0", "pages are numbered from 1".into()),
            (
                "--page-map",
                "last:1",
                format!("`--page-map last:1`: `last:1` {last}"),
            ),
            (
                "--page-map",
                "not 2:1",
                format!("`--page-map not 2:1`: `not 2:1` {last}"),
            ),
            (
                "--page-map",
                "odd 2:1",
                format!("`--page-map odd 2:1`: `odd 2:1` {last}"),
            ),
        ] {
            let args = [flag.to_owned(), value.to_owned()];
            assert_eq!(Options::parse(&args).err(), Some(why));
        }
        for value in ["0:1", "x:1", "5-3:1", ":1"] {
            let args = ["--page-map".to_owned(), value.to_owned()];
            assert!(Options::parse(&args).is_err(), "{value}");
        }
    }
}

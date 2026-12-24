//! `tpdf annots`: what a document is marked up with, listed, and taken out.
//!
//! Wrappers over the facade (ruling 11). `annots list` prints a line for each
//! annotation of [`tinker_pdf::Page::annotation_list`], and of what comes after
//! those that one listing reads, and `annots remove` is
//! [`annotate::remove_from`], saved as every
//! writing command saves (`writing`'s documentation). It sets
//! [`WriteOptions::garbage_collect`], the option that removal documents as its
//! other half: a rewrite keeps objects nothing reaches unless asked otherwise,
//! so without it the appearance a comment came with would still be there for
//! anyone who scans the file.
//!
//! Both take the same flags for which annotations are meant — `--page` or
//! `--pages`, `--number`, their numbers on their page, and `--subtype` — so
//! what one lists is what the other is asked for. An annotation is known by its
//! page and its number there, counted from 1 as `grep` counts it, since one that
//! its page holds in place has no object number.
//!
//! `annots remove` takes out nothing on a guess: with no flag that says which it
//! is refused, as `sanitise` is, and so is a number the page does not have, a
//! number without its page where there are several, a subtype that no edition of
//! ISO 32000 defines and the file has none of, and a form's widget, which is its
//! field's. A widget that is asked for only as one of a page's annotations is
//! left and counted.

use std::collections::BTreeMap;

use tinker_pdf::annotate;
use tinker_pdf::{
    Action, Annotation, AnnotationFlags, AnnotationKind, AnnotationList, AnnotationPayload,
    Destination, Document, DocumentEditor, Link, ObjRef, WriteOptions,
};

use crate::writing::{
    check, needs_out, only_input, open_input, pages, plural, rewrite, save_to, takes, write_pages,
};
use crate::Options;

/// The flags that say which annotations are meant, but for the one that is every one.
pub(crate) const PICKED: [&str; 4] = ["--page", "--pages", "--number", "--subtype"];

/// The flags of `annots remove` that say which it takes out.
const WHICH: [&str; 5] = ["--page", "--pages", "--number", "--subtype", "--all"];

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
    let kind = match &annotation.kind {
        AnnotationKind::Unnamed => "of no subtype".to_string(),
        AnnotationKind::Unreadable => "no dictionary".to_string(),
        // A name is any bytes but a null (7.3.5).
        kind => kind.as_name().escape_debug().to_string(),
    };
    let object = annotation
        .reference
        .map_or_else(|| "held in the page".to_string(), object);
    format!("{}: {kind} ({object})", place(page, at))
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
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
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

/// Refuses `--number` where the annotations asked for are those of any number of pages but one,
/// of the document at `path`, which has `count`: a number is one's on its page.
pub(crate) fn numbers_are_of_one(
    options: &Options,
    path: &str,
    of: &[u32],
    count: u32,
) -> Result<(), String> {
    match options.annotations_asked.is_some() && of.len() != 1 {
        true => Err(format!(
            "{path} has {}, and --number counts those of one: say which with --page",
            pages(count)
        )),
        false => Ok(()),
    }
}

/// Refuses a number that `--number` has and no annotation of page `page`, which lists `listed`.
pub(crate) fn numbers_are_there(options: &Options, page: u32, listed: usize) -> Result<(), String> {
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
pub(crate) fn subtypes_are_known(path: &str, unseen: &[String]) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::{fixture, held, objects, parse, reopen, scratch, write};
    use crate::written_support::authored;
    use std::path::Path;
    use tinker_pdf::write::{save, SaveOptions};
    use tinker_pdf::{LadderLevel, WriteMode};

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
            let write = WriteOptions {
                mode: WriteMode::Rewrite,
                garbage_collect: true,
                ..WriteOptions::default()
            };
            let by_the_facade = save(
                &mut editor,
                &SaveOptions {
                    write,
                    ..SaveOptions::default()
                },
            );
            assert!(
                std::fs::read(&out).expect("the output") == by_the_facade.bytes,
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
}

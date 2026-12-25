//! `tpdf annots flatten`, `tpdf forms flatten` and `tpdf bake`: what a document is
//! marked up and filled in with, made a part of what its pages draw.
//!
//! Each is a wrapper over the facade (ruling 11), [`DocumentEditor::flatten`] of the
//! pages asked for by a [`FlattenPolicy`]. What they differ in is which annotations
//! they are for: `annots flatten` is for all but the widgets of a form, `forms
//! flatten` for those, and `bake` for both. Each saves as every writing command
//! does (`writing`'s documentation) and sets [`WriteOptions::garbage_collect`],
//! the option that flattening documents as its other half: what only an annotation
//! referred to — a file it attached, what was written in it — is not left in the
//! file for anyone who scans it.
//!
//! An annotation that was asked for and stays one is named with why it does, by the
//! number that `annots list` has for it in the file that is written.

use tinker_pdf::annotate;
use tinker_pdf::{DocumentEditor, FlattenPolicy, KeptAnnotation, WhyKept, WriteOptions};

use crate::annots::{each, named};
use crate::writing::{
    check, needs_out, only_input, open_input, plural, rewrite, save_to, takes, write_pages,
};
use crate::Options;

/// The flags each of the three takes beside those of every writing command.
const FLAGS: [&str; 4] = ["--page", "--pages", "--usage", "--covering"];

/// `tpdf annots flatten <file.pdf> --out FILE`: every annotation that is no widget
/// of a form.
pub(crate) fn annotations(options: &Options) -> Result<Vec<String>, String> {
    let of = FlattenPolicy {
        widgets: false,
        ..FlattenPolicy::default()
    };
    flatten(options, "annots flatten", of, ("annotation", "annotations"))
}

/// `tpdf forms flatten <file.pdf> --out FILE`: the widgets of the form, which its
/// fields go with.
pub(crate) fn forms(options: &Options) -> Result<Vec<String>, String> {
    let of = FlattenPolicy {
        others: false,
        ..FlattenPolicy::default()
    };
    flatten(options, "forms flatten", of, ("widget", "widgets"))
}

/// `tpdf bake <file.pdf> --out FILE`: both.
pub(crate) fn bake(options: &Options) -> Result<Vec<String>, String> {
    let of = FlattenPolicy::default();
    flatten(options, "bake", of, ("annotation", "annotations"))
}

/// What the three do with the annotations that `of` is for, by the flags that
/// `command` was given.
fn flatten(
    options: &Options,
    command: &str,
    of: FlattenPolicy,
    (one, many): (&str, &str),
) -> Result<Vec<String>, String> {
    takes(options, command, &FLAGS)?;
    let out = needs_out(options, command, "FILE")?;
    let path = only_input(options, command)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "flattening it")?;
    let pages = write_pages(options, doc.page_count(), path)?;
    let policy = FlattenPolicy {
        usage: options.usage,
        covering: options.covering,
        ..of
    };
    let done = editor
        .flatten(&pages, policy)
        .ok_or_else(|| format!("{path}: a page of it could not be read"))?;

    let with = match done.taken {
        0 => String::new(),
        more => format!(", and {more} that went with them"),
    };
    let painted = plural(done.painted, one, many);
    let mut lines = vec![format!("  {path}: {painted} flattened{with}")];
    lines.extend(left(&editor, &done.kept)?);
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// A line for each of `kept`, which stay on the pages of `editor`, with why.
fn left(editor: &DocumentEditor, kept: &[KeptAnnotation]) -> Result<Vec<String>, String> {
    let mut lines = Vec::with_capacity(kept.len());
    for kept in kept.chunk_by(|one, next| one.page == next.page) {
        let Some(page) = kept.first().map(|kept| kept.page) else {
            continue;
        };
        let mut kept = kept.iter().peekable();
        let read = |first| {
            annotate::on_page_from(editor, page, first)
                .ok_or_else(|| format!("page {} could not be read", page + 1))
        };
        each(read, |at, annotation| {
            if let Some(kept) = kept.next_if(|kept| kept.index == at) {
                let named = named(page, at, annotation);
                lines.push(format!("  left {named}, {}", why(kept.why)));
            }
            Ok(())
        })?;
    }
    Ok(lines)
}

/// Why an annotation stays, as what it is.
fn why(why: WhyKept) -> &'static str {
    match why {
        WhyKept::Signature => "a signature's",
        WhyKept::Link => "which is there to be followed",
        WhyKept::Unseen => "which nobody sees",
        WhyKept::NoAppearance => "which has no appearance",
        WhyKept::Covers => "which lies over one that stays: --covering flattens it",
        WhyKept::Unread => "whose page has more content than is read",
        // The library says why; this one is a reason it has learned since.
        _ => "which cannot be flattened",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::annots::list_lines;
    use crate::writing::tests::{fixture, held, objects, parse, reopen, scratch, write};
    use crate::written_support::rewritten;
    use std::path::Path;
    use tinker_pdf::write::{save, SaveOptions};
    use tinker_pdf::{Document, FlattenUsage, RenderOptions, Usage, WriteMode};

    type Command = fn(&Options) -> Result<Vec<String>, String>;

    /// The three, each with whether it is for the widgets of forms and whether it is
    /// for all others.
    const COMMANDS: [(&str, Command, (bool, bool)); 3] = [
        ("annots flatten", annotations, (false, true)),
        ("forms flatten", forms, (true, false)),
        ("bake", bake, (true, true)),
    ];

    /// What `command` prints of the file at `path` with `flags`, writing `out`.
    fn run(command: Command, path: &str, flags: &[&str], out: &str) -> Vec<String> {
        let mut args = vec![path, "--out", out];
        args.extend(flags);
        command(&parse(&args)).expect("it is flattened")
    }

    /// What `editor` is as the facade saves it for these commands.
    pub(crate) fn saved(editor: &mut DocumentEditor) -> Vec<u8> {
        let write = WriteOptions {
            mode: WriteMode::Rewrite,
            garbage_collect: true,
            ..WriteOptions::default()
        };
        let options = SaveOptions {
            write,
            ..SaveOptions::default()
        };
        save(editor, &options).bytes
    }

    /// The pixels of each page of `doc`, on a screen and in a print.
    pub(crate) fn looks(doc: &Document) -> Vec<Vec<u8>> {
        let mut drawn = Vec::new();
        for usage in [Usage::View, Usage::Print] {
            let options = RenderOptions {
                usage: Some(usage),
                ..RenderOptions::at_dpi(72.0)
            };
            let pages = (0..doc.page_count()).filter_map(|index| doc.page(index));
            drawn.extend(pages.map(|page| page.render(&options).data));
        }
        drawn
    }

    /// The form fixture, filled in: both of its texts, the box and one of the two
    /// buttons.
    fn filled(dir: &str) -> String {
        let source = fixture("form-fields.pdf");
        let mut editor = reopen(&source, None).editor();
        for (name, value) in [
            ("name", "Ada"),
            ("notes", "Before noon"),
            ("agree", "On"),
            ("colour", "blue"),
        ] {
            editor.fill_field(name, value).expect(name);
        }
        let bytes = saved(&mut editor);
        let source = std::fs::read(source).expect("the fixture");
        rewritten("the form, filled in", source, &bytes);
        write(dir, "filled.pdf", &bytes)
    }

    /// **Each command's file is the facade's own**, byte for byte, for the pages, the
    /// usage and the policy that its flags say, and it is a valid file whose pages look
    /// as they did, on a screen and in a print.
    #[test]
    fn each_command_writes_what_the_facade_does() {
        let dir = scratch("flatten-facade");
        let out = format!("{dir}/out.pdf");
        for source in [fixture("annotations.pdf"), filled(&dir)] {
            let before = reopen(&source, None);
            let looked = looks(&before);
            let every: Vec<u32> = (0..before.page_count()).collect();
            for (command, run_it, (widgets, others)) in COMMANDS {
                for (flags, pages, usage, covering) in [
                    (&[][..], &every[..], FlattenUsage::All, false),
                    (
                        &["--usage", "all", "--page", "1"],
                        &[0],
                        FlattenUsage::All,
                        false,
                    ),
                    (&["--usage", "print"], &every, FlattenUsage::Print, false),
                    (
                        &["--covering", "--usage", "screen"],
                        &every,
                        FlattenUsage::Screen,
                        true,
                    ),
                ] {
                    let what = format!("{command} {source} {flags:?}");
                    run(run_it, &source, flags, &out);

                    let mut editor = before.editor();
                    let policy = FlattenPolicy {
                        usage,
                        widgets,
                        others,
                        covering,
                    };
                    editor.flatten(pages, policy).expect("the pages are there");
                    let written = std::fs::read(&out).expect("the output");
                    assert!(written == saved(&mut editor), "{what}");
                    held(&what, (&source, None), &out, None);
                    // What lies under another's edge is asked to be under it.
                    if !covering {
                        assert!(looks(&reopen(&out, None)) == looked, "{what}");
                    }
                }
            }
        }
    }

    /// What stays is named with why it does, as `annots list` then names it.
    #[test]
    fn what_stays_is_said_with_why() {
        let dir = scratch("flatten-left");
        let out = format!("{dir}/out.pdf");
        let marked = fixture("annotations.pdf");
        let look = "0 0 9 9 re f";
        let on_the_page =
            |entries: &str| format!("<< /Type /Annot {entries} /AP << /N 4 0 R >> >>");
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Resources << >> \
             /Annots [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R] >>"
                .to_string(),
            format!(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources << >> \
                 /Length {} >>\nstream\n{look}\nendstream",
                look.len()
            ),
            on_the_page("/Subtype /Widget /FT /Sig /T (sign) /Rect [0 0 9 9] /F 4"),
            on_the_page("/Subtype /Square /Rect [20 20 40 40] /F 4"),
            on_the_page("/Subtype /Circle /Rect [20 20 40 40] /F 2"),
            "<< /Type /Annot /Subtype /Link /Rect [60 60 80 80] /F 4 /Dest [3 0 R /Fit] >>"
                .to_string(),
            on_the_page("/Subtype /Highlight /Rect [5 5 18 18] /F 4"),
        ];
        let bodies: Vec<Vec<u8>> = bodies.into_iter().map(String::into_bytes).collect();
        let kinds = write(&dir, "kinds.pdf", &crate::tests::file_of(&bodies));

        let signature = "annotation 1 on page 1: Widget (5 0 R), a signature's";
        for (path, command, flags, count, left) in [
            (
                &marked,
                bake as Command,
                &[][..],
                "6 annotations flattened, and 2 that went with them",
                &[
                    "annotation 1 on page 1: Link (9 0 R), which is there to be followed",
                    "annotation 2 on page 1: Underline (held in the page), which has no \
                     appearance",
                    "annotation 1 on page 2: Line (24 0 R), which has no appearance",
                    "annotation 2 on page 2: Link (25 0 R), which is there to be followed",
                ][..],
            ),
            (
                &marked,
                annotations,
                &["--page", "2"],
                "0 annotations flattened",
                &[
                    "annotation 1 on page 2: Line (24 0 R), which has no appearance",
                    "annotation 2 on page 2: Link (25 0 R), which is there to be followed",
                ],
            ),
            (
                &kinds,
                bake,
                &[],
                "1 annotation flattened",
                &[
                    signature,
                    "annotation 2 on page 1: Circle (7 0 R), which nobody sees",
                    "annotation 3 on page 1: Link (8 0 R), which is there to be followed",
                    "annotation 4 on page 1: Highlight (9 0 R), which lies over one that \
                     stays: --covering flattens it",
                ],
            ),
            (
                &kinds,
                annotations,
                &["--covering", "--usage", "print"],
                "2 annotations flattened",
                &["annotation 3 on page 1: Link (8 0 R), which is there to be followed"],
            ),
            (&kinds, forms, &[], "0 widgets flattened", &[signature]),
        ] {
            let lines = run(command, path, flags, &out);
            assert_eq!(lines[0], format!("  {path}: {count}"));
            let said: Vec<String> = left.iter().map(|left| format!("  left {left}")).collect();
            assert_eq!(lines[1..=left.len()], said, "{flags:?}");
            assert!(lines[left.len() + 1].starts_with("wrote "), "{lines:?}");

            let listed = list_lines(&parse(&[&out]), &out, &reopen(&out, None));
            let listed = listed.expect("it lists");
            for left in left {
                let (named, _) = left.split_once("), ").expect(left);
                let named = format!("  {named}) at ");
                assert!(listed.iter().any(|line| line.starts_with(&named)), "{left}");
            }
        }
    }

    /// A form that is filled in is what was filled in, and no form any more: nothing in
    /// the file is a field, and what was chosen and typed is on the page.
    #[test]
    fn a_form_is_flattened_to_what_it_says() {
        let dir = scratch("flatten-form");
        let (source, out) = (filled(&dir), format!("{dir}/out.pdf"));
        assert_eq!(reopen(&source, None).form_fields().len(), 4);
        let lines = run(forms, &source, &[], &out);
        assert_eq!(lines[0], format!("  {source}: 5 widgets flattened"));
        assert!(lines[1].starts_with("wrote "), "nothing is left: {lines:?}");

        let doc = reopen(&out, None);
        assert!(doc.form_fields().is_empty());
        let page = doc.page(0).expect("its page");
        assert!(page.annotations().is_empty());
        let text = page.text().plain_text();
        for said in ["Tinker form fixture", "Ada", "Before noon"] {
            assert!(text.contains(said), "{said} in {text:?}");
        }
        let kind = doc.cos().intern(b"FT");
        let fields = objects(&doc).into_iter().filter(|(_, object)| {
            let dict = object.as_dict();
            dict.is_some_and(|dict| dict.contains_key(kind))
        });
        assert_eq!(fields.count(), 0);

        // The commands for the others leave it what it was, and one that is not filled in
        // has texts that nothing says the look of.
        let lines = run(annotations, &source, &[], &out);
        assert_eq!(lines[0], format!("  {source}: 0 annotations flattened"));
        assert_eq!(reopen(&out, None).form_fields().len(), 4);
        let source = fixture("form-fields.pdf");
        let lines = run(forms, &source, &[], &out);
        assert_eq!(
            lines[..3],
            [
                format!("  {source}: 3 widgets flattened"),
                "  left annotation 1 on page 1: Widget (6 0 R), which has no appearance"
                    .to_string(),
                "  left annotation 2 on page 1: Widget (15 0 R), which has no appearance"
                    .to_string(),
            ]
        );
    }

    /// A flag that is no flag of theirs, a usage there is not and a page there is not are
    /// refused by name, and nothing is written then.
    #[test]
    fn what_cannot_be_asked_of_them_is_refused() {
        let dir = scratch("flatten-refused");
        let out = format!("{dir}/out.pdf");
        let source = fixture("annotations.pdf");
        for (command, run_it, _) in COMMANDS {
            for (args, why) in [
                (
                    &[source.as_str()][..],
                    format!("{command} needs --out FILE"),
                ),
                (
                    &[&source, &source, "--out", &out],
                    format!("{command} rewrites one file and was given 2"),
                ),
                (
                    &[&source, "--out", &out, "--number", "2"],
                    format!("{command} takes no --number"),
                ),
                (
                    &[&source, "--out", &out, "--pages", "2-3"],
                    format!("{source} has 2 pages, so there is no page 3"),
                ),
            ] {
                assert_eq!(run_it(&parse(args)), Err(why), "{args:?}");
            }
            let of_others = Options::parse(&["--usage".to_string(), "export".to_string()]);
            let why = "`--usage export`: the usages are `all`, `print` and `screen`";
            assert_eq!(of_others.err().as_deref(), Some(why));
        }
        assert!(!Path::new(&out).exists(), "nothing is written");
        let rotate = crate::writing::rotate(&parse(&[&source, "--out", &out, "--covering"]));
        assert_eq!(rotate, Err("rotate takes no --covering".to_string()));
    }
}

//! `tpdf revisions`: the revisions an incrementally saved file holds (7.5.6),
//! one for every save, listed, one of them written out, two of them compared,
//! and the file rolled back to one.
//!
//! Each is a call of the facade's (ruling 11): [`Document::revision_range`]
//! for the list, [`Document::revision_bytes`] for `--extract`,
//! [`Document::revision_changes`] for `--diff` and [`Document::roll_back`] for
//! `--roll-back`.
//!
//! What the two that write a file write is the front of the one they read,
//! its own bytes and none of theirs, where every command of [`crate::writing`]
//! makes a new document out of the whole of it. So they take neither the font
//! nor the image policy, an encrypted file's revision is as encrypted as it
//! was, and a signature over it is a signature over all that is written.

use tinker_pdf::{
    Difference, DifferenceKind, Document, DocumentEditor, EntryHolder, ObjRef, Object,
    ObjectChangeKind, ObjectPath, RevisionError, WriteMode, WriteOptions,
};

use crate::writing::{needs_out, only_input, open_input, pages, plural, print, takes_only};
use crate::{inline, run_whole, sound, summarize, Options};

/// `tpdf revisions`, by which of its four things is asked for.
pub(crate) fn revisions(options: &Options) -> Result<(), String> {
    takes_only(
        options,
        "revisions",
        &[
            "--extract",
            "--diff",
            "--roll-back",
            "--out",
            "--password",
            "--quiet",
        ],
    )?;
    let report = match (options.extract, options.diff, options.roll_back) {
        (Some(number), None, None) => extract(options, number),
        (None, None, Some(number)) => roll_back(options, number),
        (None, _, None) if options.out.is_some() => {
            return Err("--out is where --extract and --roll-back write their file".to_string())
        }
        (None, None, None) => return crate::run(options, listed),
        (None, Some(_), None) => return run_whole(options, compared),
        _ => return Err("choose one of --extract, --diff and --roll-back".to_string()),
    };
    print(options, report)
}

/// `tpdf revisions <file.pdf>`: how long the file is at each revision, and how
/// much of that the revision added.
fn listed(_options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let lines = list(path, doc)?;
    sound()?;
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

/// What a listing prints, built rather than printed so it can be asserted on.
fn list(path: &str, doc: &Document) -> Result<Vec<String>, String> {
    let count = doc.revision_count();
    let mut lines = vec![format!("{path}: {}", counted(count))];
    for number in 1..=count {
        let added = doc
            .revision_range(number)
            .map_err(|error| refused(&error, path, number, doc))?;
        lines.push(match added.start {
            0 => format!("  revision {number}: {} bytes", added.end),
            start => format!(
                "  revision {number}: {} bytes, {} of them added",
                added.end,
                added.end - start
            ),
        });
    }
    Ok(lines)
}

/// `tpdf revisions <file.pdf> --diff M,N`: each object that is not the same in
/// both, and where in it they part.
fn compared(options: &Options, path: &str, doc: &Document) -> Result<(), String> {
    let (from, to) = options.diff.unwrap_or_default();
    for line in changes(path, doc, from, to)? {
        println!("{line}");
    }
    Ok(())
}

/// What a comparison prints.
fn changes(path: &str, doc: &Document, from: u32, to: u32) -> Result<Vec<String>, String> {
    let failed = |number| move |error| refused(&error, path, number, doc);
    let older = doc.at_revision(from).map_err(failed(from))?.editor();
    let newer = doc.at_revision(to).map_err(failed(to))?.editor();
    let changes = doc.revision_changes(from, to).map_err(failed(to))?;

    let mut lines = vec![format!("{path}: from revision {from} to {to}")];
    if changes.is_unchanged() {
        lines.push("  nothing changed".to_string());
    }
    for change in &changes.objects {
        let object = change.object;
        match &change.kind {
            ObjectChangeKind::Added => {
                lines.push(format!("  added {}", whole(&newer, object)));
            }
            ObjectChangeKind::Removed => {
                lines.push(format!("  removed {}", whole(&older, object)));
            }
            ObjectChangeKind::Changed(places) => {
                let holder = EntryHolder::Object(object);
                lines.extend(places.iter().map(|at| place(&older, &newer, &holder, at)));
            }
        }
    }
    let trailer = changes.trailer.iter();
    lines.extend(trailer.map(|at| place(&older, &newer, &EntryHolder::Trailer, at)));
    if !changes.storage.is_empty() {
        let streams: Vec<String> = (changes.storage.iter())
            .map(|r| format!("{} {} R", r.num, r.gen))
            .collect();
        lines.push(format!("  stored in {}", streams.join(", ")));
    }
    if !changes.exact {
        lines.push(
            "  not everything was compared: an object listed as changed may be the same"
                .to_string(),
        );
    }
    Ok(lines)
}

/// An object by its number and what it is.
fn whole(editor: &DocumentEditor, r: ObjRef) -> String {
    let object = editor.get(r).unwrap_or(Object::Null);
    let said = summarize(editor.document(), &object);
    format!("{} {} R: {said}", r.num, r.gen)
}

/// Where the two revisions of a value part, and what each has there.
fn place(
    older: &DocumentEditor,
    newer: &DocumentEditor,
    holder: &EntryHolder,
    difference: &Difference,
) -> String {
    let path = ObjectPath {
        holder: holder.clone(),
        steps: difference.path.clone(),
    }
    .to_string();
    let value = |editor: &DocumentEditor| {
        let named = match editor.entry_at(&path) {
            Ok(Object::Ref(r)) => format!("{} {} R, ", r.num, r.gen),
            _ => String::new(),
        };
        let said = match editor.object_at(&path) {
            Ok(array @ Object::Array(_)) => inline(editor.document(), &array),
            Ok(object) => summarize(editor.document(), &object),
            Err(error) => error.to_string(),
        };
        named + &said
    };
    match difference.kind {
        DifferenceKind::OnlyLeft => format!("  changed {path}: {}, now gone", value(older)),
        DifferenceKind::OnlyRight => format!("  changed {path}: now {}", value(newer)),
        DifferenceKind::Data => format!("  changed {path}: other data"),
        _ => format!("  changed {path}: {}, now {}", value(older), value(newer)),
    }
}

/// `tpdf revisions <file.pdf> --extract N --out FILE`: the file as revision
/// `number` left it, byte for byte.
fn extract(options: &Options, number: u32) -> Result<Vec<String>, String> {
    let out = needs_out(options, "revisions --extract", "FILE")?;
    let path = only_input(options, "revisions --extract")?;
    let doc = open_input(path, options)?;
    let bytes = doc
        .revision_bytes(number)
        .map_err(|error| refused(&error, path, number, &doc))?;
    std::fs::write(out, bytes).map_err(|e| format!("writing {out}: {e}"))?;
    Ok(vec![format!(
        "wrote {out} (revision {number} of {}, {} bytes)",
        doc.revision_count(),
        bytes.len()
    )])
}

/// `tpdf revisions <file.pdf> --roll-back N --out FILE`: the file with every
/// revision after `number` undone, which has to open as a document.
fn roll_back(options: &Options, number: u32) -> Result<Vec<String>, String> {
    let out = needs_out(options, "revisions --roll-back", "FILE")?;
    let path = only_input(options, "revisions --roll-back")?;
    let doc = open_input(path, options)?;
    let editor = doc
        .roll_back(number)
        .map_err(|error| refused(&error, path, number, &doc))?;
    let bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    std::fs::write(out, &bytes).map_err(|e| format!("writing {out}: {e}"))?;
    Ok(vec![
        format!(
            "  {path}: {} undone",
            counted(doc.revision_count().saturating_sub(number))
        ),
        format!(
            "wrote {out} ({}, {} bytes)",
            pages(editor.page_refs().len()),
            bytes.len()
        ),
    ])
}

fn counted(count: u32) -> String {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    plural(count, "revision", "revisions")
}

/// Why revision `number` of `path` was not to be had.
pub(crate) fn refused(error: &RevisionError, path: &str, number: u32, doc: &Document) -> String {
    match error {
        RevisionError::NoSuchRevision => format!(
            "{path} has {}, so there is no revision {number}",
            counted(doc.revision_count())
        ),
        error => format!("{path}, revision {number}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::{rewritten, Key, Locked};

    fn incremental() -> WriteOptions {
        WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        }
    }

    /// `name` in a directory of `test`'s own.
    fn scratch(test: &str, name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("tpdf-revisions-{test}"));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        let path = dir.join(name).to_string_lossy().replace('\\', "/");
        let _ = std::fs::remove_file(&path);
        path
    }

    fn fixture(name: &str) -> String {
        format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn parse(args: &[&str]) -> Result<Options, String> {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        Options::parse(&args)
    }

    /// What `tpdf revisions` answers for `args`.
    fn asked(args: &[&str]) -> Result<(), String> {
        revisions(&parse(args)?)
    }

    fn opened(bytes: &[u8]) -> Document {
        Document::open(bytes.to_vec()).expect("it opens")
    }

    /// The three-page fixture as it is committed, with its first page turned,
    /// and then with its last page gone and a title.
    fn saves() -> [Vec<u8>; 3] {
        let first = std::fs::read(fixture("simple-text.pdf")).expect("the fixture");
        let mut editor = opened(&first).editor();
        assert!(editor.rotate_page(0, 90));
        let second = editor.save(&incremental());
        rewritten("a page turned", &first, &second);
        let mut editor = opened(&second).editor();
        assert!(editor.delete_page(2));
        let _ = editor.set_title("Turned");
        let third = editor.save(&incremental());
        rewritten("a page gone", &second, &third);
        [first, second, third]
    }

    /// A file's revisions are listed with the length of the file at each, and
    /// a file saved once is the one it is.
    #[test]
    fn revisions_are_listed_by_the_length_they_left_the_file_at() {
        let saves = saves();
        let path = scratch("list", "three.pdf");
        std::fs::write(&path, &saves[2]).expect("a scratch file");
        let [first, second, third] = saves.each_ref().map(Vec::len);
        assert_eq!(
            list(&path, &opened(&saves[2])).expect("listed"),
            [
                format!("{path}: 3 revisions"),
                format!("  revision 1: {first} bytes"),
                format!(
                    "  revision 2: {second} bytes, {} of them added",
                    second - first
                ),
                format!(
                    "  revision 3: {third} bytes, {} of them added",
                    third - second
                ),
            ]
        );
        let once = ["simple-text.pdf", "form-fields.pdf", "outline-3level.pdf"].map(fixture);
        for path in &once {
            let bytes = std::fs::read(path).expect("the fixture");
            assert_eq!(
                list(path, &opened(&bytes)).expect("listed"),
                [
                    format!("{path}: 1 revision"),
                    format!("  revision 1: {} bytes", bytes.len()),
                ]
            );
        }
        // As the command runs it, over more than one file.
        assert_eq!(asked(&[&path, &once[0], &once[1]]), Ok(()));
        assert_eq!(
            asked(&[&path, &scratch("list", "none.pdf")]),
            Err("1 file failed".to_string())
        );
    }

    /// `--extract` writes each revision as the save that made it wrote it, an
    /// encrypted file's sealed as it was.
    #[test]
    fn a_revision_is_extracted_byte_for_byte() {
        let saves = saves();
        let path = scratch("extract", "three.pdf");
        std::fs::write(&path, &saves[2]).expect("a scratch file");
        for (number, save) in (1..).zip(&saves) {
            let out = scratch("extract", "out.pdf");
            let args = [&path, "--extract", &number.to_string(), "--out", &out];
            assert_eq!(
                extract(&parse(&args).expect("they parse"), number).expect("written"),
                [format!(
                    "wrote {out} (revision {number} of 3, {} bytes)",
                    save.len()
                )]
            );
            assert!(&std::fs::read(&out).expect("the file") == save, "{number}");
            let _ = std::fs::remove_file(&out);
            assert_eq!(asked(&args), Ok(()));
            assert!(&std::fs::read(&out).expect("the file") == save, "{number}");
        }

        let key = "open-sesame";
        let first = std::fs::read(fixture("encrypted-aes256.pdf")).expect("the fixture");
        let doc = opened(&first);
        doc.authenticate(key).expect("its password");
        let mut editor = doc.editor();
        let _ = editor.set_title("Sealed");
        let second = editor.save(&incremental());
        let locked = |bytes: &Vec<u8>| Locked {
            bytes: bytes.clone(),
            key: Key::Password(key),
        };
        rewritten("an encrypted file titled", locked(&first), locked(&second));
        let path = scratch("extract", "locked.pdf");
        std::fs::write(&path, &second).expect("a scratch file");
        for what in ["--extract", "--roll-back"] {
            let out = scratch("extract", "out.pdf");
            let args = [&path, "--password", key, what, "1", "--out", &out];
            assert_eq!(asked(&args), Ok(()), "{what}");
            assert!(std::fs::read(&out).expect("the file") == first, "{what}");
        }
    }

    /// `--diff` lists what one revision has and the other has not, and each
    /// place in an object that is in both, with what stood there and what does.
    #[test]
    fn two_revisions_are_compared_object_by_object() {
        let saves = saves();
        let doc = opened(&saves[2]);
        let compared = |from, to| {
            let lines = changes("three.pdf", &doc, from, to).expect("compared");
            assert_eq!(lines[0], format!("three.pdf: from revision {from} to {to}"));
            lines[1..].to_vec()
        };
        assert_eq!(compared(1, 2), ["  changed 4 0 R/Rotate: 0, now 90"]);
        let info = doc.cos().trailer().get_ref(tinker_pdf::Name::INFO);
        let info = info.expect("the title is in it").num;
        let gone = opened(&saves[0]).editor().page_refs()[2].num;
        assert_eq!(
            compared(2, 3),
            [
                "  changed 2 0 R/Count: 3, now 2".to_string(),
                format!("  changed 2 0 R/Kids/2: {gone} 0 R, dict /Page (6 keys), now gone"),
                format!("  added {info} 0 R: dict (1 keys)"),
                format!("  changed /Info: now {info} 0 R, dict (1 keys)"),
            ]
        );
        assert_eq!(
            compared(3, 1),
            [
                "  changed 2 0 R/Count: 2, now 3".to_string(),
                format!("  changed 2 0 R/Kids/2: now {gone} 0 R, dict /Page (6 keys)"),
                "  changed 4 0 R/Rotate: 90, now 0".to_string(),
                format!("  removed {info} 0 R: dict (1 keys)"),
                format!("  changed /Info: {info} 0 R, dict (1 keys), now gone"),
            ]
        );
        assert_eq!(compared(2, 2), ["  nothing changed"]);

        let path = scratch("diff", "three.pdf");
        std::fs::write(&path, &saves[2]).expect("a scratch file");
        assert_eq!(asked(&[&path, "--diff", "1,3"]), Ok(()));
        assert_eq!(
            parse(&[&path, "--diff", "3"]).expect("parses").diff,
            Some((2, 3))
        );
        assert_eq!(
            asked(&[&path, "--diff", "1,4"]),
            Err("1 file failed".to_string())
        );
    }

    /// `--roll-back` writes the file with every later revision undone: the
    /// revision's own bytes, which open as the document it was.
    #[test]
    fn a_file_is_rolled_back_to_a_revision() {
        let saves = saves();
        let path = scratch("roll-back", "three.pdf");
        std::fs::write(&path, &saves[2]).expect("a scratch file");
        for (number, save) in (1..).zip(&saves) {
            let out = scratch("roll-back", "out.pdf");
            let args = [&path, "--roll-back", &number.to_string(), "--out", &out];
            let undone = ["2 revisions", "1 revision", "0 revisions"][number as usize - 1];
            let count = opened(save).page_count();
            assert_eq!(
                roll_back(&parse(&args).expect("they parse"), number).expect("written"),
                [
                    format!("  {path}: {undone} undone"),
                    format!("wrote {out} ({count} pages, {} bytes)", save.len()),
                ]
            );
            let back = std::fs::read(&out).expect("the file");
            assert!(&back == save, "{number}");
            rewritten("the file rolled back", &saves[2], &back);
            let _ = std::fs::remove_file(&out);
            assert_eq!(asked(&args), Ok(()));
            assert!(&std::fs::read(&out).expect("the file") == save, "{number}");
        }

        // A first save of nothing is bytes to extract and no document.
        let mut empty = b"%PDF-1.7\nxref\n0 1\n0000000000 65535 f \n".to_vec();
        empty.extend_from_slice(b"trailer\n<< /Size 1 >>\nstartxref\n9\n%%EOF\n");
        let mut whole = empty.clone();
        let catalog = whole.len();
        whole.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let tree = whole.len();
        whole.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let table = whole.len();
        whole.extend_from_slice(
            format!(
                "xref\n1 2\n{catalog:010} 00000 n \n{tree:010} 00000 n \ntrailer\n\
                 << /Size 3 /Root 1 0 R /Prev 9 >>\nstartxref\n{table}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let path = scratch("roll-back", "nothing-first.pdf");
        std::fs::write(&path, &whole).expect("a scratch file");
        let out = scratch("roll-back", "nothing.pdf");
        assert_eq!(asked(&[&path, "--extract", "1", "--out", &out]), Ok(()));
        assert!(std::fs::read(&out).expect("the file") == empty);
        let _ = std::fs::remove_file(&out);
        assert_eq!(
            asked(&[&path, "--roll-back", "1", "--out", &out]),
            Err(format!(
                "{path}, revision 1: the revision holds no indirect objects"
            ))
        );
        assert!(
            !std::path::Path::new(&out).exists(),
            "and nothing is written"
        );
    }

    /// What it cannot do, or would do something else for, is refused by name.
    #[test]
    fn what_revisions_does_not_take_is_refused() {
        let path = fixture("simple-text.pdf");
        let out = scratch("refused", "out.pdf");
        let one = "choose one of --extract, --diff and --roll-back";
        let nowhere = "--out is where --extract and --roll-back write their file";
        for (args, refusal) in [
            (
                vec!["--extract", "1", "--roll-back", "1", "--out", &out],
                one.to_string(),
            ),
            (
                vec!["--extract", "1", "--diff", "1,1", "--out", &out],
                one.to_string(),
            ),
            (vec!["--out", &out], nowhere.to_string()),
            (vec!["--diff", "1,1", "--out", &out], nowhere.to_string()),
            (
                vec!["--extract", "1"],
                "revisions --extract needs --out FILE".to_string(),
            ),
            (
                vec!["--roll-back", "2", "--out", &out],
                format!("{path} has 1 revision, so there is no revision 2"),
            ),
            (
                vec!["--extract", "9", "--out", &out],
                format!("{path} has 1 revision, so there is no revision 9"),
            ),
            (
                vec!["--extract", "0"],
                "revisions are numbered from 1".to_string(),
            ),
            (
                vec!["--diff", "1,x"],
                "`--diff x` is not a revision's number".to_string(),
            ),
            (
                vec!["--diff", "1"],
                "`--diff 1`: no revision comes before the first".to_string(),
            ),
            (
                vec!["--extract", "1", "--out", &out, "--font-policy", "keep"],
                "revisions takes no --font-policy".to_string(),
            ),
            (
                vec!["--pages", "1"],
                "revisions takes no --pages".to_string(),
            ),
        ] {
            let mut all = vec![path.as_str()];
            all.extend(args);
            assert_eq!(asked(&all), Err(refusal), "{all:?}");
        }
        assert!(
            !std::path::Path::new(&out).exists(),
            "and nothing is written"
        );
    }
}

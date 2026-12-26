//! `tpdf compare`: what differs between two files, or between a revision of a
//! file and the file as it is.
//!
//! `--text` compares their words (`docs/features/content-and-text.md`,
//! "Comparing two documents"), each part a call of the facade's (ruling 11):
//! [`Document::compare_text`], with [`Document::at_revision`] for
//! `--revision`; [`Comparison::serialize`] for the report; and
//! [`Comparison::annotate`] for `--mark`, whose file is an update of the one it
//! marks and not a rewrite of it, so a signature over it covers what it
//! covered, an encrypted file stays as encrypted as it was, and neither the
//! font nor the image policy has a say.
//!
//! `--visual` compares their pages as they look (`docs/features/rendering.md`,
//! "Two pages compared by their pictures"): [`Document::compare_visually`],
//! [`VisualComparison::serialize`] and, for the PNG of each page that is not
//! the same, `Page::compare_overlaid`.
//!
//! The status tells the outcomes apart: 0 when nothing differs, 1 when
//! something does, and 2 when the two were not compared, or a file that was
//! asked for was not written.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use tinker_pdf::{
    CompareError, ComparedDocument, Comparison, ComparisonFormat, Document, IgnoredRegion,
    TextFormat, VisualComparison, VisualOptions, VisualPair, WriteMode, WriteOptions,
};

use crate::revisions::refused;
use crate::writing::{needs_out, pages, password_used, plural, takes_only};
use crate::{finite_numbers, open, write_page, Options, Reads};

/// The status of two documents that do not differ.
pub(crate) const SAME: u8 = 0;
/// The status of two that do.
pub(crate) const DIFFERENT: u8 = 1;
/// The status of a comparison that was not made, or not written.
pub(crate) const NOT_COMPARED: u8 = 2;

/// The verb: what differs written to `out`, or to `err` why the two were not
/// compared; the exit status.
pub(crate) fn run(options: &Options, out: &mut impl Write, err: &mut impl Write) -> u8 {
    match compare(options) {
        Ok((is_same, report)) => {
            if !options.quiet {
                let _ = out.write_all(report.as_bytes());
            }
            match is_same {
                true => SAME,
                false => DIFFERENT,
            }
        }
        Err(message) => {
            let _ = writeln!(err, "tpdf: {message}");
            NOT_COMPARED
        }
    }
}

/// One of the two documents, with what a line calls it.
struct Side {
    name: String,
    document: Document,
}

/// What `--visual` is asked for with, beside what `render` is too.
#[derive(Default)]
pub(crate) struct Looks {
    /// `--visual`.
    asked: bool,
    threshold: Option<u8>,
    gap: Option<f64>,
    align: Option<f64>,
    ignored: Vec<IgnoredRegion>,
    objects: bool,
}

impl Looks {
    /// Reads `flag` if it is one of these and `command` is `compare`, `value`
    /// being what gives the argument after it. Returns whether it is.
    pub(crate) fn take(
        &mut self,
        command: &str,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        if command != "compare" {
            return Ok(false);
        }
        let mut read = |what: &str| {
            let raw = value()?;
            let error = format!("`{flag} {raw}` is not {what}");
            Ok::<_, String>((raw, error))
        };
        match flag {
            "--visual" => self.asked = true,
            "--objects" => self.objects = true,
            "--threshold" => {
                let (raw, error) = read("a number from 0 to 255")?;
                self.threshold = Some(raw.trim().parse().map_err(|_| error)?);
            }
            "--gap" | "--align" => {
                let (raw, error) = read("a distance in points")?;
                let points = match finite_numbers(&raw).as_deref() {
                    Some([points]) if *points >= 0.0 => *points,
                    _ => return Err(error),
                };
                match flag {
                    "--gap" => self.gap = Some(points),
                    _ => self.align = Some(points),
                }
            }
            "--ignore" => {
                let (raw, error) =
                    read("a rectangle `x0,y0,x1,y1` in points, or one on a page `N:x0,y0,x1,y1`")?;
                self.ignored.push(ignored(&raw).ok_or(error)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// A rectangle that is not compared, on every page or after the number of one.
fn ignored(raw: &str) -> Option<IgnoredRegion> {
    let (page, sides) = match raw.split_once(':') {
        Some((page, sides)) => (
            Some(page.trim().parse::<u32>().ok()?.checked_sub(1)?),
            sides,
        ),
        None => (None, raw),
    };
    match finite_numbers(sides)?.as_slice() {
        [x0, y0, x1, y1] => Some(IgnoredRegion {
            page,
            rect: (*x0, *y0, *x1, *y1),
        }),
        _ => None,
    }
}

/// Makes the comparison asked for. Whether nothing differs, and what is printed.
fn compare(options: &Options) -> Result<(bool, String), String> {
    match (options.words, options.looks.asked) {
        (true, false) => words(options),
        (false, true) => pictures(options),
        (true, true) => Err("choose one of --text and --visual".to_string()),
        (false, false) => Err(
            "compare needs what to compare: --text, the words of the two, or --visual, how their \
             pages look"
                .to_string(),
        ),
    }
}

/// `--text`: the words of the two compared, and the report, or with `--mark` what
/// was written.
fn words(options: &Options) -> Result<(bool, String), String> {
    takes_only(
        options,
        "compare --text",
        &[
            "--text",
            "--revision",
            "--json",
            "--mark",
            "--out",
            "--password",
            "--quiet",
        ],
    )?;
    let json = options.format == Some(TextFormat::Json);
    if options.mark.is_none() && options.out.is_some() {
        return Err("--out is where --mark writes its file".to_string());
    }
    let out = match options.mark {
        Some(_) if json => {
            return Err("--json is a form of the report, and --mark prints none".to_string())
        }
        Some(which) => Some((which, needs_out(options, "compare --mark", "FILE")?)),
        None => None,
    };

    let [old, new] = sides(options)?;
    let compared = old.document.compare_text(&new.document);
    let comparison = compared.map_err(|error| not_compared(&error, [&old, &new]))?;
    let report = match out {
        Some((which, path)) => marked(&comparison, which, [&old, &new], path)?,
        None => comparison.serialize(format(options)),
    };
    Ok((comparison.changes.is_empty(), report))
}

/// `--visual`: the pages of the two compared as they look, and the report, with
/// what `--out` wrote after it where it is one to be read.
fn pictures(options: &Options) -> Result<(bool, String), String> {
    takes_only(
        options,
        "compare --visual",
        &[
            "--visual",
            "--revision",
            "--json",
            "--out",
            "--dpi",
            "--threshold",
            "--gap",
            "--align",
            "--ignore",
            "--objects",
            "--no-annotations",
            "--fonts",
            "--metric-matching",
            "--password",
            "--quiet",
        ],
    )?;
    let looks = &options.looks;
    let mut asked = VisualOptions::default();
    // The resolution of `render` is another by default.
    if options.given.iter().any(|flag| flag == "--dpi") {
        asked.render.scale = options.dpi / 72.0;
    }
    asked.render.annotations = options.annotations;
    asked.threshold = looks.threshold.unwrap_or(asked.threshold);
    asked.gap = looks.gap.unwrap_or(asked.gap);
    asked.align = looks.align.unwrap_or(asked.align);
    asked.ignored.clone_from(&looks.ignored);
    asked.objects = looks.objects;

    let [old, new] = sides(options)?;
    let compared = old.document.compare_visually(&new.document, &asked);
    let comparison = compared.map_err(|error| not_compared(&error, [&old, &new]))?;
    let mut report = comparison.serialize(format(options));
    if let Some(dir) = &options.out {
        // The file the new pages are of, whichever of its revisions the old ones are.
        let file = options.files.last().map_or("", String::as_str);
        let written = overlaid(&comparison, [&old, &new], &asked, (dir, file))?;
        if format(options) == ComparisonFormat::Text {
            report += &written;
        }
    }
    Ok((comparison.is_same(), report))
}

/// Writes the picture of each page of `file` that is not the same into `dir`, by
/// the page's number as `render` names it. What was written, a line for each.
fn overlaid(
    comparison: &VisualComparison,
    [old, new]: [&Side; 2],
    asked: &VisualOptions,
    (dir, file): (&str, &str),
) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("creating {dir}: {e}"))?;
    let stem = Path::new(file).file_stem().unwrap_or_default();
    let stem = stem.to_string_lossy();
    let mut said = String::new();
    for pair in &comparison.pages {
        let VisualPair::Compared(page) = pair else {
            continue;
        };
        let before = old.document.page(page.old.page);
        let after = new.document.page(page.new.page);
        let Some((before, after)) = before.zip(after).filter(|_| !page.is_same()) else {
            continue;
        };
        let (_, picture) = before.compare_overlaid(&after, asked);
        let out = format!("{dir}/{stem}-{:04}.png", page.new.page + 1);
        write_page(&out, picture.to_png())?;
        said += &format!("wrote {out} {}x{}\n", picture.width, picture.height);
    }
    Ok(said)
}

/// The form the report is printed in.
fn format(options: &Options) -> ComparisonFormat {
    match options.format {
        Some(TextFormat::Json) => ComparisonFormat::Json,
        _ => ComparisonFormat::Text,
    }
}

/// Why the two were not compared, with the name of the one it is for.
fn not_compared(error: &CompareError, [old, new]: [&Side; 2]) -> String {
    match error {
        CompareError::Unreadable { document, error } => {
            let side = match document {
                ComparedDocument::Old => old,
                ComparedDocument::New => new,
            };
            format!("{}: {error}", side.name)
        }
        error => error.to_string(),
    }
}

/// The old document and the new one: the two files in the order given, or with
/// `--revision` the one file's revision and the file.
fn sides(options: &Options) -> Result<[Side; 2], String> {
    let count = options.files.len();
    let password = options.password.as_deref();
    let fonts = options.font_provider()?;
    let opened = |path: &String| {
        let matching = options.metric_matching;
        open(path, Reads::Whole, password, fonts.as_ref(), matching).map(|(document, _)| document)
    };
    if let Some(number) = options.revision {
        let [path] = options.files.as_slice() else {
            return Err(format!(
                "compare --revision compares one file with itself and was given {count}"
            ));
        };
        let document = opened(path)?;
        password_used(path, &document, options)?;
        let old = document
            .at_revision(number)
            .map_err(|error| refused(&error, path, number, &document))?;
        return Ok([
            Side {
                name: format!("{path}, revision {number}"),
                document: old,
            },
            Side {
                name: path.clone(),
                document,
            },
        ]);
    }
    let [old, new] = options.files.as_slice() else {
        return Err(format!(
            "compare compares two files and was given {count}; one alone is compared with \
             a revision of it, --revision N"
        ));
    };
    let side = |path: &String| {
        Ok::<_, String>(Side {
            name: path.clone(),
            document: opened(path)?,
        })
    };
    let sides = [side(old)?, side(new)?];
    // The password is for whichever of the two is encrypted.
    if options.password.is_some() && !sides.iter().any(|side| side.document.is_encrypted()) {
        return Err(format!(
            "neither {old} nor {new} is encrypted, so --password opens nothing"
        ));
    }
    Ok(sides)
}

/// `--mark old|new --out FILE`: that one of the two with the changes marked on
/// its pages, appended to it. The report is not printed, so what could not be
/// marked and what the comparison warns of is said here.
fn marked(
    comparison: &Comparison,
    which: ComparedDocument,
    [old, new]: [&Side; 2],
    out: &str,
) -> Result<String, String> {
    let side = match which {
        ComparedDocument::Old => old,
        ComparedDocument::New => new,
    };
    let mut editor = side.document.editor();
    let marks = comparison.annotate(&mut editor, which);
    let bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    std::fs::write(out, &bytes).map_err(|e| format!("writing {out}: {e}"))?;

    let changes = comparison.changes.len();
    let mut said = format!(
        "  {} to {}: {}\n",
        old.name,
        new.name,
        plural(changes, "change", "changes")
    );
    let on: BTreeSet<usize> = marks.iter().map(|mark| mark.change).collect();
    if on.len() < changes {
        said += &format!(
            "  {} with no place in {} to mark\n",
            plural(changes - on.len(), "change", "changes"),
            side.name
        );
    }
    for warning in &comparison.warnings {
        said += &format!("  warning: {warning}\n");
    }
    said += &format!(
        "wrote {out} ({}, {}, {} bytes)\n",
        pages(editor.page_count()),
        plural(marks.len(), "mark", "marks"),
        bytes.len()
    );
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::{rewritten, Key, Locked};
    use std::sync::Arc;
    use tinker_pdf::{AnnotationKind, CompareWarning, SimpleFontProvider};

    fn fixture(name: &str) -> String {
        format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// `name` in a directory of `test`'s own, with no file there yet.
    fn scratch(test: &str, name: &str) -> String {
        let dir = crate::scratch::directory(&format!("compare-{test}"));
        let path = dir.join(name).to_string_lossy().replace('\\', "/");
        let _ = std::fs::remove_file(&path);
        path
    }

    /// A run of the verb over `args`: its standard output, its standard error
    /// and its status.
    fn asked(args: &[&str]) -> (String, String, u8) {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        let options = Options::of("compare", &args).expect("the arguments parse");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(&options, &mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).expect("text");
        (text(out), text(err), status)
    }

    fn opened(path: &str, password: Option<&str>) -> Document {
        let document = Document::open(std::fs::read(path).expect("the file")).expect("it opens");
        if let Some(password) = password {
            document.authenticate(password).expect("its password");
        }
        document
    }

    /// The two versions of one lease.
    fn leases() -> [String; 2] {
        ["versions/lease-1.pdf", "versions/lease-2.pdf"].map(fixture)
    }

    /// What was done to the first of them to make the second, as
    /// `testdata/versions.py` lists it, in the order of the second.
    const LEASE: &str = concat!(
        "page 1: replaced\n",
        "- one year\n",
        "+ two years\n",
        "page 1: replaced\n",
        "- 1,150\n",
        "+ 1,200\n",
        "page 1: inserted\n",
        "+ in advance,\n",
        "page 1: deleted\n",
        "- The telephone is in the tenant's name.\n",
        "page 2, now page 1: set another way\n",
        "  Either of them may end this lease by three months' notice in writing.\n",
        "- in Helvetica 11 #000000\n",
        "+ in Helvetica-Bold 11 #000000\n",
        "page 1, now page 2: moved\n",
        "- The landlord keeps the roof, the gutters and the outer walls in good repair.\n",
        "+ The landlord keeps the roof, the gutters and all walls in good repair.\n",
        "page 1, now page 2: replaced\n",
        "- the outer\n",
        "+ all\n",
        "page 2: inserted\n",
        "+ The garden is for both houses, and each of them cuts half of the grass.\n",
    );

    /// **The report is the facade's, whichever two files are compared**: over
    /// pairs of the committed fixtures, one with itself, one with an encrypted
    /// one and the two versions of one text, in either order and either format.
    #[test]
    fn the_report_is_the_facades_over_the_fixtures() {
        let [one, two] = leases();
        let [text, outline, form, locked] = [
            "simple-text.pdf",
            "outline-3level.pdf",
            "form-fields.pdf",
            "encrypted-aes256.pdf",
        ]
        .map(fixture);
        let key = Some("open-sesame");
        for (old, new, password) in [
            (&one, &two, None),
            (&two, &one, None),
            (&text, &outline, None),
            (&outline, &text, None),
            (&form, &one, None),
            (&text, &text, None),
            (&locked, &text, key),
            (&text, &locked, key),
            (&locked, &locked, key),
        ] {
            let encrypted = |path: &String| password.filter(|_| *path == locked);
            let (before, after) = (opened(old, encrypted(old)), opened(new, encrypted(new)));
            let comparison = before.compare_text(&after).expect("compared");
            let status = u8::from(!comparison.changes.is_empty());
            assert_eq!(status, u8::from(old != new), "{old} and {new}");
            for (flag, format) in [
                (None, ComparisonFormat::Text),
                (Some("--json"), ComparisonFormat::Json),
            ] {
                let mut args = vec!["--text", old, new];
                args.extend(password.into_iter().flat_map(|key| ["--password", key]));
                args.extend(flag);
                let report = comparison.serialize(format);
                assert_eq!(asked(&args), (report, String::new(), status), "{args:?}");
                args.push("--quiet");
                let silent = (String::new(), String::new(), status);
                assert_eq!(asked(&args), silent, "{args:?}");
            }
        }
    }

    /// **The report on the pages is the facade's too, whichever two files are
    /// compared**, by every flag there is for it, and the PNGs are the facade's
    /// pictures of the pages that differ, and of no others.
    #[test]
    fn the_visual_report_is_the_facades_over_the_fixtures() {
        let [one, two] = leases();
        let [text, outline, form, notes, locked] = [
            "simple-text.pdf",
            "outline-3level.pdf",
            "form-fields.pdf",
            "annotations.pdf",
            "encrypted-aes256.pdf",
        ]
        .map(fixture);
        // The faces of these are not embedded, and not every build has any.
        let face = format!(
            "{}/../../crates/tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf",
            env!("CARGO_MANIFEST_DIR")
        );
        let lettered = |path: &str, password: Option<&str>| {
            let face = std::fs::read(&face).expect("the face");
            let fonts = Arc::new(SimpleFontProvider::new(face));
            opened(path, password)
                .with_fonts(fonts)
                .with_metric_matching(true)
        };
        // The scale of 36 pixels an inch, at which a page is soon drawn.
        let plain = || {
            let mut options = VisualOptions::default();
            options.render.scale = 0.5;
            options
        };
        let mut noted = plain();
        noted.render.annotations = false;
        let region = |page: Option<u32>, rect| IgnoredRegion { page, rect };
        let every = VisualOptions {
            threshold: 40,
            gap: 12.5,
            align: 6.0,
            ignored: vec![
                region(None, (0.0, 700.0, 612.0, 800.0)),
                region(Some(0), (10.0, 10.0, 200.0, 90.5)),
            ],
            objects: true,
            ..plain()
        };
        let every_flag = [
            "--threshold",
            "40",
            "--gap",
            "12.5",
            "--align",
            "6",
            "--ignore",
            "0,700,612,800",
            "--ignore",
            "1:10,10,200,90.5",
            "--objects",
        ];
        let key = Some("open-sesame");
        for (old, new, password, flags, asked_for) in [
            (&one, &two, None, &[][..], plain()),
            (&two, &one, None, &every_flag, every.clone()),
            (&text, &outline, None, &every_flag, every),
            (&outline, &text, None, &[], plain()),
            (&form, &notes, None, &["--no-annotations"], noted),
            (&notes, &notes, None, &[], plain()),
            (&locked, &text, key, &[], plain()),
            (&text, &locked, key, &[], plain()),
        ] {
            let encrypted = |path: &String| password.filter(|_| *path == locked);
            let [before, after] = [old, new].map(|path| lettered(path, encrypted(path)));
            let compared = before.compare_visually(&after, &asked_for);
            let comparison = compared.expect("compared");
            let status = u8::from(!comparison.is_same());
            assert_eq!(status, u8::from(old != new), "{old} and {new}");
            let mut args = vec!["--visual", old, new, "--dpi", "36", "--fonts", &face];
            args.extend(flags);
            args.extend(password.into_iter().flat_map(|key| ["--password", key]));
            let report = comparison.serialize(ComparisonFormat::Text);
            assert_eq!(asked(&args), (report.clone(), String::new(), status));

            let dir = scratch("visual", "pages");
            let _ = std::fs::remove_dir_all(&dir);
            let json = [&args[..], &["--json", "--out", &dir]].concat();
            let expected = comparison.serialize(ComparisonFormat::Json);
            assert_eq!(asked(&json), (expected, String::new(), status));
            let stem = Path::new(new)
                .file_stem()
                .expect("a name")
                .to_string_lossy();
            let mut said = report;
            let mut files = 0;
            for pair in &comparison.pages {
                let VisualPair::Compared(page) = pair else {
                    continue;
                };
                let name = format!("{dir}/{stem}-{:04}.png", page.new.page + 1);
                let file = std::fs::read(&name).ok();
                assert_eq!(file.is_none(), page.is_same(), "{name}");
                let Some(file) = file else {
                    continue;
                };
                files += 1;
                let (before, after) = (before.page(page.old.page), after.page(page.new.page));
                let (before, after) = before.zip(after).expect("the pages");
                let (_, picture) = before.compare_overlaid(&after, &asked_for);
                assert_eq!(Some(file), picture.to_png(), "{name}");
                said += &format!("wrote {name} {}x{}\n", picture.width, picture.height);
            }
            let there = std::fs::read_dir(&dir)
                .expect("the directory is made")
                .count();
            assert_eq!(there, files);
            let args = [&args[..], &["--out", &dir]].concat();
            assert_eq!(asked(&args), (said, String::new(), status));
        }

        // A file beside itself as it was; the resolution there is by default; and no words
        // where it is told to be quiet.
        let lettered_as = ["--fonts", face.as_str()];
        let as_it_was = [&["--visual", &one, "--revision", "1"][..], &lettered_as].concat();
        let (report, _, status) = asked(&as_it_was);
        assert!(report.starts_with("nothing changed\n"), "{report}");
        assert_eq!(status, SAME);
        let [before, after] = [&one, &two].map(|path| lettered(path, None));
        let compared = before.compare_visually(&after, &VisualOptions::default());
        let report = compared
            .expect("compared")
            .serialize(ComparisonFormat::Text);
        let both = [&["--visual", &one, &two][..], &lettered_as].concat();
        assert_eq!(asked(&both), (report, String::new(), DIFFERENT));
        let quiet = asked(&[&both[..], &["--quiet"]].concat());
        assert_eq!(quiet, (String::new(), String::new(), DIFFERENT));

        // Where a picture cannot be written the two were compared for nothing.
        let taken = scratch("visual", "taken");
        std::fs::write(&taken, b"a file").expect("a scratch file");
        let (said, wrong, status) = asked(&[&both[..], &["--out", &taken]].concat());
        assert_eq!((said.as_str(), status), ("", NOT_COMPARED));
        assert!(wrong.contains(&taken), "{wrong}");
    }

    /// **What was done to the lease is what is printed**: each edit, on the
    /// pages it is on, and nothing of the lines and the page that only broke
    /// elsewhere.
    #[test]
    fn two_versions_of_a_lease_are_compared() {
        let [one, two] = leases();
        let (report, _, status) = asked(&["--text", &one, &two]);
        assert_eq!(status, DIFFERENT);
        assert_eq!(report, LEASE);
        let (report, _, status) = asked(&["--text", &one, &one]);
        assert_eq!((report.as_str(), status), ("nothing changed\n", SAME));
    }

    /// `--revision` compares that revision of a file with the file: the same
    /// changes that the two have as files of their own.
    #[test]
    fn a_file_is_compared_with_a_revision_of_it() {
        let [one, two] = leases();
        let first = std::fs::read(&one).expect("the fixture");
        let new = opened(&two, None);
        let mut editor = opened(&one, None).editor();
        let count = editor.page_count();
        for page in 0..new.page_count() {
            let put = editor.import_page(new.cos(), page, count + page);
            assert!(put.is_some());
        }
        for _ in 0..count {
            assert!(editor.delete_page(0));
        }
        let second = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        rewritten("a lease updated in its file", &first, &second);
        let path = scratch("revision", "lease.pdf");
        std::fs::write(&path, &second).expect("a scratch file");

        for flag in [None, Some("--json")] {
            let run = |args: &[&str]| asked(&[args, flag.as_slice()].concat());
            let expected = run(&["--text", &one, &two]);
            assert_eq!(run(&["--text", &path, "--revision", "1"]), expected);
        }
        let same = ("nothing changed\n".to_string(), String::new(), SAME);
        assert_eq!(asked(&["--text", &path, "--revision", "2"]), same);
        let refusal = format!("tpdf: {path} has 2 revisions, so there is no revision 3\n");
        let refused = (String::new(), refusal, NOT_COMPARED);
        assert_eq!(asked(&["--text", &path, "--revision", "3"]), refused);
    }

    /// `--mark` writes either of the two with the facade's marks on it: the
    /// file as it was and an update after it, which is as valid, says the same
    /// words and stays as encrypted.
    #[test]
    fn either_file_is_written_with_the_changes_marked() {
        let [one, two] = leases();
        let locked = fixture("encrypted-aes256.pdf");
        let key = "open-sesame";
        for (old, new, which, password) in [
            (&one, &two, "old", None),
            (&one, &two, "new", None),
            (&locked, &two, "old", Some(key)),
            (&two, &locked, "new", Some(key)),
            (&two, &two, "new", None),
        ] {
            let out = scratch("mark", "marked.pdf");
            let mut args = vec!["--text", old, new, "--mark", which, "--out", &out];
            args.extend(password.into_iter().flat_map(|key| ["--password", key]));
            let (said, wrong, status) = asked(&args);
            assert_eq!((wrong.as_str(), status), ("", u8::from(old != new)));

            let path = if which == "old" { old } else { new };
            let opens = |of: &String| password.filter(|_| *of == locked);
            let comparison = opened(old, opens(old))
                .compare_text(&opened(new, opens(new)))
                .expect("compared");
            let count = comparison.changes.len();
            let before = std::fs::read(path).expect("the file");
            let after = std::fs::read(&out).expect("the marked file");
            assert!(after.starts_with(&before), "an update: {args:?}");
            let marked = match password {
                None => rewritten("a lease marked", &before, &after),
                Some(key) => {
                    let [before, after] = [&before, &after].map(|bytes| Locked {
                        bytes: bytes.clone(),
                        key: Key::Password(key),
                    });
                    rewritten("an encrypted file marked", before, after)
                }
            };
            assert_eq!(marked.is_encrypted(), password.is_some());
            let marks: Vec<_> = (0..marked.page_count())
                .flat_map(|page| marked.page(page).expect("a page").annotations())
                .collect();
            assert_eq!(marks.len(), count, "each change on one page here");
            assert!(marks.iter().all(|mark| matches!(
                mark.kind,
                AnnotationKind::Highlight | AnnotationKind::Caret
            )));
            let same = opened(path, opens(path)).compare_text(&marked);
            assert_eq!(same, Ok(Comparison::default()));
            assert_eq!(
                said,
                format!(
                    "  {old} to {new}: {}\nwrote {out} ({}, {}, {} bytes)\n",
                    plural(count, "change", "changes"),
                    pages(marked.page_count()),
                    plural(count, "mark", "marks"),
                    after.len()
                )
            );
        }
    }

    /// The report is not printed with `--mark`, so a change that has no place
    /// in the file to be marked at and a warning of the comparison are said
    /// beside what was written.
    #[test]
    fn what_is_not_marked_is_said() {
        let [one, _] = leases();
        let picture = fixture("formats/picture.png");
        let out = scratch("unmarked", "marked.pdf");
        let (said, _, _) = asked(&["--text", &picture, &one, "--mark", "old", "--out", &out]);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(
            lines[..2],
            [
                format!("  {picture} to {one}: 2 changes"),
                format!("  1 change with no place in {picture} to mark"),
            ]
        );
        assert!(lines[2].starts_with(&format!("wrote {out} (1 page, 1 mark, ")));
        assert_eq!(lines.len(), 3);
        let page = opened(&out, None).page(0).expect("a page");
        assert_eq!(page.annotations().len(), 1, "where a running head would be");

        let side = |name: &str| Side {
            name: name.to_string(),
            document: opened(&one, None),
        };
        let comparison = Comparison {
            changes: Vec::new(),
            warnings: vec![CompareWarning::NotTheFewest { cuts: 2 }],
        };
        let sides = [&side("a"), &side("b")];
        let said = marked(&comparison, ComparedDocument::Old, sides, &out).expect("written");
        let warned = format!("  warning: {}\n", comparison.warnings[0]);
        assert!(said.starts_with(&("  a to b: 0 changes\n".to_string() + &warned)));
    }

    /// What it cannot compare, or would do something else for, is refused by
    /// name, and nothing is written.
    #[test]
    fn what_compare_does_not_take_is_refused() {
        let [one, two] = leases();
        let locked = fixture("encrypted-aes256.pdf");
        let out = scratch("refused", "out.pdf");
        let given = |count: u32| {
            format!(
                "compare compares two files and was given {count}; one alone is compared with \
                 a revision of it, --revision N"
            )
        };
        for (args, refusal) in [
            (
                vec![&one[..], &two],
                "compare needs what to compare: --text, the words of the two, or --visual, how \
                 their pages look"
                    .to_string(),
            ),
            (vec!["--text", &one], given(1)),
            (vec!["--text", &one, &two, &one], given(3)),
            (
                vec!["--text", &one, &two, "--revision", "1"],
                "compare --revision compares one file with itself and was given 2".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--out", &out],
                "--out is where --mark writes its file".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--mark", "new"],
                "compare --mark needs --out FILE".to_string(),
            ),
            (
                vec![
                    "--text", &one, &two, "--mark", "new", "--out", &out, "--json",
                ],
                "--json is a form of the report, and --mark prints none".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--password", "one"],
                format!("neither {one} nor {two} is encrypted, so --password opens nothing"),
            ),
            (
                vec!["--text", &one, &locked],
                format!("{locked}: the password was not accepted"),
            ),
            (
                vec!["--text", &one, &two, "--xml"],
                "compare --text takes no --xml".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--font-policy", "keep"],
                "compare --text takes no --font-policy".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--objects"],
                "compare --text takes no --objects".to_string(),
            ),
            (
                vec!["--text", "--visual", &one, &two],
                "choose one of --text and --visual".to_string(),
            ),
            (
                vec!["--visual", &one, &two, "--mark", "old", "--out", &out],
                "compare --visual takes no --mark".to_string(),
            ),
            (vec!["--visual", &one], given(1)),
            (
                vec!["--visual", &one, &two, "--password", "one"],
                format!("neither {one} nor {two} is encrypted, so --password opens nothing"),
            ),
            (
                vec!["--visual", &locked, &two],
                format!("{locked}: the password was not accepted"),
            ),
        ] {
            let refused = (String::new(), format!("tpdf: {refusal}\n"), NOT_COMPARED);
            assert_eq!(asked(&args), refused, "{args:?}");
        }
        let none = scratch("refused", "none.pdf");
        let (said, wrong, status) = asked(&["--text", &one, &none]);
        assert_eq!((said.as_str(), status), ("", NOT_COMPARED));
        assert!(wrong.contains(&none), "{wrong}");
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
            Options::of("compare", &args).map(|_| ())
        };
        assert_eq!(
            parse(&["--text", &one, &two, "--mark", "both"]),
            Err("`--mark both`: the two are `old` and `new`".to_string())
        );
        assert_eq!(
            parse(&["--text", &one, "--revision", "0"]),
            Err("revisions are numbered from 1".to_string())
        );
        let sides = "a rectangle `x0,y0,x1,y1` in points, or one on a page `N:x0,y0,x1,y1`";
        for (flag, value, what) in [
            ("--threshold", "256", "a number from 0 to 255"),
            ("--threshold", "a few", "a number from 0 to 255"),
            ("--gap", "-1", "a distance in points"),
            ("--align", "inf", "a distance in points"),
            ("--align", "1,2", "a distance in points"),
            ("--ignore", "1,2,3", sides),
            ("--ignore", "0:1,2,3,4", sides),
            ("--ignore", "all:1,2,3,4", sides),
        ] {
            let refused = Err(format!("`{flag} {value}` is not {what}"));
            assert_eq!(parse(&["--visual", &one, &two, flag, value]), refused);
        }
        // Of another command they are what they were, or nothing.
        let other = |command: &str, flag: &str| {
            let args = [flag, "3", "a.pdf"].map(str::to_string);
            Options::of(command, &args).map(|options| options.files)
        };
        assert_eq!(other("impose", "--gap"), Ok(vec!["a.pdf".to_string()]));
        assert_eq!(
            other("render", "--align"),
            Err("unknown option `--align`".to_string())
        );
        assert!(!std::path::Path::new(&out).exists(), "nothing is written");
        assert!(crate::help().contains("tpdf compare --text"));
        assert!(crate::help().contains("tpdf compare --visual"));
    }
}

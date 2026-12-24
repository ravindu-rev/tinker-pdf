//! `tpdf redact`: what stands under rectangles of a document's pages, taken out of the
//! file.
//!
//! A wrapper over the facade (ruling 11), [`redact::apply_with`] of each page with the
//! rectangles that are on it. They come from `--area`, each on every page that is named,
//! and from the file `--areas` names, each line with the pages of its own rectangle. What
//! becomes of each kind of thing under them is its own flag's to say, and each removes
//! where the flag is not given. With `--invisible-text` that alone goes which nobody sees of
//! the text, from the whole of a page where no rectangle is given, and nothing is marked.
//! What the document says elsewhere of what went is scrubbed with it, whatever the flags are,
//! but for the places that `--leave` names.
//!
//! It saves as every writing command does (`writing`'s documentation), with
//! [`WriteOptions::garbage_collect`]: a form that was cut in a copy may have no use left,
//! and what nothing draws any more would still say what was under the rectangle. The flags
//! that recode the images of a file as it is saved are not among its own, since an image
//! that stays is written with every sample as it was, and one that is blanked in part with
//! every other.
//!
//! What could not be judged is named with the page it is on and the facade's reason.

use std::collections::BTreeMap;

use tinker_pdf::page_ranges::PageRanges;
use tinker_pdf::redact::{
    self, ImageMode, LineArtMode, RedactionOptions, RedactionReport, Residue, Scrubbed, TextMode,
};
use tinker_pdf::{Rect, WriteOptions};

use crate::writing::{
    check, needs_out, only_input, open_input, pages, plural, read, rewrite, save_to, takes_only,
    within, write_pages,
};
use crate::{finite_numbers, page_list, Options};

/// The flags `redact` takes.
const FLAGS: [&str; 14] = [
    "--out",
    "--quiet",
    "--password",
    "--font-policy",
    "--page",
    "--pages",
    "--area",
    "--areas",
    "--text",
    "--images",
    "--line-art",
    "--no-marks",
    "--invisible-text",
    "--leave",
];

/// Those that say what becomes of what can be seen, of which `--invisible-text` leaves all as
/// it is.
const OF_WHAT_IS_SEEN: [&str; 4] = ["--text", "--images", "--line-art", "--no-marks"];

/// What `--invisible-text` asks of the facade.
const INVISIBLE: RedactionOptions = RedactionOptions {
    text: TextMode::Invisible,
    images: ImageMode::Keep,
    line_art: LineArtMode::Keep,
    leave: Residue::NONE,
};

/// The switch of the facade that a place has.
type Switch = fn(&mut Residue) -> &mut bool;

/// The places that `--leave` can name.
const PLACES: [(&str, Switch); 10] = [
    ("structure", |leave| &mut leave.structure),
    ("private-data", |leave| &mut leave.private_data),
    ("annotations", |leave| &mut leave.annotations),
    ("annotation-text", |leave| &mut leave.annotation_text),
    ("field-values", |leave| &mut leave.field_values),
    ("outline", |leave| &mut leave.outline),
    ("destinations", |leave| &mut leave.destinations),
    ("attachments", |leave| &mut leave.attachments),
    ("metadata", |leave| &mut leave.metadata),
    ("other-text", |leave| &mut leave.other_text),
];

/// What `--leave` takes, where what it was given is none of that.
const LIST: &str = "`all`, or of `structure`, `private-data`, `annotations`, `annotation-text`, \
                    `field-values`, `outline`, `destinations`, `attachments`, `metadata` and \
                    `other-text` those that stay, with commas between";

/// How many of something the facade scrubbed.
type Count = fn(&mut Scrubbed) -> &mut usize;

/// What it counts, and what one of each is and several are.
const SCRUBBED: [(Count, &str, &str); 11] = [
    (|went| &mut went.marks, "property list", "property lists"),
    (
        |went| &mut went.elements,
        "structure element",
        "structure elements",
    ),
    (
        |went| &mut went.private_data,
        "private entry",
        "private entries",
    ),
    (|went| &mut went.annotations, "annotation", "annotations"),
    (
        |went| &mut went.annotation_text,
        "text of an annotation",
        "texts of annotations",
    ),
    (
        |went| &mut went.field_values,
        "entry of a field",
        "entries of fields",
    ),
    (|went| &mut went.outline, "outline title", "outline titles"),
    (
        |went| &mut went.destinations,
        "destination name",
        "destination names",
    ),
    (|went| &mut went.attachments, "attachment", "attachments"),
    (
        |went| &mut went.metadata,
        "metadata entry",
        "metadata entries",
    ),
    (|went| &mut went.other_text, "other text", "other texts"),
];

/// What a rectangle is, where one that was given is none.
const RECTANGLE: &str = "a rectangle `x0,y0,x1,y1` in points";

/// The flags of `redact` that are its own, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Redaction {
    /// `--area X0,Y0,X1,Y1`, once for each.
    areas: Vec<Rect>,
    /// `--areas FILE`.
    from: Option<String>,
    /// `--text`, `--images`, `--line-art` and `--leave`.
    options: RedactionOptions,
    /// `--no-marks`.
    is_unmarked: bool,
    /// `--invisible-text`.
    is_of_invisible_text: bool,
}

impl Redaction {
    /// Reads `flag` if it is one of these, `value` being what gives the argument after it.
    /// Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--area" => self
                .areas
                .push(read(flag, &value()?, RECTANGLE, rectangle)?),
            "--areas" => self.from = Some(value()?),
            "--text" => {
                let mode = |raw: &str| match raw {
                    "remove" => Some(TextMode::Remove),
                    "none" => Some(TextMode::Keep),
                    _ => None,
                };
                self.options.text = read(flag, &value()?, "`remove` or `none`", mode)?;
            }
            "--images" => {
                let mode = |raw: &str| match raw {
                    "remove" => Some(ImageMode::Remove),
                    "blank" => Some(ImageMode::Blank),
                    "unless-invisible" => Some(ImageMode::RemoveUnlessInvisible),
                    "none" => Some(ImageMode::Keep),
                    _ => None,
                };
                let what = "`remove`, `blank`, `unless-invisible` or `none`";
                self.options.images = read(flag, &value()?, what, mode)?;
            }
            "--line-art" => {
                let mode = |raw: &str| match raw {
                    "covered" => Some(LineArtMode::Covered),
                    "touched" => Some(LineArtMode::Touched),
                    "none" => Some(LineArtMode::Keep),
                    _ => None,
                };
                let what = "`covered`, `touched` or `none`";
                self.options.line_art = read(flag, &value()?, what, mode)?;
            }
            "--no-marks" => self.is_unmarked = true,
            "--invisible-text" => {
                let leave = self.options.leave;
                self.is_of_invisible_text = true;
                self.options = RedactionOptions { leave, ..INVISIBLE };
            }
            "--leave" => self.options.leave = read(flag, &value()?, LIST, places)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Whether neither flag gives a rectangle.
    fn has_no_area(&self) -> bool {
        self.areas.is_empty() && self.from.is_none()
    }

    /// The rectangles on each page of a document of `count` pages, those of `--area` on the
    /// pages that are `named`: all there is on each of those, where invisible text is asked
    /// for and no rectangle is given.
    fn on_pages(
        &self,
        named: &[u32],
        count: u32,
        path: &str,
    ) -> Result<BTreeMap<u32, Vec<redact::Redaction>>, String> {
        let mut on_pages: BTreeMap<u32, Vec<redact::Redaction>> = BTreeMap::new();
        if self.has_no_area() {
            let everywhere = |page: &u32| (*page, vec![redact::Redaction::everywhere()]);
            return Ok(named.iter().map(everywhere).collect());
        }
        let mut put = |pages: &[u32], area: Rect| {
            let mark = !self.is_unmarked && !self.is_of_invisible_text;
            for page in pages {
                let areas = on_pages.entry(*page).or_default();
                areas.push(redact::Redaction { area, mark });
            }
        };
        for area in &self.areas {
            put(named, *area);
        }
        if let Some(from) = &self.from {
            for (list, area) in areas_of(from)? {
                match list {
                    Some(list) => {
                        within(&list, count, path)?;
                        put(&list.pages(count), area);
                    }
                    None => put(named, area),
                }
            }
        }
        Ok(on_pages)
    }
}

/// The places that `raw` names, with commas between.
fn places(raw: &str) -> Option<Residue> {
    if raw == "all" {
        return Some(Residue::ALL);
    }
    let mut leave = Residue::NONE;
    for name in raw.split(',').map(str::trim) {
        let (_, switch) = PLACES.iter().find(|(place, _)| *place == name)?;
        *switch(&mut leave) = true;
    }
    Some(leave)
}

/// What `scrubbed` has any of, as one says it.
fn said_of(mut scrubbed: Scrubbed) -> Option<String> {
    let counts = SCRUBBED.map(|(count, one, many)| match *count(&mut scrubbed) {
        0 => None,
        some => Some(plural(some, one, many)),
    });
    let said: Vec<String> = counts.into_iter().flatten().collect();
    let (last, before) = said.split_last()?;
    let before = match before {
        [] => String::new(),
        before => format!("{} and ", before.join(", ")),
    };
    Some(format!("  elsewhere: {before}{last} scrubbed"))
}

/// `raw` as a rectangle that something can be under.
fn rectangle(raw: &str) -> Option<Rect> {
    match *finite_numbers(raw)?.as_slice() {
        [x0, y0, x1, y1] if x0 != x1 && y0 != y1 => Some(Rect { x0, y0, x1, y1 }),
        _ => None,
    }
}

/// The rectangles of the file at `path`, one a line, each with the pages that the line says
/// it is on.
fn areas_of(path: &str) -> Result<Vec<(Option<PageRanges>, Rect)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("reading {path}: {e}"))?;
    let lines = text.lines().enumerate().filter_map(|(at, line)| {
        let line = line.split('#').next().unwrap_or_default().trim();
        (!line.is_empty()).then_some((at + 1, line))
    });
    let read = |(at, line): (usize, &str)| {
        let (list, area) = match line.rsplit_once(char::is_whitespace) {
            Some((list, area)) => (Some(list.trim()), area),
            None => (None, line),
        };
        let area = rectangle(area).ok_or_else(|| {
            format!(
                "{path}, line {at}: `{area}` is not {RECTANGLE}, which ends a line, with the \
                 pages it is on before it"
            )
        })?;
        let list = list
            .map(|list| page_list("--areas", list))
            .transpose()
            .map_err(|error| format!("{path}, line {at}: {error}"))?;
        Ok((list, area))
    };
    lines.map(read).collect()
}

/// `tpdf redact <file.pdf> --out FILE [--area X0,Y0,X1,Y1]... [--areas FILE] [--page N |
/// --pages LIST] [--text remove|none] [--images remove|blank|unless-invisible|none]
/// [--line-art covered|touched|none] [--no-marks] [--leave LIST]`: what stands under each
/// rectangle taken out of the file, with what is said of it elsewhere, and a black mark over it.
/// With `[--invisible-text]` in place of the flags from `--text` to `--no-marks`, the text that
/// is there and is not seen, of the whole page where there is no rectangle.
pub(crate) fn redact(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "redact";
    takes_only(options, COMMAND, &FLAGS)?;
    let asked = &options.redaction;
    let is_given = |flag: &&&str| options.given.iter().any(|given| given == **flag);
    match OF_WHAT_IS_SEEN.iter().find(is_given) {
        Some(flag) if asked.is_of_invisible_text => {
            return Err(format!("redact --invisible-text takes no {flag}"));
        }
        _ => {}
    }
    if asked.has_no_area() && !asked.is_of_invisible_text {
        return Err("redact needs --area X0,Y0,X1,Y1 or --areas FILE".to_string());
    }
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let count = doc.page_count();
    let named = write_pages(options, count, path)?;
    let on_pages = asked.on_pages(&named, count, path)?;
    let mut editor = doc.editor();
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "redacting it")?;

    let mut done = RedactionReport::default();
    let mut unjudged = Vec::new();
    for (index, areas) in &on_pages {
        let report = redact::apply_with(&mut editor, *index, areas, &asked.options);
        let page = index + 1;
        let mut report = report.ok_or_else(|| format!("{path}: page {page} could not be read"))?;
        done.glyphs += report.glyphs;
        done.images += report.images;
        done.paths += report.paths;
        done.paths_left += report.paths_left;
        for (count, ..) in SCRUBBED {
            *count(&mut done.scrubbed) += *count(&mut report.scrubbed);
        }
        let warnings = report.warnings.iter();
        unjudged.extend(warnings.map(|warning| format!("  page {page}: {warning}")));
    }
    let of = match asked.has_no_area() {
        true => "the invisible text".to_string(),
        false => plural(on_pages.values().map(Vec::len).sum(), "area", "areas"),
    };
    let left = match done.paths_left {
        0 => String::new(),
        left => format!(", and {left} left that reach past the rectangles"),
    };
    let mut lines = vec![
        format!("  {path}: {of} redacted on {}", pages(on_pages.len())),
        format!(
            "  content: {}, {} and {} taken out{left}",
            plural(done.glyphs, "glyph", "glyphs"),
            plural(done.images, "image", "images"),
            plural(done.paths, "path", "paths"),
        ),
    ];
    lines.extend(said_of(done.scrubbed));
    lines.extend(unjudged);
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::{fixture, held, objects, reopen, scratch, write};
    use crate::written_support::authored;
    use std::collections::BTreeSet;
    use std::path::Path;
    use tinker_pdf::write::{save, SaveOptions};
    use tinker_pdf::{Document, DocumentBuilder, DocumentEditor, ImageData, Object};

    /// The options of `redact` given `args`.
    fn parse(args: &[&str]) -> Result<Options, String> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        Options::of("redact", &args)
    }

    /// What the command prints given `args`.
    fn run(args: &[&str]) -> Result<Vec<String>, String> {
        redact(&parse(args)?)
    }

    /// What `editor` is as the facade saves it for this command.
    fn saved(editor: &mut DocumentEditor) -> Vec<u8> {
        let write = WriteOptions {
            garbage_collect: true,
            ..rewrite()
        };
        let options = SaveOptions {
            write,
            ..SaveOptions::default()
        };
        save(editor, &options).bytes
    }

    /// Two pages, each with a word, a square no wider than it, a line across the page, and an
    /// image of its own above them, of which the first page shows the left half alone.
    fn drawn(dir: &str) -> String {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        let pages = [(&b"Im0"[..], "first", 19), (b"Im1", "second", 40)];
        for (name, word, seen) in pages {
            let data: Vec<u8> = (0..64).map(|at| at * 2 + word.len() as u8).collect();
            let (width, height) = (8, 8);
            let gray = ImageData::Gray8 {
                width,
                height,
                data: &data,
            };
            assert!(builder.add_image(name, &gray));
            builder.add_page(200.0, 200.0, |page| {
                page.text(b"F0", 12.0, 60.0, 120.0, word);
                page.raw(b"65 90 20 20 re f 10 100 m 190 100 l S");
                page.raw(format!("q 40 140 {seen} 40 re W n").as_bytes());
                page.image(name, 40.0, 140.0, 40.0, 40.0);
                page.raw(b"Q");
            });
        }
        let bytes = builder.finish();
        authored("words, squares, lines and images", &bytes);
        write(dir, "drawn.pdf", &bytes)
    }

    fn area([x0, y0, x1, y1]: [f64; 4], mark: bool) -> redact::Redaction {
        let area = Rect { x0, y0, x1, y1 };
        redact::Redaction { area, mark }
    }

    /// The fixtures of the repository, and a page that draws one of each kind of thing.
    fn sources(dir: &str) -> Vec<String> {
        let every = ["simple-text.pdf", "annotations.pdf", "form-fields.pdf"];
        let mut sources: Vec<String> = every.map(fixture).to_vec();
        sources.extend([fixture("outline-3level.pdf"), drawn(dir)]);
        sources
    }

    /// Holds what the command writes to `out` for `source` and `flags` to what the facade
    /// does with `options`, byte for byte, where the rectangle has a `mark` or none, and what
    /// it prints to what the facade reports, which is returned.
    fn agree(
        (source, out): (&str, &str),
        flags: &[&str],
        options: &RedactionOptions,
        mark: bool,
    ) -> RedactionReport {
        let what = format!("{source}, {flags:?}, marked: {mark}");
        let mut args = vec![source, "--out", out, "--area", "60,85,240,730"];
        args.extend(flags);
        if !mark {
            args.push("--no-marks");
        }
        let lines = run(&args).expect(&what);

        let before = reopen(source, None);
        let mut editor = before.editor();
        let areas = [area([60.0, 85.0, 240.0, 730.0], mark)];
        let mut done = RedactionReport::default();
        for index in 0..before.page_count() {
            let report = redact::apply_with(&mut editor, index, &areas, options);
            let report = report.expect("the page is there");
            done.glyphs += report.glyphs;
            done.images += report.images;
            done.paths += report.paths;
            assert_eq!(report.warnings, [], "{what}");
        }
        let written = std::fs::read(out).expect("the output");
        assert!(written == saved(&mut editor), "{what}");
        held(&what, (source, None), out, None);
        let content = format!(
            "  content: {}, {} and {} taken out",
            plural(done.glyphs, "glyph", "glyphs"),
            plural(done.images, "image", "images"),
            plural(done.paths, "path", "paths")
        );
        assert!(lines[1].starts_with(&content), "{what}: {lines:?}");
        done
    }

    /// **`redact` writes what the facade does**, byte for byte: each mode of what becomes of
    /// text and of paths, marked and unmarked, over every fixture and over a page that draws
    /// both.
    #[test]
    fn redact_writes_the_bytes_the_facade_does() {
        let dir = scratch("redact");
        let out = format!("{dir}/out.pdf");
        let texts = [("remove", TextMode::Remove), ("none", TextMode::Keep)];
        let arts = [
            ("covered", LineArtMode::Covered),
            ("touched", LineArtMode::Touched),
            ("none", LineArtMode::Keep),
        ];
        let mut taken = (0, 0);
        for source in sources(&dir) {
            for (text, text_mode) in texts {
                for (art, line_art) in arts {
                    let options = RedactionOptions {
                        text: text_mode,
                        line_art,
                        ..RedactionOptions::default()
                    };
                    let flags = ["--text", text, "--line-art", art];
                    let mark = text_mode == TextMode::Keep;
                    let done = agree((&source, &out), &flags, &options, mark);
                    taken = (taken.0 + done.glyphs, taken.1 + done.paths);
                }
            }
        }
        assert!(taken.0 > 50 && taken.1 > 5, "{taken:?}");
    }

    /// **`redact --images` does with each mode what the facade does**, over every fixture and
    /// over pages that show an image and hide the part of one that is under the rectangle.
    #[test]
    fn redact_does_with_images_what_the_facade_does() {
        let dir = scratch("redact-images");
        let out = format!("{dir}/out.pdf");
        for (mode, images, taken) in [
            ("remove", ImageMode::Remove, 2),
            ("blank", ImageMode::Blank, 2),
            ("unless-invisible", ImageMode::RemoveUnlessInvisible, 1),
            ("none", ImageMode::Keep, 0),
        ] {
            let options = RedactionOptions {
                images,
                ..RedactionOptions::default()
            };
            let files = sources(&dir);
            let done = files
                .iter()
                .map(|source| agree((source, &out), &["--images", mode], &options, true).images);
            assert_eq!(done.collect::<Vec<_>>(), [0, 0, 0, 0, taken], "{mode}");
        }
    }

    /// A scanned page: a picture, and behind it the words of it that nobody sees, with a line
    /// of text that is seen in the same text object.
    fn scanned(dir: &str) -> String {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        let data = [200; 64];
        let gray = ImageData::Gray8 {
            width: 8,
            height: 8,
            data: &data,
        };
        assert!(builder.add_image(b"Im0", &gray));
        for word in ["first", "second"] {
            builder.add_page(200.0, 200.0, |page| {
                let text = format!(
                    "BT /F0 12 Tf 3 Tr 20 150 Td ({word}) Tj 0 -50 Td (below) Tj 0 Tr (seen) Tj ET"
                );
                page.raw(text.as_bytes());
                page.image(b"Im0", 0.0, 120.0, 200.0, 80.0);
            });
        }
        let bytes = builder.finish();
        authored("a picture over its words", &bytes);
        write(dir, "scanned.pdf", &bytes)
    }

    /// **`redact --invisible-text` writes what the facade does**, byte for byte, over every
    /// fixture and over pages that have words nobody sees: of the whole of each page that is
    /// asked for, and of the rectangles where any is given.
    #[test]
    fn redact_takes_out_the_invisible_text_as_the_facade_does() {
        let dir = scratch("redact-invisible");
        let out = format!("{dir}/out.pdf");
        let scan = scanned(&dir);
        let everywhere = || vec![redact::Redaction::everywhere()];
        let above = || vec![area([0.0, 120.0, 200.0, 200.0], false)];
        for (flags, of_page, taken) in [
            (
                &[][..],
                [everywhere(), everywhere()],
                ["the invisible text", "2 pages", "21 glyphs"],
            ),
            (
                &["--page", "2"],
                [vec![], everywhere()],
                ["the invisible text", "1 page", "11 glyphs"],
            ),
            (
                &["--area", "0,120,200,200"],
                [above(), above()],
                ["2 areas", "2 pages", "11 glyphs"],
            ),
        ] {
            let args = [&[&scan, "--out", &out, "--invisible-text"][..], flags].concat();
            let lines = run(&args).expect("it is redacted");
            let [of, pages, glyphs] = taken;
            let said = [
                format!("  {scan}: {of} redacted on {pages}"),
                format!("  content: {glyphs}, 0 images and 0 paths taken out"),
            ];
            assert_eq!(lines[..2], said, "{flags:?}");

            let mut editor = reopen(&scan, None).editor();
            for (index, areas) in of_page.iter().enumerate() {
                if !areas.is_empty() {
                    let done = redact::apply_with(&mut editor, index as u32, areas, &INVISIBLE);
                    assert_eq!(done.expect("the page is there").warnings, []);
                }
            }
            let written = std::fs::read(&out).expect("the output");
            assert!(written == saved(&mut editor), "{flags:?}");
            held("invisible text", (&scan, None), &out, None);
        }

        for source in sources(&dir) {
            run(&[&source, "--out", &out, "--invisible-text"]).expect("it is redacted");
            let before = reopen(&source, None);
            let mut editor = before.editor();
            for index in 0..before.page_count() {
                let done = redact::apply_with(&mut editor, index, &everywhere(), &INVISIBLE);
                assert_eq!(done, Some(RedactionReport::default()), "{source}");
            }
            let written = std::fs::read(&out).expect("the output");
            assert!(written == saved(&mut editor), "{source}");
            held("no invisible text", (&source, None), &out, None);
        }
    }

    /// Rectangles from the flags are on the pages that are named, those of a file on the
    /// pages of their own lines, and what went and what stays is said.
    #[test]
    fn areas_are_on_the_pages_they_name() {
        let dir = scratch("redact-areas");
        let (source, out) = (drawn(&dir), format!("{dir}/out.pdf"));
        let words = |doc: &Document| -> Vec<bool> {
            let text = |index| doc.page(index).expect("a page").text().plain_text();
            let is_there = |(index, word)| text(index).contains(word);
            [(0, "first"), (1, "second")].map(is_there).to_vec()
        };
        let lines = "# what is in confidence\n\n2 55,115,120,135 # the word\n60,85,90,111\n";
        let file = write(&dir, "areas.txt", lines.as_bytes());
        for (args, there, said) in [
            (
                &["--area", "120,135,55,115"][..],
                [false, false],
                [
                    "2 areas redacted on 2 pages",
                    "11 glyphs, 0 images and 0 paths taken out",
                ],
            ),
            (
                &[
                    "--area",
                    "55,115,120,135",
                    "--page",
                    "1",
                    "--area",
                    "0,0,9,9",
                ],
                [false, true],
                [
                    "2 areas redacted on 1 page",
                    "5 glyphs, 0 images and 0 paths taken out",
                ],
            ),
            (
                &["--areas", &file],
                [true, false],
                [
                    "3 areas redacted on 2 pages",
                    "6 glyphs, 0 images and 2 paths taken out, and 2 left that reach past the \
                     rectangles",
                ],
            ),
            (
                &["--areas", &file, "--pages", "2", "--area", "9,9,1,1"],
                [true, false],
                [
                    "3 areas redacted on 1 page",
                    "6 glyphs, 0 images and 1 path taken out, and 1 left that reach past the \
                     rectangles",
                ],
            ),
        ] {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            let lines = run(&args).expect("it is redacted");
            let said = [
                format!("  {source}: {}", said[0]),
                format!("  content: {}", said[1]),
            ];
            assert_eq!(lines[..2], said, "{args:?}");
            assert!(lines[2].starts_with("wrote "), "{lines:?}");
            held("a redacted file", (&source, None), &out, None);
            assert_eq!(words(&reopen(&out, None)), there, "{args:?}");
        }
    }

    /// What is said of a run that nothing measures is the facade's reason, with its page.
    #[test]
    fn what_is_left_is_said_with_why() {
        let dir = scratch("redact-left");
        let mut builder = DocumentBuilder::new();
        for _ in 0..2 {
            builder.add_page(99.0, 99.0, |page| {
                page.raw(b"BT /F9 9 Tf 9 9 Td (left) Tj ET");
            });
        }
        let bytes = builder.finish();
        authored("text in a font there is not", &bytes);
        let source = write(&dir, "unknown.pdf", &bytes);
        let out = format!("{dir}/out.pdf");
        let lines = run(&[&source, "--out", &out, "--area", "0,0,50,50"]).expect("it writes");
        let left = "text in the font /F9 was left whole, 4 bytes of it: nothing is known of the \
                    font, so no glyph of it can be placed";
        let said = [1, 2].map(|page| format!("  page {page}: {left}"));
        assert_eq!(lines[2..4], said);
    }

    /// What cannot be asked is refused by name, and nothing is written then.
    #[test]
    fn what_cannot_be_asked_of_it_is_refused() {
        let dir = scratch("redact-refused");
        let (source, out) = (drawn(&dir), format!("{dir}/out.pdf"));
        let locked = fixture("encrypted-aes256.pdf");
        let file = |name: &str, text: &str| write(&dir, name, text.as_bytes());
        let (flat, listed, past) = (
            file("flat.txt", "1 0,0,9,9\n1 5,5,5,9\n"),
            file("listed.txt", "x 0,0,9,9"),
            file("past.txt", "3 0,0,9,9"),
        );
        let missing = format!("{dir}/none.txt");
        let area = ["--area", "0,0,9,9"];
        for (args, why) in [
            (
                &[source.as_str(), "--out", &out][..],
                "redact needs --area X0,Y0,X1,Y1 or --areas FILE".to_string(),
            ),
            (
                &[&source, area[0], area[1]],
                "redact needs --out FILE".to_string(),
            ),
            (
                &[&source, &source, "--out", &out, area[0], area[1]],
                "redact rewrites one file and was given 2".to_string(),
            ),
            (
                &[&source, "--out", &out, "--area", "0,0,0,9"],
                format!("`--area 0,0,0,9` is not {RECTANGLE}"),
            ),
            (
                &[&source, "--out", &out, "--area", "crop"],
                format!("`--area crop` is not {RECTANGLE}"),
            ),
            (
                &[&source, "--out", &out, "--areas", &flat],
                format!(
                    "{flat}, line 2: `5,5,5,9` is not {RECTANGLE}, which ends a line, with the \
                     pages it is on before it"
                ),
            ),
            (
                &[&source, "--out", &out, "--areas", &past],
                format!("{source} has 2 pages, so there is no page 3"),
            ),
            (
                &[&source, "--out", &out, area[0], area[1], "--pages", "1,3"],
                format!("{source} has 2 pages, so there is no page 3"),
            ),
            (
                &[&source, "--out", &out, area[0], area[1], "--text", "keep"],
                "`--text keep` is not `remove` or `none`".to_string(),
            ),
            (
                &[&source, "--out", &out, area[0], area[1], "--images", "keep"],
                "`--images keep` is not `remove`, `blank`, `unless-invisible` or `none`"
                    .to_string(),
            ),
            (
                &[
                    &source,
                    "--out",
                    &out,
                    area[0],
                    area[1],
                    "--leave",
                    "outline,fonts",
                ],
                format!("`--leave outline,fonts` is not {LIST}"),
            ),
            (
                &[
                    &source,
                    "--out",
                    &out,
                    area[0],
                    area[1],
                    "--line-art",
                    "all",
                ],
                "`--line-art all` is not `covered`, `touched` or `none`".to_string(),
            ),
            (
                &[&source, "--out", &out, area[0], area[1], "--max-ppi", "72"],
                "redact takes no --max-ppi".to_string(),
            ),
            (
                &[&source, "--out", &out, "--invisible-text", "--no-marks"],
                "redact --invisible-text takes no --no-marks".to_string(),
            ),
            (
                &[
                    &source,
                    "--out",
                    &out,
                    "--text",
                    "remove",
                    "--invisible-text",
                ],
                "redact --invisible-text takes no --text".to_string(),
            ),
        ] {
            assert_eq!(run(args), Err(why), "{args:?}");
        }
        let refused = |args: &[&str]| run(args).err().unwrap_or_default();
        let listed = refused(&[&source, "--out", &out, "--areas", &listed]);
        assert!(listed.contains("listed.txt, line 1: "), "{listed}");
        let unread = refused(&[&source, "--out", &out, "--areas", &missing]);
        assert!(
            unread.starts_with(&format!("reading {missing}: ")),
            "{unread}"
        );
        let password = ["--password", "owner-secret"];
        let args = [&[locked.as_str(), "--out", &out][..], &area, &password].concat();
        let decrypted = refused(&args);
        assert!(
            decrypted.starts_with(&format!("{locked} is encrypted")),
            "{decrypted}"
        );
        assert!(!Path::new(&out).exists(), "nothing is written");
    }

    /// The word that [`telling`] shows.
    const WORD: &str = "Quillfoot";

    /// A page that shows [`WORD`] under the rectangle of [`agree`], beside a note, in a
    /// document that says it in every place that `--leave` can name.
    fn telling(dir: &str) -> String {
        let stream = |entries: &str, data: &str| {
            let length = data.len();
            format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
        };
        let content = format!(
            "/P << /MCID 0 /ActualText ({WORD}) >> BDC BT /F0 12 Tf 70 120 Td ({WORD}) Tj ET EMC"
        );
        let objects = [
            format!(
                "<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 6 0 R \
                 /AcroForm << /Fields [10 0 R] /DA (/F0 9 Tf) /DR << /Font << /F0 5 0 R >> >> >> \
                 /Names << /Dests << /Names [({WORD}) [3 0 R /Fit]] >> \
                 /EmbeddedFiles << /Names [(a.txt) 13 0 R] >> >> /Outlines 11 0 R \
                 /PageLabels << /Nums [0 << /P ({WORD} ) /S /D >>] >> >>"
            ),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
                 /StructParents 0 /Resources << /Font << /F0 5 0 R >> >> \
                 /Annots [8 0 R 9 0 R 10 0 R] /LastModified (D:20260101000000Z) \
                 /PieceInfo << /App << /LastModified (D:20260101000000Z) /Private ({WORD}) >> >> >>"
            ),
            stream("", &content),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .into(),
            "<< /Type /StructTreeRoot /K 7 0 R /ParentTree << /Nums [0 [7 0 R]] >> >>".into(),
            format!("<< /Type /StructElem /S /P /P 6 0 R /Pg 3 0 R /ActualText ({WORD}) /K 0 >>"),
            "<< /Type /Annot /Subtype /Text /Rect [80 140 98 158] /Contents (Aside) >>".into(),
            format!("<< /Type /Annot /Subtype /Text /Rect [5 5 23 23] /Contents (Of {WORD}) >>"),
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (whom) /V ({WORD}) \
                 /Rect [5 40 50 55] /DA (/F0 9 Tf) >>"
            ),
            "<< /Type /Outlines /First 12 0 R /Last 12 0 R /Count 1 >>".into(),
            format!("<< /Title (On {WORD}) /Parent 11 0 R /Dest ({WORD}) >>"),
            "<< /Type /Filespec /F (a.txt) /UF (a.txt) /EF << /F 14 0 R >> >>".into(),
            stream("/Type /EmbeddedFile", &format!("What {WORD} wrote.")),
            format!("<< /Title ({WORD}) >>"),
        ];
        let mut file = String::from("%PDF-1.7\n");
        let mut table = String::from("0000000000 65535 f \n");
        for (object, number) in objects.iter().zip(1..) {
            table.push_str(&format!("{:010} 00000 n \n", file.len()));
            file.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        let (at, size) = (file.len(), objects.len() + 1);
        file.push_str(&format!(
            "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R /Info 15 0 R >>\n\
             startxref\n{at}\n%%EOF\n"
        ));
        write(dir, "telling.pdf", file.as_bytes())
    }

    /// The strings of the document at `path` and the data of its streams, each as the letters
    /// in it, of whichever encoding.
    fn strings(path: &str) -> Vec<String> {
        fn letters(bytes: &[u8]) -> String {
            // The other half of each letter in UTF-16.
            let written = bytes.iter().filter(|byte| **byte != 0);
            written.map(|byte| char::from(*byte)).collect()
        }
        fn of(object: &Object, out: &mut Vec<String>) {
            match object {
                Object::String(string) => out.push(letters(&string.bytes)),
                Object::Array(items) => items.iter().for_each(|item| of(item, out)),
                Object::Dict(dict) => dict.iter().for_each(|(_, value)| of(value, out)),
                Object::Stream(stream) => stream.dict.iter().for_each(|(_, value)| of(value, out)),
                _ => {}
            }
        }
        let doc = reopen(path, None);
        let mut out = Vec::new();
        for (at, object) in objects(&doc) {
            of(&object, &mut out);
            let data = doc.cos().stream_decoded(at).unwrap_or_default();
            out.push(letters(&data));
        }
        out
    }

    /// **What the document says elsewhere of what went goes too, with no flag to ask for it**,
    /// as the facade has it go, byte for byte; and each place that `--leave` names stays as it
    /// is, that one alone. What went from each is said.
    #[test]
    fn redact_scrubs_every_place_that_it_is_not_told_to_leave() {
        let dir = scratch("redact-elsewhere");
        let (source, out) = (telling(&dir), format!("{dir}/out.pdf"));
        let area = ["--area", "60,85,240,730"];
        let is_said = || strings(&out).iter().any(|said| said.contains(WORD));
        let notes = || {
            let page = reopen(&out, None).page(0).expect("the page");
            page.annotations().len()
        };

        let lines = run(&[&source, "--out", &out, area[0], area[1]]).expect("it is redacted");
        assert_eq!(
            lines[2],
            "  elsewhere: 1 property list, 1 structure element, 1 private entry, 1 annotation, \
             1 text of an annotation, 1 entry of a field, 1 outline title, 2 destination names, \
             1 attachment, 1 metadata entry and 1 other text scrubbed"
        );
        assert!(!is_said(), "{:?}", strings(&out));
        assert_eq!(notes(), 2);

        for (name, switch) in PLACES {
            let mut options = RedactionOptions::default();
            *switch(&mut options.leave) = true;
            agree((&source, &out), &["--leave", name], &options, true);
            // The note under the rectangle is asked for by where it is, and says another word.
            let is_there = notes() == 3;
            assert_eq!(
                (is_there, is_said()),
                (name == "annotations", name != "annotations")
            );
        }
        for (list, leave) in [
            ("all", Residue::ALL),
            (
                "outline, metadata",
                Residue {
                    outline: true,
                    metadata: true,
                    ..Residue::NONE
                },
            ),
        ] {
            let options = RedactionOptions {
                leave,
                ..RedactionOptions::default()
            };
            agree((&source, &out), &["--leave", list], &options, false);
        }
        let lines = run(&[&source, "--out", &out, area[0], area[1], "--leave", "all"]);
        assert!(lines.expect("it is redacted")[2].starts_with("wrote "));

        // It is of what is seen by nobody as well, whichever of the two is given first.
        for flags in [
            ["--leave", "structure", "--invisible-text"],
            ["--invisible-text", "--leave", "structure"],
        ] {
            let asked = parse(&[&[source.as_str(), "--out", &out][..], &flags].concat());
            let leave = Residue {
                structure: true,
                ..Residue::NONE
            };
            let options = RedactionOptions { leave, ..INVISIBLE };
            assert_eq!(
                asked.expect("the arguments parse").redaction.options,
                options
            );
        }
    }

    /// **Over the fixtures**, with all of each page redacted and nothing else asked for, no
    /// string of the file has a word yet that a page showed.
    #[test]
    fn a_fixture_says_nothing_of_what_went() {
        let dir = scratch("redact-fixtures");
        let out = format!("{dir}/out.pdf");
        let mut scrubbed = 0;
        for source in sources(&dir) {
            let before = reopen(&source, None);
            let mut words = BTreeSet::new();
            for index in 0..before.page_count() {
                let text = before.page(index).expect("a page").text().plain_text();
                let its = text.split(|each: char| !each.is_alphanumeric());
                words.extend(its.filter(|word| word.len() > 3).map(str::to_lowercase));
            }
            assert!(!words.is_empty(), "{source}");
            let lines = run(&[&source, "--out", &out, "--area", "0,0,2000,2000"]);
            let lines = lines.expect("it is redacted");
            scrubbed += usize::from(lines[2].starts_with("  elsewhere: "));
            held("a fixture redacted whole", (&source, None), &out, None);
            for said in strings(&out) {
                let said = said.to_lowercase();
                let left: Vec<&String> = words.iter().filter(|word| said.contains(*word)).collect();
                assert!(left.is_empty(), "{source}: {left:?} in {said}");
            }
        }
        assert!(scrubbed > 1, "some say things elsewhere: {scrubbed}");
    }
}

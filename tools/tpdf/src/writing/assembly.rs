//! `collate`, `overlay` and `impose`, a document put together of pages that were
//! apart, or of the pages of another on sheets of paper; and `split --by`, one
//! taken apart.
//!
//! The facade says how: the order the sides of a stack of sheets have once they
//! are together is [`DuplexScan`]'s, which page is laid on which, where and how
//! large, is [`Overlay`]'s, what stands where on a sheet is said by the layouts of
//! [`tinker_pdf::impose`], and where the pieces of a document are by
//! [`tinker_pdf::split`]. What this adds is opening the files the pages are in and
//! saving the ones they come to.

use tinker_pdf::geometry::{Insets, PaperSize};
use tinker_pdf::impose::{self, Booklet, Grid, Order, Poster, PosterSize, Sheet, Tiles};
use tinker_pdf::overlay::{Overlay, PageMap};
use tinker_pdf::page_ranges::{BackOrder, DuplexScan, PageRanges};
use tinker_pdf::split::{by_blank_pages, by_count, by_outline, by_size};
use tinker_pdf::{Document, WriteOptions};

use super::furniture::{finite, pair, parsed, read, Furniture};
use super::{
    check, needs_out, only_input, open_input, pages, plural, rewrite, save_options, save_to, stem,
    takes, within, write_saved,
};
use crate::{page_list, Options};

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Assembly {
    /// `--backs reversed|forward`: the order the backs were scanned in.
    backs: BackOrder,
    /// `--stamp-pages LIST`: the pages that are laid, one after another.
    laid: Option<PageRanges>,
    /// `--repeat LIST`: the ones that are laid again and again after those.
    repeat: Option<PageRanges>,
    /// `--n-up N`, `--grid CxR`, `--booklet`, `--tiles CxR` or `--poster SIZE`.
    layout: Option<Layout>,
    /// `--paper SIZE`: how large a sheet is.
    paper: Option<PaperSize>,
    /// `--turn auto|never`: whether the paper may be turned.
    turns: Option<bool>,
    /// `--columns-first`.
    columns_first: bool,
    /// `--right-to-left`.
    right_to_left: bool,
    /// `--gap G`, both ways, or `--gap X,Y`, in points.
    gap: Option<[f64; 2]>,
    /// `--border W`, in points.
    border: Option<f64>,
    /// `--overlap W`, in points.
    overlap: Option<f64>,
    /// `--no-marks`.
    no_marks: bool,
    /// `--each N`: the pages of a piece.
    each: Option<u32>,
    /// `--limit SIZE`: how many bytes a piece may have.
    limit: Option<usize>,
}

/// How pages are put on sheets, and what says how many of them.
#[derive(Clone, Copy, Debug)]
enum Layout {
    NUp(u32),
    Grid([u32; 2]),
    Booklet,
    Tiles([u32; 2]),
    Poster(PosterSize),
}

/// The flags a [`Grid`] has.
const GRID: [&str; 11] = [
    "--paper",
    "--turn",
    "--margins",
    "--gap",
    "--columns-first",
    "--right-to-left",
    "--border",
    "--scale",
    "--fit",
    "--cover",
    "--at",
];

impl Layout {
    /// The flag that asks for it, and those that say more of it.
    fn flags(&self) -> (&'static str, &'static [&'static str]) {
        match self {
            Layout::NUp(_) => ("--n-up", &GRID),
            Layout::Grid(_) => ("--grid", &GRID),
            Layout::Booklet => (
                "--booklet",
                &[
                    "--paper",
                    "--margins",
                    "--gap",
                    "--right-to-left",
                    "--border",
                    "--scale",
                    "--fit",
                    "--cover",
                ],
            ),
            Layout::Tiles(_) => ("--tiles", &["--columns-first", "--right-to-left"]),
            Layout::Poster(_) => (
                "--poster",
                &[
                    "--paper",
                    "--turn",
                    "--margins",
                    "--overlap",
                    "--at",
                    "--no-marks",
                ],
            ),
        }
    }
}

impl Assembly {
    /// Reads `flag` if it is one of these, `value` being what gives the
    /// argument after it. Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            // Refused where it is neither: the other order puts every back
            // with a sheet that is not its own.
            "--backs" => {
                let raw = value()?;
                self.backs = match raw.as_str() {
                    "reversed" => BackOrder::Reversed,
                    "forward" => BackOrder::Forward,
                    _ => {
                        return Err(format!(
                            "`--backs {raw}`: the orders are `reversed` and `forward`"
                        ))
                    }
                };
            }
            "--stamp-pages" => self.laid = Some(page_list(flag, &value()?)?),
            "--repeat" => self.repeat = Some(page_list(flag, &value()?)?),
            "--n-up" | "--grid" | "--booklet" | "--tiles" | "--poster" => {
                let several = "a number `CxR` of columns and rows";
                let layout = match flag {
                    "--n-up" => Layout::NUp(read(flag, &value()?, "a number of pages", parsed)?),
                    "--grid" => Layout::Grid(read(flag, &value()?, several, columns_and_rows)?),
                    "--tiles" => Layout::Tiles(read(flag, &value()?, several, columns_and_rows)?),
                    "--poster" => {
                        let what = "how many times as large, a size of paper, or a number `CxR` \
                                    of sheets";
                        Layout::Poster(read(flag, &value()?, what, poster_size)?)
                    }
                    _ => Layout::Booklet,
                };
                let kind = std::mem::discriminant(&layout);
                let had = self.layout.as_ref().map(std::mem::discriminant);
                if had.is_some_and(|had| had != kind) {
                    return Err(
                        "choose one of --n-up, --grid, --booklet, --tiles and --poster".to_string(),
                    );
                }
                self.layout = Some(layout);
            }
            "--paper" => {
                let what = "the name of a size of paper, or `WIDTHxHEIGHT` in `mm`, `in` or `pt`";
                self.paper = Some(read(flag, &value()?, what, paper_size)?);
            }
            "--turn" => {
                let turns = |raw: &str| match raw {
                    "auto" => Some(true),
                    "never" => Some(false),
                    _ => None,
                };
                self.turns = Some(read(flag, &value()?, "`auto` or `never`", turns)?);
            }
            "--columns-first" => self.columns_first = true,
            "--right-to-left" => self.right_to_left = true,
            "--gap" => {
                let gap = |raw: &str| match raw.contains(',') {
                    true => pair(raw, finite),
                    false => finite(raw).map(|gap| [gap; 2]),
                };
                let what = "a length in points, or two `X,Y`";
                self.gap = Some(read(flag, &value()?, what, gap)?);
            }
            "--border" => self.border = Some(read(flag, &value()?, "a width in points", finite)?),
            "--overlap" => self.overlap = Some(read(flag, &value()?, "a width in points", finite)?),
            "--no-marks" => self.no_marks = true,
            "--each" => self.each = Some(read(flag, &value()?, "a number of pages", parsed)?),
            "--limit" => {
                let what = "a number of bytes, or one with KB, MB, GB, KiB, MiB or GiB behind it";
                self.limit = Some(read(flag, &value()?, what, bytes)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The sheets with `pages` of `document` on them as `layout` has them, but
    /// for what else was given, here and among what says how something is laid.
    fn sheets(
        &self,
        layout: Layout,
        laid: &Furniture,
        document: &Document,
        pages: &[u32],
    ) -> Result<Vec<Sheet>, String> {
        let paper = || {
            let (flag, _) = layout.flags();
            let paper = self.paper;
            paper.ok_or_else(|| format!("impose {flag} needs --paper SIZE, the paper it is for"))
        };
        let margins = laid.margins.map(|[left, bottom, right, top]| Insets {
            left,
            bottom,
            right,
            top,
        });
        let order = match self.columns_first {
            true => Order::Columns,
            false => Order::Rows,
        };
        let grid = |usual: Grid| {
            let grid = Grid {
                paper: self.paper,
                turns: self.turns.unwrap_or(usual.turns),
                order,
                right_to_left: self.right_to_left,
                margins: margins.unwrap_or(usual.margins),
                gaps: self.gap.unwrap_or(usual.gaps),
                scale: laid.scale.unwrap_or(usual.scale),
                at: laid.at.unwrap_or(usual.at),
                border: self.border,
                ..usual
            };
            grid.sheets(document, pages)
        };
        let sheets = match layout {
            Layout::NUp(count) => grid(Grid::n_up(count, paper()?)),
            Layout::Grid([columns, rows]) => grid(Grid::of(columns, rows)),
            Layout::Booklet => {
                let usual = Booklet::on(PaperSize::A4);
                let gap = match self.gap {
                    Some([across, up]) if across != up => {
                        return Err(
                            "impose --booklet has one --gap, that between the two pages \
                                    of a side"
                                .to_string(),
                        );
                    }
                    Some([across, _]) => across,
                    None => usual.gap,
                };
                let booklet = Booklet {
                    paper: self.paper,
                    right_to_left: self.right_to_left,
                    margins: margins.unwrap_or(usual.margins),
                    gap,
                    scale: laid.scale.unwrap_or(usual.scale),
                    border: self.border,
                };
                booklet.sheets(document, pages)
            }
            Layout::Tiles([columns, rows]) => {
                let usual = Tiles::of(columns, rows);
                let tiles = Tiles {
                    order,
                    right_to_left: self.right_to_left,
                    ..usual
                };
                tiles.sheets(document, pages)
            }
            Layout::Poster(size) => {
                let usual = Poster::of(size, paper()?);
                let poster = Poster {
                    turns: self.turns.unwrap_or(usual.turns),
                    margins: margins.unwrap_or(usual.margins),
                    overlap: self.overlap.unwrap_or(usual.overlap),
                    at: laid.at.unwrap_or(usual.at),
                    marks: !self.no_marks,
                    ..usual
                };
                poster.sheets(document, pages)
            }
        };
        sheets.map_err(|error| error.to_string())
    }
}

/// A number of bytes, in thousands or in 1024s of them where a unit says so.
fn bytes(raw: &str) -> Option<usize> {
    let units: [(&str, u64); 6] = [
        ("KiB", 1 << 10),
        ("MiB", 1 << 20),
        ("GiB", 1 << 30),
        ("KB", 1_000),
        ("MB", 1_000_000),
        ("GB", 1_000_000_000),
    ];
    let unit = units.into_iter().find_map(|(unit, many)| {
        let at = raw.len().checked_sub(unit.len())?;
        let (number, named) = (raw.get(..at)?, raw.get(at..)?);
        named.eq_ignore_ascii_case(unit).then_some((number, many))
    });
    let Some((number, many)) = unit else {
        return parsed(raw);
    };
    let bytes = finite(number)? * many as f64;
    (bytes >= 0.0).then_some(bytes as usize)
}

/// `CxR`: how many side by side, and how many one above the other.
fn columns_and_rows(raw: &str) -> Option<[u32; 2]> {
    let (columns, rows) = raw.split_once('x')?;
    Some([parsed(columns)?, parsed(rows)?])
}

/// A size of paper by its name, or by its sides and the unit they are in.
fn paper_size(raw: &str) -> Option<PaperSize> {
    let sides = |unit: &str| {
        let (width, height) = raw.strip_suffix(unit)?.split_once('x')?;
        Some((finite(width)?, finite(height)?))
    };
    let metric = sides("mm").map(|(width, height)| PaperSize::millimetres(width, height));
    let inches = || sides("in").map(|(width, height)| PaperSize::inches(width, height));
    let points = || sides("pt").map(|(width, height)| PaperSize { width, height });
    let measured = metric.or_else(inches).or_else(points);
    measured.or_else(|| PaperSize::named(raw))
}

/// How large a poster is: so many times as large as the page, as large as paper,
/// or as large as so many sheets.
fn poster_size(raw: &str) -> Option<PosterSize> {
    if let Some(times) = finite(raw) {
        return Some(PosterSize::Times(times));
    }
    let sheets = columns_and_rows(raw).map(|[columns, rows]| PosterSize::Sheets { columns, rows });
    sheets.or_else(|| paper_size(raw).map(PosterSize::Within))
}

/// `tpdf collate <scan.pdf> [--backs ORDER] --out FILE`, or `tpdf collate
/// <fronts.pdf> <backs.pdf> [--backs ORDER] --out FILE`: the two sides of a
/// stack of sheets, scanned one after the other, put together sheet by sheet.
///
/// One file has every front and after them every back; of two, the first has
/// the fronts. The first is the document that is written, as `merge`'s is: its
/// outline and its destinations go with their pages, and its page labels stay
/// with the places, so a scan that numbers its pages numbers them as they are
/// read.
pub(crate) fn collate(options: &Options) -> Result<Vec<String>, String> {
    takes(options, "collate", &["--backs"])?;
    let out = needs_out(options, "collate", "FILE")?;
    let (first, second) = match options.files.as_slice() {
        [scan] => (scan, None),
        [fronts, backs] => (fronts, Some(backs)),
        files => {
            return Err(format!(
                "collate puts together the sides of one file, or of two, and was given {}",
                files.len()
            ))
        }
    };
    let doc = open_input(first, options)?;
    let mut editor = doc.editor();
    let mut inputs = vec![(first.as_str(), doc.is_encrypted())];
    let write = WriteOptions {
        deduplicate_streams: second.is_some(),
        ..rewrite()
    };
    check(&editor, &write, &inputs, "collating it")?;
    let mut scan = DuplexScan::of(doc.page_count());
    if let Some(second) = second {
        let doc = open_input(second, options)?;
        (scan.fronts, scan.backs) = (scan.fronts + scan.backs, doc.page_count());
        let every: Vec<u32> = (0..scan.backs).collect();
        editor
            .import_pages(doc.cos(), &every, scan.fronts)
            .ok_or_else(|| format!("{second}: its pages could not be imported"))?;
        inputs.push((second.as_str(), doc.is_encrypted()));
        check(&editor, &write, &inputs, "collating it")?;
    }
    scan.order = options.assembly.backs;
    let read = scan
        .collated()
        .map_err(|uneven| format!("{}: {uneven}", inputs[inputs.len() - 1].0))?;
    if !editor.keep_pages(&read) {
        return Err(format!("{first}: its pages could not be put in order"));
    }
    let mut lines = vec![format!(
        "  {}: {}, {} and {}",
        inputs
            .iter()
            .map(|(path, _)| *path)
            .collect::<Vec<_>>()
            .join(" with "),
        pages(read.len()),
        plural(scan.fronts as usize, "front", "fronts"),
        plural(scan.backs as usize, "back", "backs")
    )];
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// `tpdf overlay <file.pdf> --stamp FILE [--stamp-pages LIST] [--repeat LIST]
/// [--pages LIST] --out FILE`: pages of one document laid over all that the
/// pages of another draw, or under it, where and as large as the other flags say
/// ([`Overlay`]).
///
/// Unless a list says otherwise the first page is laid on the first, the second
/// on the second and so on, until either document ends.
pub(crate) fn overlay(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "overlay";
    let flags = [
        "--stamp",
        "--stamp-pages",
        "--repeat",
        "--page",
        "--pages",
        "--over",
        "--under",
        "--scale",
        "--fit",
        "--cover",
        "--at",
        "--offset",
        "--layer",
    ];
    takes(options, COMMAND, &flags)?;
    let given = |flag: &str| options.given.iter().any(|given| given == flag);
    if given("--over") && given("--under") {
        return Err("choose one of --over and --under".to_string());
    }
    let source = options.stamp.as_deref();
    let source = source.ok_or("overlay needs --stamp FILE, whose pages are laid")?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let doing = "laying pages on it";
    let mut inputs = vec![(path, doc.is_encrypted())];
    let mut editor = doc.editor();
    check(&editor, &rewrite(), &inputs, doing)?;
    let laid = open_input(source, options)?;

    let map = PageMap {
        from: options.assembly.laid.clone().unwrap_or_default(),
        to: options.listed.clone().unwrap_or_default(),
        repeat: options.assembly.repeat.clone(),
    };
    let usual = match options.under {
        true => Overlay::under(map),
        false => Overlay::over(map),
    };
    let asked = &options.furniture;
    let overlay = Overlay {
        scale: asked.scale.unwrap_or(usual.scale),
        at: asked.at.unwrap_or(usual.at),
        offset: asked.offset.unwrap_or(usual.offset),
        layer: asked.layer.clone().filter(|name| !name.is_empty()),
        ..usual
    };
    let on = overlay.lay(&mut editor, &laid);
    let on = on.map_err(|e| format!("{path}, with {source}: {e}"))?;
    inputs.push((source, laid.is_encrypted()));
    check(&editor, &rewrite(), &inputs, doing)?;
    let mut lines = vec![format!(
        "  {path}: pages of {source} laid {} {}",
        if options.under { "under" } else { "over" },
        pages(on.len()),
    )];
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// `tpdf impose <file.pdf> --out FILE [--pages LIST]` with one of `--n-up N`,
/// `--grid CxR`, `--booklet`, `--tiles CxR` and `--poster SIZE`, and what else is
/// said of it: the pages on sheets of paper as that layout has them
/// ([`impose::impose`]), each side of a sheet a page of the new document.
pub(crate) fn impose(options: &Options) -> Result<Vec<String>, String> {
    let asked = &options.assembly;
    let layout = asked.layout.ok_or(
        "impose needs one of --n-up N, --grid CxR, --booklet, --tiles CxR and --poster SIZE",
    )?;
    let (flag, more) = layout.flags();
    let own = [&["--page", "--pages", flag], more].concat();
    takes(options, &format!("impose {flag}"), &own)?;
    let out = needs_out(options, "impose", "FILE")?;
    let path = only_input(options, "impose")?;
    let doc = open_input(path, options)?;
    let inputs = [(path, doc.is_encrypted())];
    check(&doc.editor(), &rewrite(), &inputs, "imposing it")?;
    // A page that is named twice stands on the sheets twice.
    let listed = options.listed.clone().unwrap_or_default();
    within(&listed, doc.page_count(), path)?;
    let listed = listed.pages(doc.page_count());
    let failed = |error: String| format!("{path}: {error}");
    let sheets = asked.sheets(layout, &options.furniture, &doc, &listed);
    let sheets = sheets.map_err(failed)?;
    let editor = impose::impose(&doc, &sheets);
    let mut editor = editor.map_err(|error| failed(error.to_string()))?;
    let mut lines = vec![format!(
        "  {path}: {} on {}",
        pages(listed.len()),
        plural(sheets.len(), "side", "sides")
    )];
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// `tpdf split <file.pdf> --out DIR` with `--by count --each N`, `--by outline`,
/// `--by size --limit SIZE` or `--by blank`: a file for each piece the facade parts
/// the document into ([`tinker_pdf::split`]), named after the input and the piece.
///
/// A page of a piece keeps the label it has in the document, where
/// [`super::split`] of a list leaves the labels with the places they are for.
pub(super) fn split_by(options: &Options, by: &str) -> Result<Vec<String>, String> {
    let own: &[&str] = match by {
        "count" => &["--by", "--each"],
        "size" => &["--by", "--limit"],
        "outline" | "blank" => &["--by"],
        _ => {
            return Err(format!(
                "`--by {by}`: a file is split by `count`, `outline`, `size` or `blank`"
            ))
        }
    };
    takes(options, &format!("split --by {by}"), own)?;
    let dir = needs_out(options, "split", "DIR")?;
    let path = only_input(options, "split")?;
    let doc = open_input(path, options)?;
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
    let inputs = [(path, doc.is_encrypted())];
    check(&doc.editor(), &write, &inputs, "splitting it")?;
    let save = save_options(options, write)?;
    let asked = &options.assembly;
    let split = match by {
        "count" => {
            let each = asked.each;
            let each = each.ok_or("split --by count needs --each N, how many pages a piece has")?;
            by_count(&doc, each)
        }
        "size" => {
            let limit = asked.limit;
            let limit =
                limit.ok_or("split --by size needs --limit SIZE, how large a file may be")?;
            by_size(&doc, limit, &save)
        }
        "outline" => by_outline(&doc),
        _ => Ok(by_blank_pages(&doc)),
    };
    let split = split.map_err(|error| format!("{path}: {error}"))?;
    if split.pieces.is_empty() {
        return Err(format!("{path}: there is no page that is not blank"));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("creating {dir}: {e}"))?;

    let mut lines = vec![format!(
        "  {path}: {}, {}",
        pages(doc.page_count()),
        plural(split.pieces.len(), "piece", "pieces")
    )];
    let warnings = split.warnings.iter();
    lines.extend(warnings.map(|warning| format!("  {path}: {warning}")));
    let stem = stem(path);
    for piece in &split.pieces {
        let saved = piece.save(&doc, &save);
        let saved = saved.map_err(|error| format!("{path}: {error}"))?;
        let file = format!("{dir}/{stem}-{}.pdf", piece.name);
        lines.extend(write_saved(&save, &file, piece.pages.len(), &saved)?);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        count_named, facade, fixture, held, parse, pictures, reopen, scratch, texts, write,
        FURNISHED,
    };
    use super::super::{encrypt, rotate};
    use super::*;
    use crate::written_support::authored;
    use tinker_pdf::impose::Scale;
    use tinker_pdf::write::SaveOptions;
    use tinker_pdf::{DestKind, OutlineEntry, Target};
    use tinker_pdf::{DocumentBuilder, ImageData};

    /// What a scanner reads of a side of a sheet.
    fn side(sheet: u32, name: &str) -> String {
        format!("sheet {sheet} {name}")
    }

    /// A scan: a picture for every side, the light of the paper in it that of
    /// its place, with the text a recogniser found laid over it.
    fn scan(dir: &str, name: &str, sides: &[String]) -> String {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for (at, _) in sides.iter().enumerate() {
            let light = 255 - u8::try_from(at).expect("few sides");
            assert!(builder.add_image(
                format!("Im{at}").as_bytes(),
                &ImageData::Gray8 {
                    width: 4,
                    height: 6,
                    data: &[light; 24],
                }
            ));
        }
        for (at, text) in sides.iter().enumerate() {
            builder.add_page(200.0, 300.0, |page| {
                page.image(format!("Im{at}").as_bytes(), 0.0, 0.0, 200.0, 300.0);
                page.text(b"F0", 12.0, 10.0, 50.0, text);
            });
        }
        let bytes = builder.finish();
        authored("a scan of a stack", &bytes);
        write(dir, name, &bytes)
    }

    /// The two sides of a stack of `sheets` as they are read one after the
    /// other, the backs in `order`, the last one there where `whole`; and the
    /// sides as they are read of the sheets.
    fn stack(sheets: u32, order: &str, whole: bool) -> (Vec<String>, Vec<String>, Vec<String>) {
        let backs = 1..=(if whole { sheets } else { sheets - 1 });
        let fronts: Vec<String> = (1..=sheets).map(|sheet| side(sheet, "front")).collect();
        let mut read = Vec::new();
        for sheet in 1..=sheets {
            read.push(side(sheet, "front"));
            if backs.contains(&sheet) {
                read.push(side(sheet, "back"));
            }
        }
        let mut backs: Vec<String> = backs.map(|sheet| side(sheet, "back")).collect();
        if order == "reversed" {
            backs.reverse();
        }
        (fronts, backs, read)
    }

    #[test]
    fn collate_puts_the_sides_of_a_stack_together() {
        let dir = scratch("collate");
        for sheets in [1, 2, 5] {
            for (order, whole) in [
                ("reversed", true),
                ("forward", true),
                ("reversed", false),
                ("forward", false),
            ] {
                let (fronts, backs, read) = stack(sheets, order, whole);
                let what = format!("{sheets} sheets, the backs {order}, whole: {whole}");
                let one = scan(&dir, "one.pdf", &[&fronts[..], &backs[..]].concat());
                let out = format!("{dir}/of-one.pdf");
                let lines = collate(&parse(&[&one, "--backs", order, "--out", &out])).expect(&what);
                let said = |inputs: String| {
                    format!(
                        "  {inputs}: {}, {} and {}",
                        plural(read.len(), "page", "pages"),
                        plural(fronts.len(), "front", "fronts"),
                        plural(backs.len(), "back", "backs")
                    )
                };
                assert_eq!(lines[0], said(one.clone()));
                let together = reopen(&out, None);
                assert_eq!(texts(&together), read, "{what}");
                for page in 0..together.page_count() {
                    assert_eq!(together.page(page).expect("a page").images().len(), 1);
                }
                held(&what, (&one, None), &out, None);
                if backs.is_empty() {
                    continue;
                }

                let first = scan(&dir, "fronts.pdf", &fronts);
                let second = scan(&dir, "backs.pdf", &backs);
                let out = format!("{dir}/of-two.pdf");
                let asked = [&first, &second, "--backs", order, "--out", &out];
                let lines = collate(&parse(&asked)).expect(&what);
                assert_eq!(lines[0], said(format!("{first} with {second}")));
                let together = reopen(&out, None);
                assert_eq!(texts(&together), read, "{what}");
                assert_eq!(
                    count_named(&together, b"Subtype", b"Image"),
                    fronts.len(),
                    "a picture both files have is in the one once"
                );
                held(&what, (&first, None), &out, None);
            }
        }
    }

    /// The order is the one a stack that is turned over comes in, unless
    /// another is asked for.
    #[test]
    fn collate_takes_the_backs_as_a_turned_stack_has_them() {
        let dir = scratch("collate-order");
        let (fronts, backs, read) = stack(3, "reversed", true);
        let source = scan(&dir, "scan.pdf", &[fronts, backs].concat());
        let out = format!("{dir}/out.pdf");
        collate(&parse(&[&source, "--out", &out])).expect("collates");
        assert_eq!(texts(&reopen(&out, None)), read);
        held("a turned stack", (&source, None), &out, None);

        // Six pages of three sheets, with an outline that goes with them.
        let source = fixture("outline-3level.pdf");
        collate(&parse(&[&source, "--out", &out])).expect("collates");
        let read = [1, 6, 2, 5, 3, 4].map(|page| format!("Outline fixture, page {page}"));
        assert_eq!(texts(&reopen(&out, None)), read);
        held("the outline fixture", (&source, None), &out, None);

        let args = ["scan.pdf", "--backs", "up"].map(str::to_string);
        assert_eq!(
            Options::parse(&args).err().as_deref(),
            Some("`--backs up`: the orders are `reversed` and `forward`")
        );
    }

    /// Nothing is written of sides that do not go together, and nothing of what
    /// is not one scan or two.
    #[test]
    fn collate_refuses_what_is_not_the_sides_of_one_stack() {
        let dir = scratch("collate-refused");
        let out = format!("{dir}/out.pdf");
        let (fronts, backs, _) = stack(4, "reversed", true);
        let four = scan(&dir, "four.pdf", &fronts);
        let two = scan(&dir, "two.pdf", &backs[..2]);
        let refused = |args: &[&str]| collate(&parse(args)).expect_err("it is refused");
        assert_eq!(
            refused(&[&four, &two, "--out", &out]),
            format!(
                "{two}: {}",
                DuplexScan {
                    fronts: 4,
                    backs: 2,
                    order: BackOrder::Reversed
                }
                .collated()
                .expect_err("uneven")
            )
        );
        assert!(refused(&[&two, &four, "--out", &out]).starts_with(&format!("{four}: ")));
        assert_eq!(
            refused(&[&four, &two, &two, "--out", &out]),
            "collate puts together the sides of one file, or of two, and was given 3"
        );
        assert_eq!(refused(&[&four]), "collate needs --out FILE");
        let other = refused(&[&four, "--pages", "1", "--out", &out]);
        assert!(other.contains("--pages"), "{other}");
        assert!(rotate(&parse(&[
            &four, "--by", "90", "--backs", "forward", "--out", &out
        ]))
        .is_err());
        assert!(!std::path::Path::new(&out).exists());
    }

    /// What the command lays on the committed files is what the same map, place
    /// and size give through the facade, to the byte, and says on how many pages
    /// it is.
    #[test]
    fn overlay_does_what_the_facade_does() {
        let dir = scratch("overlay");
        let list = |raw: &str| PageRanges::parse(raw).expect("a list");
        type Asked<'a> = (&'a [&'a str], Overlay, fn(u32, u32) -> u32);
        let asked: [Asked<'_>; 3] = [
            (&[], Overlay::over(PageMap::default()), u32::min),
            (
                &[
                    "--under",
                    "--stamp-pages",
                    "last",
                    "--repeat",
                    "1",
                    "--pages",
                    "odd",
                ],
                Overlay::under(PageMap {
                    from: list("last"),
                    to: list("odd"),
                    repeat: Some(list("1")),
                }),
                |pages, _| pages.div_ceil(2),
            ),
            (
                &[
                    "--over", "--repeat", "1", "--scale", "0.5", "--at", "1,0", "--offset",
                    "-9,12.5", "--layer", "Approved",
                ],
                Overlay {
                    scale: Scale::Times(0.5),
                    at: [1.0, 0.0],
                    offset: [-9.0, 12.5],
                    layer: Some("Approved".to_string()),
                    ..Overlay::over(PageMap {
                        repeat: Some(list("1")),
                        ..PageMap::default()
                    })
                },
                |pages, _| pages,
            ),
        ];
        for (name, laid) in FURNISHED.iter().zip(FURNISHED.iter().rev()) {
            let (source, stamp) = (fixture(name), fixture(laid));
            for (at, (args, overlay, on)) in asked.iter().enumerate() {
                let out = format!("{dir}/{at}-{name}");
                let asked = [&[&source, "--stamp", &stamp, "--out", &out], *args].concat();
                let lines = super::overlay(&parse(&asked)).expect("it is laid");
                let (original, from) = (reopen(&source, None), reopen(&stamp, None));
                let on = on(original.page_count(), from.page_count());
                let way = if at == 1 { "under" } else { "over" };
                assert_eq!(
                    lines[0],
                    format!(
                        "  {source}: pages of {stamp} laid {way} {}",
                        pages(on as usize)
                    )
                );

                let mut editor = original.editor();
                let changed = overlay.lay(&mut editor, &from).expect("laid");
                assert_eq!(changed.len(), on as usize);
                let bytes = std::fs::read(&out).expect("it is written");
                assert!(bytes == facade(&mut editor), "{name}, {args:?}");
                held("the file pages are laid on", (&source, None), &out, None);
                // Text in a font that is not there is not seen, and is read.
                let made = reopen(&out, None);
                let is_there =
                    texts(&made) != texts(&original) || pictures(&made) != pictures(&original);
                assert!(is_there, "{name}, {args:?}");
            }
        }
    }

    /// Nothing is written of what cannot be laid, and the list that is wrong is
    /// named.
    #[test]
    fn overlay_refuses_what_it_cannot_lay() {
        let dir = scratch("overlay-refused");
        let out = format!("{dir}/out.pdf");
        let source = fixture("simple-text.pdf");
        // A document that opens without a password, and is encrypted all the same.
        let locked = format!("{dir}/locked.pdf");
        let entropy = write(&dir, "entropy", &[7u8; 48]);
        let lock = [
            "--owner-password",
            "owner",
            "--entropy",
            &entropy,
            "--out",
            &locked,
        ];
        encrypt(&parse(&[&[source.as_str()][..], &lock].concat())).expect("it encrypts");
        let refused = |args: &[&str]| {
            let args = [&[source.as_str()], args, &["--out", &out]].concat();
            super::overlay(&parse(&args)).expect_err("it is refused")
        };
        assert_eq!(
            refused(&[]),
            "overlay needs --stamp FILE, whose pages are laid"
        );
        let both = refused(&["--stamp", &source, "--over", "--under"]);
        assert_eq!(both, "choose one of --over and --under");
        let none = refused(&["--stamp", &source, "--stamp-pages", "7"]);
        assert!(
            none.starts_with(&format!("{source}, with {source}: ")),
            "{none}"
        );
        let other = refused(&["--stamp", &source, "--annotation"]);
        assert!(other.contains("--annotation"), "{other}");
        let open = refused(&["--stamp", &locked]);
        assert!(open.contains(&locked), "{open}");
        assert!(!std::path::Path::new(&out).exists());

        let args = ["a.pdf", "--repeat", "3-1x"].map(str::to_string);
        let wrong = Options::parse(&args).err().expect("no list");
        assert!(wrong.starts_with("`--repeat 3-1x`: "), "{wrong}");
    }

    /// What the command puts on sheets of the committed files is what the same
    /// layout gives through the facade, to the byte, for every layout by itself
    /// and with all that can be said of it.
    #[test]
    fn impose_does_what_the_facade_does() {
        let dir = scratch("impose");
        type Sheets = Box<dyn Fn(&Document, &[u32]) -> Vec<Sheet>>;
        let margins = Insets {
            left: 20.0,
            bottom: 10.0,
            right: 5.5,
            top: 0.0,
        };
        let laid: Vec<(&[&str], Sheets)> = vec![
            (
                &["--n-up", "4", "--paper", "A4"],
                Box::new(|doc, pages| {
                    let grid = Grid::n_up(4, PaperSize::A4);
                    grid.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &[
                    "--n-up",
                    "2",
                    "--paper",
                    "8.5x14in",
                    "--turn",
                    "never",
                    "--margins",
                    "20,10,5.5,0",
                    "--gap",
                    "6,4.5",
                    "--columns-first",
                    "--right-to-left",
                    "--border",
                    "0.5",
                    "--fit",
                    "0.75",
                    "--at",
                    "0,1",
                    "--pages",
                    "last,1",
                ],
                Box::new(move |doc, pages| {
                    let grid = Grid {
                        turns: false,
                        margins,
                        gaps: [6.0, 4.5],
                        order: Order::Columns,
                        right_to_left: true,
                        border: Some(0.5),
                        scale: Scale::Within(0.75),
                        at: [0.0, 1.0],
                        ..Grid::n_up(2, PaperSize::inches(8.5, 14.0))
                    };
                    let pages = [pages[pages.len() - 1], pages[0]];
                    grid.sheets(doc, &pages).expect("sheets")
                }),
            ),
            (
                &["--grid", "2x3"],
                Box::new(|doc, pages| Grid::of(2, 3).sheets(doc, pages).expect("sheets")),
            ),
            (
                &[
                    "--grid", "3x1", "--paper", "a3", "--turn", "auto", "--gap", "7", "--cover",
                ],
                Box::new(|doc, pages| {
                    let grid = Grid {
                        paper: PaperSize::named("A3"),
                        turns: true,
                        gaps: [7.0; 2],
                        scale: Scale::Cover,
                        ..Grid::of(3, 1)
                    };
                    grid.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &["--booklet"],
                Box::new(|doc, pages| {
                    let booklet = Booklet {
                        paper: None,
                        ..Booklet::on(PaperSize::A4)
                    };
                    booklet.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &[
                    "--booklet",
                    "--paper",
                    "210x297mm",
                    "--margins",
                    "20,10,5.5,0",
                    "--gap",
                    "14",
                    "--right-to-left",
                    "--border",
                    "1",
                    "--scale",
                    "0.5",
                ],
                Box::new(move |doc, pages| {
                    let booklet = Booklet {
                        margins,
                        gap: 14.0,
                        right_to_left: true,
                        border: Some(1.0),
                        scale: Scale::Times(0.5),
                        ..Booklet::on(PaperSize::A4)
                    };
                    booklet.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &["--tiles", "2x2", "--columns-first", "--right-to-left"],
                Box::new(|doc, pages| {
                    let tiles = Tiles {
                        order: Order::Columns,
                        right_to_left: true,
                        ..Tiles::of(2, 2)
                    };
                    tiles.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &["--poster", "1.5", "--paper", "letter"],
                Box::new(|doc, pages| {
                    let poster = Poster::of(PosterSize::Times(1.5), PaperSize::LETTER);
                    poster.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &[
                    "--poster",
                    "2x1",
                    "--paper",
                    "300x400pt",
                    "--turn",
                    "never",
                    "--margins",
                    "20,10,5.5,0",
                    "--overlap",
                    "12",
                    "--at",
                    "0,0",
                    "--no-marks",
                ],
                Box::new(move |doc, pages| {
                    let size = PosterSize::Sheets {
                        columns: 2,
                        rows: 1,
                    };
                    let poster = Poster {
                        turns: false,
                        margins,
                        overlap: 12.0,
                        at: [0.0; 2],
                        marks: false,
                        ..Poster::of(
                            size,
                            PaperSize {
                                width: 300.0,
                                height: 400.0,
                            },
                        )
                    };
                    poster.sheets(doc, pages).expect("sheets")
                }),
            ),
            (
                &["--poster", "A2", "--paper", "A4"],
                Box::new(|doc, pages| {
                    let size = PosterSize::Within(PaperSize::named("a2").expect("paper"));
                    let poster = Poster::of(size, PaperSize::A4);
                    poster.sheets(doc, pages).expect("sheets")
                }),
            ),
        ];
        for name in FURNISHED {
            let source = fixture(name);
            let original = reopen(&source, None);
            let every: Vec<u32> = (0..original.page_count()).collect();
            for (at, (args, sheets)) in laid.iter().enumerate() {
                let out = format!("{dir}/{at}-{name}");
                let asked = [&[&source, "--out", &out], *args].concat();
                let lines = super::impose(&parse(&asked)).expect("it is imposed");
                let sheets = sheets(&original, &every);
                let on = match args.contains(&"--pages") {
                    true => 2,
                    false => every.len(),
                };
                let sides = plural(sheets.len(), "side", "sides");
                assert_eq!(lines[0], format!("  {source}: {} on {sides}", pages(on)));

                let editor = tinker_pdf::impose::impose(&original, &sheets);
                let bytes = std::fs::read(&out).expect("it is written");
                let facade = facade(&mut editor.expect("they are drawn"));
                assert!(bytes == facade, "{name}, {args:?}");
                authored("sheets", bytes);
                assert_eq!(reopen(&out, None).page_count() as usize, sheets.len());
            }
        }
    }

    /// Nothing is written where no layout is asked for, or two are, where one
    /// needs paper or has no use for a flag, and where no page fits.
    #[test]
    fn impose_refuses_what_it_cannot_lay_out() {
        let dir = scratch("impose-refused");
        let out = format!("{dir}/out.pdf");
        let source = fixture("outline-3level.pdf");
        let refused = |args: &[&str]| {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            super::impose(&parse(&args)).expect_err("it is refused")
        };
        for (args, says) in [
            (&["--pages", "1"][..], "impose needs one of --n-up N, "),
            (&["--n-up", "4"], "impose --n-up needs --paper SIZE"),
            (&["--poster", "2"], "impose --poster needs --paper SIZE"),
            (
                &["--tiles", "2x2", "--paper", "A4"],
                "impose --tiles takes no --paper",
            ),
            (
                &["--booklet", "--columns-first"],
                "impose --booklet takes no --columns-first",
            ),
            (
                &["--booklet", "--gap", "3,4"],
                "impose --booklet has one --gap, ",
            ),
            (
                &["--grid", "2x2", "--no-marks"],
                "impose --grid takes no --no-marks",
            ),
        ] {
            let error = refused(args);
            assert!(error.contains(says), "{error}");
        }
        for args in [
            &["--grid", "0x2"][..],
            &["--n-up", "2", "--paper", "A6", "--margins", "200"],
            &["--grid", "2x2", "--gap", "-1"],
            &["--tiles", "1x1", "--pages", "99"],
        ] {
            let error = refused(args);
            assert!(error.starts_with(&source), "{error}");
        }
        let locked = fixture("encrypted-aes256.pdf");
        let args = [
            &locked,
            "--password",
            "open-sesame",
            "--booklet",
            "--out",
            &out,
        ];
        let error = super::impose(&parse(&args)).expect_err("it would be written open");
        assert!(error.contains(&locked), "{error}");
        assert!(!std::path::Path::new(&out).exists());

        for (args, says) in [
            (
                &["--n-up", "2", "--booklet"][..],
                "choose one of --n-up, --grid, --booklet, --tiles and --poster",
            ),
            (&["--n-up", "two"], "`--n-up two` is not a number of pages"),
            (
                &["--tiles", "2"],
                "`--tiles 2` is not a number `CxR` of columns and rows",
            ),
            (
                &["--paper", "210x297"],
                "`--paper 210x297` is not the name of a size of paper",
            ),
            (&["--turn", "yes"], "`--turn yes` is not `auto` or `never`"),
            (
                &["--gap", "1,2,3"],
                "`--gap 1,2,3` is not a length in points",
            ),
        ] {
            let args = args.iter().map(|arg| (*arg).to_string());
            let error = Options::parse(&args.collect::<Vec<_>>())
                .err()
                .expect("no such");
            assert!(error.starts_with(says), "{error}");
        }
    }

    /// A size of paper is a name or two sides in a unit, and a poster's size one
    /// of those, a number of times or a number of sheets.
    #[test]
    fn sizes_are_read_as_they_are_meant() {
        assert_eq!(paper_size("A4"), Some(PaperSize::A4));
        assert_eq!(paper_size("210x297mm"), Some(PaperSize::A4));
        assert_eq!(paper_size("8.5x11in"), Some(PaperSize::LETTER));
        let [width, height] = [595.0, 842.0];
        assert_eq!(paper_size("595x842pt"), Some(PaperSize { width, height }));
        for raw in ["", "x", "210x297", "210mm", "mm", "ax4mm", "infx1in", "A11"] {
            assert_eq!(paper_size(raw), None, "{raw}");
        }
        assert_eq!(poster_size("2.5"), Some(PosterSize::Times(2.5)));
        let (columns, rows) = (3, 2);
        assert_eq!(
            poster_size("3x2"),
            Some(PosterSize::Sheets { columns, rows })
        );
        assert_eq!(poster_size("a4"), Some(PosterSize::Within(PaperSize::A4)));
        assert_eq!(
            poster_size("3x2mm").map(|size| matches!(size, PosterSize::Within(_))),
            Some(true)
        );
        assert_eq!(poster_size("large"), None);
    }

    /// Nine pages of which the third and the seventh are blank, with an outline
    /// of three items, two of one title.
    fn bound() -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for number in 1..=9u32 {
            builder.add_page(200.0, 100.0, |page| {
                if number != 3 && number != 7 {
                    page.text(b"F0", 12.0, 10.0, 50.0, &format!("page {number}"));
                }
            });
        }
        let item = |title: &str, page: u32| OutlineEntry {
            title: title.to_string(),
            target: Some(Target::Page {
                index: page,
                view: DestKind::Fit,
            }),
            open: false,
            children: Vec::new(),
            ..OutlineEntry::default()
        };
        let items = vec![item("Part: one", 0), item("Notes", 3), item("Notes", 7)];
        builder.set_outline(items);
        let bytes = builder.finish();
        authored("nine pages in three parts", &bytes);
        bytes
    }

    /// Each way of splitting writes a file for each piece the facade has, with the
    /// facade's bytes and named after it, and no other.
    #[test]
    fn split_by_writes_the_pieces_of_the_facade() {
        let dir = scratch("split-by");
        let source = write(&dir, "bound.pdf", &bound());
        let doc = reopen(&source, None);
        let save = SaveOptions {
            write: WriteOptions {
                garbage_collect: true,
                ..rewrite()
            },
            ..SaveOptions::default()
        };
        let whole = by_count(&doc, 9).expect("one piece").pieces[0].save(&doc, &save);
        let limit = whole.expect("it is written").bytes.len() * 3 / 5;
        let limited = limit.to_string();
        let sized = by_size(&doc, limit, &save).expect("pieces");
        assert!((2..9).contains(&sized.pieces.len()), "{sized:?}");
        for (by, args, split, names) in [
            (
                "count",
                &["--each", "4"][..],
                by_count(&doc, 4).expect("pieces"),
                Some(&["0001-0004", "0005-0008", "0009"][..]),
            ),
            (
                "outline",
                &[],
                by_outline(&doc).expect("pieces"),
                Some(&["Part_ one", "Notes", "Notes (2)"]),
            ),
            ("size", &["--limit", &limited], sized, None),
            (
                "blank",
                &[],
                by_blank_pages(&doc),
                Some(&["0001-0002", "0004-0006", "0008-0009"]),
            ),
        ] {
            let out = format!("{dir}/{by}");
            let asked = [&[&source, "--out", &out, "--by", by], args].concat();
            let lines = super::super::split(&parse(&asked)).expect(by);
            let pieces = plural(split.pieces.len(), "piece", "pieces");
            assert_eq!(lines[0], format!("  {source}: 9 pages, {pieces}"));
            let given: Vec<&str> = split
                .pieces
                .iter()
                .map(|piece| piece.name.as_str())
                .collect();
            if let Some(names) = names {
                assert_eq!(given, names, "{by}");
            }
            for piece in &split.pieces {
                let file = format!("{out}/bound-{}.pdf", piece.name);
                let written = std::fs::read(&file).expect(&file);
                let facade = piece.save(&doc, &save).expect("it is written").bytes;
                assert!(written == facade, "{file}");
                let pages = piece.pages.iter().map(|page| match page {
                    2 | 6 => String::new(),
                    page => format!("page {}", page + 1),
                });
                assert_eq!(
                    texts(&reopen(&file, None)),
                    pages.collect::<Vec<_>>(),
                    "{file}"
                );
                held(&file, (&source, None), &file, None);
            }
            let written = std::fs::read_dir(&out).expect("the directory").count();
            assert_eq!(written, split.pieces.len(), "{by}");
        }
    }

    /// A piece of a file that is committed has the pages it is named for and no
    /// other in it, in the page tree or not.
    #[test]
    fn split_by_leaves_the_other_pages_of_a_fixture_out() {
        let dir = scratch("split-by-fixture");
        let source = fixture("outline-3level.pdf");
        let whole = &[("0001-0006", 1..=6)][..];
        for (args, pieces) in [
            (
                &["outline"][..],
                &[("Part One", 1..=4), ("Part Two", 5..=6)][..],
            ),
            (
                &["count", "--each", "5"],
                &[("0001-0005", 1..=5), ("0006", 6..=6)],
            ),
            (&["size", "--limit", "1MB"], whole),
            (&["blank"], whole),
        ] {
            let out = format!("{dir}/{}", args[0]);
            let asked = [&[&source, "--out", &out, "--by"], args].concat();
            super::super::split(&parse(&asked)).expect(args[0]);
            for (name, pages) in pieces {
                let file = format!("{out}/outline-3level-{name}.pdf");
                let piece = reopen(&file, None);
                let says = pages
                    .clone()
                    .map(|page| format!("Outline fixture, page {page}"));
                let says: Vec<String> = says.collect();
                assert_eq!(texts(&piece), says, "{file}");
                assert_eq!(count_named(&piece, b"Type", b"Page"), says.len(), "{file}");
                held(&file, (&source, None), &file, None);
            }
            let written = std::fs::read_dir(&out).expect("the directory").count();
            assert_eq!(written, pieces.len(), "{}", args[0]);
        }
    }

    /// Nothing is written where the way of splitting is none, lacks what it is
    /// measured by or has no use for a flag, or where there is nothing to split
    /// by.
    #[test]
    fn split_by_refuses_what_it_cannot_split() {
        let dir = scratch("split-by-refused");
        let out = format!("{dir}/pieces");
        let source = fixture("simple-text.pdf");
        let mut blank = DocumentBuilder::new();
        blank.add_page(50.0, 50.0, |_| {});
        let blank = blank.finish();
        authored("a blank page", &blank);
        let blank = write(&dir, "blank.pdf", &blank);
        for (path, args, says) in [
            (
                &source,
                &["--by", "90"][..],
                "`--by 90`: a file is split by `count`",
            ),
            (
                &source,
                &["--by", "count"],
                "split --by count needs --each N",
            ),
            (
                &source,
                &["--by", "size"],
                "split --by size needs --limit SIZE",
            ),
            (
                &source,
                &["--by", "outline", "--each", "2"],
                "split --by outline takes no --each",
            ),
            (
                &source,
                &["--by", "blank", "--pages", "1"],
                "split --by blank takes no --pages",
            ),
            (&source, &["--each", "2"], "split takes no --each"),
            (
                &source,
                &["--by", "outline"],
                "no item of an outline goes to one of the pages",
            ),
            (
                &source,
                &["--by", "count", "--each", "0"],
                "no document can be split by this count",
            ),
            (
                &blank,
                &["--by", "blank"],
                "there is no page that is not blank",
            ),
        ] {
            let args = [&[path.as_str(), "--out", &out], args].concat();
            let error = super::super::split(&parse(&args)).expect_err("it is refused");
            assert!(error.contains(says), "{error}");
        }
        let locked = fixture("encrypted-aes256.pdf");
        let args = [&locked, "--password", "open-sesame", "--by", "blank"];
        let args = [&args[..], &["--out", &out]].concat();
        let error = super::super::split(&parse(&args)).expect_err("it would be written open");
        assert!(error.contains(&locked), "{error}");
        let args = [&source, "--by", "pages", "--out", &out].map(str::to_string);
        let error = Options::parse(&args).err().expect("no way to split");
        assert!(
            error.starts_with("`--by pages` is not a number, nor `count`"),
            "{error}"
        );
        assert!(!std::path::Path::new(&out).exists());
    }

    /// A size is a number of bytes, or one of thousands or of 1024s of them.
    #[test]
    fn a_size_is_read_in_its_unit() {
        for (raw, size) in [
            ("0", Some(0)),
            ("1500", Some(1_500)),
            ("1.5MB", Some(1_500_000)),
            ("10kb", Some(10_000)),
            ("2KiB", Some(2_048)),
            ("0.5 GiB", Some(1 << 29)),
            ("3GB", Some(3_000_000_000)),
            ("1.5", None),
            ("MB", None),
            ("-1MB", None),
            ("10TB", None),
            ("ten", None),
            ("\u{e9}KB", None),
        ] {
            assert_eq!(bytes(raw), size, "{raw}");
        }
    }
}

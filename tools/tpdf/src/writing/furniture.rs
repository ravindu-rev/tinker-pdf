//! `header-footer`, `bates` and `watermark`: what is laid on the pages of a
//! document and can be changed there or taken off again.
//!
//! The facade does it ([`tinker_pdf::pagination`], [`tinker_pdf::bates`],
//! [`tinker_pdf::watermark`]): it draws what is laid, records what that was
//! made from and finds it again. What this adds is what a host has and the
//! engine asks its caller for: the bytes of the fonts and of the file a
//! watermark shows, the name of the file that is written, and the time.

use std::collections::BTreeSet;
use std::path::Path;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use tinker_pdf::bates::{BatesNumbering, BatesRange};
use tinker_pdf::page_ranges::{PageNumber, PageRanges};
use tinker_pdf::pagination::{
    Band, BatesCounter, HeaderFooter, PageSet, Paginated, PaginationError, Parity,
    RecordedHeaderFooter, RecordedStyle, Tokens,
};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::watermark::{
    Carrier, Occasion, RecordedSource, RecordedWatermark, Scale, Watermark, WatermarkError,
    WatermarkSource, Watermarked,
};
use tinker_pdf::{Artwork, Date, Document, StampPlacement};

use super::{
    check, needs_out, only_input, open_input, pages, plural, rewrite, save_to, takes, within,
};
use crate::{Options, BUNDLED};

/// The flags of this module's commands, as they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct Furniture {
    /// `--font FILE`, once for each, the first choice first.
    fonts: Vec<String>,
    /// `--size N`, in points.
    size: Option<f64>,
    /// `--color RRGGBB`.
    color: Option<[f64; 3]>,
    /// `--margins N` or `--margins LEFT,BOTTOM,RIGHT,TOP`, in points.
    pub(super) margins: Option<[f64; 4]>,
    /// `--date YYYY-MM-DD`, or with a time after a `T`.
    date: Option<Date>,
    /// `--odd` or `--even`.
    parity: Option<Parity>,
    /// `--start N`: the number of the first page.
    start: Option<u32>,
    /// `--header-left`, `--header-center` and `--header-right`.
    header: [Option<String>; 3],
    /// `--footer-left`, `--footer-center` and `--footer-right`.
    footer: [Option<String>; 3],
    /// `--prefix TEXT` and `--suffix TEXT`.
    prefix: Option<String>,
    suffix: Option<String>,
    /// `--digits N`.
    digits: Option<u8>,
    /// `--from N`: the Bates number of the first page.
    from: Option<u64>,
    /// `--text TEXT`: what a watermark says.
    text: Option<String>,
    /// `--scale X`, `--fit X` or `--cover`.
    pub(super) scale: Option<Scale>,
    /// `--rotate DEGREES`, against the clock.
    rotate: Option<f64>,
    /// `--at X,Y`, as parts of the page, and `--offset X,Y`, in points.
    pub(super) at: Option<[f64; 2]>,
    pub(super) offset: Option<[f64; 2]>,
    /// `--opacity X`, from 0 to 1.
    opacity: Option<f64>,
    /// `--layer NAME`, an empty one for no layer.
    pub(super) layer: Option<String>,
    /// `--when always|view|print`.
    pub(crate) when: Option<Occasion>,
    /// `--update` or `--remove`.
    update: bool,
    remove: bool,
}

/// The flags that say what is laid.
const LAID: [&str; 12] = [
    "--header-left",
    "--header-center",
    "--header-right",
    "--footer-left",
    "--footer-center",
    "--footer-right",
    "--font",
    "--size",
    "--color",
    "--margins",
    "--date",
    "--start",
];

/// The flags that say how a Bates number is written.
const NUMBERED: [&str; 4] = ["--prefix", "--suffix", "--digits", "--from"];

/// The flags that say what a watermark shows, where and how.
const MARKED: [&str; 19] = [
    "--text",
    "--font",
    "--size",
    "--color",
    "--stamp",
    "--stamp-page",
    "--scale",
    "--fit",
    "--cover",
    "--rotate",
    "--at",
    "--offset",
    "--opacity",
    "--over",
    "--under",
    "--annotation",
    "--layer",
    "--when",
    "--date",
];

/// The flags that say on which pages.
const PAGES: [&str; 4] = ["--page", "--pages", "--odd", "--even"];

impl Furniture {
    /// Reads `flag` if it is one of these, `value` being what gives the
    /// argument after it. Returns whether it is.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        mut value: impl FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--font" => self.fonts.push(value()?),
            "--size" => self.size = Some(read(flag, &value()?, "a size in points", size)?),
            "--color" => self.color = Some(read(flag, &value()?, "a colour `RRGGBB`", color)?),
            "--margins" => {
                let what = "a margin, or four `LEFT,BOTTOM,RIGHT,TOP`, in points";
                self.margins = Some(read(flag, &value()?, what, margins)?);
            }
            "--date" => {
                let what = "a date `YYYY-MM-DD`, or a date and a time `YYYY-MM-DDThh:mm:ss`";
                self.date = Some(read(flag, &value()?, what, date)?);
            }
            "--odd" | "--even" => {
                let parity = match flag {
                    "--odd" => Parity::Odd,
                    _ => Parity::Even,
                };
                if self.parity.is_some_and(|had| had != parity) {
                    return Err("choose one of --odd and --even".to_string());
                }
                self.parity = Some(parity);
            }
            "--start" => self.start = Some(read(flag, &value()?, "a page number", parsed)?),
            "--prefix" => self.prefix = Some(value()?),
            "--suffix" => self.suffix = Some(value()?),
            "--digits" => self.digits = Some(read(flag, &value()?, "a number of digits", parsed)?),
            "--from" => self.from = Some(read(flag, &value()?, "a Bates number", parsed)?),
            "--text" => self.text = Some(value()?),
            "--scale" | "--fit" | "--cover" => {
                let what = "a number above nothing";
                let scale = match flag {
                    "--scale" => Scale::Times(read(flag, &value()?, what, size)?),
                    "--fit" => Scale::Within(read(flag, &value()?, what, size)?),
                    _ => Scale::Cover,
                };
                let kind = std::mem::discriminant(&scale);
                let had = self.scale.as_ref().map(std::mem::discriminant);
                if had.is_some_and(|had| had != kind) {
                    return Err("choose one of --scale, --fit and --cover".to_string());
                }
                self.scale = Some(scale);
            }
            "--rotate" => self.rotate = Some(read(flag, &value()?, "a turn in degrees", finite)?),
            "--at" => {
                let what = "two parts `X,Y` of the page, from 0 to 1";
                self.at = Some(read(flag, &value()?, what, |raw| pair(raw, part))?);
            }
            "--offset" => {
                let what = "a way `X,Y` in points";
                self.offset = Some(read(flag, &value()?, what, |raw| pair(raw, finite))?);
            }
            "--opacity" => self.opacity = Some(read(flag, &value()?, "a part from 0 to 1", part)?),
            // Which of them was given is read with `--under`, which `stamp` has
            // too.
            "--over" | "--annotation" => {}
            "--layer" => self.layer = Some(value()?),
            "--when" => {
                self.when = Some(read(flag, &value()?, "`always`, `view` or `print`", when)?);
            }
            "--update" | "--remove" => {
                self.update |= flag == "--update";
                self.remove |= flag == "--remove";
                if self.update && self.remove {
                    return Err("choose one of --update and --remove".to_string());
                }
            }
            _ => {
                let band = match flag.strip_prefix("--header-") {
                    Some(place) => Some((&mut self.header, place)),
                    None => flag
                        .strip_prefix("--footer-")
                        .map(|place| (&mut self.footer, place)),
                };
                let at = |place: &str| ["left", "center", "right"].iter().position(|p| *p == place);
                let text = band.and_then(|(band, place)| band.get_mut(at(place)?));
                match text {
                    Some(text) => *text = Some(value()?),
                    None => return Ok(false),
                }
            }
        }
        Ok(true)
    }

    /// Whether any text was given.
    fn has_texts(&self) -> bool {
        self.header.iter().chain(&self.footer).any(Option::is_some)
    }

    /// What the texts of `command` are set in: as `had`, but for the size and
    /// the fonts that were given.
    fn style(&self, command: &str, had: Option<&RecordedStyle>) -> Result<TextStyle, String> {
        let fonts = self.fonts.iter().map(|name| font(name));
        let fonts = fonts.collect::<Result<Vec<TextFont>, String>>()?;
        let needs = |what: &str| format!("{command} needs {what}");
        let first = fonts
            .first()
            .ok_or_else(|| needs("--font FILE, the face to set its text in"))?;
        let size = self.size.or(had.map(|had| had.size));
        let mut style = TextStyle::new(first, size.ok_or_else(|| needs("--size N, in points"))?);
        if let Some(had) = had {
            style.direction = had.direction;
            style.leading = had.leading;
        }
        style.fonts = fonts;
        Ok(style)
    }

    /// `settings`, but for what was given, for the file that is written as
    /// `out`.
    fn change(&self, settings: &mut HeaderFooter, out: &str) {
        for (texts, band) in [
            (&self.header, &mut settings.header),
            (&self.footer, &mut settings.footer),
        ] {
            let places = [&mut band.left, &mut band.center, &mut band.right];
            for (given, text) in texts.iter().zip(places) {
                if let Some(given) = given {
                    given.clone_into(text);
                }
            }
        }
        settings.margins = self.margins.unwrap_or(settings.margins);
        settings.color = self.color.or(settings.color);
        let tokens = &mut settings.tokens;
        tokens.file = Some(file_name(out));
        tokens.date = self.date.unwrap_or(tokens.date);
        tokens.start = self.start.or(tokens.start);
    }

    /// The Bates numbers asked for: at the right side of the foot, or in the
    /// texts that were given.
    fn numbering(&self) -> BatesNumbering {
        let usual = BatesCounter::default();
        let counter = BatesCounter {
            prefix: self.prefix.clone().unwrap_or(usual.prefix),
            suffix: self.suffix.clone().unwrap_or(usual.suffix),
            digits: self.digits.unwrap_or(usual.digits),
            start: self.from.unwrap_or(usual.start),
        };
        let mut numbering = BatesNumbering::new(counter, now());
        if self.has_texts() {
            numbering.texts.footer = Band::default();
        }
        numbering
    }

    /// What was given for the watermark that shows `had` now to show, or for a
    /// new one: `None` for nothing, so that one there is shows what it does.
    fn shows(
        &self,
        options: &Options,
        command: &str,
        had: Option<&RecordedSource>,
    ) -> Result<Option<Shows>, String> {
        let styled = !self.fonts.is_empty() || self.size.is_some() || self.color.is_some();
        let Some(file) = &options.stamp else {
            if options.given.iter().any(|flag| flag == "--stamp-page") {
                return Err("--stamp-page is a page of --stamp FILE".to_string());
            }
            if self.text.is_none() && !styled {
                return Ok(None);
            }
            let (text, style, color) = match had {
                Some(RecordedSource::Text { text, style, color }) => {
                    (Some(text), Some(style), *color)
                }
                _ => (None, None, None),
            };
            let text = self.text.as_ref().or(text);
            let text = text.ok_or("--font, --size and --color are for a text: give --text")?;
            return Ok(Some(Shows::Text {
                text: text.clone(),
                style: self.style(command, style)?,
                color: self.color.or(color),
            }));
        };
        if self.text.is_some() || styled {
            return Err(
                "--text, with --font, --size and --color, is one thing to show and --stamp \
                 another: choose one"
                    .to_string(),
            );
        }
        let doc = open_input(file, options)?;
        let page = options.stamp_page;
        let shown = PageNumber::FromStart(page.saturating_add(1));
        within(&PageRanges::from(shown), doc.page_count(), file)?;
        let artwork = Artwork::page(&doc, page);
        let artwork =
            artwork.ok_or_else(|| format!("{file}: page {} is none to show", page + 1))?;
        Ok(Some(Shows::Artwork(artwork)))
    }

    /// `settings`, but for what was given. The date is always that of the
    /// change.
    fn mark(&self, options: &Options, settings: &mut Watermark) -> Result<(), String> {
        let given = |flag: &str| options.given.iter().any(|given| given == flag);
        let (placement, layer) = match &settings.carrier {
            Carrier::Content { placement, layer } => (Some(*placement), layer.clone()),
            Carrier::Annotation => (None, None),
        };
        let placement = match ["--over", "--under", "--annotation"].map(given) {
            [false, false, false] => placement,
            [true, false, false] => Some(StampPlacement::Over),
            [false, true, false] => Some(StampPlacement::Under),
            [false, false, true] => None,
            _ => return Err("choose one of --over, --under and --annotation".to_string()),
        };
        let layer = match &self.layer {
            Some(name) => Some(name.clone()).filter(|name| !name.is_empty()),
            None => layer,
        };
        settings.carrier = match placement {
            Some(placement) => Carrier::Content { placement, layer },
            None if self.layer.is_some() => {
                return Err(
                    "an annotation is in no layer: --layer is for --over and --under".into(),
                )
            }
            None => Carrier::Annotation,
        };
        settings.occasion = self.when.unwrap_or(settings.occasion);
        settings.scale = self.scale.unwrap_or(settings.scale);
        settings.rotation = self.rotate.unwrap_or(settings.rotation);
        settings.at = self.at.unwrap_or(settings.at);
        settings.offset = self.offset.unwrap_or(settings.offset);
        settings.opacity = self.opacity.unwrap_or(settings.opacity);
        settings.date = self.date.unwrap_or_else(now);
        Ok(())
    }

    /// The document at `path`, which is to be written anew after `doing` what
    /// it is opened for, and the pages of it that are asked for.
    fn opened(
        &self,
        options: &Options,
        path: &str,
        doing: &str,
    ) -> Result<(Document, PageSet), String> {
        let doc = open_input(path, options)?;
        let inputs = [(path, doc.is_encrypted())];
        check(&doc.editor(), &rewrite(), &inputs, doing)?;
        let set = self.pages(options, doc.page_count(), path)?;
        Ok((doc, set))
    }

    /// The pages asked for, in a document of `count`: every one where
    /// nothing is said.
    fn pages(&self, options: &Options, count: u32, path: &str) -> Result<PageSet, String> {
        let mut set = PageSet::default();
        if let Some(list) = &options.listed {
            within(list, count, path)?;
            set = list
                .run(count)
                .ok_or("the pages are numbered as one run: give --pages one range")?;
        }
        if let Some(parity) = self.parity {
            if ![Parity::All, parity].contains(&set.parity) {
                return Err(
                    "--pages names the pages on the other side: leave out --odd or \
                            --even"
                        .to_string(),
                );
            }
            set.parity = parity;
        }
        Ok(set)
    }
}

/// `tpdf header-footer <file.pdf> --header-left TEXT... --font FILE --size N
/// --out FILE`: up to three texts at the top of the pages and three at their
/// foot, each with tokens for what differs from page to page ([`Tokens`]).
///
/// `--update` changes those the file has in what is given and in nothing
/// else, and `--remove` takes them off: every one there is, or those that are
/// on none but the pages given. What the file has is what
/// [`HeaderFooter::recorded`] finds, which is what this command and other
/// callers of the engine put there; a file with none is refused, since what
/// another program drew is still on its pages.
pub(crate) fn header_footer(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "header-footer";
    let asked = &options.furniture;
    match asked.remove {
        true => takes(options, COMMAND, &[&PAGES[..], &["--remove"]].concat())?,
        false => takes(
            options,
            COMMAND,
            &[&LAID[..], &PAGES, &["--update"]].concat(),
        )?,
    }
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    if !asked.has_texts() && !asked.update && !asked.remove {
        return Err(format!(
            "{COMMAND} needs a text: --header-left, --header-center, --header-right, \
             --footer-left, --footer-center or --footer-right; or --update or --remove"
        ));
    }
    let (doc, set) = asked.opened(options, path, "changing its headers")?;
    let mut editor = doc.editor();
    let laid = |laid: Result<Paginated, PaginationError>, done: &str| match laid {
        Ok(laid) => {
            let on = pages(laid.pages.len());
            let first = format!("  {path}: {done} {on}");
            Ok(said(first, &laid.without_room, &laid.missing))
        }
        Err(e) => Err(format!("{path}: {e}")),
    };

    let mut lines = Vec::new();
    if asked.update || asked.remove {
        let recorded = HeaderFooter::recorded(&editor);
        let on = |had: &RecordedHeaderFooter| had.pages.clone();
        for had in on_alone(recorded, on, set, path, "header or footer", COMMAND)? {
            if asked.remove {
                lines.push(format!("  {path}: taken off {}", pages(had.pages.len())));
                had.remove(&mut editor);
                continue;
            }
            let mut settings = had.settings.clone();
            asked.change(&mut settings, out);
            let style = asked.style(COMMAND, Some(&had.style))?;
            lines.extend(laid(
                had.replace(&mut editor, &settings, &style),
                "changed on",
            )?);
        }
    } else {
        let mut settings = HeaderFooter::new(Tokens::new(now()));
        settings.tokens.pages = set;
        asked.change(&mut settings, out);
        let style = asked.style(COMMAND, None)?;
        lines.extend(laid(settings.add(&mut editor, &style), "put on")?);
    }
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// `tpdf bates <a.pdf> <b.pdf>... --font FILE --size N --out DIR`: a number on
/// every page of the files, which runs on from each to the next in the order
/// they are given ([`BatesNumbering`]). Each file is written to DIR under its
/// own name, and the first and the last number it got are said, and after all
/// of them the number the next page would get, for `--from`.
///
/// The number stands at the right side of the foot, or where a text that is
/// given has it. `--remove` takes off again what [`BatesNumbering::recorded`]
/// finds, and leaves the pages as they were.
///
/// Every file is opened, and what would be refused is, before any is written:
/// a set of which some files have their numbers and some do not is no use.
/// What fails afterwards says how far it came.
pub(crate) fn bates(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "bates";
    let asked = &options.furniture;
    match asked.remove {
        true => takes(options, COMMAND, &[&PAGES[..], &["--remove"]].concat())?,
        false => takes(options, COMMAND, &[&LAID[..], &NUMBERED, &PAGES].concat())?,
    }
    let dir = needs_out(options, COMMAND, "DIR")?;
    let files = each_into(dir, &options.files)?;
    let style = match asked.remove {
        true => None,
        false => Some(asked.style(COMMAND, None)?),
    };
    let doing = "numbering its pages";
    let has = |doc: &Document, set, path| {
        let recorded = BatesNumbering::recorded(&doc.editor());
        let on = |had: &RecordedHeaderFooter| had.pages.clone();
        on_alone(recorded, on, set, path, "Bates number", COMMAND)
    };
    for (path, _) in &files {
        let (doc, set) = asked.opened(options, path, doing)?;
        if asked.remove {
            has(&doc, set, path)?;
        }
    }

    let mut numbering = asked.numbering();
    let mut lines = Vec::new();
    for (written, (path, out)) in files.iter().enumerate() {
        let from = numbering.counter.start;
        let mut one = || {
            let (doc, set) = asked.opened(options, path, doing)?;
            let mut editor = doc.editor();
            let mut lines = Vec::new();
            match &style {
                Some(style) => {
                    asked.change(&mut numbering.texts, out);
                    numbering.texts.tokens.pages = set;
                    let range = numbering.number(&mut editor, style);
                    let range = range.map_err(|e| format!("{path}: {e}"))?;
                    let laid = &range.laid;
                    let first = numbers(path, &range);
                    lines.extend(said(first, &laid.without_room, &laid.missing));
                }
                None => {
                    for had in has(&doc, set, path)? {
                        lines.push(format!("  {path}: taken off {}", pages(had.pages.len())));
                        had.remove(&mut editor);
                    }
                }
            }
            std::fs::create_dir_all(dir).map_err(|e| format!("creating {dir}: {e}"))?;
            lines.extend(save_to(options, &mut editor, out, rewrite())?);
            Ok::<Vec<String>, String>(lines)
        };
        lines.extend(one().map_err(|e| {
            let before = plural(written, "file before it is", "files before it are");
            match (written, &style) {
                (0, _) => e,
                (_, None) => format!("{e}; the {before} written to {dir}"),
                (_, Some(_)) => format!(
                    "{e}; the {before} written to {dir}, and the numbers go on with --from {from}"
                ),
            }
        })?);
    }
    if style.is_some() {
        let next = &numbering.counter;
        let bears = next.text(next.start);
        lines.push(format!(
            "  the next number is {bears}, --from {}",
            next.start
        ));
    }
    Ok(lines)
}

/// The numbers the pages of `path` got.
fn numbers(path: &str, range: &BatesRange) -> String {
    let on = pages(range.laid.pages.len());
    match (range.numbers.is_empty(), range.first == range.last) {
        (true, _) => format!("  {path}: none of its pages is to have a number"),
        (_, true) => format!("  {path}: {} on {on}", range.first),
        _ => format!("  {path}: {} to {} on {on}", range.first, range.last),
    }
}

/// Where each of `files` is written: into `dir`, under its own name. Refused
/// where that is one name for two of them, on a system that takes a capital
/// for a small letter too, or where it is the file itself.
fn each_into<'a>(dir: &str, files: &'a [String]) -> Result<Vec<(&'a str, String)>, String> {
    let mut seen = BTreeSet::new();
    let into = files.iter().map(|path| {
        let name = file_name(path);
        let out = format!("{dir}/{name}");
        if !seen.insert(name.to_lowercase()) {
            return Err(format!(
                "{path}: another of the files is named {name}, and both would be written to {out}"
            ));
        }
        let real = |path: &str| std::fs::canonicalize(path).ok();
        if real(path).is_some_and(|path| Some(path) == real(&out)) {
            return Err(format!(
                "{path} is in {dir} itself, and would be written over"
            ));
        }
        Ok((path.as_str(), out))
    });
    into.collect()
}

/// What a watermark is to show.
enum Shows {
    Text {
        text: String,
        style: TextStyle,
        color: Option<[f64; 3]>,
    },
    Artwork(Artwork),
}

impl Shows {
    fn source(&self) -> WatermarkSource<'_> {
        match self {
            Shows::Text { text, style, color } => WatermarkSource::Text {
                text,
                style,
                color: *color,
            },
            Shows::Artwork(artwork) => WatermarkSource::Artwork(artwork),
        }
    }
}

/// `tpdf watermark <file.pdf> --text TEXT --font FILE --size N --out FILE`, or
/// with `--stamp FILE` a page of another document, an SVG or a picture: drawn
/// over what the pages draw or under it, where and as large as the other flags
/// say ([`Watermark`]).
///
/// `--update` changes those the file has in what is given and in nothing else,
/// so that one shows what it did unless `--text` or `--stamp` is given, and
/// `--remove` takes them off: every one there is, or those that are on none
/// but the pages given. What the file has is what [`Watermark::recorded`]
/// finds, as with [`header_footer`].
pub(crate) fn watermark(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "watermark";
    let asked = &options.furniture;
    match asked.remove {
        true => takes(options, COMMAND, &[&PAGES[..], &["--remove"]].concat())?,
        false => takes(
            options,
            COMMAND,
            &[&MARKED[..], &PAGES, &["--update"]].concat(),
        )?,
    }
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doing = "changing its watermarks";
    let (doc, set) = asked.opened(options, path, doing)?;
    let mut editor = doc.editor();
    let laid = |laid: Result<Watermarked, WatermarkError>, done: &str| match laid {
        Ok(laid) => {
            let on = pages(laid.pages.len());
            Ok(said(format!("  {path}: {done} {on}"), &[], &laid.missing))
        }
        Err(e) => Err(format!("{path}: {e}")),
    };

    let mut lines = Vec::new();
    if asked.update || asked.remove {
        let recorded = Watermark::recorded(&editor);
        let on = |had: &RecordedWatermark| had.pages.clone();
        for had in on_alone(recorded, on, set, path, "watermark", COMMAND)? {
            if asked.remove {
                lines.push(format!("  {path}: taken off {}", pages(had.pages.len())));
                had.remove(&mut editor);
                continue;
            }
            let mut settings = had.settings.clone();
            asked.mark(options, &mut settings)?;
            let shows = asked.shows(options, COMMAND, Some(&had.shows))?;
            let source = shows.as_ref().map(Shows::source);
            lines.extend(laid(
                had.replace(&mut editor, &settings, source),
                "changed on",
            )?);
        }
    } else {
        let mut settings = Watermark::new(now());
        settings.pages = set;
        asked.mark(options, &mut settings)?;
        let shows = asked.shows(options, COMMAND, None)?.ok_or_else(|| {
            format!(
                "{COMMAND} needs something to show: --text TEXT or --stamp FILE; or --update or \
                 --remove"
            )
        })?;
        lines.extend(laid(settings.add(&mut editor, shows.source()), "put on")?);
    }
    // An encrypted file was refused when it was opened, so what would be
    // written decrypted now is what `--stamp` shows.
    let stamp = options.stamp.as_deref().unwrap_or(path);
    check(&editor, &rewrite(), &[(stamp, true)], doing)?;
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// Those of `recorded`, each a `what` that `command` puts on a file, that are
/// `on` none but the pages of `set`. Refused where `path` has none.
fn on_alone<T>(
    mut recorded: Vec<T>,
    on: impl Fn(&T) -> Vec<u32>,
    set: PageSet,
    path: &str,
    what: &str,
    command: &str,
) -> Result<Vec<T>, String> {
    recorded.retain(|had| on(had).into_iter().all(|page| set.contains(page)));
    match recorded.is_empty() {
        true => Err(format!(
            "{path} has no {what} that `tpdf {command}` put on these pages alone"
        )),
        false => Ok(recorded),
    }
}

/// `first`, what was done to a file's pages, and what could not be: the pages
/// `without_room` for it, and the characters no font has.
fn said(first: String, without_room: &[u32], missing: &[char]) -> Vec<String> {
    let mut lines = vec![first];
    let listed = |items: Vec<String>| items.join(", ");
    if !without_room.is_empty() {
        let numbers = without_room.iter().map(|page| (page + 1).to_string());
        let numbers = listed(numbers.collect());
        lines.push(format!("  no room between the margins of page {numbers}"));
    }
    if !missing.is_empty() {
        let named = missing.iter();
        let named = named.map(|c| format!("`{c}` (U+{:04X})", u32::from(*c)));
        let named = listed(named.collect());
        lines.push(format!("  no --font has a glyph for {named}"));
    }
    lines
}

/// What `--font` names: a file, or the sans serif face this build carries.
fn font(name: &str) -> Result<TextFont, String> {
    let bytes = match name {
        BUNDLED => bundled()?,
        path => std::fs::read(path).map_err(|e| format!("--font {path}: {e}"))?,
    };
    TextFont::new(bytes).map_err(|e| format!("--font {name}: {e}"))
}

/// The face a build with `bundled-fonts` draws Helvetica in.
#[cfg(feature = "bundled-fonts")]
fn bundled() -> Result<Vec<u8>, String> {
    use tinker_pdf::{fonts::BundledFonts, FontProvider, FontRequest};
    let request = FontRequest {
        base_font: "Helvetica".to_string(),
        ..FontRequest::default()
    };
    let face = BundledFonts.substitute(&request);
    face.map(|face| face.to_vec())
        .ok_or_else(|| "--font bundled: this build carries no such face".to_string())
}

/// Refused in a build with no faces, as `--fonts bundled` is.
#[cfg(not(feature = "bundled-fonts"))]
fn bundled() -> Result<Vec<u8>, String> {
    Err(
        "--font bundled: this build carries no faces. Rebuild with `--features bundled-fonts`, \
         or name a file"
            .to_string(),
    )
}

/// The name of the file at `path`, without where it is.
fn file_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(
        || path.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `raw`, which `flag` was given, as `reads` reads it.
pub(crate) fn read<T>(
    flag: &str,
    raw: &str,
    what: &str,
    reads: impl FnOnce(&str) -> Option<T>,
) -> Result<T, String> {
    reads(raw).ok_or_else(|| format!("`{flag} {raw}` is not {what}"))
}

pub(super) fn parsed<T: FromStr>(raw: &str) -> Option<T> {
    raw.parse().ok()
}

pub(super) fn finite(raw: &str) -> Option<f64> {
    parsed(raw.trim()).filter(|number: &f64| number.is_finite())
}

fn size(raw: &str) -> Option<f64> {
    finite(raw).filter(|size| *size > 0.0)
}

/// One margin for the four sides, or each side's.
fn margins(raw: &str) -> Option<[f64; 4]> {
    let read: Option<Vec<f64>> = raw.split(',').map(finite).collect();
    match read?.as_slice() {
        [all] => Some([*all; 4]),
        [left, bottom, right, top] => Some([*left, *bottom, *right, *top]),
        _ => None,
    }
}

/// A number from nothing to one.
fn part(raw: &str) -> Option<f64> {
    finite(raw).filter(|part| (0.0..=1.0).contains(part))
}

/// Two of what `reads` reads, with a comma between.
pub(super) fn pair(raw: &str, reads: impl Fn(&str) -> Option<f64>) -> Option<[f64; 2]> {
    let (first, second) = raw.split_once(',')?;
    Some([reads(first)?, reads(second)?])
}

/// When a watermark is seen.
fn when(raw: &str) -> Option<Occasion> {
    match raw {
        "always" => Some(Occasion::Always),
        "view" => Some(Occasion::Viewed),
        "print" => Some(Occasion::Printed),
        _ => None,
    }
}

/// Six hexadecimal digits, two each for red, green and blue.
pub(crate) fn color(raw: &str) -> Option<[f64; 3]> {
    if raw.len() != 6 || !raw.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(raw, 16).ok()?;
    let part = |shift: u32| f64::from((number >> shift) & 0xff) / 255.0;
    Some([part(16), part(8), part(0)])
}

/// `YYYY-MM-DD`, and after a `T` the time, `hh:mm` or `hh:mm:ss`.
pub(crate) fn date(raw: &str) -> Option<Date> {
    let (day, time) = raw.split_once('T').unwrap_or((raw, "00:00"));
    let digits = |text: &str, count: usize| {
        text.len() == count && text.bytes().all(|digit| digit.is_ascii_digit())
    };
    let pairs = |text: &str, between: char| -> Option<Vec<u8>> {
        let pair = |pair: &str| digits(pair, 2).then(|| parsed(pair)).flatten();
        text.split(between).map(pair).collect()
    };
    let (year, day) = day.split_once('-')?;
    let [month @ 1..=12, day @ 1..=31] = pairs(day, '-')?[..] else {
        return None;
    };
    let (hour, minute, second) = match pairs(time, ':')?[..] {
        [hour, minute] => (hour, minute, 0),
        [hour, minute, second] => (hour, minute, second),
        _ => return None,
    };
    (digits(year, 4) && hour < 24 && minute < 60 && second < 60).then_some(Date {
        year: parsed(year)?,
        month,
        day,
        hour,
        minute,
        second,
        utc_offset_minutes: None,
    })
}

/// The time now, in UTC: the engine asks no clock, and this is a host.
fn now() -> Date {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    at_second(since.map_or(0, |since| since.as_secs()))
}

/// The date and the time `seconds` after 1970 began, in UTC.
fn at_second(seconds: u64) -> Date {
    // Days are counted from the first of March of the year 0, 719 468 of them
    // before 1970: a leap day is then the last of its year, and 400 years are
    // always 146 097 days.
    let days = seconds / 86_400 + 719_468;
    let (cycles, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    // From March, the months are 31, 30, 31, 30 and 31 days long, and again.
    let month = (5 * day + 2) / 153;
    let part = |value: u64| u8::try_from(value).unwrap_or_default();
    let time = seconds % 86_400;
    Date {
        year: i32::try_from(400 * cycles + year + u64::from(month >= 10)).unwrap_or(i32::MAX),
        month: part(if month < 10 { month + 3 } else { month - 9 }),
        day: part(day - (153 * month + 2) / 5 + 1),
        hour: part(time / 3_600),
        minute: part(time / 60 % 60),
        second: part(time % 60),
        utc_offset_minutes: Some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whole days and the seconds either side of a leap day, a century that
    /// has none and one that has.
    #[test]
    fn a_second_is_a_date() {
        for (seconds, year, rest) in [
            (0, 1970, [1, 1, 0, 0, 0]),
            (951_782_399, 2000, [2, 28, 23, 59, 59]),
            (951_782_400, 2000, [2, 29, 0, 0, 0]),
            (951_868_800, 2000, [3, 1, 0, 0, 0]),
            (978_307_199, 2000, [12, 31, 23, 59, 59]),
            (1_773_039_904, 2026, [3, 9, 7, 5, 4]),
            (4_107_542_399, 2100, [2, 28, 23, 59, 59]),
            (4_107_542_400, 2100, [3, 1, 0, 0, 0]),
        ] {
            let date = at_second(seconds);
            let said = [date.month, date.day, date.hour, date.minute, date.second];
            assert_eq!((date.year, said), (year, rest), "{seconds}");
            assert_eq!(date.utc_offset_minutes, Some(0));
        }
    }

    /// What a flag's value says, and what says nothing.
    #[test]
    fn a_value_is_read_or_refused() {
        let day = date("2026-03-09").expect("a day");
        assert_eq!((day.year, day.month, day.day), (2026, 3, 9));
        assert_eq!((day.hour, day.minute, day.second), (0, 0, 0));
        assert_eq!(day.utc_offset_minutes, None);
        let time = date("2026-03-09T07:05").expect("a day and a time");
        assert_eq!((time.hour, time.minute, time.second), (7, 5, 0));
        let time = date("2026-03-09T07:05:04").expect("to the second");
        assert_eq!((time.hour, time.minute, time.second), (7, 5, 4));
        for wrong in [
            "",
            "2026",
            "2026-3-9",
            "26-03-09",
            "2026-13-09",
            "2026-03-32",
            "2026-00-01",
            "2026-03-09T",
            "2026-03-09T24:00",
            "2026-03-09T07:60",
            "2026-03-09T7:05",
            "2026-03-09 07:05",
            "+026-03-09",
        ] {
            assert!(date(wrong).is_none(), "{wrong}");
        }
        assert_eq!(margins("18"), Some([18.0; 4]));
        assert_eq!(margins("1, 2,3.5,-4"), Some([1.0, 2.0, 3.5, -4.0]));
        for wrong in ["", "1,2", "1,2,3,4,5", "x", "inf", "1,,2,3"] {
            assert!(margins(wrong).is_none(), "{wrong}");
        }
        assert_eq!(color("00ff33"), Some([0.0, 1.0, 0.2]));
        for wrong in ["", "fff", "#00ff33", "00ff3g", "+0ff33", "00ff33 "] {
            assert!(color(wrong).is_none(), "{wrong}");
        }
        assert_eq!(size("10.5"), Some(10.5));
        for wrong in ["0", "-1", "nan", "inf", "ten"] {
            assert!(size(wrong).is_none(), "{wrong}");
        }
        assert_eq!(file_name("a/b.c/report.pdf"), "report.pdf");
        assert_eq!(file_name(".."), "..");
    }
}

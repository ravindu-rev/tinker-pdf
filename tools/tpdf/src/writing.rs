//! The write half: `merge`, `convert`, `split`, `collate`, `rotate`,
//! `encrypt`, `decrypt`, `attach`, `stamp`, `overlay`, `impose`, `sanitise`,
//! `clean`, `linearize`, `repair`, `outline-text`, `recolour`, `trim`,
//! `optimise`, `header-footer`, `bates` and `watermark` — the commands that write
//! a document out again — and `create`, which writes one that was not there.
//! `header-footer`, `bates` and `watermark` are in a module of their own,
//! [`furniture`], `collate`, `overlay` and `impose` are in [`assembly`], and
//! `linearize` is in [`saving`].
//!
//! Each is a wrapper over the facade (ruling 11): what a command decides,
//! the facade decides, the two refusals about an encrypted input included
//! (below). It opens
//! its inputs, makes the calls its name says —
//! [`Merge`] or [`DocumentEditor::import_pages`],
//! [`DocumentEditor::keep_pages`], [`DocumentEditor::rotate_page`],
//! [`DocumentEditor::attach_file`],
//! [`DocumentEditor::import_pages_as_forms`] with [`DocumentEditor::stamp`],
//! [`DocumentEditor::sanitise`], [`tinker_pdf::clean::apply`],
//! [`Document::repaired`] with [`tinker_pdf::structure::repair`],
//! [`tinker_pdf::outline_text::apply`], [`tinker_pdf::recolour::apply`],
//! [`tinker_pdf::trim::apply`] or [`tinker_pdf::trim::auto_crop`], or
//! none at all for the three that only change the cipher or the layout of the
//! file and for `optimise`, whose [`Preset`] is save options — and saves through
//! [`tinker_pdf::write::save`], the facade's save door. That door is the one
//! that carries the font policy, so **every one of these takes
//! `--font-policy`**, and subsets by default because the facade does: the
//! caller who needed the embedded programs cut down to the glyphs the document
//! still draws is the caller who would have forgotten to ask. What the pass
//! did is printed with every save, a program left whole
//! named with its reason, because a subsetting pass that left one face whole
//! left every outline in it in the file (ruling 10).
//!
//! The same door carries the image policy, and so every command takes that
//! too — `--images`, `--bilevel` and `--max-ppi`, [`image_policy`] — off
//! unless one is given, as the facade's [`ImagePolicy::Keep`] is, or under
//! `optimise` what its preset has.
//!
//! `create` has no document to edit: it is [`DocumentBuilder`], and what the
//! builder makes is what it writes. The font policy is the builder's own then,
//! [`DocumentBuilder::set_subset_fonts`], and there is no image policy, since
//! the images go in as their files have them.
//!
//! What each command prints is built rather than printed, so a test can hold
//! it; and each test reopens what was written through the facade and asks it,
//! rather than spawning this binary (ruling 13, `cargo xtask oracles`).
//!
//! # Every write is a rewrite
//!
//! [`WriteMode::Rewrite`], always, with no flag for an incremental update.
//! An update appends (7.5.6), so the original bytes — the pages a split left
//! out, the scripts a sanitise took away, the plaintext an encrypt was asked
//! to hide — would still be in the file's prefix, and a command whose whole
//! point is that something has left the file would be one that left it in.
//! The price is the one a rewrite always has: a signature over the original
//! bytes no longer covers the new ones.
//!
//! `optimise` writes with what its preset sets. Some of the others set one more
//! [`WriteOptions`] field. `split` sets
//! [`WriteOptions::garbage_collect`]: a rewrite keeps objects nothing reaches
//! unless asked otherwise, so without it every piece would carry every
//! page's content, unreferenced and readable by anyone who scans the file,
//! which is why [`DocumentEditor::keep_pages`]' documentation names that
//! option as what makes its result a split. `outline-text`, `recolour` and `trim`
//! set it too: the fonts nothing is shown in any more, what an image or a
//! shading was in the colours it had, and what was drawn outside of what a page
//! keeps, are objects of the file until then.
//! `merge` sets [`WriteOptions::deduplicate_streams`], and so do `convert
//! --insert` and `collate` of two files: a [`Merge`], as
//! [`DocumentEditor::import_pages`] does, copies what the pages of one
//! document share once, and a face or a picture that two documents hold
//! arrives with each of them. `linearize` sets [`WriteOptions::linearize`], and
//! it and `clean` have the flags of [`saving`], each of which is a field that
//! says how the streams and the objects of the file are written.
//!
//! # An encrypted input
//!
//! A rewrite of an encrypted document that asks for no encryption writes it
//! **decrypted** — the facade drops `/Encrypt` rather than carry it over
//! plaintext — and so does any save of pages or a stamp copied in from one.
//! `decrypt`, and `encrypt` over a file that already is, replace the owner's
//! restrictions with none or with new ones, so they want the owner's
//! authority: a user password is enough only when the owner withheld nothing
//! from the user.
//!
//! **Both decisions are the facade's**:
//! [`DocumentEditor::check_save`] answers whether a save would write an
//! encrypted document's plaintext unasked ([`SaveRefusal::WouldDecrypt`]) or
//! replace its encryption with the user's authority over withheld
//! permissions ([`SaveRefusal::OwnerAuthorityNeeded`]), and
//! [`DocumentEditor::check_decrypt`] whether decrypting on purpose is
//! allowed. Every command asks before it writes anything and maps the answer
//! into its own words ([`refused`]), naming the input the refusal is about —
//! `decrypt` asks the second question, every other command the first, which
//! is what each command is for and not a decision about the input. What is
//! still the owner's, and the ROADMAP's CLI row's: whether the facade's save
//! doors refuse on their own, which `save` returning bytes makes an API
//! change. Until then the C ABI and the bindings, which save through those
//! doors without asking, rewrite an encrypted input decrypted.

use std::collections::HashMap;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use tinker_pdf::clean::CleanOptions;
use tinker_pdf::content_filter::FilterError;
use tinker_pdf::epub::{BookLayout, BookOptionDefect};
use tinker_pdf::outline_text::OutlineOptions;
use tinker_pdf::page_ranges::{PageRangeProblem, PageRanges};
use tinker_pdf::recolour::RecolourOptions;
use tinker_pdf::trim::{self, CropOptions, TrimArea, TrimOptions};
use tinker_pdf::write::{
    save, ContentPolicy, FilterReport, Preset, SaveOptions, Saved, Standard14Outcome,
    Standard14Programs,
};
use tinker_pdf::{
    BilevelCodec, ContinuousCodec, Document, DocumentBuilder, DocumentEditor, EmbeddedFile,
    Encryption, EntryHolder, FontPolicy, FontProvider, ImageOutcome, ImagePolicy, ImageRecoding,
    JpegHuffman, JpegProcess, JpegTables, Merge, MergeError, MergeOptions, Merged, NameKind,
    OpenOptions, OutlineMode, PageForm, PathStep, Removal, Renamed, Sanitise, SaveRefusal,
    StampPlacement, SubsetOutcome, WriteMode, WriteOptions,
};

use crate::{open, prepared, read_file, Options, Reads};

mod assembly;
mod furniture;
mod saving;
pub(crate) use assembly::{collate, impose, overlay, Assembly};
pub(crate) use furniture::{bates, color, date, header_footer, read, watermark, Furniture};
pub(crate) use saving::{linearize, Saving};

/// Where `encrypt` reads its 48 bytes of randomness when `--entropy` names
/// no file: the operating system's own source.
///
/// The engine links no random number generator — `wasm32-unknown-unknown`
/// has nothing to ask — so a host supplies the bytes, and this is a host.
/// A platform without the device has no default, and `encrypt` there says to
/// name a file rather than inventing randomness of its own.
#[cfg(unix)]
const SYSTEM_ENTROPY: Option<&str> = Some("/dev/urandom");
#[cfg(not(unix))]
const SYSTEM_ENTROPY: Option<&str> = None;

/// `--images`: [`ContinuousCodec`]'s three codings by name, before the tables
/// of the third have been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Continuous {
    /// [`ContinuousCodec::Keep`].
    Keep,
    /// [`ContinuousCodec::Flate`].
    Flate,
    /// [`ContinuousCodec::Jpeg`], with the tables `--jpeg-preset` or
    /// `--jpeg-tables` names.
    Jpeg,
}

/// Prints what a writing command reports, unless `--quiet` asked for
/// failures only.
pub(crate) fn print(options: &Options, report: Result<Vec<String>, String>) -> Result<(), String> {
    let lines = report?;
    if !options.quiet {
        for line in lines {
            println!("{line}");
        }
    }
    Ok(())
}

/// `tpdf create <a.txt>... --out FILE`: a document of the pages each annotated
/// content text is, one text's after another's
/// ([`DocumentBuilder::add_content_text`]).
///
/// A file a text names is looked for beside that text, and may be any the
/// person who runs this can read: the text is theirs, as the command line is.
/// Nothing is written unless every text is without a slip.
pub(crate) fn create(options: &Options) -> Result<Vec<String>, String> {
    takes_only(options, "create", &["--out", "--quiet", "--font-policy"])?;
    let out = needs_out(options, "create", "FILE")?;
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(options.font_policy == FontPolicy::Subset);
    let (mut lines, mut count) = (Vec::new(), 0);
    for path in &options.files {
        let text = std::fs::read(path).map_err(|e| format!("reading {path}: {e}"))?;
        let beside = Path::new(path).parent().unwrap_or(Path::new(""));
        let made = builder
            .add_content_text(&text, |file| std::fs::read(beside.join(file)))
            .map_err(|slip| format!("{path}: {slip}"))?;
        lines.push(format!("  {path}: {}", pages(made)));
        count += made;
    }
    let (bytes, whole) = builder.finish_reporting();
    std::fs::write(out, &bytes).map_err(|e| format!("writing {out}: {e}"))?;
    lines.push(format!(
        "wrote {out} ({}, {} bytes)",
        pages(count),
        bytes.len()
    ));
    lines.extend(whole.iter().map(|font| format!("  fonts: {font}")));
    Ok(lines)
}

/// `tpdf merge <a.pdf> <b.pdf>... --out FILE`: the first file, with every
/// page of each later one appended in order, and what each has beside its
/// pages joined to what the first has.
///
/// A document goes by its file's name, which is what `--renaming named` puts
/// before a name of it that is taken, and what `--outline per-document` calls
/// the item its outline is under.
pub(crate) fn merge(options: &Options) -> Result<Vec<String>, String> {
    takes(options, "merge", &["--renaming", "--outline"])?;
    let out = needs_out(options, "merge", "FILE")?;
    let Some((first, rest)) = options.files.split_first() else {
        return Err("no input file".to_string());
    };
    let base = open_input(first, options)?;
    let mut editor = base.editor();
    let mut counts = vec![base.page_count() as usize];
    let mut inputs = vec![(first.as_str(), base.is_encrypted())];
    let write = WriteOptions {
        deduplicate_streams: true,
        ..rewrite()
    };
    // Asked after each input joins, so an encrypted one is refused before
    // the next is opened, in the order they were given.
    check(&editor, &write, &inputs, "merging it")?;
    let mut merge = Merge::new(&mut editor, joining(options, first));
    for path in rest {
        let doc = open_input(path, options)?;
        let put = merge
            .append(&doc, &stem(path))
            .map_err(|refusal| not_put_in(&refusal, first, path))?;
        counts.push(put.len());
        inputs.push((path.as_str(), doc.is_encrypted()));
        check(merge.editor(), &write, &inputs, "merging it")?;
    }
    let merged = merge.finish();
    let files = options.files.iter().zip(counts);
    let said = files.map(|(path, count)| vec![format!("  {path}: {}", pages(count))]);
    let mut lines = merged_lines(said.collect(), &merged);
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// How `--renaming` and `--outline` have files joined to `first`.
fn joining(options: &Options, first: &str) -> MergeOptions {
    MergeOptions {
        renaming: options.renaming,
        outline: match options.per_document {
            true => OutlineMode::PerDocument { first: stem(first) },
            false => OutlineMode::Joined,
        },
    }
}

/// Why `path` was not put into `first`, by the name of the one it is about.
fn not_put_in(refusal: &MergeError, first: &str, path: &str) -> String {
    let whose = match refusal {
        MergeError::NoPageTree | MergeError::DocumentLocked => first,
        _ => path,
    };
    format!("{whose}: {refusal}")
}

/// `tpdf convert <file> [--page-size W,H] [--font-size S] [--insert FILE
/// [--before N]] --out FILE`: a file of any format the engine opens as the PDF it is
/// laid out into, and with `--insert` the pages of another among its own.
///
/// Every document is a PDF once it is open, so a conversion is a save of what
/// [`Document::open_with`] gives, and an insertion is [`Merge::insert`] of the one
/// into the other, before page `--before`, joined as `merge` joins files. What a file
/// held that the conversion did not carry is its [`tinker_pdf::ArchiveReport`]'s to
/// say, and is printed under the file's line.
pub(crate) fn convert(options: &Options) -> Result<Vec<String>, String> {
    takes(
        options,
        "convert",
        &[
            "--page-size",
            "--font-size",
            "--insert",
            "--before",
            "--renaming",
            "--outline",
        ],
    )?;
    let out = needs_out(options, "convert", "FILE")?;
    let path = only_input(options, "convert")?;
    let inserts = options.given.iter().filter(|flag| *flag == "--insert");
    if inserts.count() > 1 {
        return Err("convert puts in the pages of one file: give --insert once".to_string());
    }
    let how = laid_out_on(options)?;
    let doc = open_converted(path, &how, options)?;
    let mut editor = doc.editor();
    let mut write = rewrite();
    let mut inputs = vec![(path, doc.is_encrypted())];
    check(&editor, &write, &inputs, "converting it")?;
    let mut lines = converted(format!("  {path}: {}", pages(doc.page_count())), &doc);

    let Some(source) = options.insert.as_deref() else {
        // What says how pages are put in says nothing where none are.
        if let Some(flag) = given(options, &["--before", "--renaming", "--outline"]) {
            return Err(format!(
                "convert takes {flag} with --insert, whose pages it is about"
            ));
        }
        sized(options, path, &[&doc])?;
        lines.extend(save_to(options, &mut editor, out, write)?);
        return Ok(lines);
    };

    let put = open_converted(source, &how, options)?;
    sized(options, path, &[&doc, &put])?;
    let count = doc.page_count();
    let index = options.before.unwrap_or(count);
    let place = match index < count {
        true => format!("before page {}", index + 1),
        false => "after the last page".to_string(),
    };
    write.deduplicate_streams = true;
    let mut merge = Merge::new(&mut editor, joining(options, path));
    merge
        .insert(&put, &stem(source), index)
        .map_err(|refusal| match refusal {
            MergeError::PastLastPage { index, .. } => format!(
                "{path} has {}, so there is no page {} to insert before",
                pages(count),
                index + 1
            ),
            refusal => not_put_in(&refusal, path, source),
        })?;
    inputs.push((source, put.is_encrypted()));
    check(merge.editor(), &write, &inputs, "converting it")?;
    let merged = merge.finish();
    let put = converted(
        format!("  {source}: {}, {place}", pages(put.page_count())),
        &put,
    );
    let mut lines = merged_lines(vec![lines, put], &merged);
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// The page and the text size `convert` lays a document out on that states
/// neither, each the facade's unless given. What the facade would replace with its
/// own, because no page can be laid out on it, is refused here: a person who gave
/// it asked for something.
fn laid_out_on(options: &Options) -> Result<OpenOptions, String> {
    let mut how = OpenOptions::default();
    how.page = options.page_size.unwrap_or(how.page);
    how.font_size = options.font_size.unwrap_or(how.font_size);
    let ((width, height), size) = (how.page, how.font_size);
    match BookLayout::sanitised(how.page, size).1.first() {
        None => Ok(how),
        Some(BookOptionDefect::FontSize) => Err(format!(
            "`--font-size {size}`: no text can be set at that size on a page {width} by {height}"
        )),
        Some(_) => Err(format!(
            "`--page-size {width},{height}`: no page can be laid out at that size"
        )),
    }
}

/// Refuses `--page-size` and `--font-size` where every document of `docs` states
/// the size of its pages, and they would be ignored.
fn sized(options: &Options, path: &str, docs: &[&Document]) -> Result<(), String> {
    let laid_out = |doc: &&Document| {
        doc.archive()
            .is_some_and(|report| report.layout().is_some())
    };
    let Some(flag) = given(options, &["--page-size", "--font-size"]) else {
        return Ok(());
    };
    if docs.iter().any(laid_out) {
        return Ok(());
    }
    let stated = match options.insert.as_deref() {
        Some(source) => format!("{path} and {source} state the size of their pages"),
        None => format!("{path} states the size of its pages"),
    };
    Err(format!("{stated}, so {flag} changes nothing"))
}

/// The first of `flags` that was given.
fn given<'a>(options: &'a Options, flags: &[&str]) -> Option<&'a str> {
    let mut given = options.given.iter().map(String::as_str);
    given.find(|flag| flags.contains(flag))
}

/// Opens a file of any format, laid out as `how` says where it states no size of
/// its own. Markdown is told by its file's name, since nothing in it tells it from
/// any other text ([`Document::open_markdown`]).
fn open_converted(path: &str, how: &OpenOptions, options: &Options) -> Result<Document, String> {
    let named = Path::new(path).extension().unwrap_or_default();
    let markdown = ["md", "markdown"].map(|name| named.eq_ignore_ascii_case(name));
    let bytes = read_file(path)?;
    let doc = match markdown.contains(&true) {
        true => Document::open_markdown(bytes, how),
        false => Document::open_with(bytes, how),
    }
    .map_err(|e| format!("{path}: {e:?}"))?;
    let password = options.password.as_deref();
    let doc = prepared(path, doc, password, None, options.metric_matching)?;
    password_used(path, &doc, options)?;
    Ok(doc)
}

/// How many of the things a file held that were not converted are listed, before
/// the rest are counted: a comic of a thousand pages can have one of each.
const LOST_LISTED: usize = 20;

/// `line`, and under it what `doc` was opened from had and its PDF has not.
fn converted(line: String, doc: &Document) -> Vec<String> {
    let lost = doc.archive().map_or(&[][..], |report| report.warnings());
    let mut lines = vec![line];
    let listed = lost.iter().take(LOST_LISTED);
    lines.extend(listed.map(|warning| format!("    {warning:?}")));
    if lost.len() > LOST_LISTED {
        lines.push(format!("    ... and {} more", lost.len() - LOST_LISTED));
    }
    lines
}

/// How many names of one kind a merge lists as renamed, a document. Two files
/// one program wrote have thousands alike, one for each page and each heading.
const RENAMED_LISTED: usize = 20;

/// What came of each file joined: under what is `said` of each already, each name
/// of it that is another now, up to [`RENAMED_LISTED`] of a kind, and all it had
/// that the joined document has not.
pub(crate) fn merged_lines(mut said: Vec<Vec<String>>, merged: &Merged) -> Vec<String> {
    // In the order each kind of name first comes, a document.
    let mut kinds: Vec<Vec<&Renamed>> = Vec::new();
    let mut known: HashMap<(usize, &NameKind), usize> = HashMap::new();
    for renamed in &merged.renamed {
        let kind = *known
            .entry((renamed.document, &renamed.kind))
            .or_insert(kinds.len());
        match kinds.get_mut(kind) {
            Some(names) => names.push(renamed),
            None => kinds.push(vec![renamed]),
        }
    }
    for names in kinds {
        let (listed, more) = names.split_at(names.len().min(RENAMED_LISTED));
        let Some(lines) = listed.first().and_then(|name| said.get_mut(name.document)) else {
            continue;
        };
        lines.extend(listed.iter().map(|name| format!("    {name}")));
        if let Some(name) = more.first() {
            lines.push(format!(
                "    {} more {} names are renamed",
                more.len(),
                name.kind
            ));
        }
    }
    for warning in &merged.warnings {
        if let Some(lines) = said.get_mut(warning.document) {
            lines.push(format!("    {}", warning.kind));
        }
    }
    said.concat()
}

/// `tpdf split <file.pdf> --out DIR [--pages LIST]`: one file per item of
/// the list — `--pages 1-3,5` writes pages one to three as one file and page
/// five as another — or one per page when no list is given.
///
/// Files are `<stem>-NNNN.pdf` for one page and `<stem>-NNNN-NNNN.pdf` for the
/// pages from one to another, numbered from 1 as the list is; a second piece of
/// other pages between the same two, as `odd` is beside `1-last`, has a `-2`
/// after that.
///
/// A piece carries what its pages reach and nothing else: what the outline, the
/// named destinations, the links, the fields and the structure say of a page
/// that is not in it, a save leaves out ([`DocumentEditor::keep_pages`]), and
/// then nothing leads the garbage collector there
/// (`a_page_the_outline_names_is_not_in_a_piece_that_dropped_it`).
///
/// With `--by` the pieces are the ones the facade parts a document into
/// ([`assembly::split_by`]).
pub(crate) fn split(options: &Options) -> Result<Vec<String>, String> {
    if let Some(by) = &options.by {
        return assembly::split_by(options, by);
    }
    takes(options, "split", &["--page", "--pages"])?;
    let dir = needs_out(options, "split", "DIR")?;
    let path = only_input(options, "split")?;
    let doc = open_input(path, options)?;
    let write = WriteOptions {
        garbage_collect: true,
        ..rewrite()
    };
    check(
        &doc.editor(),
        &write,
        &[(path, doc.is_encrypted())],
        "splitting it",
    )?;
    let count = doc.page_count();
    let pieces = match &options.listed {
        Some(list) => {
            within(list, count, path)?;
            list.items(count)
        }
        None => (0..count).map(|page| vec![page]).collect(),
    };
    // Two pieces may overlap — `1-3,3-5` is two files sharing a page — but
    // the same piece twice is one file written over itself.
    let mut seen = BTreeSet::new();
    if let Some((first, last)) = pieces
        .iter()
        .find(|piece| !seen.insert(piece.as_slice()))
        .and_then(|piece| ends(piece))
    {
        let piece = match first == last {
            true => format!("{}", first + 1),
            false => format!("{}-{}", first + 1, last + 1),
        };
        return Err(format!(
            "{path}: the piece {piece} is named twice in --pages, and would be written twice \
             to one file"
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("creating {dir}: {e}"))?;

    let stem = stem(path);
    let mut lines = vec![format!(
        "  {path}: {}, {}",
        pages(count),
        plural(pieces.len(), "piece", "pieces")
    )];
    let mut between: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for piece in pieces {
        let Some((first, last)) = ends(&piece) else {
            continue;
        };
        let mut editor = doc.editor();
        if !editor.keep_pages(&piece) {
            return Err(format!(
                "{path}: pages {}-{} were refused",
                first + 1,
                last + 1
            ));
        }
        let mut name = match first == last {
            true => format!("{stem}-{:04}", first + 1),
            false => format!("{stem}-{:04}-{:04}", first + 1, last + 1),
        };
        // `1-9` and `odd 1-9` are other pages between the same two.
        let same = between.entry((first, last)).or_insert(0);
        *same += 1;
        if *same > 1 {
            name.push_str(&format!("-{same}"));
        }
        let file = format!("{dir}/{name}.pdf");
        lines.extend(save_to(options, &mut editor, &file, write.clone())?);
    }
    Ok(lines)
}

/// The first page of a piece and its last.
fn ends(piece: &[u32]) -> Option<(u32, u32)> {
    Some((*piece.first()?, *piece.last()?))
}

/// `tpdf rotate <file.pdf> --by DEGREES --out FILE [--page N | --pages LIST]`:
/// each page named, or every page, turned clockwise by a quarter-turn
/// multiple on top of the turn it already has (7.7.3.3).
pub(crate) fn rotate(options: &Options) -> Result<Vec<String>, String> {
    takes(options, "rotate", &["--by", "--page", "--pages"])?;
    let raw = options.by.as_deref();
    let raw = raw.ok_or_else(|| "rotate needs --by DEGREES".to_string())?;
    // Passed to `rotate_page` as given: a turn that is not a multiple of 90 is
    // the facade's to refuse (7.7.3.3).
    let by: i64 = raw
        .parse()
        .map_err(|_| format!("`--by {raw}` is not a number"))?;
    let out = needs_out(options, "rotate", "FILE")?;
    let path = only_input(options, "rotate")?;
    let doc = open_input(path, options)?;
    let turned = write_pages(options, doc.page_count(), path)?;
    let mut editor = doc.editor();
    check(
        &editor,
        &rewrite(),
        &[(path, doc.is_encrypted())],
        "rotating it",
    )?;
    for &page in &turned {
        if !editor.rotate_page(page, by) {
            return Err(format!(
                "{path}: page {} was not turned by {by}: `rotate_page` turns a page by a \
                 multiple of 90 and refuses any other turn",
                page + 1
            ));
        }
    }
    let mut lines = vec![format!("  {path}: {} turned by {by}", pages(turned.len()))];
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// `tpdf encrypt <file.pdf> [--user-password U] [--owner-password O]
/// [--permissions P] [--entropy FILE] --out FILE`: the document written
/// again at R6 (AES-256), the facade's one revision on save.
///
/// The two passwords are [`Encryption`]'s two fields, each empty unless
/// given, and what an empty one means is the facade's: an empty user
/// password is a file anyone opens, whose permissions ask; an empty owner
/// password makes the user password the owner's too, so a file with only a
/// user password opens with it and nothing else, and its permissions bind
/// nobody who can open it. `--permissions` is `/P` as Table 22 stores it and
/// defaults to `-1`, everything permitted, as the bindings' does. The 48
/// bytes of entropy come from `--entropy FILE`, or the system's source where
/// there is one; a file of predictable bytes makes a predictable key, which
/// is the caller's decision and is only for reproducing output.
pub(crate) fn encrypt(options: &Options) -> Result<Vec<String>, String> {
    takes(
        options,
        "encrypt",
        &[
            "--user-password",
            "--owner-password",
            "--permissions",
            "--entropy",
        ],
    )?;
    let out = needs_out(options, "encrypt", "FILE")?;
    let path = only_input(options, "encrypt")?;
    let doc = open_input(path, options)?;
    let encryption = Encryption {
        user_password: options.user_password.clone().unwrap_or_default(),
        owner_password: options.owner_password.clone().unwrap_or_default(),
        permissions: options.permissions.unwrap_or(-1),
        entropy: entropy(options)?,
    };
    let write = WriteOptions {
        encryption: Some(encryption),
        ..rewrite()
    };
    let mut editor = doc.editor();
    check(
        &editor,
        &write,
        &[(path, doc.is_encrypted())],
        "encrypting it again",
    )?;
    save_to(options, &mut editor, out, write)
}

/// `tpdf decrypt <file.pdf> --password P --out FILE`: the document written
/// again without its encryption.
///
/// Needs the owner password unless the owner withheld nothing from the user
/// (this module's documentation).
pub(crate) fn decrypt(options: &Options) -> Result<Vec<String>, String> {
    takes(options, "decrypt", &[])?;
    let out = needs_out(options, "decrypt", "FILE")?;
    let path = only_input(options, "decrypt")?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    editor
        .check_decrypt()
        .map_err(|refusal| refused(refusal, path, "decrypting it"))?;
    save_to(options, &mut editor, out, rewrite())
}

/// `tpdf attach <file.pdf> --attach FILE [--name NAME] [--mime TYPE]
/// [--description TEXT] --out FILE`: one file embedded (7.11.4).
///
/// Filed under `--name`, or the attached file's own name when none is given,
/// which is also the file name a viewer offers when it is saved out. A name
/// already filed is the facade's refusal, `AttachError::NameTaken`, and
/// nothing is written.
pub(crate) fn attach(options: &Options) -> Result<Vec<String>, String> {
    let own = ["--attach", "--name", "--mime", "--description"];
    attach_as(options, "attach", &own)
}

/// [`attach`], for a `command` that takes the flags `own`.
///
/// With `--replace` the file takes the place of the one that is filed under its
/// name, which there has to be. It has that one's type and description where no
/// flag gives another, and none of its dates, which were of other bytes.
pub(crate) fn attach_as(
    options: &Options,
    command: &str,
    own: &[&str],
) -> Result<Vec<String>, String> {
    takes(options, command, own)?;
    let file = options
        .attach
        .as_deref()
        .ok_or_else(|| format!("{command} needs --attach FILE"))?;
    let out = needs_out(options, command, "FILE")?;
    let path = only_input(options, command)?;
    let doc = open_input(path, options)?;
    check(
        &doc.editor(),
        &rewrite(),
        &[(path, doc.is_encrypted())],
        "attaching to it",
    )?;
    let data = std::fs::read(file).map_err(|e| format!("reading {file}: {e}"))?;
    let filename = Path::new(file).file_name().map_or_else(
        || file.to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let mut embedded = EmbeddedFile {
        name: options.name.clone().unwrap_or_else(|| filename.clone()),
        filename,
        description: options.description.clone(),
        mime_type: options.mime.clone(),
        created: None,
        modified: None,
        data,
    };
    let mut editor = doc.editor();
    let (done, how) = if options.replace {
        let mut files = doc.attachments().into_iter();
        if let Some(was) = files.find(|file| file.name == embedded.name) {
            let info = was.stream.and_then(|r| doc.embedded_file_info(r));
            let mime = info.and_then(|info| info.mime_type);
            embedded.mime_type = embedded.mime_type.or(mime);
            embedded.description = embedded.description.or(was.description);
        }
        (editor.replace_attached_file(&embedded), "put in place of")
    } else {
        (editor.attach_file(&embedded), "attached as")
    };
    done.map_err(|e| format!("{path}: {e}"))?;
    let mut lines = vec![format!(
        "  {path}: {file} {how} `{}` ({} bytes)",
        embedded.name,
        embedded.data.len()
    )];
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// `tpdf stamp <file.pdf> --stamp FILE [--stamp-page N] [--under]
/// [--page N | --pages LIST] --out FILE`: a page of another document drawn
/// over — or with `--under`, beneath — each page named, or every page.
///
/// The stamp is the facade's form of that page: its content, its crop box as
/// the form's `/BBox`, in the stamped page's own user space and as large on
/// paper as it is by itself, whatever the `/UserUnit` of either page. Its
/// `/Rotate` is not applied, since a form has none, and nothing here makes up
/// for it.
pub(crate) fn stamp(options: &Options) -> Result<Vec<String>, String> {
    takes(
        options,
        "stamp",
        &["--stamp", "--stamp-page", "--under", "--page", "--pages"],
    )?;
    let source = options
        .stamp
        .as_deref()
        .ok_or_else(|| "stamp needs --stamp FILE".to_string())?;
    let out = needs_out(options, "stamp", "FILE")?;
    let path = only_input(options, "stamp")?;
    let doc = open_input(path, options)?;
    check(
        &doc.editor(),
        &rewrite(),
        &[(path, doc.is_encrypted())],
        "stamping it",
    )?;
    let stamp = open_input(source, options)?;
    let stamped = write_pages(options, doc.page_count(), path)?;

    // The units the stamped pages have: one, but in a document of mixed ones.
    let unit = |page: u32| doc.page(page).map_or(1.0, |page| page.user_unit());
    let mut units = Vec::new();
    for unit in stamped.iter().map(|&page| unit(page)) {
        if !units.contains(&unit) {
            units.push(unit);
        }
    }
    if units.is_empty() {
        units.push(1.0);
    }
    let wanted = units.iter().map(|unit| PageForm {
        page: options.stamp_page,
        matrix: (*unit != 1.0).then(|| [1.0 / unit, 0.0, 0.0, 1.0 / unit, 0.0, 0.0]),
        ..PageForm::default()
    });
    let wanted: Vec<PageForm> = wanted.collect();
    let mut editor = doc.editor();
    let forms = editor
        .import_pages_as_forms(stamp.cos(), &wanted)
        .ok_or_else(|| {
            format!(
                "{source}: page {} cannot be a stamp: it has {}, or the page's crop box has no area",
                options.stamp_page + 1,
                pages(stamp.page_count())
            )
        })?;
    check(
        &editor,
        &rewrite(),
        &[(path, doc.is_encrypted()), (source, stamp.is_encrypted())],
        "stamping it",
    )?;
    let placement = match options.under {
        true => StampPlacement::Under,
        false => StampPlacement::Over,
    };
    for &page in &stamped {
        let of = units.iter().position(|had| *had == unit(page));
        of.and_then(|of| editor.stamp(page, *forms.get(of)?, placement))
            .ok_or_else(|| format!("{path}: page {} could not be stamped", page + 1))?;
    }
    let mut lines = vec![format!(
        "  {path}: {} stamped {} with page {} of {source}",
        pages(stamped.len()),
        if options.under { "under" } else { "over" },
        options.stamp_page + 1
    )];
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// `tpdf sanitise <file.pdf> [--javascript] [--actions] [--embedded-files]
/// [--metadata] [--all] --out FILE`: what each flag names taken out — each
/// flag one [`Sanitise`] field, `--all` [`Sanitise::ALL`] — and every entry
/// removed and object deleted listed.
///
/// No flag at all is refused rather than read as anything: the facade's
/// `Sanitise::default()` takes out nothing, and reading it as everything, as
/// this command once did, was a default of its own (ruling 11).
pub(crate) fn sanitise(options: &Options) -> Result<Vec<String>, String> {
    takes(
        options,
        "sanitise",
        &[
            "--javascript",
            "--actions",
            "--embedded-files",
            "--metadata",
            "--all",
        ],
    )?;
    let out = needs_out(options, "sanitise", "FILE")?;
    if options.sanitise == Sanitise::default() {
        return Err("sanitise needs what to take out: --javascript, --actions, \
                    --embedded-files, --metadata, or --all for the four"
            .to_string());
    }
    let path = only_input(options, "sanitise")?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    check(
        &editor,
        &rewrite(),
        &[(path, doc.is_encrypted())],
        "sanitising it",
    )?;
    let report = editor.sanitise(&options.sanitise);

    let mut lines = vec![format!(
        "  {path}: {} removed, {} deleted",
        plural(report.removed.len(), "entry", "entries"),
        plural(report.deleted.len(), "object", "objects")
    )];
    for entry in &report.removed {
        let holder = match &entry.holder {
            EntryHolder::Trailer => "the trailer".to_string(),
            EntryHolder::Object(r) => format!("{} {} R", r.num, r.gen),
        };
        let steps: String = entry
            .path
            .iter()
            .map(|step| match step {
                PathStep::Key(key) => format!(" /{}", String::from_utf8_lossy(key)),
                PathStep::Index(index) => format!(" [{index}]"),
            })
            .collect();
        lines.push(format!(
            "  removed {holder}{steps}: {}",
            removal(&entry.what)
        ));
    }
    for gone in &report.deleted {
        lines.push(format!(
            "  deleted {} {} R: {}",
            gone.object.num,
            gone.object.gen,
            removal(&gone.what)
        ));
    }
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// Why [`DocumentEditor::sanitise`] took something out, in words.
fn removal(what: &Removal) -> String {
    match what {
        Removal::JavaScript => "a JavaScript action".to_string(),
        Removal::DocumentJavaScript => "the document-level scripts".to_string(),
        Removal::CalculationOrder => "the calculation order".to_string(),
        Removal::XfaForm => "an XFA form".to_string(),
        Removal::Action(kind) => format!("a /{} action", String::from_utf8_lossy(kind)),
        Removal::EmbeddedFileTree => "the embedded file tree".to_string(),
        Removal::EmbeddedFile => "an embedded file".to_string(),
        Removal::Info => "the document information dictionary".to_string(),
        Removal::Metadata => "a metadata stream".to_string(),
    }
}

/// `tpdf clean <file.pdf> [--normalise] [--balance] [--colours] [--isolate]
/// --out FILE`: the content of every page, and of every stream the pages name,
/// written so that it draws what it drew.
///
/// Each of those flags is one [`CleanOptions`] field. With none of them the
/// facade's default is done, which is all four. The flags of [`saving`] say how
/// the file is written.
pub(crate) fn clean(options: &Options) -> Result<Vec<String>, String> {
    let of_content = ["--normalise", "--balance", "--colours", "--isolate"];
    takes(
        options,
        "clean",
        &[&of_content[..], &saving::WRITTEN, &saving::PACKED].concat(),
    )?;
    let out = needs_out(options, "clean", "FILE")?;
    let path = only_input(options, "clean")?;
    let write = options.saving.write()?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    check(
        &editor,
        &write,
        &[(path, doc.is_encrypted())],
        "cleaning it",
    )?;
    let asked = match options.clean == CleanOptions::NONE {
        true => CleanOptions::default(),
        false => options.clean.clone(),
    };
    let report = tinker_pdf::clean::apply(&mut editor, &asked);

    let mut lines = vec![
        format!(
            "  {path}: {} cleaned, {} written",
            pages(doc.page_count()),
            plural(report.written.len(), "object", "objects")
        ),
        format!(
            "  content: {} added and {} taken out, {} taken out, {} ended, {} set apart",
            plural(report.restores_added, "restore", "restores"),
            report.restores_dropped,
            plural(report.colours_dropped, "colour", "colours"),
            plural(
                report.sequences_ended,
                "marked sequence",
                "marked sequences"
            ),
            pages(report.wrapped)
        ),
    ];
    for left in &report.left {
        lines.push(format!(
            "  content: {} {} R left as it was, since it would be more than 64 MiB longer",
            left.num, left.gen
        ));
    }
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// How many of the things that were wrong with a file, or with its structure tree,
/// `repair` lists before it counts the rest: a file whose streams all say the wrong
/// length has as many as it has streams.
const REPAIRS_LISTED: usize = 20;

/// `tpdf repair <file.pdf> [--structure] --out FILE`: a file that is read as it is
/// written, of one that is not.
///
/// Where anything of the file is read otherwise than it is written
/// ([`Document::first_repair`]) the document that is written is the one that has every
/// object where the file has it ([`Document::repaired`]), and what was wrong is listed.
/// Where nothing is, the tables are right, and they are kept: what a revision took out
/// is said in them alone.
///
/// With `--structure` its structure tree is mended too
/// ([`tinker_pdf::structure::repair`]), and what was wrong with that is listed by the
/// element it was wrong with.
pub(crate) fn repair(options: &Options) -> Result<Vec<String>, String> {
    takes(options, "repair", &["--structure"])?;
    let out = needs_out(options, "repair", "FILE")?;
    let path = only_input(options, "repair")?;
    let doc = open_input(path, options)?;
    let inputs = [(path, doc.is_encrypted())];
    check(&doc.editor(), &rewrite(), &inputs, "repairing it")?;

    let first = doc
        .first_repair()
        .map_err(|miss| format!("{path}: {miss}"))?;
    let mut lines = Vec::new();
    let mut editor = match first {
        None => {
            lines.push(format!("  {path}: nothing to repair"));
            doc.editor()
        }
        Some(_) => {
            let warnings = doc.warnings().into_iter();
            let repairs: Vec<_> = warnings
                .filter(|warning| warning.kind.is_a_repair())
                .collect();
            let count = plural(repairs.len(), "thing", "things");
            lines.push(format!("  {path}: {count} repaired"));
            lines.extend(listed(&repairs));
            let repaired = doc
                .repaired()
                .map_err(|refusal| format!("{path}: {refusal}"))?;
            repaired.editor()
        }
    };
    if options.structure {
        let check = tinker_pdf::structure::repair(&mut editor);
        lines.push(match check.faults.len() {
            0 => "  structure: nothing to mend".to_string(),
            count => format!("  structure: {} mended", plural(count, "thing", "things")),
        });
        lines.extend(listed(&check.faults));
        if !check.is_whole {
            lines.push(
                "    it is larger than is read, and its tables were left as they are".to_string(),
            );
        }
    }
    lines.extend(save_to(options, &mut editor, out, rewrite())?);
    Ok(lines)
}

/// The first [`REPAIRS_LISTED`] of `things`, a line each, and how many more there are.
pub(crate) fn listed<T: std::fmt::Display>(things: &[T]) -> Vec<String> {
    let first = things.iter().take(REPAIRS_LISTED);
    let mut lines: Vec<String> = first.map(|thing| format!("    {thing}")).collect();
    if let Some(more) = things
        .len()
        .checked_sub(REPAIRS_LISTED)
        .filter(|more| *more > 0)
    {
        lines.push(format!("    ... and {more} more"));
    }
    lines
}

/// `tpdf outline-text <file.pdf> [--fonts PATH] [--metric-matching on|off]
/// --out FILE`: the text of every page, and of everything the pages draw, drawn
/// as the outlines of its glyphs.
///
/// Text whose font the document does not embed is drawn in the faces `--fonts`
/// names, as `render` draws it. What stays text is named with the facade's
/// reason.
pub(crate) fn outline_text(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "outline-text";
    takes(options, COMMAND, &["--fonts", "--metric-matching"])?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "converting it")?;
    let asked = OutlineOptions {
        fonts: options.font_provider()?,
        metric_matching: options.metric_matching,
    };
    let report = tinker_pdf::outline_text::apply(&mut editor, &asked)
        .map_err(|error| format!("{path}: {error}"))?;

    let mut lines = vec![
        format!(
            "  {path}: {} converted, {} written",
            pages(doc.page_count()),
            plural(report.written.len(), "object", "objects")
        ),
        format!(
            "  text: {} drawn as outlines, {} taken out that nothing showed",
            plural(report.outlined, "glyph", "glyphs"),
            report.dropped
        ),
    ];
    lines.extend(report.left.iter().map(|left| format!("  text: {left}")));
    lines.extend(save_to(options, &mut editor, out, collected())?);
    Ok(lines)
}

/// `tpdf recolour <file.pdf> --to gray|rgb|cmyk --out FILE
/// [--remove-output-intents]`: the colours of every page, and of everything the
/// pages draw, stated in one device space.
///
/// What stays in the colours it had is named with the facade's reason.
pub(crate) fn recolour(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "recolour";
    takes(options, COMMAND, &["--to", "--remove-output-intents"])?;
    let to = options
        .to
        .ok_or_else(|| "recolour needs --to gray|rgb|cmyk".to_string())?;
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "recolouring it")?;
    let asked = RecolourOptions {
        remove_output_intents: options.remove_output_intents,
        ..RecolourOptions::to(to)
    };
    let report = tinker_pdf::recolour::apply(&mut editor, &asked)
        .map_err(|error| format!("{path}: {error}"))?;

    let off = match report.deviation > 0.0 {
        true => format!(", {:.2} of a level in 255 off at most", report.deviation),
        false => String::new(),
    };
    let mut lines = vec![
        format!(
            "  {path}: {} recoloured, {} written",
            pages(doc.page_count()),
            plural(report.written.len(), "object", "objects")
        ),
        format!(
            "  colour: {}, {}, {} and {} converted{off}",
            plural(report.colours, "colour", "colours"),
            plural(report.images, "image", "images"),
            plural(report.shadings, "shading", "shadings"),
            plural(
                report.colorants,
                "space of colorants",
                "spaces of colorants"
            ),
        ),
    ];
    if asked.remove_output_intents {
        let taken = plural(report.output_intents, "output intent", "output intents");
        lines.push(format!("  colour: {taken} taken out"));
    }
    lines.extend(report.left.iter().map(|left| format!("  colour: {left}")));
    lines.extend(save_to(options, &mut editor, out, collected())?);
    Ok(lines)
}

/// `tpdf trim <file.pdf> --area AREA --out FILE [--margin M] [--exclude]
/// [--page N | --pages LIST] [--fonts PATH] [--metric-matching on|off]`: what is not in
/// the area taken out of each page named, or of every page, and with `--exclude` what is
/// in it.
///
/// With `--auto` in place of `--area`, the crop box of each is set to what the page draws
/// and nothing is taken out. How far text reaches whose font the document does not embed
/// is read from the faces `--fonts` names. What stays unjudged is named with the facade's
/// reason.
pub(crate) fn trim(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "trim";
    let own = [
        "--area",
        "--auto",
        "--margin",
        "--exclude",
        "--page",
        "--pages",
        "--fonts",
        "--metric-matching",
    ];
    takes(options, COMMAND, &own)?;
    let area = match (options.area, options.auto) {
        (None, false) => return Err("trim needs --area AREA or --auto".to_string()),
        (Some(_), true) => return Err("choose one of --area and --auto".to_string()),
        (None, true) if options.exclude => {
            return Err("--exclude is for --area, and --auto takes nothing out".to_string())
        }
        (None, true) => None,
        (Some(TrimArea::PageBox(boundary, _)), false) => Some(TrimArea::PageBox(
            boundary,
            options.margins.unwrap_or_default(),
        )),
        (Some(_), false) if options.margins.is_some() => {
            return Err("--margin is for a box of the page and for --auto".to_string())
        }
        (Some(area), false) => Some(area),
    };
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let named = write_pages(options, doc.page_count(), path)?;
    // Every page at once where all are meant, so that what they share is trimmed once.
    let some = options.listed.as_ref().map(|_| named.as_slice());
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &rewrite(), &inputs, "trimming it")?;
    let fonts = options.font_provider()?;
    let failed = |error: FilterError| format!("{path}: {error}");

    let (mut lines, write) = match area {
        Some(area) => {
            let asked = TrimOptions {
                excludes: options.exclude,
                fonts,
                metric_matching: options.metric_matching,
                ..TrimOptions::to(area)
            };
            let reports = match some {
                None => vec![trim::apply(&mut editor, &asked).map_err(failed)?],
                Some(some) => some
                    .iter()
                    .map(|index| trim::page(&mut editor, *index, &asked).map_err(failed))
                    .collect::<Result<_, _>>()?,
            };
            let written: BTreeSet<_> = reports.iter().flat_map(|r| &r.written).collect();
            let left: BTreeSet<_> = reports.iter().flat_map(|r| &r.left).collect();
            let removed = reports.iter().map(|report| report.removed).sum();
            let clipped: usize = reports.iter().map(|report| report.clipped).sum();
            let mut lines = vec![
                format!(
                    "  {path}: {} trimmed, {} written",
                    pages(named.len()),
                    plural(written.len(), "object", "objects")
                ),
                format!(
                    "  content: {} taken out, {clipped} put under a clip",
                    plural(removed, "graphics object", "graphics objects"),
                ),
            ];
            lines.extend(left.iter().map(|left| format!("  content: {left}")));
            (lines, collected())
        }
        None => {
            let asked = CropOptions {
                margins: options.margins.unwrap_or_default(),
                fonts,
                metric_matching: options.metric_matching,
                ..CropOptions::with_margin(0.0)
            };
            let reports = match some {
                None => vec![trim::auto_crop(&mut editor, &asked).map_err(failed)?],
                Some(some) => some
                    .iter()
                    .map(|index| trim::auto_crop_page(&mut editor, *index, &asked).map_err(failed))
                    .collect::<Result<_, _>>()?,
            };
            let cropped: Vec<_> = reports.iter().flat_map(|r| &r.cropped).collect();
            let mut lines = vec![format!(
                "  {path}: {} of {} cropped to what is drawn",
                cropped.len(),
                pages(named.len())
            )];
            lines.extend(cropped.iter().map(|(index, to)| {
                let tinker_pdf::Rect { x0, y0, x1, y1 } = to;
                format!("  page {}: {x0:.2} {y0:.2} {x1:.2} {y1:.2}", index + 1)
            }));
            let left = reports.iter().flat_map(|report| &report.left);
            lines.extend(left.map(|left| {
                let page = left.within;
                format!(
                    "  {} {} R keeps its crop box: {}",
                    page.num, page.gen, left.why
                )
            }));
            (lines, rewrite())
        }
    };
    lines.extend(save_to(options, &mut editor, out, write)?);
    Ok(lines)
}

/// `tpdf optimise <file.pdf> --preset screen|ebook|print|prepress --out FILE [--within P]
/// [--drop-standard-14]`: the file written by the facade's [`Preset`] of that name.
///
/// What the flags of every writing command say stands in the place of what the preset
/// says of the same thing, `--font-policy` of its fonts and [`image_policy`]'s of its
/// images.
pub(crate) fn optimise(options: &Options) -> Result<Vec<String>, String> {
    const COMMAND: &str = "optimise";
    takes(
        options,
        COMMAND,
        &["--preset", "--within", "--drop-standard-14"],
    )?;
    let mut asked = options.preset.map(Preset::options).ok_or_else(|| {
        let names = Preset::ALL.map(Preset::name);
        format!("{COMMAND} needs --preset {}", names.join("|"))
    })?;
    if options.given.iter().any(|flag| flag == "--font-policy") {
        asked.fonts = options.font_policy;
    }
    asked.images = image_policy(options, asked.images)?;
    if let Some(within) = options.within {
        asked.content = ContentPolicy::MinifyWithin(within);
    }
    if options.drop_standard_14 {
        asked.standard_14 = Standard14Programs::Drop;
    }
    let out = needs_out(options, COMMAND, "FILE")?;
    let path = only_input(options, COMMAND)?;
    let doc = open_input(path, options)?;
    let mut editor = doc.editor();
    let inputs = [(path, doc.is_encrypted())];
    check(&editor, &asked.write, &inputs, "optimising it")?;

    let mut lines = vec![format!(
        "  {path}: {}, {} bytes",
        pages(doc.page_count()),
        doc.cos().bytes().len()
    )];
    lines.extend(save_by(&asked, &mut editor, out)?);
    Ok(lines)
}

/// The options `outline-text`, `recolour`, `trim`, `forms fill` and `forms reset` write
/// with: what nothing names any more is not written.
pub(crate) fn collected() -> WriteOptions {
    WriteOptions {
        garbage_collect: true,
        ..rewrite()
    }
}

/// The options every command here writes with: a rewrite, as this module's
/// documentation says, and otherwise the facade's defaults.
pub(crate) fn rewrite() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    }
}

/// [`save_by`] with the font and image policies asked for.
pub(crate) fn save_to(
    options: &Options,
    editor: &mut DocumentEditor,
    out: &str,
    write: WriteOptions,
) -> Result<Vec<String>, String> {
    save_by(&save_options(options, write)?, editor, out)
}

/// What a command saves with: `write`, and the font and image policies asked
/// for.
pub(crate) fn save_options(options: &Options, write: WriteOptions) -> Result<SaveOptions, String> {
    Ok(SaveOptions {
        write,
        fonts: options.font_policy,
        images: image_policy(options, ImagePolicy::Keep)?,
        ..SaveOptions::default()
    })
}

/// Saves through the facade's door, writes the file, and says what was written and what
/// each pass did.
fn save_by(
    asked: &SaveOptions,
    editor: &mut DocumentEditor,
    out: &str,
) -> Result<Vec<String>, String> {
    let saved = save(editor, asked);
    write_saved(asked, out, editor.page_refs().len(), &saved)
}

/// Writes a document of so many pages that a save by `asked` has made as `out`, and says
/// what was written and what each pass did.
pub(crate) fn write_saved(
    asked: &SaveOptions,
    out: &str,
    count: usize,
    saved: &Saved,
) -> Result<Vec<String>, String> {
    std::fs::write(out, &saved.bytes).map_err(|e| format!("writing {out}: {e}"))?;
    let mut lines = vec![format!(
        "wrote {out} ({}, {} bytes)",
        pages(count),
        saved.bytes.len()
    )];
    lines.extend(filter_lines(saved.filters.as_ref()));
    lines.extend(content_line(asked, saved));
    lines.extend(standard_14_lines(&saved.standard_14));
    lines.extend(font_lines(&saved.fonts));
    lines.extend(image_lines(&saved.images));
    Ok(lines)
}

/// What came of undoing the filters of the streams
/// ([`WriteOptions::undo_filters`]): nothing to say where nobody asked for it, and
/// otherwise a line for each stream that was written with the filters it came
/// with, with the facade's reason (ruling 10).
fn filter_lines(report: Option<&FilterReport>) -> Vec<String> {
    let Some(report) = report else {
        return Vec::new();
    };
    let mut lines = vec![match report.kept.len() {
        0 => "  filters: undone".to_string(),
        kept => format!(
            "  filters: undone, but for those of {}",
            plural(kept, "stream", "streams")
        ),
    }];
    lines.extend(report.kept.iter().map(|kept| format!("  filters: {kept}")));
    lines
}

/// `--images`, `--bilevel` and `--max-ppi` as the facade's [`ImagePolicy`]:
/// `otherwise` when none of the three is given, and else a recoding with what they
/// say, each in the place of what `otherwise` has of it; [`ImagePolicy::Keep`], the
/// facade's default, has each kind kept as stored. What says how one
/// of them is done — `--jpeg-*` of `--images jpeg`, `--resample` and
/// `--threshold-ppi` of `--max-ppi` — is refused without it.
///
/// `--images jpeg` needs `--jpeg-preset` or `--jpeg-tables`: the facade codes
/// with the caller's quantisation tables and has no quality setting, and a
/// table this command chose would be a default of its own (ruling 11). A table
/// the encoder will not take — a zero entry — is the facade's to refuse, image
/// by image, in the report.
fn image_policy(options: &Options, otherwise: ImagePolicy) -> Result<ImagePolicy, String> {
    let jpeg = options.images == Some(Continuous::Jpeg);
    if let Some(flag) = options
        .given
        .iter()
        .find(|flag| !jpeg && flag.starts_with("--jpeg-"))
    {
        return Err(format!("{flag} is for --images jpeg"));
    }
    if options.max_ppi.is_none() {
        let of_a_resolution = ["--resample", "--threshold-ppi"];
        let mut given = options.given.iter();
        if let Some(flag) = given.find(|flag| of_a_resolution.contains(&flag.as_str())) {
            return Err(format!("{flag} is for --max-ppi"));
        }
    }
    if options.images.is_none() && options.bilevel.is_none() && options.max_ppi.is_none() {
        return Ok(otherwise);
    }
    let mut recoding = match otherwise {
        ImagePolicy::Keep => ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep),
        ImagePolicy::Recode(recoding) => recoding,
    };
    if let Some(continuous) = options.images {
        recoding.continuous = match continuous {
            Continuous::Keep => ContinuousCodec::Keep,
            Continuous::Flate => ContinuousCodec::Flate,
            Continuous::Jpeg => ContinuousCodec::Jpeg(jpeg_tables(options)?),
        };
    }
    if let Some(bilevel) = options.bilevel {
        recoding.bilevel = bilevel;
    }
    if options.jpeg_progressive {
        recoding.jpeg_process = JpegProcess::Progressive;
    }
    if options.jpeg_optimised {
        recoding.jpeg_huffman = JpegHuffman::Optimised;
    }
    if options.max_ppi.is_some() {
        recoding.max_ppi = options.max_ppi;
        recoding.resampling = options.resampling.unwrap_or_default();
        recoding.threshold_ppi = options.threshold_ppi;
    }
    Ok(ImagePolicy::Recode(recoding))
}

/// `--jpeg-preset NAME`, or `--jpeg-tables FILE`: exactly 128 bytes, the
/// luminance table and then the chrominance one, each in natural row-major
/// order as [`JpegTables`] takes them.
fn jpeg_tables(options: &Options) -> Result<JpegTables, String> {
    let path = match (options.jpeg_preset, options.jpeg_tables.as_deref()) {
        (Some(_), Some(_)) => {
            return Err("choose one of --jpeg-preset and --jpeg-tables".to_string())
        }
        (Some(preset), None) => {
            return Ok(JpegTables {
                subsampled: options.jpeg_subsampled,
                ..JpegTables::preset(preset)
            })
        }
        (None, Some(path)) => path,
        (None, None) => {
            return Err(
                "--images jpeg needs --jpeg-preset NAME or --jpeg-tables FILE: the facade \
                 codes with the caller's quantisation tables, and this command chooses none"
                    .to_string(),
            )
        }
    };
    let bytes = std::fs::read(path).map_err(|e| format!("--jpeg-tables {path}: {e}"))?;
    let (Some(luminance), Some(chrominance), 128) = (
        bytes.get(..64).and_then(|t| <[u8; 64]>::try_from(t).ok()),
        bytes
            .get(64..128)
            .and_then(|t| <[u8; 64]>::try_from(t).ok()),
        bytes.len(),
    ) else {
        return Err(format!(
            "--jpeg-tables {path}: {} bytes, where two tables of 64 are 128",
            bytes.len()
        ));
    };
    Ok(JpegTables {
        luminance,
        chrominance,
        subsampled: options.jpeg_subsampled,
    })
}

/// What the content pass did in totals: nothing to say when it did not run, and how many
/// streams were rounded where that was asked for.
fn content_line(asked: &SaveOptions, saved: &Saved) -> Option<String> {
    let report = saved.content.report()?;
    let minified = &report.minified;
    let rounded = match asked.content {
        ContentPolicy::MinifyWithin(_) => {
            let rounded = minified.iter().filter(|stream| stream.is_rounded).count();
            format!(" ({rounded} rounded)")
        }
        _ => String::new(),
    };
    Some(format!(
        "  content: {} written in fewer bytes{rounded}, {} left as stored; {} bytes of content \
         before, {} after",
        plural(minified.len(), "stream", "streams"),
        report.kept.len(),
        minified.iter().map(|stream| stream.before).sum::<usize>(),
        minified.iter().map(|stream| stream.after).sum::<usize>()
    ))
}

/// What was done with the programs of the standard fonts: nothing to say when it was not
/// asked for, and otherwise a line for each that went, and for each that stays with the
/// facade's reason (ruling 10).
fn standard_14_lines(outcome: &Standard14Outcome) -> Vec<String> {
    let Some(report) = outcome.report() else {
        return Vec::new();
    };
    if report.dropped.is_empty() && report.kept.is_empty() {
        return vec!["  fonts: no program of a standard font".to_string()];
    }
    let dropped = report.dropped.iter().map(|gone| {
        let (name, bytes) = (&gone.base_font, gone.bytes);
        format!("  fonts: /{name} is the reader's own; its program of {bytes} bytes is gone")
    });
    let kept = report.kept.iter().map(|kept| format!("  fonts: {kept}"));
    dropped.chain(kept).collect()
}

/// What the image pass did: nothing to say when it did not run, and
/// otherwise a line for the totals and one for each image, recoded or left
/// as stored with the facade's reason (ruling 10).
fn image_lines(outcome: &ImageOutcome) -> Vec<String> {
    let Some(report) = outcome.report() else {
        return Vec::new();
    };
    let mut lines = vec![format!(
        "  images: {} recoded, {} left as stored; {} bytes of image before, {} after",
        report.recoded.len(),
        report.untouched.len(),
        report.bytes_before(),
        report.bytes_after()
    )];
    for done in &report.recoded {
        let mut line = format!(
            "  images: image {} {} R recoded as {:?}, {}x{} to {}x{}, {} bytes to {}",
            done.image.num,
            done.image.gen,
            done.coding,
            done.size.0,
            done.size.1,
            done.resized.0,
            done.resized.1,
            done.before,
            done.after
        );
        if let Some(mask) = &done.soft_mask {
            line.push_str(&format!(
                "; its own opacity as the soft mask {} {} R",
                mask.num, mask.gen
            ));
        }
        if let Some(globals) = &done.globals {
            line.push_str(&format!(
                "; its symbols in the stream {} {} R",
                globals.num, globals.gen
            ));
        }
        if let Some(why) = &done.resolution_kept {
            line.push_str(&format!("; its resolution kept: {why}"));
        }
        lines.push(line);
    }
    for whole in &report.untouched {
        lines.push(format!("  images: {whole}"));
    }
    if matches!(outcome, ImageOutcome::RecodedButTheOriginalsRemain(_)) {
        lines.push("  images: the original streams are still in the file".to_string());
    }
    lines
}

/// What the font pass did, a line for the totals and one for each program it
/// left whole, with the reason the facade gives (ruling 10).
fn font_lines(outcome: &SubsetOutcome) -> Vec<String> {
    let Some(report) = outcome.report() else {
        return vec!["  fonts: every program written through as it arrived".to_string()];
    };
    let measured = report.subsetted.len()
        + report.untouched.len()
        + report.type3.len()
        + report.type3_untouched.len();
    if measured == 0 {
        return vec!["  fonts: nothing embedded to cut".to_string()];
    }
    let mut lines = vec![format!(
        "  fonts: {} cut to the glyphs drawn, {} measured; {} bytes of program before, {} after",
        plural(report.subsetted.len(), "program", "programs"),
        plural(report.type3.len(), "Type 3 font", "Type 3 fonts"),
        report.bytes_before(),
        report.bytes_after()
    )];
    if !report.joined.is_empty() {
        lines.push(format!(
            "  fonts: {} gone, whose glyphs another holds",
            plural(report.joined.len(), "program", "programs")
        ));
    }
    for whole in &report.untouched {
        lines.push(format!("  fonts: {whole}"));
    }
    for kept in &report.unconverted {
        lines.push(format!("  fonts: {kept}"));
    }
    for apart in &report.apart {
        lines.push(format!("  fonts: {apart}"));
    }
    for whole in &report.type3_untouched {
        lines.push(format!("  fonts: Type 3 {whole}"));
    }
    if matches!(outcome, SubsetOutcome::CutButTheOriginalsRemain(_)) {
        lines.push("  fonts: the original programs are still in the file".to_string());
    }
    lines
}

/// `--out`, which every command here needs: a file, or for `split` a
/// directory.
pub(crate) fn needs_out<'a>(
    options: &'a Options,
    command: &str,
    what: &str,
) -> Result<&'a str, String> {
    options
        .out
        .as_deref()
        .ok_or_else(|| format!("{command} needs --out {what}"))
}

/// Whether the two paths lead to one file, which is there.
pub(crate) fn are_one(path: &str, other: &str) -> bool {
    let real = |path: &str| std::fs::canonicalize(path).ok();
    real(path).is_some_and(|path| Some(path) == real(other))
}

/// The one file a command that rewrites a single document was given.
///
/// More than one is refused rather than looped over, as the reading commands
/// do: they would all be written to the one `--out`, each over the last.
pub(crate) fn only_input<'a>(options: &'a Options, command: &str) -> Result<&'a str, String> {
    match options.files.as_slice() {
        [path] => Ok(path.as_str()),
        files => Err(format!(
            "{command} rewrites one file and was given {}",
            files.len()
        )),
    }
}

/// Asks the facade whether saving `editor` with `write` would undo an
/// encryption ([`DocumentEditor::check_save`], this module's documentation),
/// and says so in this command's words, naming the first encrypted input.
pub(crate) fn check(
    editor: &DocumentEditor,
    write: &WriteOptions,
    inputs: &[(&str, bool)],
    doing: &str,
) -> Result<(), String> {
    editor.check_save(write).map_err(|refusal| {
        let path = inputs
            .iter()
            .find(|(_, encrypted)| *encrypted)
            .map_or("an input", |(path, _)| *path);
        refused(refusal, path, doing)
    })
}

/// The facade's [`SaveRefusal`], in this command's words, about `path`.
fn refused(refusal: SaveRefusal, path: &str, doing: &str) -> String {
    match refusal {
        SaveRefusal::WouldDecrypt => format!(
            "{path} is encrypted, and a rewrite would write it decrypted; \
             `tpdf decrypt` it first, and `tpdf encrypt` the result if it should stay encrypted"
        ),
        SaveRefusal::OwnerAuthorityNeeded { .. } => format!(
            "{path}: opened as its user, from whom the owner withholds {}; \
             {doing} would lift that, so it needs the owner password",
            refusal.withheld().join(", ")
        ),
        SaveRefusal::NotEncrypted => format!("{path} is not encrypted"),
        other => format!("{path}: {other}"),
    }
}

/// The flags every command that rewrites a document takes: where it writes, how
/// quietly, the password that opens an encrypted input, and the save door's two
/// policies.
const SAVE_FLAGS: [&str; 14] = [
    "--out",
    "--quiet",
    "--password",
    "--font-policy",
    "--images",
    "--bilevel",
    "--max-ppi",
    "--resample",
    "--threshold-ppi",
    "--jpeg-preset",
    "--jpeg-tables",
    "--jpeg-subsampled",
    "--jpeg-progressive",
    "--jpeg-optimised",
];

/// Refuses a flag `command` would ignore: one outside [`SAVE_FLAGS`] and its
/// own.
///
/// Every flag parses globally, so without this a writing command took a
/// flag meant for another and did nothing with it: `rotate --fonts keep`
/// subset a face somebody asked to keep — `--fonts` names faces to draw with
/// and `--font-policy` is the one that keeps them — and `merge --pages 1-2`
/// merged every page. A command that writes a file does not get to guess
/// that a flag did not matter.
pub(crate) fn takes(options: &Options, command: &str, own: &[&str]) -> Result<(), String> {
    takes_only(options, command, &[&SAVE_FLAGS, own].concat())
}

/// Refuses a flag that is not one of `taken`, which are all `command` takes.
pub(crate) fn takes_only(options: &Options, command: &str, taken: &[&str]) -> Result<(), String> {
    let Some(flag) = options
        .given
        .iter()
        .find(|flag| !taken.contains(&flag.as_str()))
    else {
        return Ok(());
    };
    let hint = match flag.as_str() {
        "--fonts" => {
            "; it names faces to draw with, and what happens to the embedded programs \
             is --font-policy subset|keep"
        }
        _ => "",
    };
    Err(format!("{command} takes no {flag}{hint}"))
}

/// Opens an input a writing command reads, refusing a `--password` it would
/// ignore.
///
/// `--password` opens an encrypted input. On one that is not encrypted it
/// opens nothing, and the likeliest reading of `encrypt clear.pdf --password
/// P` is a person who took it for the new file's password and would get a
/// file anybody opens.
pub(crate) fn open_input(path: &str, options: &Options) -> Result<Document, String> {
    open_drawn(path, options, None)
}

/// [`open_input`] for a command that draws pages, with the faces of `fonts`.
pub(crate) fn open_drawn(
    path: &str,
    options: &Options,
    fonts: Option<&Arc<dyn FontProvider>>,
) -> Result<Document, String> {
    let (doc, _) = open(
        path,
        Reads::Whole,
        options.password.as_deref(),
        fonts,
        options.metric_matching,
    )?;
    password_used(path, &doc, options)?;
    Ok(doc)
}

/// Refuses a `--password` that opened nothing of `doc`, which is not encrypted.
pub(crate) fn password_used(path: &str, doc: &Document, options: &Options) -> Result<(), String> {
    match options.password.is_some() && !doc.is_encrypted() {
        true => Err(format!(
            "{path} is not encrypted, so --password opens nothing; the passwords a new \
             file is locked with are encrypt's --user-password and --owner-password"
        )),
        false => Ok(()),
    }
}

/// Refuses a list of pages a writing command was given that is not one for a
/// document of `count` pages: a page it does not have, a range that runs
/// backwards in it, an item that comes to no page.
///
/// A reading command skips one ([`Options::pages`]): over a directory of
/// files that is the normal case. A writing command that did would write a
/// document short of what it was asked for, and say nothing.
pub(crate) fn within(list: &PageRanges, count: u32, path: &str) -> Result<(), String> {
    list.check(count).map_err(|error| match error.problem {
        PageRangeProblem::NoPage { page, count } => {
            format!("{path} has {}, so there is no page {page}", pages(count))
        }
        _ => format!("{path}: {error}"),
    })
}

/// The pages a writing command acts on, in the order given: `--page`,
/// `--pages`, or every page.
///
/// A page the list names twice — `1-2,2` — is refused: `rotate` would turn it twice and
/// `stamp` stamp it twice, and the report would count the list rather than
/// the pages. Which of the two a person meant is theirs to say.
pub(crate) fn write_pages(options: &Options, count: u32, path: &str) -> Result<Vec<u32>, String> {
    let Some(list) = &options.listed else {
        return Ok((0..count).collect());
    };
    within(list, count, path)?;
    let pages = list.pages(count);
    let mut seen = BTreeSet::new();
    match pages.iter().find(|page| !seen.insert(**page)) {
        Some(page) => Err(format!(
            "{path}: page {} is named twice in --pages",
            page + 1
        )),
        None => Ok(pages),
    }
}

/// `--entropy FILE`'s first 48 bytes, or the system source's.
fn entropy(options: &Options) -> Result<[u8; 48], String> {
    let path = options
        .entropy
        .as_deref()
        .or(SYSTEM_ENTROPY)
        .ok_or_else(|| {
            "this platform has no system entropy source here; name a file of at least 48 \
         random bytes with --entropy FILE"
                .to_string()
        })?;
    let mut bytes = [0u8; 48];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| format!("--entropy {path}: 48 bytes could not be read: {e}"))?;
    Ok(bytes)
}

/// What the file at `path` is called, without what that ends in.
pub(crate) fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map_or_else(|| "page".to_string(), |s| s.to_string_lossy().into_owned())
}

/// `count` pages, from a page count or a list's length.
pub(crate) fn pages(count: impl TryInto<usize>) -> String {
    plural(count.try_into().unwrap_or(usize::MAX), "page", "pages")
}

pub(crate) fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::written_support::{authored, rewritten, Handed, Key, Locked};
    use tinker_pdf::bates::BatesNumbering;
    use tinker_pdf::pagination::{BatesCounter, HeaderFooter, PageSet, Parity, Tokens};
    use tinker_pdf::recolour::DeviceSpace;
    use tinker_pdf::subset::{
        Apart, ApartReason, DroppedProgram, Joined, KeptProgram, KeptReason, Standard14Report,
        SubsetReport, Unconverted, UnconvertedReason, Untouched, UntouchedReason,
    };
    use tinker_pdf::trim::TrimMargins;
    use tinker_pdf::typeset::{TextFont, TextStyle};
    use tinker_pdf::watermark::{Carrier, Occasion, Scale, Watermark, WatermarkSource};
    use tinker_pdf::{
        Artwork, AuthLevel, Date, DestKind, Destination, Dict, DocumentBuilder, ImageData,
        NewField, NewFieldKind, NewOutputIntent, ObjRef, Object, OutlineEntry, PageBoundary,
        PdfString, Rect, Renaming, RenderOptions, Tag, Target, XrefEntry,
    };

    /// An empty directory of this test's own, named after it.
    pub(crate) fn scratch(name: &str) -> String {
        crate::scratch::empty(&format!("writing-{name}"))
    }

    pub(crate) fn parse(args: &[&str]) -> Options {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        Options::parse(&args).expect("the arguments parse")
    }

    pub(crate) fn fixture(name: &str) -> String {
        format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    pub(crate) fn write(dir: &str, name: &str, bytes: &[u8]) -> String {
        let path = format!("{dir}/{name}");
        std::fs::write(&path, bytes).expect("a scratch file");
        path
    }

    /// The file as the facade reads it, with `password` when it needs one.
    pub(crate) fn reopen(path: &str, password: Option<&str>) -> Document {
        let doc = Document::open(std::fs::read(path).expect(path)).expect("the output opens");
        if let Some(password) = password {
            doc.authenticate(password).expect("the password opens it");
        }
        doc
    }

    /// Each page's text, trimmed.
    pub(super) fn texts(doc: &Document) -> Vec<String> {
        (0..doc.page_count())
            .map(|index| {
                doc.page(index)
                    .expect("the page")
                    .text()
                    .plain_text()
                    .trim()
                    .to_string()
            })
            .collect()
    }

    /// `bytes` as a door takes them: locked with `password` when there is one.
    fn handed<'k>(bytes: Vec<u8>, password: Option<&'k str>) -> Handed<'k> {
        match password {
            Some(password) => Locked {
                bytes,
                key: Key::Password(password),
            }
            .into(),
            None => bytes.into(),
        }
    }

    /// The file a command wrote at `path`, held to the validate-on-save
    /// helper as a save of `input`, the file it opened, and its password when
    /// it is locked: a command opens one document and rewrites it, whatever
    /// else it copies in. `password` opens what it wrote, when that is locked.
    /// A written file is then a valid PDF, not merely one this engine's
    /// tolerant reader opens.
    #[track_caller]
    pub(crate) fn held(
        what: &str,
        input: (&str, Option<&str>),
        path: &str,
        password: Option<&str>,
    ) {
        let before = std::fs::read(input.0).expect(input.0);
        let after = std::fs::read(path).expect(path);
        rewritten(what, handed(before, input.1), handed(after, password));
    }

    /// Every object the file's table lists, as the facade parsed it.
    pub(crate) fn objects(doc: &Document) -> Vec<(ObjRef, std::sync::Arc<Object>)> {
        let cos = doc.cos();
        cos.xref()
            .iter()
            .filter_map(|(number, entry)| {
                let generation = match entry {
                    XrefEntry::Offset { gen, .. } => gen,
                    XrefEntry::InStream { .. } => 0,
                    XrefEntry::Free { .. } => return None,
                };
                let r = ObjRef::new(number, generation);
                cos.get(r).ok().map(|object| (r, object))
            })
            .collect()
    }

    /// How many objects are dictionaries or streams whose `key` is the name
    /// `value`.
    pub(super) fn count_named(doc: &Document, key: &[u8], value: &[u8]) -> usize {
        let cos = doc.cos();
        let (key, value) = (cos.intern(key), cos.intern(value));
        objects(doc)
            .iter()
            .filter(|(_, object)| {
                let dict = match object.as_ref() {
                    Object::Dict(dict) => dict,
                    Object::Stream(stream) => &stream.dict,
                    _ => return false,
                };
                dict.get_name(key) == Some(value)
            })
            .count()
    }

    /// Whether any stream in the file decodes to bytes containing `needle`.
    fn any_stream_says(doc: &Document, needle: &[u8]) -> bool {
        objects(doc).iter().any(|(r, object)| {
            matches!(object.as_ref(), Object::Stream(_))
                && doc
                    .cos()
                    .stream_decoded(*r)
                    .is_ok_and(|data| data.windows(needle.len()).any(|w| w == needle))
        })
    }

    /// A page of text per entry, in Helvetica, so no program is embedded.
    fn pages_saying(lines: &[&str]) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for line in lines {
            builder.add_page(200.0, 100.0, |page| {
                page.text(b"F0", 12.0, 10.0, 50.0, line);
            });
        }
        let bytes = builder.finish();
        authored("a page of text per line", &bytes);
        bytes
    }

    /// Liberation Serif, whole: the face `bundled-fonts` embeds, and the one
    /// the facade's own subsetting tests embed.
    pub(crate) fn face() -> Vec<u8> {
        let path = format!(
            "{}/../../crates/tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(path).expect("the vendored Liberation face")
    }

    /// One page of text over the whole face, as a producer that does not
    /// subset writes it.
    fn whole_face_document() -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"LiberationSerif", &face()));
        builder.add_page(300.0, 100.0, |page| {
            page.text(b"F0", 24.0, 20.0, 40.0, "Hello");
        });
        let bytes = builder.finish();
        authored("a page of text over the whole face", &bytes);
        bytes
    }

    /// The program the output embeds for its one font.
    fn only_program(doc: &Document) -> Vec<u8> {
        let fonts = doc.fonts();
        assert_eq!(fonts.len(), 1, "{fonts:?}");
        fonts[0].program_bytes().expect("the program is embedded")
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_string()).collect()
    }

    /// **`create` is the facade's builder**, given each text of
    /// `testdata/content-text/` with the files beside it, one that shows every
    /// glyph of a face, and then all of them: the file it writes is the
    /// builder's to the byte, under either font policy, and a face that is
    /// embedded whole is named.
    #[test]
    fn create_does_what_the_facade_does() {
        let dir = scratch("create");
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02X}")).collect::<String>();
        let small = fixture("../crates/tinker-pdf-font/tests/woff/synthetic-2.ttf");
        let glyphs: Vec<u8> = (0..263u16).flat_map(u16::to_be_bytes).collect();
        let every = format!(
            "%@media 0 0 99 99\n%@font /Every <{}> /Identity-H\nBT /Every 9 Tf <{}> Tj ET",
            hex(small.as_bytes()),
            hex(&glyphs)
        );
        let texts = ["shapes", "fonts", "cjk", "images"]
            .map(|name| fixture(&format!("content-text/{name}.txt")));
        let every = write(&dir, "every.txt", every.as_bytes());
        let texts = [&texts[..], &[every]].concat();

        let made = |texts: &[String], subset: bool| {
            let mut builder = DocumentBuilder::new();
            builder.set_subset_fonts(subset);
            let mut pages = Vec::new();
            for path in texts {
                let text = std::fs::read(path).expect("the text");
                let beside = Path::new(path).parent().expect("a directory");
                let made = builder.add_content_text(&text, |f| std::fs::read(beside.join(f)));
                pages.push(made.unwrap_or_else(|slip| panic!("{path}: {slip}")));
            }
            let (bytes, whole) = builder.finish_reporting();
            authored("the pages of the texts", &bytes);
            (pages, bytes, whole)
        };
        let alone = texts.iter().map(std::slice::from_ref);
        for (at, texts) in alone.chain([&texts[..]]).enumerate() {
            for (policy, subset) in [("subset", true), ("keep", false)] {
                let out = format!("{dir}/{at}-{policy}.pdf");
                let mut args: Vec<&str> = texts.iter().map(String::as_str).collect();
                args.extend(["--font-policy", policy, "--out", &out]);
                let lines = create(&parse(&args)).expect("it writes the file");
                let (counts, expected, whole) = made(texts, subset);
                let bytes = std::fs::read(&out).expect("it is written");
                assert!(bytes == expected, "{out}");
                let mut said: Vec<String> = texts
                    .iter()
                    .zip(&counts)
                    .map(|(path, count)| format!("  {path}: {}", pages(*count)))
                    .collect();
                said.push(format!(
                    "wrote {out} ({}, {} bytes)",
                    pages(counts.iter().sum::<usize>()),
                    bytes.len()
                ));
                let named = |font: &tinker_pdf::EmbeddedWhole| font.resource == b"Every";
                assert_eq!(whole.iter().any(named), subset && at >= 4, "{out}");
                said.extend(whole.iter().map(|font| format!("  fonts: {font}")));
                assert_eq!(lines, said);
            }
        }
    }

    /// A slip in a text is printed with the text's name and its line, and a
    /// file it names is looked for beside it; nothing is written of any text
    /// then, and a flag `create` would ignore is refused.
    #[test]
    fn create_writes_nothing_of_a_text_with_a_slip() {
        let dir = scratch("create-refusals");
        let out = format!("{dir}/out.pdf");
        let whole = write(&dir, "whole.txt", b"%@media 0 0 9 9\n0 0 9 9 re f");
        let slip = write(&dir, "slip.txt", b"%@media 0 0 9 9\n0 0 9 9 rect f");
        let named = write(
            &dir,
            "named.txt",
            b"%@media 0 0 9 9\n\n%@image /I (plan.png)\n/I Do",
        );
        let refused = |args: &[&str]| {
            let args: Vec<&str> = args.iter().copied().chain(["--out", &out]).collect();
            create(&parse(&args)).err().unwrap_or_default()
        };
        assert_eq!(
            refused(&[&whole, &slip]),
            format!("{slip}: line 2: rect is no operator of a page's content")
        );
        let missing = refused(&[&named]);
        let expected = format!("{named}: line 3: the file plan.png cannot be read: ");
        assert!(missing.starts_with(&expected), "{missing}");
        let absent = format!("{dir}/absent.txt");
        assert!(refused(&[&absent]).starts_with(&format!("reading {absent}: ")));
        for flag in [
            ["--images", "flate"],
            ["--password", "secret"],
            ["--pages", "1"],
        ] {
            assert_eq!(
                refused(&[&whole, flag[0], flag[1]]),
                format!("create takes no {}", flag[0])
            );
        }
        assert!(!Path::new(&out).exists(), "nothing was written");

        // The one that names a picture, once it is there.
        let picture = fixture("../crates/tinker-pdf/tests/cbz/source/page1.png");
        let picture = std::fs::read(picture).expect("the picture");
        write(&dir, "plan.png", &picture);
        assert_eq!(refused(&[&whole, &named]), "");
        let made = std::fs::read(&out).expect("it is written");
        authored("a text and the picture beside it", &made);
        assert_eq!(reopen(&out, None).page_count(), 2);
    }

    #[test]
    fn merge_appends_every_page_of_each_later_file_in_order() {
        let dir = scratch("merge");
        let out = format!("{dir}/merged.pdf");
        let (first, second) = (fixture("simple-text.pdf"), fixture("outline-3level.pdf"));
        let lines = merge(&parse(&[&first, &second, "--out", &out])).expect("merges");
        assert_eq!(lines[0], format!("  {first}: 3 pages"), "{lines:?}");
        assert_eq!(lines[1], format!("  {second}: 6 pages"), "{lines:?}");

        let merged = reopen(&out, None);
        assert_eq!(merged.page_count(), 9);
        let mut expected: Vec<String> = (1..=3)
            .map(|n| format!("Tinker fixture, page {n} of 3"))
            .collect();
        expected.extend((1..=6).map(|n| format!("Outline fixture, page {n}")));
        assert_eq!(texts(&merged), expected);
        held("the merged file", (&first, None), &out, None);
    }

    /// What pages share they share in the merged file, and what two files both
    /// hold is written once too.
    #[test]
    fn a_merge_writes_a_resource_its_pages_share_once() {
        let dir = scratch("merge-shared");
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Gray8 {
                width: 2,
                height: 2,
                data: &[0, 85, 170, 255],
            }
        ));
        for _ in 0..3 {
            builder.add_page(50.0, 50.0, |page| page.image(b"Im0", 0.0, 0.0, 50.0, 50.0));
        }
        let built = builder.finish();
        authored("three pages drawing one image", &built);
        let shared = write(&dir, "shared.pdf", &built);
        assert_eq!(count_named(&reopen(&shared, None), b"Subtype", b"Image"), 1);

        let out = format!("{dir}/merged.pdf");
        let first = fixture("simple-text.pdf");
        merge(&parse(&[&first, &shared, &shared, "--out", &out])).expect("merges");
        let merged = reopen(&out, None);
        assert_eq!(merged.page_count(), 9);
        assert_eq!(
            count_named(&merged, b"Subtype", b"Image"),
            1,
            "six pages drawing one image carry one image"
        );
        for index in 3..9 {
            assert_eq!(merged.page(index).expect("page").images().len(), 1);
        }
        held("the merged file", (&first, None), &out, None);
    }

    /// The document `builder` is given two pages of text to, with an outline of
    /// one item that leads to the second by the name `notes`, and the elements
    /// `kind` tags them as.
    fn two_pages(mut builder: DocumentBuilder, line: &str, kind: &[u8]) -> Vec<u8> {
        builder.add_base_font(b"F0", b"Helvetica");
        for (page, line) in [line, "notes"].into_iter().enumerate() {
            builder.add_page(200.0, 100.0, |drawn| {
                let tag = Tag::new(kind).id(format!("line {page}").as_bytes());
                drawn.tagged_with(&tag, |drawn| drawn.text(b"F0", 12.0, 10.0, 50.0, line));
            });
        }
        assert!(builder.add_named_destination(b"notes", 1, DestKind::Fit));
        assert!(builder.set_outline(vec![OutlineEntry {
            title: format!("Notes of {line}"),
            target: Some(Target::Named(b"notes".to_vec())),
            open: false,
            children: Vec::new(),
            ..OutlineEntry::default()
        }]));
        let bytes = builder.finish();
        authored("two pages with an outline", &bytes);
        bytes
    }

    /// Two pages, on the first of which a field called `name` holds `value`.
    fn a_form(line: &str, value: &str) -> Vec<u8> {
        let input = two_pages(DocumentBuilder::new(), line, b"P");
        let mut editor = Document::open(input.clone()).expect("it opens").editor();
        let kind = NewFieldKind::Text {
            page: 0,
            rect: Rect {
                x0: 10.0,
                y0: 10.0,
                x1: 90.0,
                y1: 30.0,
            },
            value: Some(value.to_string()),
            max_len: None,
        };
        editor
            .add_field(&NewField::new("name", kind))
            .expect("the field is made");
        let bytes = editor.save(&rewrite());
        rewritten("two pages with a field", input, bytes.clone());
        bytes
    }

    /// Two pages tagged with a type the document maps to `standard`.
    fn tagged(line: &str, standard: &[u8]) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.set_language("en");
        assert!(builder.map_role(b"Line", standard));
        two_pages(builder, line, b"Line")
    }

    /// What the facade makes of `second` put into `first`, each called after its
    /// file.
    fn put_together(first: &str, second: &str, how: MergeOptions) -> (Vec<u8>, Merged) {
        let mut editor = reopen(first, None).editor();
        let mut merge = Merge::new(&mut editor, how);
        merge
            .append(&reopen(second, None), &stem(second))
            .expect("it is put in");
        let merged = merge.finish();
        let bytes = facades(&mut editor, true);
        let before = std::fs::read(first).expect(first);
        rewritten("the facade's merge", before, bytes.clone());
        (bytes, merged)
    }

    /// The bytes the facade saves `editor` as, asked as a writing command asks.
    fn facades(editor: &mut DocumentEditor, deduplicate_streams: bool) -> Vec<u8> {
        let write = WriteOptions {
            deduplicate_streams,
            ..rewrite()
        };
        let how = SaveOptions {
            write,
            ..SaveOptions::default()
        };
        save(editor, &how).bytes
    }

    /// `merge` is the facade's merge: over two forms and over two tagged
    /// documents it writes the bytes the facade's makes, under each renaming and
    /// each outline mode, the first of each the default, and says what the facade
    /// says was renamed.
    #[test]
    fn a_merge_of_two_forms_and_of_two_tagged_files_is_the_facades() {
        let dir = scratch("merge-facade");
        let write = |name: &str, bytes: Vec<u8>| write(&dir, name, &bytes);
        let forms = [
            write("letter.pdf", a_form("a letter", "Ann")),
            write("reply.pdf", a_form("a reply", "Bob")),
        ];
        let books = [
            write("novel.pdf", tagged("a novel", b"P")),
            write("sequel.pdf", tagged("a sequel", b"H1")),
        ];
        for ([first, second], renamed) in [
            (&forms, &["destination \"notes\"", "field \"name\""][..]),
            (
                &books,
                &["destination \"notes\"", "structure type \"Line\""],
            ),
        ] {
            let mut written: Vec<Vec<u8>> = Vec::new();
            for (flags, renaming, each) in [
                (&[][..], Renaming::Numbered, false),
                (
                    &["--renaming", "numbered", "--outline", "joined"],
                    Renaming::Numbered,
                    false,
                ),
                (&["--renaming", "named"], Renaming::Named, false),
                (&["--outline", "per-document"], Renaming::Numbered, true),
                (
                    &["--outline", "per-document", "--renaming", "named"],
                    Renaming::Named,
                    true,
                ),
            ] {
                let out = format!("{dir}/out.pdf");
                let mut args = vec![first.as_str(), second.as_str(), "--out", &out];
                args.extend(flags);
                let lines = merge(&parse(&args)).expect("merges");
                held("the merged file", (first, None), &out, None);

                let how = MergeOptions {
                    renaming,
                    outline: match each {
                        true => OutlineMode::PerDocument { first: stem(first) },
                        false => OutlineMode::Joined,
                    },
                };
                let (bytes, merged) = put_together(first, second, how);
                let file = std::fs::read(&out).expect("the merged file");
                assert!(file == bytes, "{flags:?} of {first} is not the facade's");

                assert_eq!(merged.warnings, [], "{flags:?}");
                let said = merged.renamed.iter().map(|name| format!("    {name}"));
                let mut expected = vec![
                    format!("  {first}: 2 pages"),
                    format!("  {second}: 2 pages"),
                ];
                expected.extend(said);
                expected.push(format!("wrote {out} (4 pages, {} bytes)", file.len()));
                assert_eq!(lines[..expected.len()], expected, "{flags:?}");
                for name in renamed {
                    let to = match renaming {
                        Renaming::Named => format!(" is \"{}_", stem(second)),
                        _ => "_2\"".to_string(),
                    };
                    let mut lines = lines.iter();
                    let listed = lines.any(|l| l.trim().starts_with(name) && l.contains(&to));
                    assert!(listed, "{flags:?}: no {name} in {expected:?}");
                }

                let doc = reopen(&out, None);
                let outline = doc.outline();
                let titles: Vec<&str> = outline.iter().map(|item| item.title.as_str()).collect();
                match each {
                    true => assert_eq!(titles, [stem(first), stem(second)]),
                    false => assert_eq!(titles.len(), 2, "{titles:?}"),
                }
                written.push(file);
            }
            let [plain, default, others @ ..] = &written[..] else {
                panic!("{} files", written.len());
            };
            assert!(plain == default, "numbered and joined are the defaults");
            for (at, file) in others.iter().enumerate() {
                assert!(plain != file && !others[..at].contains(file), "{at}");
            }
        }
    }

    /// Two files one program wrote have the same names by the hundred. The first
    /// twenty of a kind are listed, and the rest are counted.
    #[test]
    fn a_merge_lists_twenty_names_of_a_kind_and_counts_the_rest() {
        let dir = scratch("merge-names");
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 100.0, |_| {});
        for name in 0..23 {
            let name = format!("section.{name:02}");
            assert!(builder.add_named_destination(name.as_bytes(), 0, DestKind::Fit));
        }
        let bytes = builder.finish();
        authored("twenty-three destinations", &bytes);
        let (first, second) = (write(&dir, "a.pdf", &bytes), write(&dir, "b.pdf", &bytes));
        let out = format!("{dir}/merged.pdf");
        let lines = merge(&parse(&[&first, &second, "--out", &out])).expect("merges");
        held("the merged file", (&first, None), &out, None);
        let listed = (0..20)
            .map(|at| format!("    destination \"section.{at:02}\" is \"section.{at:02}_2\""));
        let mut expected = vec![format!("  {first}: 1 page"), format!("  {second}: 1 page")];
        expected.extend(listed);
        expected.push("    3 more destination names are renamed".to_string());
        assert_eq!(lines[..expected.len()], expected);
        assert!(
            lines[expected.len()].starts_with(&format!("wrote {out} (2 pages")),
            "{lines:?}"
        );
    }

    /// What the merged file has not of one of them is said under its name, and a
    /// file that cannot be merged into is refused by its own.
    #[test]
    fn a_merge_says_what_was_left_out_and_of_which_file() {
        let dir = scratch("merge-left-out");
        let first = fixture("simple-text.pdf");
        let input = pages_saying(&["shown alone"]);
        let mut editor = Document::open(input.clone()).expect("it opens").editor();
        let mut preferences = Dict::new();
        preferences.insert(editor.intern(b"CenterWindow"), Object::Bool(true));
        editor
            .set_entry("/Root/ViewerPreferences", Object::Dict(preferences))
            .expect("the entry is set");
        let bytes = editor.save(&rewrite());
        rewritten("a page with preferences", input, bytes.clone());
        let second = write(&dir, "second.pdf", &bytes);
        let out = format!("{dir}/merged.pdf");
        let lines = merge(&parse(&[&first, &second, &first, "--out", &out])).expect("merges");
        held("the merged file", (&first, None), &out, None);
        assert_eq!(
            lines[..4],
            [
                format!("  {first}: 3 pages"),
                format!("  {second}: 1 page"),
                "    /ViewerPreferences is not the same in both, and was left out".to_string(),
                format!("  {first}: 3 pages"),
            ]
        );

        let bare = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n\
            trailer\n<< /Root 1 0 R /Size 2 >>\n";
        let bare = write(&dir, "bare.pdf", bare);
        let refused = format!("{dir}/refused.pdf");
        assert_eq!(
            merge(&parse(&[&bare, &first, "--out", &refused]))
                .err()
                .as_deref(),
            Some(format!("{bare}: the document put into has no page tree").as_str())
        );
        assert!(!Path::new(&refused).exists(), "nothing was written");
        for (flag, value, why) in [
            (
                "--renaming",
                "counted",
                "`--renaming counted`: the renamings are `numbered` and `named`",
            ),
            (
                "--outline",
                "none",
                "`--outline none`: the outlines are `joined` and `per-document`",
            ),
        ] {
            let args = strings(&[&first, &second, flag, value, "--out", &refused]);
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    /// The files of `testdata/formats/`, one of every format the engine opens but
    /// a PDF, with how many pages each is and what its first says.
    const FORMATS: [(&str, usize, &str); 8] = [
        ("book.epub", 2, "The First Chapter"),
        ("comic.cbz", 2, ""),
        ("drawing.svg", 1, "Shapes"),
        ("notes.md", 1, "Notes"),
        ("page.html", 2, "A page"),
        ("pages.xps", 2, ""),
        ("picture.png", 1, ""),
        ("story.fb2", 1, "A Short Story"),
    ];

    /// The path of `name` in `testdata/formats/`, and the document the facade
    /// opens it as.
    fn of_a_format(name: &str, how: &OpenOptions) -> (String, Document) {
        let path = fixture(&format!("formats/{name}"));
        let bytes = std::fs::read(&path).expect(name);
        let doc = match name.ends_with(".md") {
            true => Document::open_markdown(bytes, how),
            false => Document::open_with(bytes, how),
        };
        (path, doc.expect(name))
    }

    /// What the facade makes of `source` put into `doc` before page `index`,
    /// called `name` there.
    fn put_in(
        doc: &Document,
        (source, name): (&Document, &str),
        index: usize,
        how: MergeOptions,
    ) -> Vec<u8> {
        let mut editor = doc.editor();
        let mut merge = Merge::new(&mut editor, how);
        let index = u32::try_from(index).expect("a page's index");
        merge.insert(source, name, index).expect("it is put in");
        merge.finish();
        facades(&mut editor, true)
    }

    /// A file of each format is written as the PDF the facade opens it as, page
    /// for page, and a PDF as itself.
    #[test]
    fn convert_writes_a_file_of_every_format_as_the_facade_does() {
        let dir = scratch("convert");
        for (name, count, says) in FORMATS {
            let (path, doc) = of_a_format(name, &OpenOptions::default());
            let out = format!("{dir}/{name}.pdf");
            let lines = convert(&parse(&[&path, "--out", &out])).expect(name);
            let bytes = std::fs::read(&out).expect(name);
            assert!(bytes == facades(&mut doc.editor(), false), "{name}");

            let written = authored(name, bytes);
            assert!(written.archive().is_none(), "{name} is a PDF now");
            let said = texts(&written);
            assert_eq!(said, texts(&doc), "{name}");
            assert_eq!(said.len(), count, "{name}");
            assert!(said[0].starts_with(says), "{name}: {said:?}");
            assert_eq!(lines[0], format!("  {path}: {}", pages(count)));
        }
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/again.pdf");
        convert(&parse(&[&source, "--out", &out])).expect("it is a PDF already");
        held("a PDF converted", (&source, None), &out, None);
        let bytes = std::fs::read(&out).expect("the output");
        assert!(bytes == facades(&mut reopen(&source, None).editor(), false));
    }

    /// `--insert` is the facade's `Merge::insert`: over a file of each format put
    /// among a PDF's pages it writes the bytes the facade's makes, and what each
    /// page said it says where it is now.
    #[test]
    fn convert_puts_in_the_pages_of_every_format_as_the_facade_does() {
        let dir = scratch("convert-insert");
        let base = fixture("outline-3level.pdf");
        let doc = reopen(&base, None);
        let own = texts(&doc);
        for (name, count, _) in FORMATS {
            let (path, source) = of_a_format(name, &OpenOptions::default());
            let out = format!("{dir}/{name}.pdf");
            let args = [&base, "--insert", &path, "--before", "3", "--out", &out];
            let lines = convert(&parse(&args)).expect(name);
            held(name, (&base, None), &out, None);
            let bytes = std::fs::read(&out).expect(name);
            let made = put_in(&doc, (&source, &stem(name)), 2, MergeOptions::default());
            assert!(bytes == made, "{name} is not the facade's");

            let mut expected = own.clone();
            expected.splice(2..2, texts(&source));
            assert_eq!(texts(&reopen(&out, None)), expected, "{name}");
            assert_eq!(lines[0], format!("  {base}: 6 pages"));
            let line = format!("  {path}: {}, before page 3", pages(count));
            assert_eq!(lines[1], line);
        }
    }

    /// A file of any format takes pages in too, after its last where `--before` says
    /// nothing, and `--renaming` and `--outline` say of `--insert` what they say
    /// of `merge`.
    #[test]
    fn convert_puts_pages_into_a_file_of_any_format() {
        let dir = scratch("convert-into");
        let (path, book) = of_a_format("book.epub", &OpenOptions::default());
        let titles = |doc: &Document| -> Vec<String> {
            let outline = doc.outline();
            outline.iter().map(|item| item.title.clone()).collect()
        };

        let (cover, picture) = of_a_format("picture.png", &OpenOptions::default());
        let out = format!("{dir}/covered.pdf");
        let lines = convert(&parse(&[
            &path, "--insert", &cover, "--before", "1", "--out", &out,
        ]))
        .expect("the cover is put in");
        let bytes = std::fs::read(&out).expect("the covered book");
        let own = MergeOptions::default();
        assert!(bytes == put_in(&book, (&picture, "picture"), 0, own));
        let covered = authored("a covered book", bytes);
        let mut expected = texts(&picture);
        expected.extend(texts(&book));
        assert_eq!(texts(&covered), expected);
        assert_eq!(titles(&covered), titles(&book));
        let first = covered.outline().swap_remove(0).destination;
        let past = matches!(
            first,
            Some(Destination::Explicit {
                page_index: Some(1),
                ..
            })
        );
        assert!(past, "the first chapter is past the cover: {first:?}");
        assert!(lines.contains(&format!("  {cover}: 1 page, before page 1")));

        let (sequel, story) = of_a_format("story.fb2", &OpenOptions::default());
        let out = format!("{dir}/both.pdf");
        let lines = convert(&parse(&[
            &path,
            "--insert",
            &sequel,
            "--renaming",
            "named",
            "--outline",
            "per-document",
            "--out",
            &out,
        ]))
        .expect("the story is put in");
        let bytes = std::fs::read(&out).expect("both");
        let how = MergeOptions {
            renaming: Renaming::Named,
            outline: OutlineMode::PerDocument {
                first: "book".to_string(),
            },
        };
        assert!(bytes == put_in(&book, (&story, "story"), 2, how));
        let both = authored("a book and a story", bytes);
        assert_eq!(titles(&both), ["book", "story"]);
        assert!(lines.contains(&format!("  {sequel}: 1 page, after the last page")));
    }

    /// The page and the text size a file that states neither is laid out on are
    /// the ones asked for, of the file converted and of the one put in.
    #[test]
    fn convert_lays_a_file_out_on_the_page_asked_for() {
        let dir = scratch("convert-page");
        let out = format!("{dir}/small.pdf");
        let mut how = OpenOptions::at_page(300.0, 200.0);
        how.font_size = 20.0;
        let (path, book) = of_a_format("book.epub", &how);
        let sizes = ["--page-size", "300,200", "--font-size", "20"];
        let mut args = vec![path.as_str(), "--out", &out];
        args.extend(sizes);
        convert(&parse(&args)).expect("a small book");
        let bytes = std::fs::read(&out).expect("a small book");
        assert!(bytes == facades(&mut book.editor(), false));
        let small = authored("a small book", bytes);
        assert!(small.page_count() > 2, "it takes more pages than two");
        let page = small.page(0).expect("its first page");
        assert_eq!(page.size(), (300.0, 200.0));

        let base = fixture("simple-text.pdf");
        let mut args = vec![base.as_str(), "--insert", &path, "--out", &out];
        args.extend(sizes);
        convert(&parse(&args)).expect("a small book in a PDF");
        held("a small book in a PDF", (&base, None), &out, None);
        let bytes = std::fs::read(&out).expect("a small book in a PDF");
        let made = put_in(
            &reopen(&base, None),
            (&book, "book"),
            3,
            MergeOptions::default(),
        );
        assert!(bytes == made);
    }

    /// Markdown is told by its file's name, in any case, and a file of that name
    /// is read as nothing else.
    #[test]
    fn convert_reads_markdown_by_its_name() {
        let dir = scratch("convert-markdown");
        let out = format!("{dir}/out.pdf");
        for name in ["a.md", "a.markdown", "A.MD"] {
            let path = write(&dir, name, b"# Title\n\n*Said* so.\n");
            convert(&parse(&[&path, "--out", &out])).expect(name);
            let doc = authored(name, std::fs::read(&out).expect(name));
            assert_eq!(texts(&doc), ["Title\nSaid so."], "{name}");
        }
        let refused = format!("{dir}/refused.pdf");
        let path = write(&dir, "a.txt", b"# Title\n");
        assert_eq!(
            convert(&parse(&[&path, "--out", &refused])).err(),
            Some(format!("{path}: NotAPdf"))
        );
        assert!(!Path::new(&refused).exists(), "nothing was written");
    }

    /// What a file held that its PDF does not is said under the file's line, up to
    /// twenty things of each and then how many more.
    #[test]
    fn convert_says_what_was_not_converted_and_of_which_file() {
        let dir = scratch("convert-lost");
        let out = format!("{dir}/out.pdf");
        let shapes = |count: usize| {
            let lost: String = (0..count).map(|n| format!("<unknown{n}/>")).collect();
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>\
                 <rect width='9' height='9'/>{lost}</svg>"
            )
        };
        let few = write(&dir, "few.svg", shapes(1).as_bytes());
        let many = write(&dir, "many.svg", shapes(LOST_LISTED + 3).as_bytes());
        let lines =
            convert(&parse(&[&few, "--insert", &many, "--out", &out])).expect("both convert");
        authored("two drawings", std::fs::read(&out).expect("two drawings"));
        let lost = |path: &str| {
            let doc = Document::open(std::fs::read(path).expect(path)).expect(path);
            let warnings = doc.archive().expect(path).warnings().to_vec();
            let lines = warnings.iter().map(|w| format!("    {w:?}"));
            lines.collect::<Vec<String>>()
        };
        let (a, b) = (lost(&few), lost(&many));
        assert_eq!((a.len(), b.len()), (1, LOST_LISTED + 3));
        let mut expected = vec![format!("  {few}: 1 page")];
        expected.extend(a);
        expected.push(format!("  {many}: 1 page, after the last page"));
        expected.extend(b[..LOST_LISTED].iter().cloned());
        expected.push("    ... and 3 more".to_string());
        assert_eq!(lines[..expected.len()], expected);
    }

    /// `convert` refuses what it would ignore, a place its file does not have and
    /// a page nothing can be laid out on, and writes nothing.
    #[test]
    fn convert_refuses_what_it_would_ignore() {
        let dir = scratch("convert-refused");
        let out = format!("{dir}/out.pdf");
        let of = |name: &str| fixture(&format!("formats/{name}"));
        let (html, png) = (of("page.html"), of("picture.png"));
        for (args, why) in [
            (
                vec![&png, "--before", "1"],
                "convert takes --before with --insert, whose pages it is about".to_string(),
            ),
            (
                vec![&html, "--outline", "joined"],
                "convert takes --outline with --insert, whose pages it is about".to_string(),
            ),
            (
                vec![&png, "--insert", &html, "--renaming", "named", "--by", "90"],
                "convert takes no --by".to_string(),
            ),
            (
                vec![&png, "--insert", &html, "--insert", &html],
                "convert puts in the pages of one file: give --insert once".to_string(),
            ),
            (
                vec![&html, &png],
                "convert rewrites one file and was given 2".to_string(),
            ),
            (
                vec![&png, "--insert", &html, "--before", "3"],
                format!("{png} has 1 page, so there is no page 3 to insert before"),
            ),
            (
                vec![&png, "--font-size", "9"],
                format!("{png} states the size of its pages, so --font-size changes nothing"),
            ),
            (
                vec![&png, "--insert", &png, "--page-size", "300,200"],
                format!(
                    "{png} and {png} state the size of their pages, so --page-size changes nothing"
                ),
            ),
            (
                vec![&html, "--page-size", "0,200"],
                "`--page-size 0,200`: no page can be laid out at that size".to_string(),
            ),
            (
                vec![&html, "--page-size", "NaN,200"],
                "`--page-size NaN,200`: no page can be laid out at that size".to_string(),
            ),
            (
                vec![&html, "--font-size", "700"],
                "`--font-size 700`: no text can be set at that size on a page 432 by 648"
                    .to_string(),
            ),
        ] {
            let mut args = args;
            args.extend(["--out", &out]);
            assert_eq!(convert(&parse(&args)).err(), Some(why), "{args:?}");
        }
        assert!(!Path::new(&out).exists(), "nothing was written");
        for (flag, value, why) in [
            ("--before", "0", "pages are numbered from 1"),
            ("--before", "one", "`--before one` is not a number"),
            (
                "--page-size",
                "300",
                "`--page-size 300` is not a size `width,height` in points",
            ),
            (
                "--font-size",
                "large",
                "`--font-size large` is not a size in points",
            ),
        ] {
            let args = strings(&[&html, "--insert", &png, flag, value, "--out", &out]);
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    #[test]
    fn split_writes_a_file_per_item_and_each_carries_only_its_own_pages() {
        let dir = scratch("split");
        let source = write(
            &dir,
            "three.pdf",
            &pages_saying(&["first words", "second words", "third words"]),
        );
        let out = format!("{dir}/pieces");
        let lines = split(&parse(&[&source, "--pages", "3,1-2", "--out", &out])).expect("splits");
        assert_eq!(lines[0], format!("  {source}: 3 pages, 2 pieces"));

        let last = reopen(&format!("{out}/three-0003.pdf"), None);
        assert_eq!(texts(&last), vec!["third words"]);
        assert!(
            !any_stream_says(&last, b"first words") && !any_stream_says(&last, b"second words"),
            "a piece carries nothing of the pages it left out"
        );
        assert_eq!(count_named(&last, b"Type", b"Page"), 1);
        held(
            "the one-page piece",
            (&source, None),
            &format!("{out}/three-0003.pdf"),
            None,
        );

        let front = reopen(&format!("{out}/three-0001-0002.pdf"), None);
        assert_eq!(texts(&front), vec!["first words", "second words"]);
        assert!(!any_stream_says(&front, b"third words"));
        held(
            "the two-page piece",
            (&source, None),
            &format!("{out}/three-0001-0002.pdf"),
            None,
        );

        let names: Vec<String> = std::fs::read_dir(&out)
            .expect("the directory")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");

        let every = format!("{dir}/every");
        split(&parse(&[&source, "--out", &every])).expect("splits");
        for (n, words) in ["first words", "second words", "third words"]
            .iter()
            .enumerate()
        {
            let path = format!("{every}/three-{:04}.pdf", n + 1);
            let piece = reopen(&path, None);
            assert_eq!(texts(&piece), vec![*words]);
            held("a piece of every page", (&source, None), &path, None);
        }
    }

    /// A piece is an item of the list whatever pages the item names, and two of
    /// them between the same two pages are two files.
    #[test]
    fn split_writes_a_file_for_every_form_of_an_item() {
        let dir = scratch("split-forms");
        let words = ["one", "two", "three", "four", "five", "six", "seven"];
        let source = write(&dir, "seven.pdf", &pages_saying(&words));
        for (list, pieces) in [
            (
                "1-7,odd,even,last",
                &[
                    ("seven-0001-0007.pdf", &[1, 2, 3, 4, 5, 6, 7][..]),
                    ("seven-0001-0007-2.pdf", &[1, 3, 5, 7]),
                    ("seven-0002-0006.pdf", &[2, 4, 6]),
                    ("seven-0007.pdf", &[7]),
                ][..],
            ),
            ("not 4", &[("seven-0001-0007.pdf", &[1, 2, 3, 5, 6, 7])]),
            (
                "3last-last,1-4,not even",
                &[
                    ("seven-0005-0007.pdf", &[5, 7]),
                    ("seven-0001-0003.pdf", &[1, 3]),
                ],
            ),
        ] {
            let out = format!("{dir}/{}", list.replace([',', ' '], "_"));
            let lines = split(&parse(&[&source, "--pages", list, "--out", &out])).expect(list);
            assert!(
                lines[0].starts_with(&format!("  {source}: 7 pages, {} piece", pieces.len())),
                "{list}: {lines:?}"
            );
            for (name, numbers) in pieces {
                let path = format!("{out}/{name}");
                let expected: Vec<&str> = numbers.iter().map(|number| words[number - 1]).collect();
                assert_eq!(texts(&reopen(&path, None)), expected, "{list}: {name}");
                held("a piece of any form", (&source, None), &path, None);
            }
            let written = std::fs::read_dir(&out).expect("the directory").count();
            assert_eq!(written, pieces.len(), "{list}");
        }
    }

    /// The outline goes to four pages the piece does not have, and the garbage
    /// collector follows what the catalog names: a page that stayed in the file
    /// out of the page tree would be there for anyone who scans it.
    #[test]
    fn a_page_the_outline_names_is_not_in_a_piece_that_dropped_it() {
        let dir = scratch("split-outline");
        let source = fixture("outline-3level.pdf");
        split(&parse(&[&source, "--pages", "6", "--out", &dir])).expect("splits");
        held(
            "the outline fixture's sixth page",
            (&source, None),
            &format!("{dir}/outline-3level-0006.pdf"),
            None,
        );
        let piece = reopen(&format!("{dir}/outline-3level-0006.pdf"), None);
        assert_eq!(piece.page_count(), 1);
        assert_eq!(texts(&piece), vec!["Outline fixture, page 6"]);
        assert_eq!(count_named(&piece, b"Type", b"Page"), 1);
        assert_eq!(count_named(&piece, b"Type", b"Outlines"), 0);
        for page in 1..=5 {
            assert!(!any_stream_says(&piece, format!("page {page}").as_bytes()));
        }
        assert!(any_stream_says(&piece, b"page 6"));
    }

    #[test]
    fn a_writing_command_refuses_a_page_the_document_does_not_have() {
        let dir = scratch("past-the-end");
        let source = fixture("simple-text.pdf");
        let refused = split(&parse(&[&source, "--pages", "2-4", "--out", &dir]));
        assert_eq!(
            refused.err().as_deref(),
            Some(format!("{source} has 3 pages, so there is no page 4").as_str())
        );
        let out = format!("{dir}/turned.pdf");
        let refused = rotate(&parse(&[
            &source, "--by", "90", "--page", "9", "--out", &out,
        ]));
        assert_eq!(
            refused.err().as_deref(),
            Some(format!("{source} has 3 pages, so there is no page 9").as_str())
        );
        assert_eq!(
            std::fs::read_dir(&dir).expect("the directory").count(),
            0,
            "nothing was written, no piece and no file"
        );
    }

    /// A list a document of three pages does not have, in each way it can be
    /// one, is refused by the commands that write one file as by the one that
    /// writes several.
    #[test]
    fn a_writing_command_refuses_a_list_that_is_not_the_documents() {
        let dir = scratch("not-the-documents");
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/out.pdf");
        for (list, why) in [
            (
                "1,2-4",
                format!("{source} has 3 pages, so there is no page 4"),
            ),
            (
                "4last",
                format!("{source} has 3 pages, so there is no page 4last"),
            ),
            (
                "not 5",
                format!("{source} has 3 pages, so there is no page 5"),
            ),
            (
                "3-2last",
                format!("{source}: `3-2last` runs backwards in a document of 3 pages"),
            ),
            (
                "1,even 3",
                format!("{source}: `even 3` comes to no page of a document of 3 pages"),
            ),
            (
                "1-2,not 1-2",
                format!("{source}: `1-2` comes to no page of a document of 3 pages"),
            ),
        ] {
            let turned = rotate(&parse(&[
                &source, "--by", "90", "--pages", list, "--out", &out,
            ]));
            assert_eq!(turned.err().as_ref(), Some(&why), "{list}");
            let split = split(&parse(&[&source, "--pages", list, "--out", &out]));
            assert_eq!(split.err().as_ref(), Some(&why), "{list}");
        }
        assert!(!Path::new(&out).exists());
    }

    #[test]
    fn rotate_turns_the_pages_named_on_top_of_their_turn_and_no_others() {
        let dir = scratch("rotate");
        let once = format!("{dir}/once.pdf");
        let source = fixture("simple-text.pdf");
        let lines = rotate(&parse(&[
            &source, "--by", "90", "--pages", "1,3", "--out", &once,
        ]))
        .expect("rotates");
        assert_eq!(lines[0], format!("  {source}: 2 pages turned by 90"));
        let turned = reopen(&once, None);
        let rotation = |doc: &Document| -> Vec<u16> {
            (0..doc.page_count())
                .map(|index| doc.page(index).expect("page").rotation())
                .collect()
        };
        assert_eq!(rotation(&turned), vec![90, 0, 90]);
        assert_eq!(texts(&turned), texts(&reopen(&source, None)));
        held("the rotated file", (&source, None), &once, None);

        let twice = format!("{dir}/twice.pdf");
        rotate(&parse(&[&once, "--by", "-180", "--out", &twice])).expect("rotates");
        assert_eq!(rotation(&reopen(&twice, None)), vec![270, 180, 270]);

        let named = format!("{dir}/named.pdf");
        for (list, turned) in [
            ("odd", [90, 0, 90]),
            ("even", [0, 90, 0]),
            ("last,1", [90, 0, 90]),
            ("2last-last", [0, 90, 90]),
            ("not 3", [90, 90, 0]),
            ("1-3,not even", [90, 0, 90]),
        ] {
            rotate(&parse(&[
                &source, "--by", "90", "--pages", list, "--out", &named,
            ]))
            .expect(list);
            assert_eq!(rotation(&reopen(&named, None)), turned, "{list}");
            held(
                "the pages of any form turned",
                (&source, None),
                &named,
                None,
            );
        }
        held(
            "the rotated file, turned again",
            (&once, None),
            &twice,
            None,
        );

        // A turn that is not a quarter is the facade's to refuse, as it is
        // for every surface, and nothing is written.
        let refused = format!("{dir}/refused.pdf");
        assert_eq!(
            rotate(&parse(&[&source, "--by", "45", "--out", &refused]))
                .err()
                .as_deref(),
            Some(
                format!(
                    "{source}: page 1 was not turned by 45: `rotate_page` turns a page by a \
                     multiple of 90 and refuses any other turn"
                )
                .as_str()
            )
        );
        assert_eq!(
            rotate(&parse(&[&source, "--by", "count", "--out", &refused]))
                .err()
                .as_deref(),
            Some("`--by count` is not a number")
        );
        assert!(!Path::new(&refused).exists());
        // What no command reads is refused before one runs.
        for by in ["right", "9o", "", "Count", "90.0"] {
            let args = [&source, "--by", by, "--out", &refused].map(str::to_string);
            let why =
                format!("`--by {by}` is not a number, nor `count`, `outline`, `size` or `blank`");
            assert_eq!(Options::parse(&args).err(), Some(why));
        }
        assert_eq!(
            rotate(&parse(&[&source, "--out", &twice])).err().as_deref(),
            Some("rotate needs --by DEGREES")
        );
    }

    /// The row's second half: every command that rewrites a document takes
    /// the font policy, and the default is the facade's, subset.
    #[test]
    fn the_font_policy_subsets_by_default_and_keeps_the_face_whole_when_asked() {
        let dir = scratch("fonts");
        let source = write(&dir, "face.pdf", &whole_face_document());
        let whole = face();

        let cut = format!("{dir}/cut.pdf");
        let lines = rotate(&parse(&[&source, "--by", "90", "--out", &cut])).expect("rotates");
        held("the face, subset", (&source, None), &cut, None);
        let program = only_program(&reopen(&cut, None));
        assert!(
            program.len() < whole.len(),
            "{} is not smaller than the face's {}",
            program.len(),
            whole.len()
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("  fonts: 1 program cut to the glyphs drawn")),
            "{lines:?}"
        );

        let kept = format!("{dir}/kept.pdf");
        let lines = rotate(&parse(&[
            &source,
            "--by",
            "90",
            "--font-policy",
            "keep",
            "--out",
            &kept,
        ]))
        .expect("rotates");
        held("the face, kept whole", (&source, None), &kept, None);
        assert_eq!(only_program(&reopen(&kept, None)), whole, "the face, whole");
        assert!(
            lines
                .iter()
                .any(|l| l.contains("written through as it arrived")),
            "{lines:?}"
        );

        // On the shared save path, so it reaches every command that writes:
        // the merge of one file is that file, rewritten.
        let merged = format!("{dir}/merged.pdf");
        merge(&parse(&[&source, "--out", &merged])).expect("merges");
        held("the face, merged alone", (&source, None), &merged, None);
        assert!(only_program(&reopen(&merged, None)).len() < whole.len());

        let args = strings(&[&source, "--font-policy", "whole"]);
        assert_eq!(
            Options::parse(&args).err().as_deref(),
            Some("`--font-policy whole`: the policies are `subset` and `keep`")
        );
    }

    #[test]
    fn encrypt_writes_a_file_each_password_opens_with_its_own_authority() {
        let dir = scratch("encrypt");
        let entropy = write(&dir, "entropy", &[7u8; 48]);
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/locked.pdf");
        let args = [
            source.as_str(),
            "--user-password",
            "open",
            "--owner-password",
            "owner",
            "--permissions",
            "-2056",
            "--entropy",
            &entropy,
            "--out",
            &out,
        ];
        encrypt(&parse(&args)).expect("encrypts");

        let locked = reopen(&out, None);
        assert!(locked.is_encrypted());
        assert!(locked.authenticate("").is_err(), "the empty password fails");
        assert_eq!(locked.authenticate("open"), Ok(AuthLevel::User));
        assert!(!locked.permissions().print(), "/P -2056 withholds printing");
        assert!(locked.permissions().copy());
        assert_eq!(texts(&locked), texts(&reopen(&source, None)));
        held("the encrypted file", (&source, None), &out, Some("open"));
        assert_eq!(
            reopen(&out, None).authenticate("owner"),
            Ok(AuthLevel::Owner)
        );

        // The bytes come from `--entropy`, so the same file twice is the same
        // output — which is what the flag is for, and why it is not for keys.
        let again = format!("{dir}/again.pdf");
        let mut repeat = args;
        repeat[10] = &again;
        encrypt(&parse(&repeat)).expect("encrypts");
        assert_eq!(std::fs::read(&out).ok(), std::fs::read(&again).ok());

        let short = write(&dir, "short", &[1u8; 47]);
        let mut starved = args;
        starved[8] = &short;
        assert!(encrypt(&parse(&starved))
            .err()
            .is_some_and(|e| e.starts_with(&format!("--entropy {short}: 48 bytes"))));
    }

    /// Encrypting a file that already is replaces its passwords, so it wants
    /// the authority `decrypt` does.
    #[test]
    fn encrypt_over_an_encrypted_file_replaces_its_passwords_with_the_owners_authority() {
        let dir = scratch("encrypt-again");
        let entropy = write(&dir, "entropy", &[3u8; 48]);
        let out = format!("{dir}/again.pdf");
        let restricted = fixture("permissions-noprint.pdf");
        let again = |source: &str, password: &str| {
            encrypt(&parse(&[
                source,
                "--password",
                password,
                "--owner-password",
                "new owner",
                "--user-password",
                "new user",
                "--entropy",
                &entropy,
                "--out",
                &out,
            ]))
        };
        assert!(again(&restricted, "user")
            .err()
            .is_some_and(|e| e.contains("encrypting it again would lift that")));
        assert!(!Path::new(&out).exists());

        again(&restricted, "owner").expect("encrypts");
        let doc = reopen(&out, None);
        assert!(doc.authenticate("user").is_err() && doc.authenticate("owner").is_err());
        assert_eq!(doc.authenticate("new user"), Ok(AuthLevel::User));
        assert!(doc.permissions().print(), "the new /P, -1, replaced -2056");
        assert_eq!(texts(&doc), texts(&reopen(&restricted, Some("owner"))));
        held(
            "the re-encrypted file",
            (&restricted, Some("owner")),
            &out,
            Some("new user"),
        );
    }

    /// With no owner password, or an empty one, the command writes what the
    /// facade writes for one: the user password is the owner's too
    /// ([`Encryption::owner_password`]), so the file opens with it and not
    /// with the empty password every reader tries first. The facade decides it
    /// for the command and the bindings alike (ruling 11).
    #[test]
    fn encrypt_without_an_owner_password_locks_the_file_with_the_users() {
        let dir = scratch("encrypt-empty-owner");
        let entropy = write(&dir, "entropy", &[9u8; 48]);
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/locked.pdf");
        for owner in [None, Some("")] {
            let mut args = vec![source.as_str(), "--user-password", "u", "--out", &out];
            args.extend(["--entropy", &entropy, "--permissions", "-2056"]);
            if let Some(owner) = owner {
                args.extend(["--owner-password", owner]);
            }
            encrypt(&parse(&args)).expect("encrypts");
            let locked = reopen(&out, None);
            assert!(
                locked.authenticate("").is_err(),
                "the empty password opens nothing ({owner:?})"
            );
            assert_eq!(locked.authenticate("u"), Ok(AuthLevel::Owner));
            assert_eq!(texts(&locked), texts(&reopen(&source, None)));
            held(
                "the file locked with one password",
                (&source, None),
                &out,
                Some("u"),
            );
        }

        // The facade's save with the same fields writes the same bytes: the
        // command adds nothing to what an empty owner password means.
        let mut editor = reopen(&source, None).editor();
        let saved = save(
            &mut editor,
            &SaveOptions {
                write: WriteOptions {
                    encryption: Some(Encryption {
                        user_password: "u".to_string(),
                        owner_password: String::new(),
                        permissions: -2056,
                        entropy: [9u8; 48],
                    }),
                    ..rewrite()
                },
                ..SaveOptions::default()
            },
        );
        rewritten(
            "the facade's save with one password",
            std::fs::read(&source).expect("the fixture"),
            Locked {
                bytes: saved.bytes.clone(),
                key: Key::Password("u"),
            },
        );
        assert_eq!(std::fs::read(&out).ok(), Some(saved.bytes));
    }

    #[test]
    fn decrypt_needs_the_owners_authority_where_the_user_is_restricted() {
        let dir = scratch("decrypt");
        let out = format!("{dir}/open.pdf");
        let restricted = fixture("permissions-noprint.pdf");
        let refused = decrypt(&parse(&[&restricted, "--password", "user", "--out", &out]));
        assert_eq!(
            refused.err().as_deref(),
            Some(
                format!(
                    "{restricted}: opened as its user, from whom the owner withholds \
                     print, print at high resolution; decrypting it would lift that, so it \
                     needs the owner password"
                )
                .as_str()
            )
        );
        assert!(!Path::new(&out).exists());

        decrypt(&parse(&[&restricted, "--password", "owner", "--out", &out])).expect("decrypts");
        let clear = reopen(&out, None);
        assert!(!clear.is_encrypted());
        assert_eq!(texts(&clear), texts(&reopen(&restricted, Some("owner"))));
        held(
            "the decrypted file",
            (&restricted, Some("owner")),
            &out,
            None,
        );

        // A user the owner restricted in nothing has nothing to lift.
        let open_to_all = fixture("encrypted-aes256.pdf");
        let out = format!("{dir}/aes.pdf");
        decrypt(&parse(&[
            &open_to_all,
            "--password",
            "open-sesame",
            "--out",
            &out,
        ]))
        .expect("decrypts");
        held(
            "the AES-256 fixture, decrypted",
            (&open_to_all, Some("open-sesame")),
            &out,
            None,
        );
        let clear = reopen(&out, None);
        assert!(!clear.is_encrypted());
        assert_eq!(
            texts(&clear),
            vec!["This document is encrypted with AES-256."]
        );

        let plain = fixture("simple-text.pdf");
        assert_eq!(
            decrypt(&parse(&[&plain, "--out", &out])).err().as_deref(),
            Some(format!("{plain} is not encrypted").as_str())
        );
    }

    /// A rewrite asking for no encryption writes the plaintext, so every
    /// command but the two about the cipher refuses an encrypted input.
    #[test]
    fn a_rewrite_refuses_an_encrypted_input_rather_than_decrypt_it_quietly() {
        let dir = scratch("encrypted-input");
        let out = format!("{dir}/out.pdf");
        let locked = fixture("encrypted-aes256.pdf");
        let (plain, readme) = (fixture("simple-text.pdf"), fixture("README.md"));
        // Each command with the flags it takes, so what refuses is the input.
        let with = |own: &[&str]| {
            let mut args = vec![locked.as_str(), "--password", "owner-secret", "--out", &out];
            args.extend(own);
            parse(&args)
        };
        let pieces = format!("{dir}/pieces");
        let mut split_options = with(&[]);
        split_options.out = Some(pieces.clone());
        for (command, refused) in [
            ("merge", merge(&with(&[]))),
            ("convert", convert(&with(&[]))),
            ("split", split(&split_options)),
            ("rotate", rotate(&with(&["--by", "90"]))),
            ("attach", attach(&with(&["--attach", &readme]))),
            ("stamp", stamp(&with(&["--stamp", &plain]))),
            ("sanitise", sanitise(&with(&["--javascript"]))),
            ("clean", clean(&with(&[]))),
            ("linearize", linearize(&with(&[]))),
            ("repair", repair(&with(&[]))),
            ("outline-text", outline_text(&with(&[]))),
            ("recolour", recolour(&with(&["--to", "gray"]))),
            ("trim", trim(&with(&["--auto"]))),
            ("optimise", optimise(&with(&["--preset", "screen"]))),
        ] {
            assert!(
                refused
                    .as_ref()
                    .err()
                    .is_some_and(|e| e.starts_with(&format!("{locked} is encrypted"))),
                "{command}: {refused:?}"
            );
        }
        assert!(!Path::new(&out).exists() && !Path::new(&pieces).exists());
    }

    /// What `merge` copies from a later input, `convert` from its `--insert`, or
    /// `stamp` from its source, arrives decrypted, so an encrypted one is
    /// refused as the first input is, by name: the facade's `check_save` answers
    /// for what the editor imported. The file opens with the empty user password
    /// every reader tries, so no `--password` is given and the plain input opens
    /// too.
    #[test]
    fn an_encrypted_later_input_or_stamp_source_is_refused_by_name() {
        let dir = scratch("encrypted-later-input");
        let out = format!("{dir}/out.pdf");
        let plain = fixture("simple-text.pdf");
        let mut editor = reopen(&plain, None).editor();
        let locked = save(
            &mut editor,
            &SaveOptions {
                write: WriteOptions {
                    encryption: Some(Encryption {
                        user_password: String::new(),
                        owner_password: "o".to_string(),
                        permissions: -1,
                        entropy: [5u8; 48],
                    }),
                    ..rewrite()
                },
                ..SaveOptions::default()
            },
        );
        rewritten(
            "simple-text.pdf, locked with an empty user password",
            std::fs::read(&plain).expect("the fixture"),
            Locked {
                bytes: locked.bytes.clone(),
                key: Key::Password(""),
            },
        );
        let locked = write(&dir, "locked.pdf", &locked.bytes);
        assert!(reopen(&locked, None).is_encrypted());

        let decrypted = format!("{locked} is encrypted, and a rewrite would write it decrypted");
        for (command, refused) in [
            ("merge", merge(&parse(&[&plain, &locked, "--out", &out]))),
            (
                "convert",
                convert(&parse(&[&plain, "--insert", &locked, "--out", &out])),
            ),
            (
                "stamp",
                stamp(&parse(&[&plain, "--stamp", &locked, "--out", &out])),
            ),
            (
                "watermark",
                watermark(&parse(&[&plain, "--stamp", &locked, "--out", &out])),
            ),
        ] {
            assert!(
                refused
                    .as_ref()
                    .err()
                    .is_some_and(|e| e.starts_with(&decrypted)),
                "{command}: {refused:?}"
            );
        }
        assert!(!Path::new(&out).exists());

        merge(&parse(&[&plain, &plain, "--out", &out])).expect("two plain inputs merge");
        held("two plain inputs merged", (&plain, None), &out, None);
        assert_eq!(
            reopen(&out, None).page_count(),
            2 * reopen(&plain, None).page_count()
        );
    }

    /// **A flag a command would ignore is refused.** Every flag parses
    /// globally, so without a check `rotate --fonts keep` would succeed and
    /// subset the face it was asked to keep — `--fonts` names faces to draw
    /// with — and `merge --pages 1` merge every page. `--password` on an input
    /// that is not encrypted opens nothing, and `encrypt` given one would
    /// otherwise write a file anybody opens for a person who took it for the
    /// new password.
    #[test]
    fn a_writing_command_refuses_a_flag_it_would_ignore() {
        let dir = scratch("ignored-flags");
        let source = write(&dir, "face.pdf", &whole_face_document());
        let out = format!("{dir}/out.pdf");
        let refused = |result: Result<Vec<String>, String>| result.err().unwrap_or_default();

        let fonts = refused(rotate(&parse(&[
            &source, "--by", "90", "--fonts", "keep", "--out", &out,
        ])));
        assert_eq!(
            fonts,
            "rotate takes no --fonts; it names faces to draw with, and what happens to the \
             embedded programs is --font-policy subset|keep"
        );
        for (got, want) in [
            (
                refused(merge(&parse(&[&source, "--pages", "1", "--out", &out]))),
                "merge takes no --pages",
            ),
            (
                refused(stamp(&parse(&[
                    &source, "--stamp", &source, "--by", "90", "--out", &out,
                ]))),
                "stamp takes no --by",
            ),
            (
                refused(split(&parse(&[
                    &source,
                    "--outline",
                    "per-document",
                    "--out",
                    &out,
                ]))),
                "split takes no --outline",
            ),
            (
                refused(decrypt(&parse(&[
                    &source,
                    "--owner-password",
                    "o",
                    "--out",
                    &out,
                ]))),
                "decrypt takes no --owner-password",
            ),
            (
                refused(sanitise(&parse(&[
                    &source,
                    "--metadata",
                    "--dpi",
                    "300",
                    "--out",
                    &out,
                ]))),
                "sanitise takes no --dpi",
            ),
            (
                refused(clean(&parse(&[&source, "--pages", "1", "--out", &out]))),
                "clean takes no --pages",
            ),
            (
                refused(linearize(&parse(&[&source, "--normalise", "--out", &out]))),
                "linearize takes no --normalise",
            ),
            (
                refused(outline_text(&parse(&[
                    &source,
                    "--normalise",
                    "--out",
                    &out,
                ]))),
                "outline-text takes no --normalise",
            ),
            (
                refused(recolour(&parse(&[
                    &source, "--to", "gray", "--fonts", "keep", "--out", &out,
                ]))),
                "recolour takes no --fonts; it names faces to draw with, and what happens to \
                 the embedded programs is --font-policy subset|keep",
            ),
            (
                refused(trim(&parse(&[
                    &source, "--auto", "--region", "0,0,9,9", "--layout", "--out", &out,
                ]))),
                "trim takes no --region",
            ),
            (
                refused(repair(&parse(&[&source, "--pages", "1", "--out", &out]))),
                "repair takes no --pages",
            ),
            (
                refused(optimise(&parse(&[
                    &source, "--preset", "print", "--margin", "9", "--out", &out,
                ]))),
                "optimise takes no --margin",
            ),
        ] {
            assert_eq!(got, want);
        }
        for (command, result) in [
            (
                "encrypt",
                encrypt(&parse(&[&source, "--password", "secret", "--out", &out])),
            ),
            (
                "rotate",
                rotate(&parse(&[
                    &source,
                    "--by",
                    "90",
                    "--password",
                    "secret",
                    "--out",
                    &out,
                ])),
            ),
        ] {
            assert_eq!(
                refused(result),
                format!(
                    "{source} is not encrypted, so --password opens nothing; the passwords a \
                     new file is locked with are encrypt's --user-password and \
                     --owner-password"
                ),
                "{command}"
            );
        }
        assert!(!Path::new(&out).exists(), "nothing was written");
    }

    /// **A page named twice is refused rather than acted on twice.** `rotate
    /// --pages 1-2,2 --by 90` would turn page 2 by 180 and report three pages
    /// of a document whose third it never touched, `stamp` would stamp twice,
    /// and `split --pages 1,1` write one file twice over itself and count two
    /// pieces. Pieces that only overlap are two files and split.
    #[test]
    fn a_page_or_a_piece_named_twice_is_refused() {
        let dir = scratch("named-twice");
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/out.pdf");
        assert_eq!(
            rotate(&parse(&[
                &source, "--by", "90", "--pages", "1-2,2", "--out", &out,
            ]))
            .err()
            .as_deref(),
            Some(format!("{source}: page 2 is named twice in --pages").as_str())
        );
        assert_eq!(
            stamp(&parse(&[
                &source, "--stamp", &source, "--pages", "3,1-3", "--out", &out,
            ]))
            .err()
            .as_deref(),
            Some(format!("{source}: page 3 is named twice in --pages").as_str())
        );
        assert!(!Path::new(&out).exists());

        let pieces = format!("{dir}/pieces");
        for (list, piece) in [("1,1", "1"), ("2-3,1,2-3", "2-3")] {
            assert_eq!(
                split(&parse(&[&source, "--pages", list, "--out", &pieces]))
                    .err()
                    .as_deref(),
                Some(
                    format!(
                        "{source}: the piece {piece} is named twice in --pages, and would be \
                         written twice to one file"
                    )
                    .as_str()
                )
            );
        }
        assert!(!Path::new(&pieces).exists());

        let lines = split(&parse(&[&source, "--pages", "1-2,2-3", "--out", &pieces]))
            .expect("overlapping pieces split");
        assert_eq!(lines[0], format!("  {source}: 3 pages, 2 pieces"));
        let names: Vec<String> = std::fs::read_dir(&pieces)
            .expect("the directory")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .path()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names.len(), 2, "two pieces, two files");
        for piece in &names {
            held("an overlapping piece", (&source, None), piece, None);
        }

        let lines = rotate(&parse(&[
            &source, "--by", "90", "--pages", "2,1", "--out", &out,
        ]))
        .expect("rotates");
        assert_eq!(lines[0], format!("  {source}: 2 pages turned by 90"));
        held(
            "two pages turned, named in any order",
            (&source, None),
            &out,
            None,
        );
    }

    #[test]
    fn attach_files_the_bytes_under_their_name_and_refuses_a_name_taken() {
        let dir = scratch("attach");
        let data = b"a,b\n1,2\n";
        let csv = write(&dir, "numbers.csv", data);
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/attached.pdf");
        attach(&parse(&[
            &source,
            "--attach",
            &csv,
            "--mime",
            "text/csv",
            "--description",
            "the numbers",
            "--out",
            &out,
        ]))
        .expect("attaches");

        let doc = reopen(&out, None);
        let attachments = doc.attachments();
        assert_eq!(attachments.len(), 1);
        let filed = &attachments[0];
        assert_eq!(
            (filed.name.as_str(), filed.filename.as_str()),
            ("numbers.csv", "numbers.csv")
        );
        assert_eq!(filed.description.as_deref(), Some("the numbers"));
        let stream = filed.stream.expect("the embedded file stream");
        assert_eq!(
            doc.cos().stream_decoded(stream).ok().as_deref(),
            Some(&data[..])
        );
        let cos = doc.cos();
        let subtype = cos
            .get(stream)
            .ok()
            .and_then(|object| object.as_stream().map(|s| s.dict.clone()))
            .and_then(|dict| dict.get_name(cos.intern(b"Subtype")));
        assert_eq!(subtype, Some(cos.intern(b"text/csv")));
        assert_eq!(texts(&doc), texts(&reopen(&source, None)));
        held("the file with an attachment", (&source, None), &out, None);

        let named = format!("{dir}/named.pdf");
        attach(&parse(&[
            &out, "--attach", &csv, "--name", "copy", "--out", &named,
        ]))
        .expect("a second name is a second file");
        held("the file with two attachments", (&out, None), &named, None);
        let names: Vec<String> = reopen(&named, None)
            .attachments()
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(names, vec!["copy", "numbers.csv"]);

        let taken = format!("{dir}/taken.pdf");
        assert_eq!(
            attach(&parse(&[&out, "--attach", &csv, "--out", &taken]))
                .err()
                .as_deref(),
            Some(format!("{out}: a file is already attached as \"numbers.csv\"").as_str())
        );
        assert!(!Path::new(&taken).exists(), "nothing was written");
    }

    #[test]
    fn stamp_draws_another_documents_page_over_or_under_the_pages_named() {
        let dir = scratch("stamp");
        let mark = write(&dir, "mark.pdf", &pages_saying(&["unused", "DRAFT"]));
        let source = fixture("simple-text.pdf");

        let over = format!("{dir}/over.pdf");
        let lines = stamp(&parse(&[
            &source,
            "--stamp",
            &mark,
            "--stamp-page",
            "2",
            "--pages",
            "1,3",
            "--out",
            &over,
        ]))
        .expect("stamps");
        assert_eq!(
            lines[0],
            format!("  {source}: 2 pages stamped over with page 2 of {mark}")
        );
        let stamped = reopen(&over, None);
        assert_eq!(
            texts(&stamped),
            vec![
                "Tinker fixture, page 1 of 3\nDRAFT",
                "Tinker fixture, page 2 of 3",
                "Tinker fixture, page 3 of 3\nDRAFT",
            ],
            "drawn after the page's own content, and on the pages named only"
        );
        held("the stamped file", (&source, None), &over, None);

        let under = format!("{dir}/under.pdf");
        stamp(&parse(&[
            &source,
            "--stamp",
            &mark,
            "--stamp-page",
            "2",
            "--under",
            "--out",
            &under,
        ]))
        .expect("stamps");
        let beneath = reopen(&under, None);
        assert!(
            texts(&beneath)
                .iter()
                .all(|text| text.starts_with("DRAFT\nTinker fixture")),
            "drawn before the page's own content, on every page: {:?}",
            texts(&beneath)
        );
        held("the file stamped underneath", (&source, None), &under, None);

        let missing = stamp(&parse(&[
            &source,
            "--stamp",
            &mark,
            "--stamp-page",
            "3",
            "--out",
            &under,
        ]));
        assert!(missing
            .err()
            .is_some_and(|e| e.starts_with(&format!("{mark}: page 3 cannot be a stamp"))));
    }

    /// A stamp is as large on paper as its page is by itself, on a page whose
    /// unit is a point and on one whose unit is two.
    #[test]
    fn a_stamp_is_as_large_on_paper_whatever_a_pages_unit_is() {
        let dir = scratch("stamp-units");
        let mut mark = DocumentBuilder::new();
        mark.add_page(60.0, 40.0, |page| {
            page.fill_rect(10.0, 5.0, 20.0, 10.0, 0.0)
        });
        let mark = mark.finish();
        authored("a mark", &mark);
        let mark = write(&dir, "mark.pdf", &mark);

        let mut pages = DocumentBuilder::new();
        pages.add_page(200.0, 100.0, |_| {});
        pages.add_page(100.0, 50.0, |_| {});
        let pages = authored("two pages", pages.finish());
        let mut editor = pages.editor();
        let second = editor.page_ref(1).expect("a page");
        let entries = editor.get(second);
        let mut entries = entries
            .and_then(|page| page.as_dict().cloned())
            .expect("its entries");
        entries.insert(editor.intern(b"UserUnit"), Object::Int(2));
        editor.put(second, Object::Dict(entries));
        let pages = editor.save(&rewrite());
        authored("two pages, one in units of two points", &pages);
        let source = write(&dir, "pages.pdf", &pages);

        let out = format!("{dir}/stamped.pdf");
        stamp(&parse(&[&source, "--stamp", &mark, "--out", &out])).expect("stamps");
        held("two pages stamped", (&source, None), &out, None);
        let stamped = reopen(&out, None);
        let [one, other] = [0, 1].map(|page| {
            let page = stamped.page(page).expect("a page");
            page.render(&RenderOptions::default())
        });
        assert_eq!((one.width, one.height), (200, 100));
        assert_eq!((other.width, other.height), (200, 100));
        let bytes = one.data.len() / (200 * 100);
        let dark = one.data.chunks(bytes).filter(|pixel| pixel[0] == 0);
        assert_eq!(dark.count(), 20 * 10);
        assert!(one.data == other.data);
    }

    /// A document carrying one of each thing `sanitise` takes out: a
    /// document-level script, a link that runs a `/URI` action, an
    /// attachment, and `/Info`.
    fn everything_to_take_out(dir: &str) -> String {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        assert!(builder.set_info(b"Title", "a title"));
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "the page stays");
            assert!(page.link(
                0.0,
                0.0,
                50.0,
                50.0,
                &Target::Uri("https://example.com/".to_string())
            ));
        });
        let doc = authored("a page with a link", builder.finish());
        let mut editor = doc.editor();

        let mut script = Dict::new();
        script.insert(
            editor.intern(b"S"),
            Object::Name(editor.intern(b"JavaScript")),
        );
        script.insert(
            editor.intern(b"JS"),
            Object::String(PdfString::literal(b"app.alert(1)".to_vec())),
        );
        let action = editor.allocate();
        editor.put(action, Object::Dict(script));
        let tree = editor
            .add_name_tree(vec![(b"hello".to_vec(), Object::Ref(action))])
            .expect("a one-entry tree");
        let (names, javascript) = (editor.intern(b"Names"), editor.intern(b"JavaScript"));
        assert!(editor.update_catalog(|catalog| {
            let mut entries = Dict::new();
            entries.insert(javascript, Object::Ref(tree));
            catalog.insert(names, Object::Dict(entries));
        }));
        editor
            .attach_file(&EmbeddedFile {
                name: "notes.txt".to_string(),
                filename: "notes.txt".to_string(),
                data: b"private".to_vec(),
                ..EmbeddedFile::default()
            })
            .expect("attaches");
        let saved = editor.save(&WriteOptions::default());
        authored("one of everything sanitise takes out", &saved);
        write(dir, "everything.pdf", &saved)
    }

    /// What is left of the document `everything_to_take_out` built, as four
    /// facts: document-level scripts, the link (whose `/URI` action is the
    /// only thing on it), attachments, and the title in `/Info`.
    fn what_is_left(doc: &Document) -> (usize, usize, usize, Option<String>) {
        (
            doc.script_summary().document_scripts,
            doc.page(0).expect("page").annotations().len(),
            doc.attachments().len(),
            doc.metadata().title,
        )
    }

    /// Each flag takes out what it names and nothing else, `--all` takes out
    /// all four, and none at all is refused: `Sanitise::default()` takes out
    /// nothing, and to read "nothing" as "everything" would be a default of
    /// the command's own (ruling 11).
    #[test]
    fn sanitise_takes_out_what_each_flag_names_and_all_four_with_all() {
        let dir = scratch("sanitise");
        let source = everything_to_take_out(&dir);
        let before = reopen(&source, None);
        assert_eq!(before.script_summary().document_scripts, 1);
        assert_eq!(before.attachments().len(), 1);
        assert_eq!(before.metadata().title.as_deref(), Some("a title"));
        assert_eq!(before.page(0).expect("page").annotations().len(), 1);

        let scripts = format!("{dir}/scripts.pdf");
        let lines =
            sanitise(&parse(&[&source, "--javascript", "--out", &scripts])).expect("sanitises");
        assert!(
            lines
                .iter()
                .any(|l| l.ends_with(": the document-level scripts")),
            "{lines:?}"
        );
        let doc = reopen(&scripts, None);
        assert_eq!(doc.script_summary().document_scripts, 0);
        assert_eq!(doc.attachments().len(), 1, "only what was asked for");
        assert_eq!(doc.metadata().title.as_deref(), Some("a title"));
        assert_eq!(doc.page(0).expect("page").annotations().len(), 1);
        assert!(!any_stream_says(&doc, b"app.alert"));
        held("the file without scripts", (&source, None), &scripts, None);

        let title = Some("a title".to_string());
        for (flag, said, left) in [
            ("--actions", ": a /URI action", (1, 0, 1, title.clone())),
            (
                "--embedded-files",
                ": the embedded file tree",
                (1, 1, 0, title.clone()),
            ),
            (
                "--metadata",
                ": the document information dictionary",
                (1, 1, 1, None),
            ),
        ] {
            let out = format!("{dir}/{}.pdf", flag.trim_start_matches('-'));
            let lines = sanitise(&parse(&[&source, flag, "--out", &out])).expect("sanitises");
            assert!(lines.iter().any(|l| l.ends_with(said)), "{flag}: {lines:?}");
            let doc = reopen(&out, None);
            assert_eq!(what_is_left(&doc), left, "{flag} takes out only its own");
            assert_eq!(
                any_stream_says(&doc, b"private"),
                flag != "--embedded-files",
                "{flag}: the attachment's bytes"
            );
            held(flag, (&source, None), &out, None);
        }

        let nothing = format!("{dir}/nothing.pdf");
        assert_eq!(
            sanitise(&parse(&[&source, "--out", &nothing]))
                .err()
                .as_deref(),
            Some(
                "sanitise needs what to take out: --javascript, --actions, --embedded-files, \
                 --metadata, or --all for the four"
            )
        );
        assert!(!Path::new(&nothing).exists());

        let all = format!("{dir}/all.pdf");
        let lines = sanitise(&parse(&[&source, "--all", "--out", &all])).expect("sanitises");
        for what in [
            ": the document-level scripts",
            ": a /URI action",
            ": the embedded file tree",
            ": the document information dictionary",
        ] {
            assert!(lines.iter().any(|l| l.ends_with(what)), "{what}: {lines:?}");
        }
        let doc = reopen(&all, None);
        assert_eq!(doc.script_summary().document_scripts, 0);
        assert!(doc.attachments().is_empty());
        assert_eq!(doc.metadata().title, None);
        assert_eq!(
            doc.page(0).expect("page").annotations().len(),
            0,
            "a link whose action went goes with it"
        );
        assert!(
            !any_stream_says(&doc, b"private"),
            "the attachment's bytes left the file"
        );
        assert_eq!(texts(&doc), vec!["the page stays"]);
        held("the sanitised file", (&source, None), &all, None);
    }

    /// **`clean` writes what the facade does** (ED-04.6): the file its default
    /// cleaning saves, byte for byte, and with a flag what that part of it does
    /// alone; and it says what was done.
    #[test]
    fn clean_writes_the_bytes_the_facade_does() {
        let dir = scratch("clean");
        let leaky = {
            let mut builder = DocumentBuilder::new();
            builder.add_page(99.0, 99.0, |page| {
                page.raw(b"0 g q 1.50 0 0 1.5 0 0 cm 1 0 0 rg 9 9 9 9 re f");
            });
            builder.add_page(99.0, 99.0, |page| page.raw(b"q\n9 9 9 9 re\nf\nQ"));
            write(&dir, "leaky.pdf", &builder.finish())
        };
        let part = |set: fn(&mut CleanOptions)| {
            let mut options = CleanOptions::NONE;
            set(&mut options);
            options
        };
        let sources = [
            fixture("simple-text.pdf"),
            fixture("form-fields.pdf"),
            fixture("outline-3level.pdf"),
            leaky.clone(),
        ];
        for source in &sources {
            let before = reopen(source, None);
            for (flag, options) in [
                (None, CleanOptions::default()),
                (Some("--normalise"), part(|o| o.normalise = true)),
                (Some("--balance"), part(|o| o.balance = true)),
                (Some("--colours"), part(|o| o.colours = true)),
                (Some("--isolate"), part(|o| o.isolate = true)),
            ] {
                let out = format!("{dir}/out.pdf");
                let mut args = vec![source.as_str(), "--out", &out];
                args.extend(flag);
                let lines = clean(&parse(&args)).expect("it is cleaned");
                let mut editor = before.editor();
                let report = tinker_pdf::clean::apply(&mut editor, &options);
                let facade = save(
                    &mut editor,
                    &SaveOptions {
                        write: rewrite(),
                        ..SaveOptions::default()
                    },
                );
                let written = std::fs::read(&out).expect("the output");
                assert!(written == facade.bytes, "{source} {flag:?}");
                let (pages, objects) = (pages(before.page_count()), report.written.len());
                assert_eq!(
                    lines[0],
                    format!(
                        "  {source}: {pages} cleaned, {} written",
                        plural(objects, "object", "objects")
                    )
                );
                held("a cleaned file", (source, None), &out, None);
            }
        }

        let out = format!("{dir}/out.pdf");
        let lines = clean(&parse(&[&leaky, "--out", &out])).expect("it is cleaned");
        assert_eq!(
            lines[..2],
            [
                format!("  {leaky}: 2 pages cleaned, 1 object written"),
                "  content: 1 restore added and 0 taken out, 0 colours taken out, 0 marked \
                 sequences ended, 1 page set apart"
                    .to_string(),
            ]
        );
    }

    /// **`repair` writes what the facade does**: of a file whose end is lost, and its
    /// tables with it, the document that has every object where the file has it, byte for
    /// byte as the facade saves that, and what was wrong listed. A file with nothing wrong is
    /// the one that any other command writes.
    #[test]
    fn repair_writes_the_bytes_the_facade_does() {
        let dir = scratch("repair");
        let out = format!("{dir}/out.pdf");
        for name in [
            "simple-text.pdf",
            "annotations.pdf",
            "form-fields.pdf",
            "outline-3level.pdf",
        ] {
            let source = fixture(name);
            let whole = reopen(&source, None);
            let lines = repair(&parse(&[&source, "--out", &out])).expect(name);
            assert_eq!(lines[0], format!("  {source}: nothing to repair"));
            assert!(
                std::fs::read(&out).expect(name) == saved(whole.editor()),
                "{name}"
            );

            let bytes = std::fs::read(&source).expect(name);
            let end = b"startxref";
            let cut = bytes.windows(end.len()).rposition(|at| at == end);
            let damaged = write(&dir, name, &bytes[..cut.expect(name)]);
            let document = reopen(&damaged, None);
            let first = document.first_repair().expect(name).expect("it is damaged");
            let count = document.warnings();
            let count = count
                .iter()
                .filter(|warning| warning.kind.is_a_repair())
                .count();
            let lines = repair(&parse(&[&damaged, "--out", &out])).expect(name);
            assert_eq!(
                lines[..2],
                [
                    format!("  {damaged}: {} repaired", plural(count, "thing", "things")),
                    format!("    {first}"),
                ]
            );
            let repaired = document.repaired().expect(name);
            assert!(
                std::fs::read(&out).expect(name) == saved(repaired.editor()),
                "{name}"
            );
            held("a repaired file", (&damaged, None), &out, None);
            let now = reopen(&out, None);
            assert_eq!(now.first_repair(), Ok(None), "{name}");
            assert_eq!(texts(&now), texts(&whole), "{name}");
        }

        let locked = fixture("permissions-noprint.pdf");
        let refused = repair(&parse(&[&locked, "--password", "owner", "--out", &out]));
        let why = format!("{locked} is encrypted, and a rewrite would write it decrypted");
        assert!(refused.is_err_and(|refused| refused.starts_with(&why)));
    }

    /// What the facade writes of `editor`, as a command writes it.
    fn saved(mut editor: DocumentEditor) -> Vec<u8> {
        let options = SaveOptions {
            write: rewrite(),
            ..SaveOptions::default()
        };
        save(&mut editor, &options).bytes
    }

    /// `repair --structure` mends the structure tree as the facade does, and says what was
    /// wrong with which element; without the flag the tree is what it was.
    #[test]
    fn repair_mends_a_structure_tree_where_it_is_asked_to() {
        let dir = scratch("repair-structure");
        let out = format!("{dir}/out.pdf");
        let source = fixture("formats/book.epub");
        let tagged = format!("{dir}/tagged.pdf");
        convert(&parse(&[&source, "--out", &tagged])).expect("it is converted");
        let lines = repair(&parse(&[&tagged, "--structure", "--out", &out])).expect("it is sound");
        assert_eq!(lines[1], "  structure: nothing to mend");

        // An element that says it is in itself.
        let document = reopen(&tagged, None);
        let tree = document.structure().expect("it is tagged");
        let mut elements = tree.elements().into_iter();
        let element = elements.rfind(|element| element.reference.is_some());
        let element = element.and_then(|element| element.reference);
        let element = element.expect("it has elements");
        let mut editor = document.editor();
        let parent = format!("{} {} R/P", element.num, element.gen);
        let stated = editor.set_entry(&parent, Object::Ref(element));
        assert!(stated.expect("it is there").is_some());
        let damaged = write(&dir, "damaged.pdf", &editor.save(&rewrite()));
        let document = reopen(&damaged, None);
        let faults = tinker_pdf::structure::check(&document).faults;
        assert_eq!(faults.len(), 1);

        let lines =
            repair(&parse(&[&damaged, "--structure", "--out", &out])).expect("it is mended");
        assert_eq!(
            lines[..3],
            [
                format!("  {damaged}: nothing to repair"),
                "  structure: 1 thing mended".to_string(),
                format!("    {}", faults[0]),
            ]
        );
        let mut editor = document.editor();
        tinker_pdf::structure::repair(&mut editor);
        assert!(std::fs::read(&out).expect("the output") == saved(editor));
        held("a mended structure", (&damaged, None), &out, None);
        assert!(tinker_pdf::structure::check(&reopen(&out, None))
            .faults
            .is_empty());

        repair(&parse(&[&damaged, "--out", &out])).expect("it is written");
        assert_eq!(
            tinker_pdf::structure::check(&reopen(&out, None)).faults,
            faults
        );
    }

    /// **`outline-text` writes what the facade does** (ED-05.3): the file its
    /// conversion saves, byte for byte, what a document embeds no font for drawn in
    /// the faces it is given; and it says what was done and what stays text.
    #[test]
    fn outline_text_writes_the_bytes_the_facade_does() {
        let dir = scratch("outline-text");
        let faces = write(&dir, "serif.ttf", &face());
        let out = format!("{dir}/out.pdf");
        let sources = [
            fixture("simple-text.pdf"),
            fixture("form-fields.pdf"),
            fixture("outline-3level.pdf"),
            write(&dir, "embedded.pdf", &whole_face_document()),
        ];
        for source in &sources {
            let before = reopen(source, None);
            for matching in ["on", "off"] {
                let options = parse(&[
                    source,
                    "--fonts",
                    &faces,
                    "--metric-matching",
                    matching,
                    "--out",
                    &out,
                ]);
                let lines = outline_text(&options).expect("it is converted");
                let mut editor = before.editor();
                let asked = OutlineOptions {
                    fonts: options.font_provider().expect("the face is read"),
                    metric_matching: matching == "on",
                };
                let report = tinker_pdf::outline_text::apply(&mut editor, &asked);
                let report = report.expect("the facade converts it");
                let write = collected();
                let facade = save(
                    &mut editor,
                    &SaveOptions {
                        write,
                        ..SaveOptions::default()
                    },
                );
                let written = std::fs::read(&out).expect("the output");
                assert!(written == facade.bytes, "{source} {matching}");
                assert_eq!(
                    lines[..2],
                    [
                        format!(
                            "  {source}: {} converted, {} written",
                            pages(before.page_count()),
                            plural(report.written.len(), "object", "objects")
                        ),
                        format!(
                            "  text: {} glyphs drawn as outlines, 0 taken out that nothing showed",
                            report.outlined
                        ),
                    ]
                );
                assert!(report.outlined > 4 && report.left.is_empty(), "{report:?}");
                let after = reopen(&out, None);
                assert!(texts(&after).iter().all(String::is_empty), "{source}");
                // What a field's appearance is made anew in stays (12.7.3.3).
                let kept = usize::from(source.ends_with("form-fields.pdf"));
                assert_eq!(after.fonts().len(), kept, "{source}");
                held("a file of outlines", (source, None), &out, None);
            }
        }
        assert_eq!(
            count_named(&reopen(&out, None), b"Type", b"Font"),
            0,
            "the last has no font at all"
        );

        // Text in a path is what another path would end.
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(99.0, 99.0, |page| {
            page.raw(b"9 9 m BT /F0 9 Tf (A) Tj ET 50 50 l S BT 3 Tr /F0 9 Tf (BC) Tj ET");
        });
        let bytes = builder.finish();
        authored("text in a path", &bytes);
        let source = write(&dir, "in-path.pdf", &bytes);
        let lines = outline_text(&parse(&[&source, "--out", &out])).expect("it is converted");
        let page = reopen(&source, None).editor().page_ref(0).expect("a page");
        assert_eq!(
            lines[..3],
            [
                format!("  {source}: 1 page converted, 1 object written"),
                "  text: 0 glyphs drawn as outlines, 2 taken out that nothing showed".to_string(),
                format!(
                    "  text: {} {} R keeps text: it is shown while a path is under construction",
                    page.num, page.gen
                ),
            ]
        );
        held("text in a path", (&source, None), &out, None);
    }

    /// **`recolour` writes what the facade does** (ED-06a.4): the file its
    /// recolouring saves, byte for byte, to each space there is and with the output
    /// intents or without; and it says what was done and what keeps its colours.
    #[test]
    fn recolour_writes_the_bytes_the_facade_does() {
        let dir = scratch("recolour");
        let out = format!("{dir}/out.pdf");
        let painted = {
            let mut builder = DocumentBuilder::with_version(2, 0);
            builder.add_page(99.0, 99.0, |page| {
                page.raw(b"1 0 0 rg 0 0 9 9 re f .2 .4 .6 0 K 9 9 9 9 re S .3 g 20 20 9 9 re f");
                assert!(page.output_intent(NewOutputIntent::new(b"GTS_PDFX", "Custom")));
            });
            let bytes = builder.finish();
            authored("a page with an output intent", &bytes);
            write(&dir, "painted.pdf", &bytes)
        };
        let sources = [
            fixture("simple-text.pdf"),
            fixture("form-fields.pdf"),
            fixture("outline-3level.pdf"),
            painted.clone(),
        ];
        let spaces = [
            ("gray", DeviceSpace::Gray),
            ("rgb", DeviceSpace::Rgb),
            ("cmyk", DeviceSpace::Cmyk),
        ];
        for source in &sources {
            let before = reopen(source, None);
            for (name, to) in spaces {
                for flag in [None, Some("--remove-output-intents")] {
                    let mut args = vec![source.as_str(), "--to", name, "--out", &out];
                    args.extend(flag);
                    let lines = recolour(&parse(&args)).expect("it is recoloured");
                    let mut editor = before.editor();
                    let asked = RecolourOptions {
                        remove_output_intents: flag.is_some(),
                        ..RecolourOptions::to(to)
                    };
                    let report = tinker_pdf::recolour::apply(&mut editor, &asked);
                    let report = report.expect("the facade recolours it");
                    let write = collected();
                    let facade = save(
                        &mut editor,
                        &SaveOptions {
                            write,
                            ..SaveOptions::default()
                        },
                    );
                    let written = std::fs::read(&out).expect("the output");
                    assert!(written == facade.bytes, "{source} {name} {flag:?}");
                    assert_eq!(
                        lines[0],
                        format!(
                            "  {source}: {} recoloured, {} written",
                            pages(before.page_count()),
                            plural(report.written.len(), "object", "objects")
                        )
                    );
                    assert_eq!(texts(&reopen(&out, None)), texts(&before), "{source}");
                    held("a recoloured file", (source, None), &out, None);
                }
            }
        }

        let to = |more: &[&str]| {
            let mut args = vec![painted.as_str(), "--to", "gray", "--out", &out];
            args.extend(more);
            let lines = recolour(&parse(&args)).expect("it is recoloured");
            let after = reopen(&out, None);
            let left = after.page(0).expect("a page").output_intents().len();
            (lines, left)
        };
        let converted = "  colour: 2 colours, 0 images, 0 shadings and 0 spaces of colorants \
                         converted";
        let (lines, left) = to(&[]);
        assert_eq!((lines[1].as_str(), left), (converted, 1));
        assert!(
            !lines.iter().any(|line| line.contains("intent")),
            "{lines:?}"
        );
        let (lines, left) = to(&["--remove-output-intents"]);
        assert_eq!((lines[1].as_str(), left), (converted, 0));
        assert_eq!(lines[2], "  colour: 1 output intent taken out");

        // Between the ends of a table a colour may be off, and a shading that has no
        // function has none to convert.
        let ramps = [
            "%PDF-1.7",
            "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj",
            "2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 99 99] >> endobj",
            "3 0 obj << /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Shading",
            "<< /Sh0 5 0 R /Sh1 6 0 R >> >> >> endobj",
            "4 0 obj << /Length 15 >> stream\n/Sh0 sh /Sh1 sh\nendstream endobj",
            "5 0 obj << /ShadingType 2 /Coords [0 0 99 0] /ColorSpace /DeviceCMYK",
            "/Function 7 0 R >> endobj",
            "6 0 obj << /ShadingType 2 /Coords [0 0 99 0] /ColorSpace /DeviceCMYK >> endobj",
            "7 0 obj << /FunctionType 0 /Domain [0 1] /Range [0 1 0 1 0 1 0 1] /Size [2]",
            "/BitsPerSample 8 /Filter /ASCIIHexDecode /Length 17 >> stream",
            "00204000FF8010F0>\nendstream endobj\ntrailer << /Root 1 0 R /Size 8 >>\n%%EOF\n",
        ];
        let source = write(&dir, "ramps.pdf", ramps.join("\n").as_bytes());
        let mut editor = reopen(&source, None).editor();
        let report =
            tinker_pdf::recolour::apply(&mut editor, &RecolourOptions::to(DeviceSpace::Rgb));
        let off = report.expect("it reads").deviation;
        assert!(off > 0.0 && off <= 1.0, "{off}");
        let lines = recolour(&parse(&[&source, "--to", "rgb", "--out", &out]));
        assert_eq!(
            lines.expect("it is recoloured")[1..3],
            [
                format!(
                    "  colour: 0 colours, 0 images, 1 shading and 0 spaces of colorants \
                     converted, {off:.2} of a level in 255 off at most"
                ),
                "  colour: 6 0 R keeps its colours: it is not read whole".to_string(),
            ]
        );

        let unknown = ["x.pdf", "--to", "ink", "--out", &out].map(String::from);
        assert_eq!(
            Options::parse(&unknown).err().as_deref(),
            Some("`--to ink`: the spaces are `gray`, `rgb` and `cmyk`")
        );
    }

    /// **`trim` writes what the facade does** (ED-07.4): the file its trimming saves,
    /// or its auto-crop, byte for byte, for a rectangle and for boxes of the page, kept
    /// and taken out, of every page and of those named; and it says what was done and
    /// what stays.
    #[test]
    fn trim_writes_the_bytes_the_facade_does() {
        let dir = scratch("trim");
        let faces = write(&dir, "serif.ttf", &face());
        let out = format!("{dir}/out.pdf");
        let painted = {
            let mut builder = DocumentBuilder::new();
            builder.add_page(99.0, 99.0, |page| {
                page.raw(b"1 0 0 rg 0 0 10 10 re f 20 20 10 10 re f 45 40 10 10 re f");
            });
            builder.add_page(99.0, 99.0, |page| {
                page.raw(b"q 1 0 0 rg Q");
            });
            let bytes = builder.finish();
            authored("squares, and a page that draws nothing", &bytes);
            write(&dir, "painted.pdf", &bytes)
        };
        let sources = [
            fixture("simple-text.pdf"),
            fixture("form-fields.pdf"),
            fixture("outline-3level.pdf"),
            painted.clone(),
        ];
        let rect = Rect {
            x0: 60.0,
            y0: 500.0,
            x1: 240.0,
            y1: 730.0,
        };
        let by = TrimMargins {
            left: -72.0,
            bottom: -30.0,
            right: 0.5,
            top: -36.0,
        };
        // Two of them inward, by less than a line of text is high.
        let uneven = TrimMargins {
            left: -2.0,
            bottom: 3.0,
            right: 0.5,
            top: -1.0,
        };
        let within = TrimArea::PageBox(PageBoundary::CropBox, by);
        let art = PageBoundary::ArtBox;
        let areas: [(&[&str], TrimOptions); 4] = [
            (&["--area", "240,730,60,500"], TrimOptions::to(rect)),
            (
                &["--exclude", "--area", "60, 500, 240, 730"],
                TrimOptions::without(rect),
            ),
            (
                &["--area", "crop", "--margin", "-72,-30,.5,-36"],
                TrimOptions::to(within),
            ),
            (&["--area", "art", "--exclude"], TrimOptions::without(art)),
        ];
        let wrote = |source: &str, facade: &[u8], what: &str| {
            let written = std::fs::read(&out).expect("the output");
            assert!(written == facade, "{source} {what}");
            held(what, (source, None), &out, None);
        };
        let mut all = (0, 0);
        for source in &sources {
            let before = reopen(source, None);
            for some in [None, Some("1")] {
                let count = some.map_or(before.page_count(), |_| 1);
                let command = |flags: &[&str]| {
                    let mut args = vec![source.as_str(), "--fonts", &faces, "--out", &out];
                    args.extend(flags);
                    args.extend(some.iter().flat_map(|some| ["--pages", some]));
                    let options = parse(&args);
                    let lines = trim(&options).expect("it is trimmed");
                    (options.font_provider().expect("the face is read"), lines)
                };
                for (flags, asked) in &areas {
                    let (fonts, lines) = command(flags);
                    let asked = TrimOptions {
                        fonts,
                        metric_matching: true,
                        ..asked.clone()
                    };
                    let mut editor = before.editor();
                    let report = match some {
                        None => trim::apply(&mut editor, &asked),
                        Some(_) => trim::page(&mut editor, 0, &asked),
                    };
                    let report = report.expect("the facade trims it");
                    let write = collected();
                    let facade = save(
                        &mut editor,
                        &SaveOptions {
                            write,
                            ..SaveOptions::default()
                        },
                    );
                    wrote(source, &facade.bytes, "a trimmed file");
                    let (removed, clipped) = (report.removed, report.clipped);
                    all = (all.0 + removed, all.1 + clipped);
                    let objects = plural(removed, "graphics object", "graphics objects");
                    let done = [
                        format!(
                            "  {source}: {} trimmed, {} written",
                            pages(count),
                            plural(report.written.len(), "object", "objects")
                        ),
                        format!("  content: {objects} taken out, {clipped} put under a clip"),
                    ];
                    assert_eq!(lines[..2], done);
                    assert_eq!(report.left, [], "{source} {flags:?}");
                }
                for (flags, margins) in [
                    (&["--auto"][..], TrimMargins::default()),
                    (&["--auto", "--margin", "9.5"], TrimMargins::all(9.5)),
                    (&["--margin", "-2,3,.5,-1", "--auto"], uneven),
                ] {
                    let (fonts, lines) = command(flags);
                    let asked = CropOptions {
                        margins,
                        fonts,
                        metric_matching: true,
                        ..CropOptions::with_margin(0.0)
                    };
                    let mut editor = before.editor();
                    let report = match some {
                        None => trim::auto_crop(&mut editor, &asked),
                        Some(_) => trim::auto_crop_page(&mut editor, 0, &asked),
                    };
                    let report = report.expect("the facade crops it");
                    let write = rewrite();
                    let facade = save(
                        &mut editor,
                        &SaveOptions {
                            write,
                            ..SaveOptions::default()
                        },
                    );
                    wrote(source, &facade.bytes, "a cropped file");
                    let cropped = report.cropped.len();
                    let of = pages(count);
                    let done = format!("  {source}: {cropped} of {of} cropped to what is drawn");
                    assert_eq!(lines[0], done);
                    assert!(cropped > 0, "{source} {flags:?}");
                }
            }
        }
        assert!(all.0 > 20 && all.1 > 2, "{all:?}");

        let lines = |flags: &[&str]| {
            let mut args = vec![painted.as_str(), "--out", &out];
            args.extend(flags);
            trim(&parse(&args))
        };
        let trimmed = lines(&["--area", "15,15,50,50"]).expect("it is trimmed");
        assert_eq!(
            trimmed[..2],
            [
                format!("  {painted}: 2 pages trimmed, 1 object written"),
                "  content: 1 graphics object taken out, 1 put under a clip".to_string(),
            ]
        );
        let empty = reopen(&painted, None).editor().page_ref(1).expect("a page");
        let cropped = lines(&["--auto", "--margin", "2"]).expect("it is cropped");
        assert_eq!(
            cropped[..3],
            [
                format!("  {painted}: 1 of 2 pages cropped to what is drawn"),
                "  page 1: 0.00 0.00 57.00 52.00".to_string(),
                format!(
                    "  {} {} R keeps its crop box: the part of it that is meant has no area",
                    empty.num, empty.gen
                ),
            ]
        );
        for (flags, why) in [
            (
                &["--area", "crop", "--auto"][..],
                "choose one of --area and --auto",
            ),
            (
                &["--auto", "--exclude"],
                "--exclude is for --area, and --auto takes nothing out",
            ),
            (
                &["--area", "0,0,9,9", "--margin", "5"],
                "--margin is for a box of the page and for --auto",
            ),
        ] {
            assert_eq!(lines(flags).err().as_deref(), Some(why));
        }
        let flat = lines(&["--area", "5,5,5,9"]).err().unwrap_or_default();
        assert_eq!(flat, format!("{painted}: {}", FilterError::NoArea));
        for (flag, value, why) in [
            (
                "--area",
                "page",
                "`--area page`: an area is a rectangle `x0,y0,x1,y1` in points, or one of \
                 `media`, `crop`, `bleed`, `trim` and `art`",
            ),
            (
                "--margin",
                "1,2",
                "`--margin 1,2`: a margin is a number of points, or four of them, \
                 `left,bottom,right,top`",
            ),
        ] {
            let args = ["x.pdf", flag, value, "--out", &out].map(String::from);
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    /// **`optimise` writes what the facade does** (ED-24.6): the file a save by each preset
    /// is, byte for byte, with content rounded and standard programs dropped or without,
    /// and with what the flags of every command say in the place of what the preset does;
    /// and it says how large the file was and is, and what each pass did.
    #[test]
    fn optimise_writes_the_bytes_the_facade_does() {
        let dir = scratch("optimise");
        let out = format!("{dir}/out.pdf");
        let faced = write(&dir, "face.pdf", &whole_face_document());
        let pictured = write(&dir, "pictures.pdf", &two_images().0);
        // Two subsets of one face, each cut to a line of its own, and coordinates with more
        // decimals than anybody sees.
        let lined = {
            let mut builder = DocumentBuilder::new();
            for name in [b"F0", b"F1"] {
                assert!(builder.add_embedded_font(name, b"LiberationSerif", &face()));
            }
            builder.add_page(300.0, 100.0, |page| {
                page.text(b"F0", 24.0, 20.0, 40.0, "Hello");
                page.text(b"F1", 24.0, 20.0, 70.0, "World");
                page.raw(b"9.123456 9.234567 m 99.345678 9.456789 l 9.123456 30.123456 l f");
            });
            let bytes = builder.finish();
            authored("two subsets of one face", &bytes);
            write(&dir, "lines.pdf", &bytes)
        };
        let run = |source: &str, preset: Preset, flags: &[&str], asked: &SaveOptions| {
            let mut args = vec![source, "--preset", preset.name(), "--out", &out];
            args.extend(flags);
            let lines = optimise(&parse(&args)).expect("it is optimised");
            let before = reopen(source, None);
            let facade = save(&mut before.editor(), asked);
            let written = std::fs::read(&out).expect("the output");
            assert!(written == facade.bytes, "{source} {preset:?} {flags:?}");
            let count = pages(before.page_count());
            let sizes = [
                format!("  {source}: {count}, {} bytes", before.cos().bytes().len()),
                format!("wrote {out} ({count}, {} bytes)", written.len()),
            ];
            assert_eq!(lines[..2], sizes);
            assert_eq!(texts(&reopen(&out, None)), texts(&before), "{source}");
            held("an optimised file", (source, None), &out, None);
            (written, lines)
        };
        let sources = [
            fixture("simple-text.pdf"),
            fixture("form-fields.pdf"),
            fixture("outline-3level.pdf"),
            faced.clone(),
            pictured.clone(),
            lined.clone(),
        ];
        for source in &sources {
            for preset in Preset::ALL {
                run(source, preset, &[], &preset.options());
                let asked = SaveOptions {
                    content: ContentPolicy::MinifyWithin(0.01),
                    standard_14: Standard14Programs::Drop,
                    ..preset.options()
                };
                let flags = ["--within", ".01", "--drop-standard-14"];
                run(source, preset, &flags, &asked);
            }
        }

        // What a flag says stands in the place of what the preset has of the same thing,
        // and the rest is the preset's.
        let with = |preset: Preset, change: &dyn Fn(&mut ImageRecoding)| {
            let mut asked = preset.options();
            let mut recoding = match asked.images {
                ImagePolicy::Keep => ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep),
                ImagePolicy::Recode(recoding) => recoding,
            };
            change(&mut recoding);
            asked.images = ImagePolicy::Recode(recoding);
            asked
        };
        let (screen, prepress) = (Preset::Screen, Preset::Prepress);
        let fonts = |preset: Preset, fonts| SaveOptions {
            fonts,
            ..preset.options()
        };
        let brought_down = |recoding: &mut ImageRecoding| {
            recoding.max_ppi = Some(36.0);
            recoding.threshold_ppi = None;
            recoding.resampling = Default::default();
        };
        let cases: [(&str, Preset, &[&str], SaveOptions); 7] = [
            (
                &faced,
                screen,
                &["--font-policy", "keep"],
                fonts(screen, tinker_pdf::FontPolicy::Keep),
            ),
            (
                &faced,
                prepress,
                &["--font-policy", "subset"],
                fonts(prepress, tinker_pdf::FontPolicy::Subset),
            ),
            (
                &pictured,
                screen,
                &["--bilevel", "g4"],
                with(screen, &|recoding| recoding.bilevel = BilevelCodec::CcittG4),
            ),
            (
                &pictured,
                screen,
                &["--images", "keep"],
                with(screen, &|recoding| {
                    recoding.continuous = ContinuousCodec::Keep;
                }),
            ),
            (
                &pictured,
                prepress,
                &["--images", "flate"],
                with(prepress, &|recoding| {
                    recoding.continuous = ContinuousCodec::Flate;
                }),
            ),
            (
                &pictured,
                screen,
                &["--max-ppi", "36"],
                with(screen, &brought_down),
            ),
            (
                &pictured,
                prepress,
                &["--max-ppi", "36"],
                with(prepress, &brought_down),
            ),
        ];
        for (source, preset, flags, asked) in &cases {
            let (alone, _) = run(source, *preset, &[], &preset.options());
            let (written, _) = run(source, *preset, flags, asked);
            assert!(written != alone, "{source} {preset:?} {flags:?}");
        }

        let (_, lines) = run(&lined, screen, &[], &screen.options());
        let starts = |lines: &[String], start: &str| lines.iter().any(|l| l.starts_with(start));
        assert!(
            starts(
                &lines,
                "  content: 1 stream written in fewer bytes, 0 left as stored; "
            ),
            "{lines:?}"
        );
        let joined = "  fonts: 1 program gone, whose glyphs another holds".to_string();
        assert!(lines.contains(&joined), "{lines:?}");
        let asked = SaveOptions {
            content: ContentPolicy::MinifyWithin(0.5),
            standard_14: Standard14Programs::Drop,
            ..screen.options()
        };
        let flags = ["--drop-standard-14", "--within", "0.5"];
        let (_, lines) = run(&lined, screen, &flags, &asked);
        assert!(
            starts(
                &lines,
                "  content: 1 stream written in fewer bytes (1 rounded), 0 left "
            ),
            "{lines:?}"
        );
        let none = "  fonts: no program of a standard font".to_string();
        assert!(lines.contains(&none), "{lines:?}");

        for (flag, value, why) in [
            (
                "--preset",
                "Screen",
                "`--preset Screen`: the presets are `screen`, `ebook`, `print`, `prepress`",
            ),
            ("--within", "0", "`--within 0` is not a length in points"),
        ] {
            let args = ["x.pdf", flag, value, "--out", &out].map(String::from);
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    /// Every program that stays whole, of its own kind or apart is named with why, and so
    /// is each of a standard font, that went or that stays (ruling 10).
    #[test]
    fn what_was_done_with_a_font_s_program_is_said() {
        let (program, base_font) = (ObjRef::new(9, 0), "ABCDEF+Face".to_string());
        let report = SubsetReport {
            untouched: vec![Untouched {
                program,
                base_font: base_font.clone(),
                bytes: 500,
                reason: UntouchedReason::SubsetNotSmaller,
            }],
            unconverted: vec![Unconverted {
                program,
                base_font: base_font.clone(),
                reason: UnconvertedReason::NotSmaller,
            }],
            joined: vec![Joined {
                program: ObjRef::new(7, 0),
                into: program,
                base_font: base_font.clone(),
                bytes: 400,
            }],
            apart: vec![Apart {
                program,
                base_font,
                reason: ApartReason::NotSmaller,
            }],
            ..SubsetReport::default()
        };
        let named = [
            "1 program gone, whose glyphs another holds".to_string(),
            report.untouched[0].to_string(),
            report.unconverted[0].to_string(),
            report.apart[0].to_string(),
        ];
        let lines = font_lines(&SubsetOutcome::Cut(report));
        assert_eq!(lines[1..], named.map(|line| format!("  fonts: {line}")));

        let report = Standard14Report {
            dropped: vec![DroppedProgram {
                program: ObjRef::new(7, 0),
                base_font: "Helvetica".to_string(),
                bytes: 1234,
            }],
            kept: vec![KeptProgram {
                program: ObjRef::new(9, 0),
                base_font: "ABCDEF+Courier".to_string(),
                reason: KeptReason::Unreadable,
            }],
        };
        let kept = format!("  fonts: {}", report.kept[0]);
        assert_eq!(
            standard_14_lines(&Standard14Outcome::Dropped(report)),
            [
                "  fonts: /Helvetica is the reader's own; its program of 1234 bytes is gone",
                &kept
            ]
        );
        assert!(standard_14_lines(&Standard14Outcome::Kept).is_empty());
    }

    /// A single-input command given two files refuses rather than write them
    /// both to one `--out`, and each says what it is missing.
    #[test]
    fn each_command_says_what_it_needs() {
        let source = fixture("simple-text.pdf");
        let two = parse(&[&source, &source, "--by", "90", "--out", "x.pdf"]);
        assert_eq!(
            rotate(&two).err().as_deref(),
            Some("rotate rewrites one file and was given 2")
        );
        let bare = parse(&[&source]);
        for (refused, why) in [
            (create(&bare), "create needs --out FILE"),
            (merge(&bare), "merge needs --out FILE"),
            (split(&bare), "split needs --out DIR"),
            (encrypt(&bare), "encrypt needs --out FILE"),
            (decrypt(&bare), "decrypt needs --out FILE"),
            (attach(&bare), "attach needs --attach FILE"),
            (stamp(&bare), "stamp needs --stamp FILE"),
            (sanitise(&bare), "sanitise needs --out FILE"),
            (header_footer(&bare), "header-footer needs --out FILE"),
            (bates(&bare), "bates needs --out DIR"),
            (watermark(&bare), "watermark needs --out FILE"),
            (clean(&bare), "clean needs --out FILE"),
            (linearize(&bare), "linearize needs --out FILE"),
            (outline_text(&bare), "outline-text needs --out FILE"),
            (recolour(&bare), "recolour needs --to gray|rgb|cmyk"),
            (trim(&bare), "trim needs --area AREA or --auto"),
            (
                optimise(&bare),
                "optimise needs --preset screen|ebook|print|prepress",
            ),
        ] {
            assert_eq!(refused.err().as_deref(), Some(why));
        }
    }

    /// A 64 by 64 RGB image of 8 by 8 flat blocks and a 64 by 64 one-bit
    /// image, half black, each stored unfiltered and drawn at 64 points
    /// square — 72 pixels an inch — so every coding and a halving of the
    /// resolution has something to make smaller.
    fn two_images() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let rgb: Vec<u8> = (0..64u32 * 64)
            .flat_map(|i| {
                let (x, y) = ((i % 64 / 8) as u8, (i / 64 / 8) as u8);
                [x * 32, y * 32, 128]
            })
            .collect();
        let bits: Vec<u8> = (0..64 * 8)
            .map(|i| if i % 8 < 4 { 0x00 } else { 0xFF })
            .collect();
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Rgb8 {
                width: 64,
                height: 64,
                data: &rgb,
            }
        ));
        assert!(builder.add_image(
            b"Im1",
            &ImageData::Compressed(tinker_pdf::CompressedImage {
                width: 64,
                height: 64,
                bits_per_component: 1,
                color_space: tinker_pdf::ImageColorSpace::DeviceGray,
                filter: None,
                data: &bits,
                color_key_mask: None,
                soft_mask: None,
            })
        ));
        builder.add_page(200.0, 100.0, |page| {
            page.image(b"Im0", 0.0, 0.0, 64.0, 64.0);
            page.image(b"Im1", 100.0, 0.0, 64.0, 64.0);
        });
        let bytes = builder.finish();
        authored("two images, stored unfiltered", &bytes);
        (bytes, rgb, bits)
    }

    /// A page of print is coded as the shapes it repeats when that is asked
    /// for, with every sample as it was, and the stream of them is named on its
    /// image's line.
    #[test]
    fn a_page_of_print_is_coded_as_its_symbols_when_asked() {
        // Four letters in cells of eight pixels square, set bits their ink.
        const LETTERS: [[u8; 8]; 4] = [
            [0xFC, 0x80, 0x80, 0xF8, 0x80, 0x80, 0xFC, 0],
            [0x78, 0x84, 0x84, 0x84, 0x84, 0x84, 0x78, 0],
            [0x84, 0x84, 0x84, 0xFC, 0x84, 0x84, 0x84, 0],
            [0xFE, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0],
        ];
        let mut state = 7u32;
        let cells: Vec<&[u8; 8]> = (0..50 * 50)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                &LETTERS[(state >> 30) as usize]
            })
            .collect();
        let bits: Vec<u8> = cells
            .chunks(50)
            .flat_map(|line| (0..8).flat_map(move |row| line.iter().map(move |cell| !cell[row])))
            .collect();
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(
            b"Im0",
            &ImageData::Compressed(tinker_pdf::CompressedImage {
                width: 400,
                height: 400,
                bits_per_component: 1,
                color_space: tinker_pdf::ImageColorSpace::DeviceGray,
                filter: None,
                data: &bits,
                color_key_mask: None,
                soft_mask: None,
            })
        ));
        builder.add_page(200.0, 200.0, |page| {
            page.image(b"Im0", 0.0, 0.0, 200.0, 200.0);
        });
        let bytes = builder.finish();
        authored("a page of print, stored unfiltered", &bytes);

        let dir = scratch("symbols");
        let source = write(&dir, "print.pdf", &bytes);
        let coded = format!("{dir}/coded.pdf");
        let asked = parse(&[&source, "--bilevel", "jbig2-symbols", "--out", &coded]);
        let lines = merge(&asked).expect("merges");
        assert!(
            lines.iter().any(|line| {
                line.contains(" recoded as Jbig2Symbols, 400x400 to 400x400, 20000 bytes to ")
                    && line.contains("; its symbols in the stream ")
            }),
            "{lines:?}"
        );
        let doc = reopen(&coded, None);
        assert_eq!(image_filters(&doc), vec!["JBIG2Decode"]);
        assert_eq!(doc.page(0).expect("page").images()[0].samples, bits);
        held("the recoded page", (&source, None), &coded, None);
    }

    /// Each image XObject's `/Filter` name, in object order, empty for none.
    fn image_filters(doc: &Document) -> Vec<String> {
        let cos = doc.cos();
        let (subtype, image, filter) = (
            cos.intern(b"Subtype"),
            cos.intern(b"Image"),
            cos.intern(b"Filter"),
        );
        objects(doc)
            .iter()
            .filter_map(|(_, object)| match object.as_ref() {
                Object::Stream(stream) if stream.dict.get_name(subtype) == Some(image) => Some(
                    stream
                        .dict
                        .get_name(filter)
                        .map_or_else(String::new, |name| {
                            String::from_utf8_lossy(&cos.name_bytes(name).unwrap_or_default())
                                .into_owned()
                        }),
                ),
                _ => None,
            })
            .collect()
    }

    /// A stream the image pass writes beside an image is an object the file did
    /// not have, and is on its image's line: the soft mask for the opacity a
    /// codestream carried within itself, and the symbols of a JBIG2 image.
    #[test]
    fn a_stream_the_image_pass_writes_beside_an_image_is_named_on_its_line() {
        let done = |soft_mask, globals| tinker_pdf::Recoded {
            image: ObjRef::new(7, 0),
            coding: tinker_pdf::ImageCoding::Flate,
            size: (24, 16),
            resized: (12, 8),
            before: 900,
            after: 300,
            resolution_kept: None,
            soft_mask,
            globals,
        };
        let nine = Some(ObjRef::new(9, 0));
        let outcome = ImageOutcome::Recoded(tinker_pdf::ImageReport {
            recoded: vec![done(nine, None), done(None, nine), done(None, None)],
            untouched: Vec::new(),
        });
        let line = "  images: image 7 0 R recoded as Flate, 24x16 to 12x8, 900 bytes to 300";
        assert_eq!(
            image_lines(&outcome)[1..],
            [
                format!("{line}; its own opacity as the soft mask 9 0 R"),
                format!("{line}; its symbols in the stream 9 0 R"),
                line.to_string(),
            ]
        );
    }

    /// The image policy is on the shared save path, so every writer takes it;
    /// none of its flags is the facade's default, every image as stored.
    #[test]
    fn the_image_policy_recodes_and_resamples_when_asked_and_keeps_otherwise() {
        let dir = scratch("images");
        let (bytes, rgb, bits) = two_images();
        let source = write(&dir, "images.pdf", &bytes);
        assert_eq!(image_filters(&reopen(&source, None)), vec!["", ""]);

        let kept = format!("{dir}/kept.pdf");
        let lines = merge(&parse(&[&source, "--out", &kept])).expect("merges");
        assert!(lines.iter().all(|l| !l.contains("images:")), "{lines:?}");
        assert_eq!(image_filters(&reopen(&kept, None)), vec!["", ""]);
        held("the images, kept", (&source, None), &kept, None);

        let coded = format!("{dir}/coded.pdf");
        let lines = merge(&parse(&[
            &source,
            "--images",
            "flate",
            "--bilevel",
            "g4",
            "--out",
            &coded,
        ]))
        .expect("merges");
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("  images: 2 recoded, 0 left")),
            "{lines:?}"
        );
        let doc = reopen(&coded, None);
        assert_eq!(image_filters(&doc), vec!["FlateDecode", "CCITTFaxDecode"]);
        let drawn = doc.page(0).expect("page").images();
        assert_eq!(drawn[0].samples, rgb, "deflate is lossless");
        assert_eq!(drawn[1].samples, bits, "and so is G4");
        held("the recoded file", (&source, None), &coded, None);

        let halved = format!("{dir}/halved.pdf");
        let lines = rotate(&parse(&[
            &source,
            "--by",
            "0",
            "--max-ppi",
            "36",
            "--out",
            &halved,
        ]))
        .expect("rotates");
        held("the images, resampled", (&source, None), &halved, None);
        let drawn = reopen(&halved, None).page(0).expect("page").images();
        assert_eq!((drawn[0].width, drawn[0].height), (32, 32), "72 ppi to 36");
        assert_eq!(
            (drawn[1].width, drawn[1].height),
            (64, 64),
            "one bit is not resampled: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.ends_with("left as stored (512 bytes): one bit: resampling makes grey")),
            "{lines:?}"
        );
        // Sixty-four samples to the inch and an eighth less than half as many
        // asked for: a third of them by whole blocks, and 26 by the others.
        let mut resampled = Vec::new();
        for (extra, side) in [
            (&[][..], 22),
            (&["--resample", "box"][..], 22),
            (&["--resample", "average"][..], 26),
            (&["--resample", "bicubic"][..], 26),
            (&["--resample", "bicubic", "--threshold-ppi", "71"][..], 26),
            (&["--resample", "bicubic", "--threshold-ppi", "72"][..], 64),
        ] {
            let file = format!("{dir}/resampled{}.pdf", resampled.len());
            let mut args = vec![source.as_str(), "--max-ppi", "30", "--out", &file];
            args.extend(extra);
            merge(&parse(&args)).expect("merges");
            held("the images, by a filter", (&source, None), &file, None);
            let drawn = reopen(&file, None).page(0).expect("page").images();
            assert_eq!((drawn[0].width, drawn[0].height), (side, side), "{extra:?}");
            resampled.push(drawn[0].samples.clone());
        }
        assert_eq!(resampled[0], resampled[1], "a box filter unless named");
        assert_ne!(resampled[2], resampled[3], "two filters");
        assert_eq!(resampled[3], resampled[4], "72 is finer than 71");
        assert_eq!(resampled[5], rgb, "and no finer than 72");

        let ones = write(&dir, "ones", &[1u8; 128]);
        let jpeg = format!("{dir}/jpeg.pdf");
        merge(&parse(&[
            &source,
            "--images",
            "jpeg",
            "--jpeg-tables",
            &ones,
            "--out",
            &jpeg,
        ]))
        .expect("merges");
        assert_eq!(image_filters(&reopen(&jpeg, None)), vec!["DCTDecode", ""]);
        held("the images, recoded as JPEG", (&source, None), &jpeg, None);
        let samples_of = |path: &str| {
            let drawn = reopen(path, None).page(0).expect("page").images();
            drawn[0].samples.clone()
        };
        let mut before: Option<u64> = None;
        for extra in [
            &[][..],
            &["--jpeg-optimised"][..],
            &["--jpeg-progressive", "--jpeg-optimised"][..],
        ] {
            let named = format!("{dir}/named{}.pdf", extra.len());
            let mut args = vec![source.as_str(), "--images", "jpeg"];
            args.extend(["--jpeg-preset", "annex-k-halved", "--out", &named]);
            args.extend(extra);
            merge(&parse(&args)).expect("merges");
            held("the images, by a preset", (&source, None), &named, None);
            let filters = image_filters(&reopen(&named, None));
            assert_eq!(filters, vec!["DCTDecode", ""]);
            let plain = format!("{dir}/named0.pdf");
            assert_eq!(samples_of(&named), samples_of(&plain), "{extra:?}");
            let size = std::fs::metadata(&named).expect("it is there").len();
            if let Some(larger) = before {
                assert!(size < larger, "{extra:?}: {size} bytes, {larger} without");
            }
            if extra.is_empty() {
                before = Some(size);
            }
        }

        let short = write(&dir, "short", &[1u8; 100]);
        for (args, why) in [
            (
                vec![source.as_str(), "--images", "jpeg", "--out", &jpeg],
                "--images jpeg needs --jpeg-preset NAME or --jpeg-tables FILE",
            ),
            (
                vec![source.as_str(), "--jpeg-tables", &ones, "--out", &jpeg],
                "--jpeg-tables is for --images jpeg",
            ),
            (
                vec![source.as_str(), "--jpeg-optimised", "--out", &jpeg],
                "--jpeg-optimised is for --images jpeg",
            ),
            (
                vec![source.as_str(), "--resample", "average", "--out", &jpeg],
                "--resample is for --max-ppi",
            ),
            (
                vec![
                    source.as_str(),
                    "--images",
                    "flate",
                    "--threshold-ppi",
                    "9",
                    "--out",
                    &jpeg,
                ],
                "--threshold-ppi is for --max-ppi",
            ),
            (
                vec![
                    source.as_str(),
                    "--images",
                    "jpeg",
                    "--jpeg-preset",
                    "annex-k",
                    "--jpeg-tables",
                    &ones,
                    "--out",
                    &jpeg,
                ],
                "choose one of --jpeg-preset and --jpeg-tables",
            ),
            (
                vec![
                    source.as_str(),
                    "--images",
                    "jpeg",
                    "--jpeg-tables",
                    &short,
                    "--out",
                    &jpeg,
                ],
                "--jpeg-tables",
            ),
        ] {
            assert!(
                merge(&parse(&args))
                    .err()
                    .is_some_and(|e| e.starts_with(why)),
                "{args:?}"
            );
        }
        for (flag, raw, why) in [
            ("--max-ppi", "0", "`--max-ppi 0` is not a resolution"),
            ("--max-ppi", "fine", "`--max-ppi fine` is not a number"),
            (
                "--threshold-ppi",
                "-9",
                "`--threshold-ppi -9` is not a resolution",
            ),
            (
                "--resample",
                "nearest",
                "`--resample nearest`: the filters are `box`, `average` and `bicubic`",
            ),
            (
                "--images",
                "png",
                "`--images png`: the codings are `keep`, `flate` and `jpeg`",
            ),
            (
                "--jpeg-preset",
                "90",
                "`--jpeg-preset 90`: the presets are `annex-k-quartered`, `annex-k-halved`, \
                 `annex-k`, `annex-k-doubled`",
            ),
            (
                "--bilevel",
                "g3",
                "`--bilevel g3`: the codings are `keep`, `flate`, `g4`, `jbig2` and \
                 `jbig2-symbols`",
            ),
        ] {
            let args = strings(&[&source, flag, raw]);
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    /// The committed files with a text of their own, and how the pages of a
    /// document look at half the usual resolution.
    pub(super) const FURNISHED: [&str; 3] =
        ["simple-text.pdf", "outline-3level.pdf", "form-fields.pdf"];

    pub(super) fn pictures(doc: &Document) -> Vec<Vec<u8>> {
        let options = RenderOptions::at_dpi(36.0);
        let pages = (0..doc.page_count()).map(|index| doc.page(index).expect("the page"));
        pages.map(|page| page.render(&options).data).collect()
    }

    /// The bytes the facade's save gives, as every command here saves.
    pub(super) fn facade(editor: &mut DocumentEditor) -> Vec<u8> {
        let write = rewrite();
        let options = SaveOptions {
            write,
            ..SaveOptions::default()
        };
        save(editor, &options).bytes
    }

    /// **`header-footer` is the facade's own**: what it writes over each
    /// committed file is what the same settings give through the facade, to
    /// the byte; `--update` changes what is given and nothing else; and
    /// `--remove` leaves every page as it looked.
    #[test]
    fn header_footer_does_what_the_facade_does() {
        let dir = scratch("header-footer");
        let font = write(&dir, "face.ttf", &face());
        let style = |size: f64| TextStyle::new(&TextFont::new(face()).expect("a face"), size);
        for name in FURNISHED {
            let source = fixture(name);
            let original = reopen(&source, None);
            let last = original.page_count();
            let range = format!("1-{last}");
            let out = format!("{dir}/headed-{name}");
            let lines = header_footer(&parse(&[
                &source,
                "--header-right",
                "{date:D.M.YYYY hh:mm}",
                "--footer-left",
                "{file:stem}",
                "--footer-center",
                "{page} of {last}",
                "--font",
                &font,
                "--size",
                "9",
                "--color",
                "cc3300",
                "--margins",
                "20,18,20,18",
                "--date",
                "2026-03-09T07:05:04",
                "--start",
                "5",
                "--pages",
                &range,
                "--odd",
                "--out",
                &out,
            ]))
            .expect("it is headed");
            let odd: Vec<u32> = (0..last).step_by(2).collect();
            assert_eq!(lines[0], format!("  {source}: put on {}", pages(odd.len())));

            let mut settings = HeaderFooter::new(Tokens::new(Date {
                year: 2026,
                month: 3,
                day: 9,
                hour: 7,
                minute: 5,
                second: 4,
                utc_offset_minutes: None,
            }));
            settings.header.right = "{date:D.M.YYYY hh:mm}".to_string();
            settings.footer.left = "{file:stem}".to_string();
            settings.footer.center = "{page} of {last}".to_string();
            settings.margins = [20.0, 18.0, 20.0, 18.0];
            settings.color = Some([0.8, 0.2, 0.0]);
            settings.tokens.start = Some(5);
            settings.tokens.file = Some(format!("headed-{name}"));
            settings.tokens.pages = PageSet {
                first: 0,
                last: Some(last - 1),
                parity: Parity::Odd,
            };
            let mut editor = original.editor();
            let laid = settings.add(&mut editor, &style(9.0)).expect("laid");
            assert_eq!(laid.pages, odd);
            let bytes = std::fs::read(&out).expect("it is written");
            assert!(bytes == facade(&mut editor), "{name}");
            held("the headed file", (&source, None), &out, None);
            let headed = reopen(&out, None);
            assert_ne!(pictures(&headed), pictures(&original), "{name}");

            // What is not given stays, the size and the date among it.
            let updated = format!("{dir}/updated-{name}");
            let lines = header_footer(&parse(&[
                &out,
                "--update",
                "--header-right",
                "",
                "--header-left",
                "Final",
                "--font",
                &font,
                "--out",
                &updated,
            ]))
            .expect("it is updated");
            assert_eq!(
                lines[0],
                format!("  {out}: changed on {}", pages(odd.len()))
            );
            settings.header.right = String::new();
            settings.header.left = "Final".to_string();
            settings.tokens.file = Some(format!("updated-{name}"));
            let mut editor = headed.editor();
            let recorded = HeaderFooter::recorded(&editor).pop().expect("one");
            recorded
                .replace(&mut editor, &settings, &style(9.0))
                .expect("laid");
            let bytes = std::fs::read(&updated).expect("it is written");
            assert!(bytes == facade(&mut editor), "{name}");
            held("the updated file", (&out, None), &updated, None);

            let restored = format!("{dir}/restored-{name}");
            let lines = header_footer(&parse(&[&updated, "--remove", "--out", &restored]))
                .expect("it is taken off");
            assert_eq!(
                lines[0],
                format!("  {updated}: taken off {}", pages(odd.len()))
            );
            held("the restored file", (&updated, None), &restored, None);
            let doc = reopen(&restored, None);
            assert_eq!(pictures(&doc), pictures(&original), "{name}");
            assert!(HeaderFooter::recorded(&doc.editor()).is_empty());
        }
    }

    /// The pages given say which of a file's headers are meant: those on none
    /// but them.
    #[test]
    fn header_footer_changes_the_headers_of_the_pages_given() {
        let dir = scratch("header-footer-pages");
        let font = write(&dir, "face.ttf", &face());
        let mut from = fixture("simple-text.pdf");
        for (pages, text) in [("1", "First"), ("2-3", "Rest")] {
            let out = format!("{dir}/{text}.pdf");
            let args = ["--header-left", text, "--font", &font, "--size", "9"];
            let args = [&[from.as_str(), "--pages", pages, "--out", &out], &args[..]].concat();
            header_footer(&parse(&args)).expect("it is headed");
            from = out;
        }
        let said = |path: &str| -> Vec<(String, Vec<u32>)> {
            let recorded = HeaderFooter::recorded(&reopen(path, None).editor());
            let said = recorded.into_iter();
            said.map(|had| (had.settings.header.left, had.pages))
                .collect()
        };
        let both = [
            ("First".to_string(), vec![0]),
            ("Rest".to_string(), vec![1, 2]),
        ];
        assert_eq!(said(&from), both);

        let out = format!("{dir}/removed.pdf");
        for (given, left) in [
            (&["--pages", "2-3"][..], &both[..1]),
            (&["--pages", "2-last"], &both[..1]),
            (&["--pages", "3last"], &both[1..]),
            (&["--page", "1"], &both[1..]),
            (&["--odd"], &both[1..]),
            (&["--pages", "odd"], &both[1..]),
            (&["--pages", "odd", "--odd"], &both[1..]),
            (&[], &[]),
        ] {
            let args = [&[from.as_str(), "--remove", "--out", &out], given].concat();
            header_footer(&parse(&args)).expect("it is taken off");
            assert_eq!(said(&out), left, "{given:?}");
        }
        for given in [&["--page", "2"][..], &["--even"]] {
            let args = [&[from.as_str(), "--remove", "--out", &out], given].concat();
            assert_eq!(
                header_footer(&parse(&args)).err(),
                Some(format!(
                    "{from} has no header or footer that `tpdf header-footer` put on these \
                     pages alone"
                )),
                "{given:?}"
            );
        }
    }

    /// **`bates` is the facade's own, file after file**: what it writes over
    /// the committed files is what one numbering gives them through the
    /// facade, to the byte; it says what each file got and what is next; and
    /// `--remove` leaves every page as it looked.
    #[test]
    fn bates_does_what_the_facade_does() {
        let dir = scratch("bates");
        let font = write(&dir, "face.ttf", &face());
        let style = TextStyle::new(&TextFont::new(face()).expect("a face"), 8.0);
        let sources = FURNISHED.map(fixture);
        let files: Vec<&str> = sources.iter().map(String::as_str).collect();
        let day = Date {
            year: 2026,
            month: 3,
            day: 9,
            ..Date::default()
        };
        let counter = BatesCounter {
            prefix: "ACME ".to_string(),
            suffix: "-C".to_string(),
            digits: 4,
            start: 97,
        };
        // With no text the number is alone at the right of the foot, and with
        // one it is where the texts have it.
        let texts = ["--header-left", "{file}", "--footer-center", "No {bates}"];
        for (given, has) in [(&[][..], false), (&texts, true)] {
            let out = format!("{dir}/numbered-{has}");
            let counted = ["--prefix", "ACME ", "--suffix", "-C", "--digits", "4"];
            let set = ["--from", "97", "--font", &font, "--size", "8"];
            let to = ["--date", "2026-03-09", "--out", &out];
            let lines = bates(&parse(&[&files, given, &counted, &set, &to].concat()));
            let lines = lines.expect("they are numbered");

            let mut numbering = BatesNumbering::new(counter.clone(), day);
            if has {
                numbering.texts.footer.right = String::new();
                numbering.texts.footer.center = "No {bates}".to_string();
                numbering.texts.header.left = "{file}".to_string();
            }
            let mut said = Vec::new();
            for (name, source) in FURNISHED.iter().zip(&files) {
                let original = reopen(source, None);
                let count = original.page_count();
                numbering.texts.tokens.file = Some((*name).to_string());
                let mut editor = original.editor();
                let range = numbering.number(&mut editor, &style).expect("numbered");
                said.push(match count {
                    1 => format!("  {source}: {} on 1 page", range.first),
                    _ => format!(
                        "  {source}: {} to {} on {count} pages",
                        range.first, range.last
                    ),
                });
                let made = format!("{out}/{name}");
                let bytes = std::fs::read(&made).expect("it is written");
                assert!(bytes == facade(&mut editor), "{name}");
                held("a numbered file", (source, None), &made, None);
                assert_ne!(pictures(&reopen(&made, None)), pictures(&original));
            }
            let next = numbering.counter;
            said.push(format!(
                "  the next number is ACME {:04}-C, --from {}",
                next.start, next.start
            ));
            let of = |line: &&String| line.contains("ACME ");
            assert_eq!(
                lines.iter().filter(of).collect::<Vec<_>>(),
                said.iter().collect::<Vec<_>>()
            );

            let numbered = FURNISHED.map(|name| format!("{out}/{name}"));
            let numbered: Vec<&str> = numbered.iter().map(String::as_str).collect();
            let back = format!("{dir}/restored-{has}");
            bates(&parse(
                &[&numbered[..], &["--remove", "--out", &back]].concat(),
            ))
            .expect("they are taken off");
            for (name, source) in FURNISHED.iter().zip(&files) {
                let restored = format!("{back}/{name}");
                held(
                    "a restored file",
                    (&format!("{out}/{name}"), None),
                    &restored,
                    None,
                );
                let restored = reopen(&restored, None);
                assert_eq!(pictures(&restored), pictures(&reopen(source, None)));
                assert!(BatesNumbering::recorded(&restored.editor()).is_empty());
            }
        }
    }

    /// `bates` writes no file where one is not to be numbered, and says how far
    /// it came where one cannot be written.
    #[test]
    fn bates_refuses_a_set_it_cannot_number() {
        let dir = scratch("bates-refused");
        let font = write(&dir, "face.ttf", &face());
        let one = write(&dir, "one.pdf", &pages_saying(&["One"]));
        let two = write(&dir, "two.pdf", &pages_saying(&["One", "Two"]));
        let none = write(&dir, "none.pdf", b"no document");
        std::fs::create_dir_all(format!("{dir}/other")).expect("a directory");
        let same = write(&format!("{dir}/other"), "ONE.pdf", &pages_saying(&["One"]));
        let out = format!("{dir}/out");
        let set = ["--font", &font, "--size", "8"];
        for (files, given, why) in [
            (&[&one, &two][..], &[][..], "bates needs --font FILE"),
            (&[&one, &none], &set, &format!("{none}: ")),
            (
                &[&two, &one],
                &[&set[..], &["--pages", "2"]].concat(),
                &format!("{one} has 1 page, so there is no page 2"),
            ),
            (
                &[&one, &two, &same],
                &set,
                &format!(
                    "{same}: another of the files is named ONE.pdf, and both would be written to \
                     {out}/ONE.pdf"
                ),
            ),
            (
                &[&one],
                &[&set[..], &["--footer-left", "{page}"]].concat(),
                &format!("{one}: none of the texts has a `{{bates}}`"),
            ),
            (
                &[&one],
                &[&set[..], &["--update"]].concat(),
                "bates takes no --update",
            ),
            (
                &[&one],
                &["--remove", "--from", "9"],
                "bates takes no --from",
            ),
            (
                &[&two, &one],
                &["--remove"],
                &format!("{two} has no Bates number"),
            ),
        ] {
            let files: Vec<&str> = files.iter().map(|file| file.as_str()).collect();
            let args = [&files[..], given, &["--out", &out]].concat();
            let refused = bates(&parse(&args)).err().unwrap_or_default();
            assert!(refused.starts_with(why), "{args:?}: {refused}");
            assert!(!Path::new(&out).exists(), "{args:?}: nothing was written");
        }
        let args = [&[one.as_str()], &set[..], &["--out", &dir]].concat();
        assert_eq!(
            bates(&parse(&args)).err(),
            Some(format!(
                "{one} is in {dir} itself, and would be written over"
            ))
        );

        // A directory stands where the last of three is to be written.
        std::fs::create_dir_all(format!("{out}/other.pdf")).expect("a directory");
        let other = write(&dir, "other.pdf", &pages_saying(&["One"]));
        let args = [
            &[&two, &one, &other].map(String::as_str),
            &set[..],
            &["--out", &out],
        ];
        let failed = bates(&parse(&args.concat())).err().unwrap_or_default();
        assert!(
            failed.starts_with(&format!("writing {out}/other.pdf")),
            "{failed}"
        );
        let came = format!(
            "; the 2 files before it are written to {out}, and the numbers go on with --from 4"
        );
        assert!(failed.ends_with(&came), "{failed}");
        assert_eq!(reopen(&format!("{out}/two.pdf"), None).page_count(), 2);
        for (flag, value, what) in [
            ("--digits", "300", "a number of digits"),
            ("--from", "-1", "a Bates number"),
        ] {
            let args = strings(&[one.as_str(), flag, value]);
            let why = format!("`{flag} {value}` is not {what}");
            assert_eq!(Options::parse(&args).err(), Some(why));
        }
    }

    /// **`watermark` is the facade's own**: what it writes over each committed
    /// file is what the same settings give through the facade, to the byte,
    /// with a text and with a page of another file; `--update` changes what is
    /// given and keeps what the watermark shows; and `--remove` leaves every
    /// page as it looked.
    #[test]
    fn watermark_does_what_the_facade_does() {
        let dir = scratch("watermark");
        let font = write(&dir, "face.ttf", &face());
        let style = TextStyle::new(&TextFont::new(face()).expect("a face"), 40.0);
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 100.0, |_| {});
        builder.add_page(200.0, 100.0, |page| {
            page.fill_rect(10.0, 60.0, 120.0, 30.0, 0.5);
        });
        let paper = builder.finish();
        authored("a letterhead on a second page", &paper);
        let paper = write(&dir, "paper.pdf", &paper);
        let artwork = Artwork::page(&reopen(&paper, None), 1).expect("its second page");
        let day = |day: u8| Date {
            year: 2026,
            month: 3,
            day,
            ..Date::default()
        };
        let text = WatermarkSource::Text {
            text: "DRAFT\nof the day",
            style: &style,
            color: Some([0.8, 0.2, 0.0]),
        };
        let mut slanted = Watermark::new(day(9));
        slanted.pages.parity = Parity::Odd;
        slanted.scale = Scale::Within(0.8);
        slanted.rotation = 45.0;
        slanted.at = [0.5, 0.4];
        slanted.offset = [3.0, -4.0];
        slanted.opacity = 0.25;
        slanted.occasion = Occasion::Viewed;
        slanted.carrier = Carrier::Content {
            placement: StampPlacement::Over,
            layer: Some("Draft".to_string()),
        };
        let spoken = [
            "--text",
            "DRAFT\nof the day",
            "--font",
            &font,
            "--size",
            "40",
            "--color",
            "cc3300",
            "--odd",
            "--fit",
            "0.8",
            "--rotate",
            "45",
            "--at",
            "0.5,0.4",
            "--offset",
            "3,-4",
            "--opacity",
            "0.25",
            "--when",
            "view",
            "--layer",
            "Draft",
        ];
        let headed = ["--stamp", &paper, "--stamp-page", "2", "--cover", "--under"];
        let background = Watermark::background(day(9));
        let ways: [(&str, &[&str], &Watermark, WatermarkSource<'_>); 2] = [
            ("text", &spoken, &slanted, text),
            (
                "page",
                &headed,
                &background,
                WatermarkSource::Artwork(&artwork),
            ),
        ];
        for (name, (what, flags, settings, source)) in FURNISHED
            .iter()
            .flat_map(|name| ways.iter().map(move |way| (*name, *way)))
        {
            let from = fixture(name);
            let original = reopen(&from, None);
            let out = format!("{dir}/{what}-{name}");
            let to = ["--date", "2026-03-09", "--out", &out];
            let lines = watermark(&parse(&[&[from.as_str()], flags, &to].concat()));
            let lines = lines.expect("it is put on");
            let mut editor = original.editor();
            let laid = settings.add(&mut editor, source).expect("it is put on");
            let on = pages(laid.pages.len());
            assert_eq!(lines[0], format!("  {from}: put on {on}"));
            let bytes = std::fs::read(&out).expect("it is written");
            assert!(bytes == facade(&mut editor), "{what} on {name}");
            held("the marked file", (&from, None), &out, None);
            let marked = reopen(&out, None);
            assert!(
                pictures(&marked) != pictures(&original),
                "{what} on {name}: nothing is seen of it"
            );

            // What is not given stays, and what it shows among it.
            let updated = format!("{dir}/updated-{what}-{name}");
            let given = ["--annotation", "--when", "always", "--scale", "0.5"];
            let to = ["--update", "--date", "2026-03-10", "--out", &updated];
            let lines = watermark(&parse(&[&[out.as_str()], &given[..], &to].concat()));
            let lines = lines.expect("it is changed");
            assert_eq!(lines[0], format!("  {out}: changed on {on}"));
            let mut changed = settings.clone();
            changed.carrier = Carrier::Annotation;
            changed.occasion = Occasion::Always;
            changed.scale = Scale::Times(0.5);
            changed.date = day(10);
            let mut editor = marked.editor();
            let recorded = Watermark::recorded(&editor).pop().expect("one");
            recorded
                .replace(&mut editor, &changed, None)
                .expect("it is changed");
            let bytes = std::fs::read(&updated).expect("it is written");
            assert!(bytes == facade(&mut editor), "{what} on {name}, changed");
            held("the updated file", (&out, None), &updated, None);

            let restored = format!("{dir}/restored-{what}-{name}");
            let lines = watermark(&parse(&[&updated, "--remove", "--out", &restored]));
            let lines = lines.expect("it is taken off");
            assert_eq!(lines[0], format!("  {updated}: taken off {on}"));
            held("the restored file", (&updated, None), &restored, None);
            let restored = reopen(&restored, None);
            assert!(
                pictures(&restored) == pictures(&original),
                "{what} on {name}: something of it is left"
            );
            assert!(Watermark::recorded(&restored.editor()).is_empty());
        }
    }

    /// A text that is there is set anew in what is given, with the rest of it as
    /// it was, or gives way to a page.
    #[test]
    fn a_watermark_is_updated_in_what_it_shows() {
        let dir = scratch("watermark-updated");
        let font = write(&dir, "face.ttf", &face());
        let from = fixture("simple-text.pdf");
        let once = format!("{dir}/once.pdf");
        let to = ["--out", &once, "--date", "2026-03-09"];
        let set = ["--font", &font, "--size", "30", "--color", "ff0000"];
        watermark(&parse(
            &[&[from.as_str(), "--text", "First"], &set[..], &to].concat(),
        ))
        .expect("it is put on");
        held("a file with a text over it", (&from, None), &once, None);
        let shown = |given: &[&str]| {
            let out = format!("{dir}/again.pdf");
            let args = [&[once.as_str(), "--update", "--out", &out], given].concat();
            watermark(&parse(&args)).expect("it is changed");
            held("a file with another over it", (&once, None), &out, None);
            let recorded = Watermark::recorded(&reopen(&out, None).editor());
            let [recorded] = &recorded[..] else {
                panic!("one watermark, and not {}", recorded.len());
            };
            recorded.shows.clone()
        };
        let said = |text: &str, size: f64, color: [f64; 3]| {
            let mut style = TextStyle::new(&TextFont::new(face()).expect("a face"), size);
            style.leading = None;
            let mut editor = reopen(&from, None).editor();
            let source = WatermarkSource::Text {
                text,
                style: &style,
                color: Some(color),
            };
            let mark = Watermark::new(Date::default());
            mark.add(&mut editor, source).expect("it is put on");
            Watermark::recorded(&editor).remove(0).shows
        };
        let red = [1.0, 0.0, 0.0];
        assert_eq!(shown(&["--opacity", "0.5"]), said("First", 30.0, red));
        let anew = ["--text", "Second", "--font", &font];
        assert_eq!(shown(&anew), said("Second", 30.0, red));
        let anew = ["--font", &font, "--size", "12", "--color", "0000ff"];
        assert_eq!(shown(&anew), said("First", 12.0, [0.0, 0.0, 1.0]));
        assert_eq!(
            format!("{:?}", shown(&["--stamp", &from])),
            "Artwork",
            "the text gives way"
        );
    }

    /// What `watermark` is not given, or cannot do, it says, and writes
    /// nothing.
    #[test]
    fn watermark_refuses_what_it_cannot_draw() {
        let dir = scratch("watermark-refused");
        let font = write(&dir, "face.ttf", &face());
        let one = write(&dir, "one.pdf", &pages_saying(&["One"]));
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/out.pdf");
        let said = ["--text", "x", "--font", &font, "--size", "9"];
        for (args, why) in [
            (&[][..], "watermark needs something to show"),
            (&["--rotate", "45"], "watermark needs something to show"),
            (
                &["--text", "x", "--size", "9"],
                "watermark needs --font FILE",
            ),
            (
                &["--text", "x", "--font", &font],
                "watermark needs --size N",
            ),
            (
                &["--size", "9"],
                "--font, --size and --color are for a text",
            ),
            (
                &[&said[..], &["--stamp", &one]].concat(),
                "--text, with --font, --size and --color, is one thing to show and --stamp another",
            ),
            (
                &["--stamp-page", "1"],
                "--stamp-page is a page of --stamp FILE",
            ),
            (
                &["--stamp", &one, "--stamp-page", "2"],
                &format!("{one} has 1 page, so there is no page 2"),
            ),
            (
                &["--stamp", &one, "--under", "--annotation"],
                "choose one of --over, --under and --annotation",
            ),
            (
                &["--stamp", &one, "--annotation", "--layer", "Draft"],
                "an annotation is in no layer",
            ),
            (
                &[&said[..], &["--text", " "]].concat(),
                &format!("{source}: there is nothing to draw as a watermark"),
            ),
            (
                &[&said[..], &["--header-left", "x"]].concat(),
                "watermark takes no --header-left",
            ),
            (&["--remove", "--text", "x"], "watermark takes no --text"),
            (&["--remove"], &format!("{source} has no watermark that")),
            (
                &["--update", "--opacity", "0.5"],
                &format!("{source} has no watermark that"),
            ),
        ] {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            let refused = watermark(&parse(&args)).err().unwrap_or_default();
            assert!(refused.starts_with(why), "{args:?}: {refused}");
            assert!(!Path::new(&out).exists(), "{args:?}: nothing was written");
        }
        for (args, why) in [
            (
                &["--opacity", "2"][..],
                "`--opacity 2` is not a part from 0 to 1",
            ),
            (
                &["--at", "0.5"],
                "`--at 0.5` is not two parts `X,Y` of the page, from 0 to 1",
            ),
            (
                &["--at", "0.5,1.5"],
                "`--at 0.5,1.5` is not two parts `X,Y` of the page, from 0 to 1",
            ),
            (
                &["--offset", "x,1"],
                "`--offset x,1` is not a way `X,Y` in points",
            ),
            (
                &["--rotate", "left"],
                "`--rotate left` is not a turn in degrees",
            ),
            (
                &["--scale", "0"],
                "`--scale 0` is not a number above nothing",
            ),
            (
                &["--when", "never"],
                "`--when never` is not `always`, `view` or `print`",
            ),
            (
                &["--scale", "2", "--cover"],
                "choose one of --scale, --fit and --cover",
            ),
        ] {
            let args = strings(&[&[source.as_str()], args].concat());
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }

    /// `--font bundled` is the sans serif face a build with `bundled-fonts`
    /// carries, and a build that carries none says so and writes nothing.
    #[test]
    fn header_footer_sets_its_text_in_the_face_a_build_carries() {
        let dir = scratch("header-footer-bundled");
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/out.pdf");
        let args = [
            source.as_str(),
            "--footer-left",
            "Page {page}",
            "--font",
            "bundled",
            "--size",
            "9",
            "--out",
            &out,
        ];
        let ran = header_footer(&parse(&args));
        if cfg!(feature = "bundled-fonts") {
            ran.expect("it is headed");
            held("the headed file", (&source, None), &out, None);
            let fonts = reopen(&out, None).fonts();
            assert!(
                fonts
                    .iter()
                    .any(|font| font.is_embedded() && font.name == "LiberationSans"),
                "{fonts:?}"
            );
        } else {
            let refused = ran.err().unwrap_or_default();
            assert!(
                refused.starts_with("--font bundled: this build carries no faces"),
                "{refused}"
            );
            assert!(!Path::new(&out).exists());
        }
    }

    /// What `header-footer` is not given, or cannot do, it says, and writes
    /// nothing.
    #[test]
    fn header_footer_refuses_what_it_cannot_set() {
        let dir = scratch("header-footer-refused");
        let font = write(&dir, "face.ttf", &face());
        let none = write(&dir, "none.ttf", b"no face");
        let source = fixture("simple-text.pdf");
        let out = format!("{dir}/out.pdf");
        let named = ["--footer-left", "x", "--font", &font, "--size", "9"];
        for (args, why) in [
            (
                &["--font", &font, "--size", "9"][..],
                "header-footer needs a text",
            ),
            (
                &["--footer-left", "x", "--size", "9"],
                "header-footer needs --font FILE",
            ),
            (
                &["--footer-left", "x", "--font", &font],
                "header-footer needs --size N",
            ),
            (
                &["--footer-left", "x", "--font", &none, "--size", "9"],
                &format!("--font {none}: "),
            ),
            (
                &[&named[..], &["--header-left", "{pgae}"]].concat(),
                &format!("{source}: in \"{{pgae}}\": no token is named `pgae`"),
            ),
            (
                &[&named[..], &["--pages", "1,3"]].concat(),
                "the pages are numbered as one run",
            ),
            (
                &[&named[..], &["--pages", "not 2"]].concat(),
                "the pages are numbered as one run",
            ),
            (
                &[&named[..], &["--pages", "odd 1-3", "--even"]].concat(),
                "--pages names the pages on the other side",
            ),
            (
                &[&named[..], &["--pages", "2-4"]].concat(),
                &format!("{source} has 3 pages, so there is no page 4"),
            ),
            (
                &[&named[..], &["--under"]].concat(),
                "header-footer takes no --under",
            ),
            (
                &["--remove", "--size", "9"],
                "header-footer takes no --size",
            ),
            (&["--remove"], &format!("{source} has no header or footer")),
            (
                &["--update", "--header-left", "x"],
                &format!("{source} has no header or footer"),
            ),
        ] {
            let args = [&[source.as_str(), "--out", &out], args].concat();
            let refused = header_footer(&parse(&args)).err().unwrap_or_default();
            assert!(refused.starts_with(why), "{args:?}: {refused}");
            assert!(!Path::new(&out).exists(), "{args:?}: nothing was written");
        }
        for (args, why) in [
            (&["--size", "0"][..], "`--size 0` is not a size in points"),
            (
                &["--color", "red"],
                "`--color red` is not a colour `RRGGBB`",
            ),
            (
                &["--margins", "1,2"],
                "`--margins 1,2` is not a margin, or four `LEFT,BOTTOM,RIGHT,TOP`, in points",
            ),
            (&["--start", "-1"], "`--start -1` is not a page number"),
            (&["--odd", "--even"], "choose one of --odd and --even"),
            (
                &["--update", "--remove"],
                "choose one of --update and --remove",
            ),
            (
                &["--header-middle", "x"],
                "unknown option `--header-middle`",
            ),
            (&["--font"], "`--font` needs a value"),
        ] {
            let args = strings(&[&[source.as_str()], args].concat());
            assert_eq!(Options::parse(&args).err().as_deref(), Some(why));
        }
    }
}

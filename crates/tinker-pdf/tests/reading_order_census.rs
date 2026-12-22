//! The reading-order census over the fetched corpora
//! (`docs/design/reading-order.md`, milestone 2 and on).
//!
//! The design's adjudicator: every tagged file the corpora carry, its
//! structure tree hidden, the inference run over the same `TextPage`, and the
//! two orders compared. The tree is a statement somebody other than this
//! project wrote about how the page reads (14.8), which is the only
//! third-party statement about reading order that exists at this scale.
//!
//! ```text
//! cargo xtask corpus-fetch
//! TINKER_CORPUS=$PWD/corpus/files TINKER_CORPUS_REQUIRED=1 \
//!   cargo test --release -p tinker-pdf --test reading_order_census -- --ignored --nocapture
//! ```
//!
//! `TINKER_CORPUS` names the directory holding one subdirectory per corpus;
//! the default is `corpus/files` beside the workspace. With
//! `TINKER_CORPUS_REQUIRED` set a missing corpus fails rather than skips.
//! **`RAN`/`SKIPPED` is printed on the first line**, because a census whose
//! corpus is missing is otherwise a passing test that measured nothing.
//!
//! # The population
//!
//! The files the corpus runner reads, opened as its child opens them. Each
//! corpus `corpus/corpora.lock` pins is read from its files directory, the
//! lock's `subdir` included, so a forge archive's documents outside its
//! fixtures are not in it; an encrypted file is opened with the password
//! `corpus/passwords.tsv` states for it, or the empty one, and one whose
//! password is refused is not read. The files with a structure tree are then
//! held, corpus by corpus, to `corpus/ratchet.json`'s `tagged.files`, so that
//! a walk that read other files, or opened fewer, fails rather than scoring
//! another population than the floors stand for.
//!
//! # What is printed, and what is held
//!
//! Per corpus: files, tagged files, pages scored, and the **pair agreement**
//! of the content stream's order and of the inference's with the tree, both
//! as integers (`agreeing` of `pairs`) so a floor can be compared by
//! cross-multiplication the way `corpus/ratchet.json`'s bars are; the number
//! of tagged files whose stream already agrees exactly (which carry no
//! information about columns); the **column crossings** walking the tree over
//! the files that remain; and the characters the inference moved, which over
//! veraPDF's fixtures the design expects to be zero.
//!
//! And two precisions, each with its recall printed beside it and never held,
//! over every scored page of the files whose producer says anything of the
//! role, so that a call on a page that says nothing counts against precision
//! rather than being left out:
//!
//! - **running heads, feet and page numbers**: of the blocks called one, how
//!   many the tree leaves out of what it claims
//!   ([`reading_order_support::Furniture`]). What an `/Artifact` scope marks is
//!   read where its stream drew it and never called furniture (MS-16), so a
//!   call is always over text no scope marks, and it is wrong where the tree
//!   claims the text;
//! - **footnotes**: of the blocks called one, how many the producer's `/Note`
//!   elements claim.
//!
//! What is asserted whatever the corpus holds ([`held`]): the population above;
//! the inference agreeing with the tree at least as often as the stream does,
//! on every corpus; **not one character moved on veraPDF's tagged conformance
//! fixtures**, the set where nothing may move; every floor of
//! [`INFERRED_FLOORS`], [`FURNITURE_FLOORS`] and [`NOTE_FLOORS`] met, and no
//! floor on a corpus outside the ratchet population — pdfjs and SafeDocs, the
//! split by name the design requires; and every inferred order a permutation of
//! the page it was inferred over.
//!
//! # Ruling 13
//!
//! The corpora supply bytes; every number here is this engine reading them.
//! The answer key is what each file's producer wrote into it, not another
//! program's verdict about it.

mod reading_order_support;
mod text_support;
mod written_support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reading_order_support::{note_keys, role_score, Agreement, Moved, RoleScore, Scored};
use text_support::Json;
use tinker_pdf::{Document, Encryption, InferenceOptions, Role, Tag, WriteOptions};
use tinker_pdf_cos::build::{DocumentBuilder, PageBuilder};

/// Printed once when the census read the corpora. CI greps it.
const RAN: &str = "reading-order-census: RAN";

/// Printed once when it could not.
const SKIPPED: &str = "reading-order-census: SKIPPED";

/// Pages read per file. The design's K: a bound, so a document claiming a
/// hundred thousand pages is a measurement and not a timeout.
const PAGES_PER_FILE: u32 = 16;

/// The corpora whose tagged files are the population the scores stand for.
const RATCHET_POPULATION: &[&str] = &["pdfjs", "safedocs"];

/// The corpus whose tagged files are conformance fixtures, the set where
/// the inference must not move anything and never part of an average.
///
/// Not one paragraph a file: nearly every one is a single page, a few have
/// two, and the suite's own manual, which carries columns, running feet and
/// artifact text inside its body, is long enough to be scored to the
/// sixteen-page cap. Every character is held still, whether the tree claims it
/// or not, and the census names each page it moves one on.
const NOTHING_MAY_MOVE: &str = "verapdf";

/// The roles a running head, a running foot and a page number are read under.
const FURNITURE: [Role; 3] = [Role::RunningHead, Role::RunningFoot, Role::PageNumber];

/// Floors on the inference's pair agreement, as `(corpus, agreeing, pairs)`
/// — a fraction compared by cross-multiplication. Empty until a local run's
/// printed figures are pinned here.
const INFERRED_FLOORS: &[(&str, u64, u64)] = &[];

/// Floors on running-head precision, as `(corpus, correct, called)`: of the
/// blocks called a running head, a running foot or a page number, those the
/// tree leaves out. Empty until a local run's printed figures are pinned here.
const FURNITURE_FLOORS: &[(&str, usize, usize)] = &[];

/// Floors on footnote precision, as `(corpus, correct, called)`: of the blocks
/// called a footnote, those the producer's `/Note` elements claim. Empty until
/// a local run's printed figures are pinned here.
const NOTE_FLOORS: &[(&str, usize, usize)] = &[];

fn required() -> bool {
    std::env::var_os("TINKER_CORPUS_REQUIRED").is_some_and(|value| value != "0")
}

fn corpus_root() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("TINKER_CORPUS") {
        let path = PathBuf::from(path);
        return path.is_dir().then_some(path);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/files");
    root.canonicalize().ok().filter(|path| path.is_dir())
}

/// A file of `corpus/`, the committed directory the corpora are pinned from:
/// the lock, the password sidecar and the ratchet.
fn committed(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The corpora a lock pins, in its order, each with the directory inside its
/// archive its files are in: its `subdir`, empty where the whole archive is
/// the corpus.
fn pinned(lock: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for raw in lock.lines() {
        let line = raw.split('#').next().unwrap_or(raw).trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name.trim().to_string(), String::new()));
        } else if let Some((key, value)) = line.split_once('=') {
            if let (Some((_, subdir)), "subdir") = (out.last_mut(), key.trim()) {
                *subdir = value.trim().to_string();
            }
        }
    }
    out
}

/// The password a sidecar states for each file, by its corpus and its path
/// there: `corpus`, `path`, `password` and `source`, separated by tabs, the
/// fields kept whole because a password may begin or end with a space.
fn passwords(sidecar: &str) -> BTreeMap<(String, String), String> {
    let mut out = BTreeMap::new();
    for (index, line) in sidecar.lines().enumerate() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [corpus, path, password, _source] = fields.as_slice() else {
            panic!(
                "line {}: {} fields where a row has four",
                index + 1,
                fields.len()
            );
        };
        let row = ((*corpus).to_string(), (*path).to_string());
        assert!(
            out.insert(row, (*password).to_string()).is_none(),
            "line {}: {corpus}/{path} has two passwords",
            index + 1
        );
    }
    out
}

/// How many tagged files a ratchet counts in each corpus: its `tagged.files`,
/// the files the runner found a structure tree in. `Err` names what is not
/// such a bar.
fn ratchet_population(ratchet: &str) -> Result<Vec<(String, usize)>, String> {
    text_support::parse(ratchet)?
        .get("corpora")
        .and_then(Json::arr)
        .ok_or("no list of corpora")?
        .iter()
        .map(|corpus| {
            let name = corpus
                .get("name")
                .and_then(Json::str)
                .ok_or("a corpus with no name")?;
            let files = match corpus.get("tagged").and_then(|tagged| tagged.get("files")) {
                Some(Json::Number(count)) => count.parse().ok(),
                _ => None,
            };
            Ok((
                name.to_string(),
                files.ok_or_else(|| format!("{name}: no whole-number `tagged.files`"))?,
            ))
        })
        .collect()
}

/// One file of a corpus.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CorpusFile {
    /// The corpus, as the lock names it.
    corpus: String,
    /// The file's path in the corpus's files directory, with `/` separators:
    /// how the runner's report and the password sidecar name it.
    path: String,
    /// The file on disk.
    on_disk: PathBuf,
}

/// Every `.pdf` of the corpora `lock` pins, under `root`: the files the corpus
/// runner reads, a corpus's in path order.
fn corpus(root: &Path, lock: &str) -> Vec<CorpusFile> {
    let mut out = Vec::new();
    for (name, subdir) in pinned(lock) {
        let files = root.join(&name).join(subdir);
        let mut found = Vec::new();
        let mut stack = vec![files.clone()];
        while let Some(current) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let on_disk = entry.path();
                if on_disk.is_dir() {
                    stack.push(on_disk);
                } else if on_disk
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                {
                    let path = on_disk
                        .strip_prefix(&files)
                        .unwrap_or(&on_disk)
                        .to_string_lossy()
                        .replace('\\', "/");
                    found.push(CorpusFile {
                        corpus: name.clone(),
                        path,
                        on_disk,
                    });
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        out.extend(found);
    }
    out
}

/// The document `bytes` hold, opened as the corpus runner's child opens it: an
/// encrypted one with `password`, or with the empty one where none is stated,
/// and not at all where that password is refused, since a file whose text is
/// still enciphered is no file the runner counted.
fn open(bytes: Vec<u8>, password: Option<&str>) -> Option<Document> {
    let document = Document::open(bytes).ok()?;
    if document.is_encrypted() {
        document.authenticate(password.unwrap_or("")).ok()?;
    }
    Some(document)
}

/// What one corpus contributed.
#[derive(Default)]
struct Totals {
    files: usize,
    tagged: usize,
    multi_page: usize,
    pages: usize,
    stream: Agreement,
    inferred: Agreement,
    /// Tagged files whose stream agrees with the tree on every scored page.
    stream_exact: usize,
    /// Characters the inference put somewhere other than their stream
    /// position.
    moved: usize,
    /// The characters read out of stream order, by the block each was read
    /// in and by whose text each is: what names `moved`, printed and never
    /// held.
    what_moved: Moved,
    /// One line per page with a moved character, kept for the corpus where
    /// nothing may move.
    moved_pages: Vec<String>,
    /// Column crossings walking the tree, over the files whose stream does
    /// *not* already agree exactly — the design's column score, computed
    /// where it carries information.
    crossings: usize,
    /// The files those crossings were counted over.
    informative: usize,
    /// Running heads, feet and page numbers against what the tree leaves out
    /// of the margin bands, over every scored page of the files that leave
    /// any of it out.
    furniture: CorpusRole,
    /// Footnotes against the producer's `/Note` elements, over every scored
    /// page of the files whose tree has any.
    notes: CorpusRole,
}

/// One role's score over a corpus: over **every scored page of the files**
/// whose producer says anything of the role. The design scopes precision by
/// file, so a block called one on a page of such a file that says nothing is a
/// call that was wrong, not a page left out.
#[derive(Default)]
struct CorpusRole {
    score: RoleScore,
    /// The files that said anything of it.
    files: usize,
    /// The pages scored in them.
    pages: usize,
}

/// One role's score over one file: summed over every scored page, and
/// counted only if its producer says anything of the role on some page.
#[derive(Default)]
struct FileRole {
    score: RoleScore,
    pages: usize,
    told: bool,
}

impl FileRole {
    /// Adds a page's score, and whether its producer says anything of the role
    /// there.
    fn page(&mut self, score: RoleScore, told: bool) {
        self.told |= told;
        self.score = self.score.plus(score);
        self.pages += 1;
    }

    /// Into the corpus's `total`, when the file says anything of the role.
    fn into_corpus(self, total: &mut CorpusRole) {
        if self.told {
            total.score = total.score.plus(self.score);
            total.files += 1;
            total.pages += self.pages;
        }
    }
}

/// Scores one tagged file, `file`, into `totals`, keeping a line for each
/// page with a moved character when `list_pages`.
fn score(doc: &Document, file: &str, list_pages: bool, totals: &mut Totals) {
    let pages = doc.page_count().min(PAGES_PER_FILE);
    let mut file_stream = Agreement::default();
    let mut file_crossings = 0usize;
    let mut file_furniture = FileRole::default();
    let mut file_notes = FileRole::default();
    for index in 0..pages {
        let Some(scored) = Scored::read(doc, index) else {
            continue;
        };
        let n = scored.inferred.permutation.len();
        let mut seen = vec![false; n];
        for at in &scored.inferred.permutation {
            assert!(
                *at < n && !seen[*at],
                "page {index}: the inferred order is not a permutation"
            );
            seen[*at] = true;
        }
        let stream = scored.stream_agreement();
        totals.pages += 1;
        totals.stream = totals.stream.plus(stream);
        totals.inferred = totals.inferred.plus(scored.inferred_agreement());
        let moved = scored.inferred.moved();
        totals.moved += moved;
        let what = scored.what_moved();
        if list_pages && moved > 0 {
            totals.moved_pages.push(format!(
                "{file} page {}: {n} characters, {moved} moved; out of stream order {}: {}; \
                 {} columns; warnings {:?}",
                index + 1,
                what.total(),
                what.describe(),
                scored.inferred.columns,
                scored.inferred.warnings,
            ));
        }
        totals.what_moved = totals.what_moved.plus(&what);
        file_crossings += scored.crossings();
        let furniture = scored.furniture();
        file_furniture.page(
            role_score(&scored.inferred, &FURNITURE, &furniture.unclaimed),
            furniture.told(),
        );
        let notes = note_keys(doc, index);
        file_notes.page(
            role_score(&scored.inferred, &[Role::Footnote], &notes),
            !notes.is_empty(),
        );
        file_stream = file_stream.plus(stream);
    }
    file_furniture.into_corpus(&mut totals.furniture);
    file_notes.into_corpus(&mut totals.notes);
    if file_stream.at_least(1, 1) {
        totals.stream_exact += 1;
    } else {
        totals.informative += 1;
        totals.crossings += file_crossings;
    }
}

#[test]
#[ignore = "reads the fetched corpora; set TINKER_CORPUS=corpus/files"]
fn the_inference_is_scored_against_every_tagged_files_own_order() {
    let Some(root) = corpus_root() else {
        println!("{SKIPPED} (no corpus; set TINKER_CORPUS)");
        assert!(
            !required(),
            "TINKER_CORPUS_REQUIRED is set and there is no corpus at TINKER_CORPUS: \
             this census would have passed over nothing"
        );
        return;
    };
    let files = corpus(&root, &committed("corpora.lock"));
    if files.is_empty() {
        println!(
            "{SKIPPED} ({} holds no PDFs of the pinned corpora)",
            root.display()
        );
        assert!(
            !required(),
            "TINKER_CORPUS_REQUIRED is set and the corpus is empty"
        );
        return;
    }
    println!("{RAN} ({} files under {})", files.len(), root.display());

    let passwords = passwords(&committed("passwords.tsv"));
    let mut per_corpus: BTreeMap<String, Totals> = BTreeMap::new();
    for file in &files {
        let totals = per_corpus.entry(file.corpus.clone()).or_default();
        totals.files += 1;
        let password = passwords.get(&(file.corpus.clone(), file.path.clone()));
        let Some(doc) = std::fs::read(&file.on_disk)
            .ok()
            .and_then(|bytes| open(bytes, password.map(String::as_str)))
        else {
            continue;
        };
        if doc.structure().is_none() {
            continue;
        }
        totals.tagged += 1;
        if doc.page_count() > 1 {
            totals.multi_page += 1;
        }
        score(
            &doc,
            &format!("{}/{}", file.corpus, file.path),
            file.corpus == NOTHING_MAY_MOVE,
            totals,
        );
    }

    println!();
    println!(
        "{:<14} {:>6} {:>6} {:>6} {:>6} {:>22} {:>22} {:>6} {:>8}",
        "corpus",
        "files",
        "tagged",
        "multi",
        "pages",
        "stream agree/pairs",
        "inferred agree/pairs",
        "exact",
        "moved"
    );
    for (name, t) in &per_corpus {
        let role = if RATCHET_POPULATION.contains(&name.as_str()) {
            "  (ratchet population)"
        } else if name == NOTHING_MAY_MOVE {
            "  (where nothing may move)"
        } else {
            ""
        };
        println!(
            "{name:<14} {:>6} {:>6} {:>6} {:>6} {:>22} {:>22} {:>6} {:>8}{role}",
            t.files,
            t.tagged,
            t.multi_page,
            t.pages,
            format!("{}/{}", t.stream.agreeing, t.stream.pairs),
            format!("{}/{}", t.inferred.agreeing, t.inferred.pairs),
            t.stream_exact,
            t.moved,
        );
        println!(
            "{:<14} stream {:.6}  inferred {:.6}  crossings {} over {} files the stream does not already read",
            "",
            t.stream.score(),
            t.inferred.score(),
            t.crossings,
            t.informative
        );
        println!(
            "{:<14} running heads, feet and page numbers: {} of {} blocks called stood outside the tree; \
             {} of {} such unmarked characters found, over {} pages of {} files",
            "",
            t.furniture.score.correct,
            t.furniture.score.called,
            t.furniture.score.found,
            t.furniture.score.truth,
            t.furniture.pages,
            t.furniture.files
        );
        println!(
            "{:<14} footnotes: {} of {} blocks called were /Note; {} of {} /Note characters found, over {} pages of {} files",
            "",
            t.notes.score.correct,
            t.notes.score.called,
            t.notes.score.found,
            t.notes.score.truth,
            t.notes.pages,
            t.notes.files
        );
        println!(
            "{:<14} out of stream order: {} of the {} moved, by block and by text: {}",
            "",
            t.what_moved.total(),
            t.moved,
            t.what_moved.describe()
        );
        for line in &t.moved_pages {
            println!("{:<14}   {line}", "");
        }
    }
    let mut population = Agreement::default();
    for name in RATCHET_POPULATION {
        if let Some(t) = per_corpus.get(*name) {
            population = population.plus(t.inferred);
        }
    }
    println!(
        "ratchet population ({}): inferred {}/{} = {:.6}; {} not in it",
        RATCHET_POPULATION.join(", "),
        population.agreeing,
        population.pairs,
        population.score(),
        NOTHING_MAY_MOVE
    );

    let tagged: usize = per_corpus.values().map(|t| t.tagged).sum();
    assert!(
        tagged > 0,
        "the corpora hold no tagged file this engine could read"
    );
    let broken = held(
        &per_corpus,
        &Bars {
            population: &ratchet_population(&committed("ratchet.json"))
                .expect("the committed ratchet"),
            inferred: INFERRED_FLOORS,
            furniture: FURNITURE_FLOORS,
            notes: NOTE_FLOORS,
        },
    );
    assert!(broken.is_empty(), "{broken:#?}");
}

/// What a run is held to.
struct Bars<'a> {
    /// The tagged files of each corpus ([`ratchet_population`]).
    population: &'a [(String, usize)],
    /// [`INFERRED_FLOORS`].
    inferred: &'a [(&'a str, u64, u64)],
    /// [`FURNITURE_FLOORS`].
    furniture: &'a [(&'a str, usize, usize)],
    /// [`NOTE_FLOORS`].
    notes: &'a [(&'a str, usize, usize)],
}

/// What the census holds whatever the corpus measures, as the invariants it
/// broke: the tagged files of each corpus the ratchet's; the inference's
/// agreement with the tree at or above the stream's on every corpus
/// (reading-order milestone 3); the population split by corpus name — floors
/// only on the ratchet population, never on the fixtures where nothing may
/// move — each floor met; and **not one character moved on veraPDF's tagged
/// fixtures** (milestone 3's exit).
fn held(per_corpus: &BTreeMap<String, Totals>, bars: &Bars<'_>) -> Vec<String> {
    let mut broken = Vec::new();
    if RATCHET_POPULATION.contains(&NOTHING_MAY_MOVE) {
        broken.push(format!("{NOTHING_MAY_MOVE} is in the ratchet population"));
    }
    for (corpus, files) in bars.population {
        let read = per_corpus.get(corpus).map_or(0, |t| t.tagged);
        if read != *files {
            broken.push(format!(
                "{corpus}: {read} tagged files read where the ratchet counts {files}"
            ));
        }
    }
    for (corpus, t) in per_corpus {
        if t.tagged > 0 && !bars.population.iter().any(|(name, _)| name == corpus) {
            broken.push(format!(
                "{corpus}: {} tagged files of a corpus the ratchet does not count",
                t.tagged
            ));
        }
        if !t.inferred.at_least(t.stream.agreeing, t.stream.pairs) {
            broken.push(format!(
                "{corpus}: the inference agrees with the tree on {}/{} pairs, fewer than the stream's {}/{}",
                t.inferred.agreeing, t.inferred.pairs, t.stream.agreeing, t.stream.pairs
            ));
        }
    }
    for (corpus, agreeing, pairs) in bars.inferred {
        if let Some(t) = floored(per_corpus, corpus, &mut broken) {
            if !t.inferred.at_least(*agreeing, *pairs) {
                broken.push(format!(
                    "{corpus}: the inference's agreement {}/{} fell below its floor {agreeing}/{pairs}",
                    t.inferred.agreeing, t.inferred.pairs
                ));
            }
        }
    }
    hold_precision(
        per_corpus,
        "running-head",
        bars.furniture,
        |t| &t.furniture,
        &mut broken,
    );
    hold_precision(
        per_corpus,
        "footnote",
        bars.notes,
        |t| &t.notes,
        &mut broken,
    );
    if let Some(t) = per_corpus.get(NOTHING_MAY_MOVE) {
        if t.moved != 0 {
            broken.push(format!(
                "{NOTHING_MAY_MOVE}: {} characters moved where nothing may move",
                t.moved
            ));
        }
    }
    broken
}

/// Holds one role's precision `floors`, `of` reading a corpus's score for it.
fn hold_precision(
    per_corpus: &BTreeMap<String, Totals>,
    role: &str,
    floors: &[(&str, usize, usize)],
    of: fn(&Totals) -> &CorpusRole,
    broken: &mut Vec<String>,
) {
    for (corpus, correct, called) in floors {
        let Some(t) = floored(per_corpus, corpus, broken) else {
            continue;
        };
        let score = of(t).score;
        if !score.precision_at_least(*correct, *called) {
            broken.push(format!(
                "{corpus}: {role} precision {}/{} fell below its floor {correct}/{called}",
                score.correct, score.called
            ));
        }
    }
}

/// What `corpus` measured, for a floor on it: a floor stands only on the
/// ratchet population and on a corpus that ran, and one that does not is
/// `broken`.
fn floored<'t>(
    per_corpus: &'t BTreeMap<String, Totals>,
    corpus: &str,
    broken: &mut Vec<String>,
) -> Option<&'t Totals> {
    if !RATCHET_POPULATION.contains(&corpus) {
        broken.push(format!(
            "{corpus}: a floor on a corpus outside the ratchet population"
        ));
    }
    let totals = per_corpus.get(corpus);
    if totals.is_none() {
        broken.push(format!("{corpus}: a floor on a corpus that did not run"));
    }
    totals
}

/// **The invariants are held, not printed.** Totals that meet every bar pass,
/// and each bar broken alone is one failure naming its corpus: a tagged count
/// that is not the ratchet's, in a corpus that ran, one that did not and one
/// the ratchet does not count; an inference that agrees with the tree less
/// often than the stream; an agreement, a running-head precision or a footnote
/// precision under its floor, no block called at all among them; a floor on a
/// corpus outside the ratchet population or on one that did not run; and a
/// character moved where nothing may move.
#[test]
fn the_census_holds_its_invariants() {
    let counted = |of: &[(&str, usize)]| of.iter().map(|(n, c)| ((*n).to_string(), *c)).collect();
    let population: Vec<(String, usize)> = counted(&[("pdfjs", 3), (NOTHING_MAY_MOVE, 5)]);
    let agreement = |agreeing: u64| Agreement {
        pairs: 10,
        agreeing,
    };
    let called = |correct: usize, called: usize| CorpusRole {
        score: RoleScore {
            called,
            correct,
            ..RoleScore::default()
        },
        ..CorpusRole::default()
    };
    // Every bar met, by a margin or exactly.
    let run = || {
        BTreeMap::from([
            (
                "pdfjs".to_string(),
                Totals {
                    tagged: 3,
                    stream: agreement(7),
                    inferred: agreement(8),
                    furniture: called(3, 4),
                    notes: called(1, 2),
                    ..Totals::default()
                },
            ),
            (
                NOTHING_MAY_MOVE.to_string(),
                Totals {
                    tagged: 5,
                    stream: agreement(10),
                    inferred: agreement(10),
                    ..Totals::default()
                },
            ),
        ])
    };
    let bars = || Bars {
        population: &population,
        inferred: &[("pdfjs", 8, 10)],
        furniture: &[("pdfjs", 3, 4)],
        notes: &[("pdfjs", 1, 2)],
    };
    assert_eq!(held(&run(), &bars()), Vec::<String>::new());
    assert_eq!(
        held(
            &run(),
            &Bars {
                inferred: &[("pdfjs", 0, 1)],
                furniture: &[],
                notes: &[],
                ..bars()
            }
        ),
        Vec::<String>::new()
    );

    // One change to the run breaks one bar.
    let with = |corpus: &str, change: fn(&mut Totals)| {
        let mut run = run();
        change(run.get_mut(corpus).expect("a corpus of the run"));
        held(&run, &bars())
    };
    let one = |broken: Vec<String>, corpus: &str, says: &str| {
        assert!(
            matches!(broken.as_slice(), [only] if only.starts_with(corpus) && only.contains(says)),
            "{corpus} {says}: {broken:?}"
        );
    };
    let counts = "tagged files read where the ratchet counts";
    one(with("pdfjs", |t| t.tagged = 2), "pdfjs", counts);
    one(with("pdfjs", |t| t.tagged = 4), "pdfjs", counts);
    let fewer = "fewer than the stream's";
    one(with("pdfjs", |t| t.stream.agreeing = 9), "pdfjs", fewer);
    one(
        with(NOTHING_MAY_MOVE, |t| t.inferred.agreeing = 9),
        NOTHING_MAY_MOVE,
        fewer,
    );
    one(
        with("pdfjs", |t| {
            t.stream.agreeing = 0;
            t.inferred.agreeing = 7;
        }),
        "pdfjs",
        "agreement 7/10 fell below its floor 8/10",
    );
    one(
        with("pdfjs", |t| t.furniture.score.correct = 2),
        "pdfjs",
        "running-head precision 2/4 fell below its floor 3/4",
    );
    one(
        with("pdfjs", |t| t.furniture.score = RoleScore::default()),
        "pdfjs",
        "running-head precision 0/0 fell below its floor 3/4",
    );
    one(
        with("pdfjs", |t| t.notes.score.called = 3),
        "pdfjs",
        "footnote precision 1/3 fell below its floor 1/2",
    );
    one(
        with(NOTHING_MAY_MOVE, |t| t.moved = 1),
        NOTHING_MAY_MOVE,
        "1 characters moved where nothing may move",
    );

    // A corpus that did not run, and one the ratchet does not count.
    let absent = counted(&[("pdfjs", 3), (NOTHING_MAY_MOVE, 5), ("qpdf", 2)]);
    one(
        held(
            &run(),
            &Bars {
                population: &absent,
                ..bars()
            },
        ),
        "qpdf",
        "0 tagged files read where the ratchet counts 2",
    );
    let uncounted = counted(&[("pdfjs", 3)]);
    one(
        held(
            &run(),
            &Bars {
                population: &uncounted,
                ..bars()
            },
        ),
        NOTHING_MAY_MOVE,
        "a corpus the ratchet does not count",
    );

    // A floor stands only on the ratchet population, and on a corpus that ran.
    let outside = "outside the ratchet population";
    let unread = "a floor on a corpus that did not run";
    for (corpus, says) in [(NOTHING_MAY_MOVE, outside), ("safedocs", unread)] {
        let agreements = [("pdfjs", 8, 10), (corpus, 0, 1)];
        let precisions = [(corpus, 0, 1)];
        for bars in [
            Bars {
                inferred: &agreements,
                ..bars()
            },
            Bars {
                furniture: &precisions,
                ..bars()
            },
            Bars {
                notes: &precisions,
                ..bars()
            },
        ] {
            one(held(&run(), &bars), corpus, says);
        }
    }
}

/// **The population is the committed bar's.** The five corpora of
/// `corpus/ratchet.json` are the five `corpus/corpora.lock` pins, each with the
/// tagged files its `tagged.files` counts, as the file itself states them; and a
/// bar whose count is no whole number is refused rather than rounded.
#[test]
fn the_ratchet_population_is_read_from_the_committed_bar() {
    let ratchet = committed("ratchet.json");
    let population = ratchet_population(&ratchet).expect("the committed ratchet");
    assert_eq!(population.len(), 5, "{population:?}");
    assert_eq!(
        population
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
        pinned(&committed("corpora.lock"))
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    );
    // The same figures read a second way: the lines of each `tagged` object of
    // the indented file, whose one `files` is the count.
    let mut lines = ratchet.lines().map(str::trim);
    let mut stated = Vec::new();
    while lines.by_ref().any(|line| line == "\"tagged\": {") {
        let files = lines
            .by_ref()
            .take_while(|line| !line.starts_with('}'))
            .find_map(|line| line.strip_prefix("\"files\": "))
            .expect("a `files` line");
        stated.push(files.trim_end_matches(',').parse().expect("a count"));
    }
    assert_eq!(
        population
            .iter()
            .map(|(_, files)| *files)
            .collect::<Vec<usize>>(),
        stated
    );
    assert!(stated.iter().all(|files| *files > 0), "{stated:?}");

    let bar = |files: &str| {
        format!(
            r#"{{"corpora": [{{"name": "a", "total": 9, "tagged": {{"elements": 7, "files": {files}}}}}]}}"#
        )
    };
    assert_eq!(
        ratchet_population(&bar("4")),
        Ok(vec![("a".to_string(), 4)])
    );
    for count in ["4.5", "-4", "\"4\"", "null"] {
        let read = ratchet_population(&bar(count));
        assert!(read.is_err(), "{count} is no count of files: {read:?}");
    }
    let untagged = r#"{"corpora": [{"name": "a", "total": 9}]}"#;
    assert!(ratchet_population(untagged).is_err(), "a corpus not walked");
}

/// **The census reads the files the runner reads, and opens each as it does.**
/// A corpus's files are those under the directory the lock names, its `subdir`
/// included, each named by its path there; and a document encrypted with a
/// password the sidecar states opens with it, tree and all, where the empty
/// password and a wrong one open nothing.
#[test]
fn each_file_is_found_and_opened_as_the_corpus_runner_opens_it() {
    let lock = "# subdir = nowhere\n[one]\nurl = x # subdir = no\nsubdir = in/side\n\n[two]\n";
    assert_eq!(
        pinned(lock),
        [
            ("one".to_string(), "in/side".to_string()),
            ("two".to_string(), String::new())
        ]
    );
    let root = std::env::temp_dir().join(format!(
        "tinker-pdf-reading-order-census-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    for path in [
        "one/in/side/deep/b.PDF",
        "one/in/side/a.pdf",
        "one/in/side/a.pdf.link",
        "one/in/outside.pdf",
        "two/c.pdf",
        "three/d.pdf",
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("a directory");
        std::fs::write(path, b"").expect("a file");
    }
    let found = corpus(&root, lock);
    let _ = std::fs::remove_dir_all(&root);
    let named: Vec<(&str, &str)> = found
        .iter()
        .map(|file| (file.corpus.as_str(), file.path.as_str()))
        .collect();
    assert_eq!(
        named,
        [("one", "a.pdf"), ("one", "deep/b.PDF"), ("two", "c.pdf")]
    );

    let stated = passwords("# corpus\tpath\tpassword\tsource\n\none\ta.pdf\t two words\tit says\n");
    let password = stated
        .get(&("one".to_string(), "a.pdf".to_string()))
        .expect("the row's password");
    assert_eq!(password, " two words", "kept with its spaces");
    let plain = a_lower_paragraph_drawn_first();
    let locked = plain.editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: password.clone(),
            owner_password: "the owner's".to_string(),
            permissions: -4,
            entropy: [0x5A; 48],
        }),
        ..WriteOptions::default()
    });
    written_support::authored(
        "a tagged page behind a password",
        written_support::Locked {
            bytes: locked.clone(),
            key: written_support::Key::Password(password),
        },
    );
    let opened = open(locked.clone(), Some(password)).expect("its password opens it");
    assert!(opened.structure().is_some(), "its tree is read");
    assert!(open(locked.clone(), None).is_none(), "the empty password");
    assert!(open(locked, Some("another")).is_none(), "a wrong one");

    // The committed sidecar reads whole, each row's corpus one the lock pins.
    let sidecar = passwords(&committed("passwords.tsv"));
    let corpora: Vec<String> = pinned(&committed("corpora.lock"))
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(!sidecar.is_empty());
    for (corpus, path) in sidecar.keys() {
        assert!(corpora.contains(corpus), "{corpus}/{path}: no such corpus");
    }
}

/// What a producer says of a running head or a page number it draws.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    /// It is an artifact: `/Artifact /Pagination`.
    Artifact,
    /// Nothing: plain content no structure element claims.
    Nothing,
    /// It is a paragraph of the document's: the tree claims it.
    Content,
}

/// Three pages of one tagged file, each drawing its page number at the foot
/// before the body and a running head, longer than the number, after it, the
/// producer saying `head` of the one and `number` of the other.
fn furniture_drawn_out_of_place(head: Said, number: Said) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 1..=3 {
        builder.add_page(612.0, 792.0, |page| {
            let furniture = |page: &mut PageBuilder,
                             said: Said,
                             subtype: &str,
                             x: f64,
                             y: f64,
                             text: &str| match said {
                Said::Artifact => {
                    page.raw(
                        format!("/Artifact <</Type /Pagination /Subtype /{subtype}>> BDC\n")
                            .as_bytes(),
                    );
                    page.text(b"F1", 9.0, x, y, text);
                    page.raw(b"EMC\n");
                }
                Said::Nothing => {
                    page.text(b"F1", 9.0, x, y, text);
                }
                Said::Content => page.tagged_with(&Tag::new(b"P"), |page| {
                    page.text(b"F1", 9.0, x, y, text);
                }),
            };
            furniture(page, number, "Footer", 300.0, 30.0, &at.to_string());
            page.tagged_with(&Tag::new(b"P"), |page| {
                for line in 0..12 {
                    let y = 600.0 - f64::from(line) * 14.0;
                    page.text(b"F1", 10.0, 72.0, y, "The body of the page, a line of it.");
                }
            });
            furniture(page, head, "Header", 72.0, 760.0, "A Treatise On Columns");
        });
    }
    open(built("furniture drawn out of place", builder), None).expect("the fixture opens")
}

/// One page drawing a long paragraph low on the page before a short one
/// above it, tagged in the order drawn.
fn a_lower_paragraph_drawn_first() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(612.0, 792.0, |page| {
        page.tagged_with(&Tag::new(b"P"), |page| {
            for line in 0..8 {
                let y = 400.0 - f64::from(line) * 14.0;
                page.text(
                    b"F1",
                    10.0,
                    72.0,
                    y,
                    "The lower paragraph, drawn first, and the longer.",
                );
            }
        });
        page.tagged_with(&Tag::new(b"P"), |page| {
            page.text(b"F1", 10.0, 72.0, 600.0, "The upper one.");
        });
    });
    open(built("a lower paragraph drawn first", builder), None).expect("the fixture opens")
}

/// The characters of `doc`'s inferred orders, with the tree hidden, in
/// blocks of each role: counted from the inference's own blocks, so the
/// test does not decide for itself which glyphs are characters.
fn characters_by_role(doc: &Document) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for index in 0..doc.page_count() {
        let order = doc
            .inferred_order(
                index,
                &InferenceOptions {
                    hide_structure: true,
                },
            )
            .expect("an inferred order");
        for block in &order.blocks {
            let n: usize = block.lines.iter().map(|line| line.chars.len()).sum();
            *out.entry(format!("{:?}", block.role)).or_default() += n;
        }
    }
    out
}

/// **The census names what moved.** On three pages that draw the page
/// number before the body and a longer running head after it, unmarked, the
/// inference reads the head first and the number last, and the characters
/// out of stream order are the head's and the number's, under `RunningHead`
/// and `PageNumber` and as content the tree does not claim, while `moved()`
/// counts the body's as well, each an index away from where the stream drew
/// it. Marked `/Artifact`, the same furniture is read where it was drawn and
/// nothing moves (MS-16). On a page drawing a long lower paragraph before a
/// short upper one, they are the upper paragraph's, under `Body` and claimed
/// by the tree.
#[test]
fn what_moved_is_counted_under_the_block_it_was_read_in() {
    let marked = furniture_drawn_out_of_place(Said::Artifact, Said::Artifact);
    let mut totals = Totals::default();
    score(&marked, "marked.pdf", true, &mut totals);
    assert_eq!(totals.moved, 0, "{:#?}", totals.moved_pages);
    let roles = characters_by_role(&marked);
    assert!(roles.get("Artifact").is_some_and(|n| *n > 0), "{roles:?}");

    let doc = furniture_drawn_out_of_place(Said::Nothing, Said::Nothing);
    let roles = characters_by_role(&doc);
    let (head, number) = (roles["RunningHead"], roles["PageNumber"]);
    assert!(head > number && number > 0, "{roles:?}");
    let mut totals = Totals::default();
    score(&doc, "furniture.pdf", true, &mut totals);
    let what = &totals.what_moved;
    assert_eq!(
        what.by_role,
        BTreeMap::from([
            ("PageNumber".to_string(), number),
            ("RunningHead".to_string(), head),
        ]),
        "the body is where the stream drew it"
    );
    assert_eq!(
        (what.claimed, what.unclaimed, what.artifact),
        (0, head + number, 0)
    );
    assert_eq!(
        totals.moved,
        roles.values().sum::<usize>(),
        "moved() counts the body's characters too"
    );
    assert_eq!(totals.moved_pages.len(), 3, "{:#?}", totals.moved_pages);
    assert!(
        totals.moved_pages[0].starts_with("furniture.pdf page 1: "),
        "{}",
        totals.moved_pages[0]
    );

    let doc = a_lower_paragraph_drawn_first();
    let order = doc
        .inferred_order(
            0,
            &InferenceOptions {
                hide_structure: true,
            },
        )
        .expect("an inferred order");
    let upper: usize = order.blocks[0]
        .lines
        .iter()
        .map(|line| line.chars.len())
        .sum();
    let mut totals = Totals::default();
    score(&doc, "paragraphs.pdf", false, &mut totals);
    let what = &totals.what_moved;
    assert_eq!(what.by_role, BTreeMap::from([("Body".to_string(), upper)]));
    assert_eq!((what.claimed, what.unclaimed, what.artifact), (upper, 0, 0));
    assert!(totals.moved_pages.is_empty(), "listed only when asked");
}

/// **A call is right where the tree leaves the text out, and wrong where it
/// claims it.** Three pages each with a running head and a page number the
/// inference finds by their recurring: the producer says nothing of either, and
/// all six calls are right and all their text found; its tree claims the heads,
/// and three of the six are wrong, body text set aside; it marks the numbers
/// `/Artifact`, which are then read where they were drawn, called nothing and
/// asked of nobody, so the tree's heads are the three wrong calls of a file
/// that says what its furniture is; and it claims both, so the file says
/// nothing of furniture and is not scored.
#[test]
fn a_running_head_the_tree_claims_is_a_wrong_call() {
    let scored = |head: Said, number: Said| {
        let mut totals = Totals::default();
        score(
            &furniture_drawn_out_of_place(head, number),
            "furniture.pdf",
            false,
            &mut totals,
        );
        let CorpusRole {
            score,
            files,
            pages,
        } = totals.furniture;
        (
            (score.correct, score.called),
            (score.found, score.truth),
            (files, pages),
        )
    };
    let head = "A Treatise On Columns".len() * 3;
    let number = 3;
    assert_eq!(
        scored(Said::Nothing, Said::Nothing),
        ((6, 6), (head + number, head + number), (1, 3))
    );
    assert_eq!(
        scored(Said::Content, Said::Nothing),
        ((3, 6), (number, number), (1, 3))
    );
    assert_eq!(
        scored(Said::Content, Said::Artifact),
        ((0, 3), (0, 0), (1, 3))
    );
    assert_eq!(
        scored(Said::Artifact, Said::Artifact),
        ((0, 0), (0, 0), (1, 3))
    );
    assert_eq!(
        scored(Said::Content, Said::Content),
        ((0, 0), (0, 0), (0, 0))
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

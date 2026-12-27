//! Repository chores that need more than a cargo command.
//!
//! `cargo xtask <task>`. Every task exits non-zero on failure so CI can run it
//! without a wrapper.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use xtask::version::{internal_dependencies, package_name};
use xtask::{
    bench, corpus, count, coverage, determinism, diff, doc_examples, fetch, footprint, fuzzaudit,
    fuzzservice, names, parity, parts, peaks, projection, release, remap, repo_root, split,
    version, warnings, written,
};

const USAGE: &str = "\
xtask — repository chores

usage:
  cargo xtask dag       check the crate dependency graph against the declared one
  cargo xtask parts     check that the facade's PDF build has none of the crates
                        that a part of it brings, and that each part by itself
                        brings those xtask/src/parts.rs names and no other
  cargo xtask libm      check that no pixel or number is the platform's libm's
  cargo xtask oracles   check that every program this repository spawns is
                        written down with a reason (ruling 13)
  cargo xtask vendor    check vendored data against THIRDPARTY.md and deny.toml
  cargo xtask conflicts check that no unresolved merge marker is committed
  cargo xtask versions  check every manifest against the workspace version, and
                        `publish = false` where publishing would be wrong
  cargo xtask fuzz      check the fuzz roster against `fuzz_targets`, the seed
                        corpora and `fuzz/Cargo.toml`, which must agree
  cargo xtask fuzz --service-out DIR
                        check what the continuous-fuzzing service's build
                        (fuzz/service/build.sh) wrote to DIR: every target's
                        binary an ELF file, its seed archive exactly the
                        files of fuzz/corpus/<target>/, and its options the
                        local sessions' timeout of {session} seconds. Reads
                        files and spawns nothing; not part of `check`
  cargo xtask baseline  check the speed baseline's list for each group against
                        its file `benches/<group>.rs` and its `[[bench]]`
  cargo xtask footprint check that every figure in bindings/js/footprint.json
                        carries its tolerance, date and run
  cargo xtask determinism
                        check that every cross-target fingerprint test in
                        the roster is a test and runs un-ignored
  cargo xtask names     check that the roadmap names no engine, viewer,
                        validator or document tool: each of its words and
                        word pairs hashed against xtask/never-named.sha256
  cargo xtask written   check that every test that writes a document holds
                        it to the validate-on-save helper, but the files on
                        its pending list, which only shrinks
  cargo xtask tables    check that every engine crate builds every table it
                        derives at first use, in a `LazyLock`, and evaluates
                        none into a `static` or a `const`
  cargo xtask profiles  check that no member of the workspace declares a
                        build profile: cargo reads one from the root alone
                        and ignores a member's
  cargo xtask bindings-coverage
                        list every public facade item with its standing on
                        the C ABI and each binding (ruling 11), then the
                        problems: an item a surface lacks that
                        docs/features/bindings.md neither refuses by name nor
                        owes to a step of SU-12, or a ledger that has drifted
                        from the tree. `check` runs it without the listing
  cargo xtask bindings-project
                        write the projections of the facade that
                        bindings/projection.spec names, on the C ABI and each
                        binding, from the facade's sources
                        (docs/design/bindings-write.md, *The projection is
                        generated*), and the programs of the parity scripts in
                        bindings/parity. `check` makes them again and fails on
                        a file that differs. Runs rustfmt. After a change to
                        the C ABI's part the header is cbindgen's to write
                        again, by the command in
                        crates/tinker-pdf-ffi/cbindgen.toml
  cargo xtask doc-examples [MODULE...]
                        list every public facade item that no tested example
                        uses by name where a reader finds it, those of the
                        modules named where any is, each with why the nearest
                        example is none, then the problems: such an item in a
                        module that {owed}
                        does not name, or a module there that owes nothing.
                        `check` runs it without the listing
  cargo xtask warnings  write docs/warnings.md, what every typed warning and
                        refusal of the facade means and what to do about it,
                        from the doc comments of the variants. Fails on one
                        without either. `check` makes it again and fails on a
                        file that differs
  cargo xtask check     all nineteen of the above

  cargo xtask release [options]  publish to crates.io, PyPI, npm and NuGet

release options:
  (none)          a DRY RUN. Every step is reported in dependency order and
                  the tools are invoked in whatever harmless form each has
  --dry-run       the same thing, said out loud
  --execute       actually publish. This cannot be undone on crates.io
  --plan          print the steps and run nothing at all
  --only STAGE    preflight | crates | wheel | npm | nuget; repeatable
  --tag vX.Y.Z    fail unless the tag matches the workspace version
  --local-registry
                  verify each crate against the packaged copies of the crates
                  before it, instead of against crates.io. Without it, a
                  crate that depends on another of the workspace's cannot be
                  dry-run at all: `cargo publish --dry-run` resolves against
                  the live index and nothing of this name has ever been
                  published there

  cargo xtask nuget-stage        copy this machine's tinker-pdf-ffi cdylib into
                                 bindings/dotnet/runtimes/<rid>/native/

  cargo xtask remap-paths        print the `--remap-path-prefix` flags a
                                 release build adds to its RUSTFLAGS, so the
                                 artefact names no machine: the checkout's
                                 root, cargo's home and the toolchain's
                                 sources, from this machine's `rustc`
  cargo xtask remap-paths --check FILE...
                                 fail if an artefact carries the checkout,
                                 cargo's home or the toolchain, with either
                                 separator; a ZIP (a wheel) is read entry by
                                 entry

  cargo xtask bindings-parity [options]
                  run the fourteen parity scripts -- nine that write a
                  document, five that write down what a sanitise reported and
                  what the read surface, signatures, form data and a command
                  stream say -- on the facade, the wheel, the npm package, the
                  NuGet package and the Go, Ruby and Java bindings, and require
                  byte-identical output; and the scripts of bindings/parity on
                  those, on the C ABI from a C program and on the npm package
                  built with the whole surface, each line of what they write
                  down held to the text recorded beside the script. Non-zero
                  on a mismatch OR on a surface that ran and printed no
                  `WROTE sha256=` / `READ sha256=` line for a script, which is
                  the failure that gets shipped. A surface whose artefact or
                  toolchain is not here is SKIPPED, by name and with the reason
                  -- never silently. The C, Go, Ruby and Java surfaces load
                  target/release's tinker_pdf_ffi

bindings-parity options:
  --require-all   a skipped surface is a failure. What CI passes
  --python P      the interpreter that has the wheel installed (default:
                  python; skipped when `import tinker_pdf` fails in it)
  --node-dir D    a directory where the npm tarball has been installed
                  (default: target/js-parity)
  --node-whole-dir D
                  the same of the tarball built with the feature
                  whole-surface (default: target/js-whole)
  --record        run the scripts of bindings/parity on the facade alone and
                  record what they write down

  cargo xtask synth-face [--out PATH]    write the synthetic face `--fonts
                                 synthetic` measures with, so it can be looked at

  cargo xtask corpus-fetch [--record] [--force] [--corpus NAME]
                                         fetch and verify the pinned corpora
  cargo xtask corpus-licences [--check]  the corpus lock's licence table
  cargo xtask corpus-run [options]       open and render every corpus file
  cargo xtask corpus-diff BEFORE AFTER [--held-to-broke RELATION]
                                         each file whose relation's verdict
                                         differs between two reports of the
                                         same settings, with both details, and
                                         per relation how many went from held
                                         and how many came back; with
                                         --held-to-broke, each file that went
                                         from held to broke on it, a line of
                                         corpus, path and file on disk
  cargo xtask corpus-peaks REPORT...     each corpus's largest peak resident
                                         set in each report, with its file,
                                         its children, its phase and its
                                         file-backed share, beside the
                                         committed band. Decides nothing
  cargo xtask corpus-names REPORT...     give each relation of the report's
                                         corpora, in the bar of its settings,
                                         the files it broke on, from a report
                                         of the bar's own revision whose
                                         tallies are the bar's; refuses others
  cargo xtask corpus-peaks --record BAR --revision REV
      [--unheld CORPUS=REASON]... RUN=REPORT...
                                         write BAR's peak bands from three
                                         dispatches' reports at REV, each the
                                         largest of their maxima, and name the
                                         runs; refuses other settings, another
                                         denominator and a spread of 2 %, but
                                         writes a corpus the owner holds to no
                                         band as unheld, with the reason
  cargo xtask bench-check --machine NAME [--sizes [report]]
                                         hold `cargo bench` to the committed baseline,
                                         printing each operation's throughput in
                                         its committed unit; with --sizes, fail a
                                         head-side mean outside 20-300 ms that
                                         baseline.json does not name outside it,
                                         and with `report`, only list them. On
                                         every run, whatever the machine, hold
                                         the relations baseline.json keeps
                                         inside one run, each ratio printed
                                         beside its floor: the threads group's 2
                                         and 4 jobs or threads at least 1.9x and
                                         3.6x one, its 8 at least 0.95x four on
                                         a run that recorded four CPUs and,
                                         armed on the pinned machine alone,
                                         with eight CPUs or more, 6.5x one, and
                                         the render group's four bands at least
                                         2.6x one thread
  cargo xtask bench-check --wasm
                                         hold one run's three trees, {native},
                                         {plain} and
                                         {simd}, to
                                         benches/wasm.json: print each
                                         operation's plain wasm/native ratio
                                         and +simd128/plain gain, and fail a
                                         ratio over its figure or a gain under
                                         its own; an operation with no figure
                                         yet is reported, and a tree short of
                                         the set less wasm.json's exclusions
                                         is refused before anything is compared
  cargo xtask bench-check --paired BASE HEAD
                                         hold the head's ten rounds to the base's:
                                         the median paired ratio against 1 + the
                                         band, and eight slower rounds of ten;
                                         and report, not gate, the suite's
                                         geometric mean of the median ratios
  cargo xtask bench-check --paired --planning PLANNING HEAD
                                         hold the head's ten rounds to the planning
                                         baseline's by each operation's gate in
                                         baseline.json: a floor, held, or a target
                                         calibrated against the planning baseline's
                                         calibration operation, and each relation
                                         between two of the head's operations; the
                                         median beyond the bound by more than the
                                         band, eight rounds of ten beyond it, and
                                         tier P's reading beside it; and report,
                                         not gate, the suite's geometric mean of
                                         the median ratios of the operations held
                                         against their own planning figures
  cargo xtask bench-count --group NAME [--part K/N] [--base REV] [--head REV]
                                         count the group's operations, or every
                                         N-th of its list from the K-th, at the
                                         base and at the head under valgrind's
                                         cachegrind: each side checked out and
                                         built under {work}, each
                                         operation run in count mode at one
                                         iteration and at two, the second less
                                         the first its warm iteration. A head
                                         whose call counts more than {rise} % above
                                         its base's fails; a fall, and an
                                         operation new at the head, are
                                         reported. The head defaults to HEAD
                                         and the base to the head's parent;
                                         cachegrind runs on Linux
  cargo xtask search-split
                                         read the text group's run under
                                         target/criterion and print where
                                         prebuilt-text search spends its time:
                                         each search's time a call, and each
                                         phase's beside its share of it. A
                                         search or phase the run lacks fails,
                                         and so do phases that together are not
                                         within a tenth of their search
  cargo xtask footprint --profile NAME --gzipped BYTES [options]
                                         hold a profile's gzipped wasm to its
                                         figure in bindings/js/footprint.json
                                         plus its tolerance. With no options,
                                         the check above

footprint options:
  --profile NAME  the build profile, as the file names it
  --gzipped BYTES its wasm's size as `gzip -9 -c ... | wc -c` counts it. The
                  local run measures it and passes it in, so this spawns
                  nothing. A size over the figure plus the tolerance fails; a
                  shrink passes and prints the `--record` line that takes it
  --run REV@HOST  the commit the local run built and its host's triple, and
  --date DAY      the day, as YYYY-MM-DD: the `--record` line carries both
  --unrecorded    a profile with no figure is reported rather than failed.
                  Refused for a profile that has one, so the switch cannot
                  outlive its figure's commit
  --record        write the size as the profile's figure, with its run and
                  day, and keep its tolerance. A shrink only: raising a figure
                  is a price the owner decides (H-04)

corpus-run options:
  --corpus NAME   only this one; repeatable
  --timeout N     seconds per file before the child is killed (default {timeout})
  --dpi D         render resolution (default 72)
  --fonts PATH    a face, or directory of faces, for documents embedding none
  --fonts synthetic
                  the face this repository writes for itself, so the second
                  bar needs no licence, no fetch and no runner image. The
                  keyword wins over a directory of that name
  --jobs N        files at once (default: the core count)
  --sample N      at most N files per corpus, recorded as a limit
  --child PATH    the program to spawn (default: tpdf beside this binary)
  --report PATH   write the full per-file report here
  --check         compare against the bar for this --fonts setting; fail on a
                  regression. corpus/ratchet.json without faces,
                  corpus/ratchet-fonts.json with them — never each other
  --record        rewrite that bar from this run, carrying its time figures
                  over unchanged: those are five runs', never one run's
  --strict        with --check, a rise in the degradation rate also fails
  --trace C/P     run one file's child alone, C/P as <corpus>/<path> with the
                  path as report.json names it: pages 1 and 2, every stage of
                  a render announced and timed and the draw stopped at 300 s,
                  under --timeout or the corpus's own. Prints every line the
                  child wrote, then `trace:` with its outcome, the phase it
                  stopped in, its last line and, on Linux, the CPU time it had
                  used when killed. Green whatever the child did

  cargo xtask help
";

/// [`USAGE`], its defaults filled in from the constants the tasks use, so
/// the text cannot name one the code does not set.
fn usage() -> String {
    USAGE
        .replace("{timeout}", &corpus::DEFAULT_TIMEOUT_SECONDS.to_string())
        .replace("{work}", count::WORK_DIR)
        .replace("{native}", bench::NATIVE_TREE)
        .replace("{plain}", bench::PLAIN_TREE)
        .replace("{simd}", bench::SIMD_TREE)
        .replace("{rise}", &count::RISE_PERCENT.to_string())
        .replace(
            "{session}",
            &fuzzservice::SESSION_TIMEOUT_SECONDS.to_string(),
        )
        .replace("{owed}", doc_examples::OWED)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let task = args.first().cloned().unwrap_or_else(|| "help".to_string());
    let rest = args.get(1..).unwrap_or_default();

    match task.as_str() {
        "dag" => report("dag", check_dag()),
        "parts" => report("parts", parts::check(&repo_root())),
        "libm" => report("libm", check_libm()),
        "oracles" => report("oracles", check_oracles()),
        "vendor" => report("vendor", check_vendor()),
        "conflicts" => report("conflicts", check_conflicts()),
        "fuzz" if rest.is_empty() => report("fuzz", fuzzaudit::run(&repo_root()).map(|_| ())),
        "fuzz" => report("fuzz", fuzzservice::run(&repo_root(), rest)),
        "versions" => report("versions", version::check(&repo_root())),
        "baseline" => report("baseline", bench::check(&repo_root())),
        "determinism" => report("determinism", determinism::check(&repo_root())),
        "names" => report("names", names::check(&repo_root())),
        "written" => report("written", written::check(&repo_root())),
        "tables" => report("tables", check_tables()),
        "profiles" => report("profiles", check_profiles()),
        "bindings-coverage" => report("bindings-coverage", coverage::run(&repo_root())),
        "bindings-project" => report("bindings-project", projection::run(&repo_root())),
        "doc-examples" => report("doc-examples", doc_examples::run(&repo_root(), rest)),
        "warnings" => report("warnings", warnings::run(&repo_root())),
        "footprint" if rest.is_empty() => report("footprint", footprint::check(&repo_root())),
        "footprint" => one("footprint", footprint::run(&repo_root(), rest)),
        "check" => {
            let dag = check_dag();
            let parted = parts::check(&repo_root());
            let libm = check_libm();
            let oracles = check_oracles();
            let vendor = check_vendor();
            let versions = version::check(&repo_root());
            let conflicts = check_conflicts();
            let fuzz = fuzzaudit::check(&repo_root());
            let baseline = bench::check(&repo_root());
            let figures = footprint::check(&repo_root());
            let roster = determinism::check(&repo_root());
            let named = names::check(&repo_root());
            let writers = written::check(&repo_root());
            let tables = check_tables();
            let profiles = check_profiles();
            let covered = coverage::check(&repo_root());
            let projected = projection::check(&repo_root());
            let shown = doc_examples::check(&repo_root());
            let catalogued = warnings::check(&repo_root());
            let mut problems = dag.err().unwrap_or_default();
            problems.extend(parted.err().unwrap_or_default());
            problems.extend(libm.err().unwrap_or_default());
            problems.extend(oracles.err().unwrap_or_default());
            problems.extend(vendor.err().unwrap_or_default());
            problems.extend(versions.err().unwrap_or_default());
            problems.extend(conflicts.err().unwrap_or_default());
            problems.extend(fuzz.err().unwrap_or_default());
            problems.extend(baseline.err().unwrap_or_default());
            problems.extend(figures.err().unwrap_or_default());
            problems.extend(roster.err().unwrap_or_default());
            problems.extend(named.err().unwrap_or_default());
            problems.extend(writers.err().unwrap_or_default());
            problems.extend(tables.err().unwrap_or_default());
            problems.extend(profiles.err().unwrap_or_default());
            for (task, found) in [
                ("bindings-coverage", covered),
                ("bindings-project", projected),
                ("doc-examples", shown),
                ("warnings", catalogued),
            ] {
                let found = found.err().unwrap_or_default().into_iter();
                problems.extend(found.map(|problem| format!("{task}: {problem}")));
            }
            report(
                "check",
                if problems.is_empty() {
                    Ok(())
                } else {
                    Err(problems)
                },
            )
        }
        "release" => one("release", release::run(&repo_root(), rest)),
        // The flags are read by a shell into RUSTFLAGS, so nothing follows
        // them on standard output.
        "remap-paths" if rest.is_empty() => quiet("remap-paths", remap::print(&repo_root())),
        "remap-paths" => one("remap-paths", remap::run(&repo_root(), rest)),
        "nuget-stage" => one(
            "nuget-stage",
            release::stage_native_library(&repo_root()).map(|what| {
                println!("nuget-stage: {what}");
                println!(
                    "nuget-stage: RIDs now staged: {}",
                    release::staged_rids(&repo_root()).join(", ")
                );
            }),
        ),
        "bindings-parity" => one("bindings-parity", parity::run(&repo_root(), rest)),
        "corpus-licences" => one("corpus-licences", corpus::licences(&repo_root(), rest)),
        "corpus-fetch" => one("corpus-fetch", fetch::fetch(&repo_root(), rest)),
        "corpus-run" => one("corpus-run", corpus::run(&repo_root(), rest)),
        // `--held-to-broke` prints a row per file for a script to read, so
        // nothing follows the rows: an `ok` line there is one more row.
        "corpus-diff" if rest.iter().any(|arg| arg == "--held-to-broke") => {
            quiet("corpus-diff", diff::run(&repo_root(), rest))
        }
        "corpus-diff" => one("corpus-diff", diff::run(&repo_root(), rest)),
        "corpus-peaks" => one("corpus-peaks", peaks::run(&repo_root(), rest)),
        "corpus-names" => one("corpus-names", corpus::names(&repo_root(), rest)),
        "bench-check" => one("bench-check", bench::run(&repo_root(), rest)),
        "bench-count" => one("bench-count", count::run(&repo_root(), rest)),
        "search-split" => one("search-split", split::run(&repo_root(), rest)),
        "synth-face" => one("synth-face", synth_face(rest)),
        "help" | "-h" | "--help" => {
            print!("{}", usage());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("xtask: unknown task `{other}`");
            print!("{}", usage());
            ExitCode::from(2)
        }
    }
}

/// `cargo xtask synth-face` — write the face the second corpus bar uses.
///
/// Exists so the face is a file somebody can open rather than an argument
/// nobody can inspect. `corpus-run --fonts synthetic` writes the same bytes to
/// the same place and does not need this to have been run.
fn synth_face(args: &[String]) -> Result<(), String> {
    let root = repo_root();
    let mut path = xtask::face::default_path(&root);
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--out" => {
                index += 1;
                path = std::path::PathBuf::from(
                    args.get(index).ok_or("`--out` needs a path")?.clone(),
                );
            }
            other => return Err(format!("unknown option `{other}`")),
        }
        index += 1;
    }
    xtask::face::write(&path)?;
    println!(
        "synth-face: wrote {} ({} bytes, {})",
        path.display(),
        xtask::face::bytes().len(),
        xtask::face::SYNTHETIC
    );
    Ok(())
}

/// A task whose failure is one message rather than a list of problems.
fn one(task: &str, outcome: Result<(), String>) -> ExitCode {
    match outcome {
        Ok(()) => {
            println!("{task}: ok");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{task}: {message}");
            ExitCode::FAILURE
        }
    }
}

/// [`one`], for a task whose standard output a script reads: nothing is
/// printed on success, so the output holds the task's own lines alone.
fn quiet(task: &str, outcome: Result<(), String>) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{task}: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The dependency graph the architecture plan declares, as
/// `crate -> everything it may depend on`.
///
/// Ruling 8 and plan 00: the leaves take bytes and return values and know no
/// PDF types, which is what makes each of them independently fuzzable and
/// keeps the layering honest. Nothing here is checked by the compiler — a new
/// edge compiles perfectly well — so it is checked here instead.
///
/// **`cos -> font` is a deliberate amendment to the plan's DAG.** The plan
/// listed `cos -> {filters, crypto}`. Reading a font *dictionary* — its
/// encoding, its `/ToUnicode`, its standard-14 metrics — is COS work, and it
/// needs the leaf font crate's CMap and encoding tables to do it. The
/// alternative is a third crate between them whose only job is to hold two
/// tables, which is worse. The edge points from a higher layer to a leaf, so
/// it does not invert the layering.
///
/// **`math` is a second-order leaf.** Deterministic `sin`, `ln` and `pow`
/// belong *under* the rasteriser and the colour code rather than inside
/// either, because both need them and neither may depend on the other. It has
/// no dependencies of its own — not even `std` — so it adds a layer below the
/// leaves rather than an edge between them.
///
/// **`font -> filters` is the second amendment, and it is one leaf to
/// another.** Plan 05's build-time data table says the predefined CMaps ship
/// "delta-encoded ranges, deflated with our own filter code", and its
/// dependency section already says the phase "needs ... the filters phase
/// (FlateDecode for FontFile2/3 **and for the bundled-asset pipeline**)".
/// This is that edge, arriving where the plan said it would: `build.rs`
/// deflates with `tinker-pdf-filters` and the crate inflates with it. Ruling 3
/// is untouched — a sibling workspace crate is not a third-party dependency —
/// and the graph cannot cycle, because `filters` depends on nothing but
/// `pool`, which depends on nothing. The
/// runtime half is optional and disappears with `cmap-predefined`; the
/// build-time half is unconditional and never reaches a binary.
///
/// **`zip -> filters` is the third amendment, and the second leaf-to-leaf
/// edge.** A ZIP entry stored with method 8 is raw RFC 1951 by definition
/// (APPNOTE 4.4.5), and every entry carries a CRC-32 the format requires be
/// checked. Both already exist in `filters` — `inflate_raw` was made public
/// for exactly this caller, and `crc32` was written there because PNG needs
/// the identical routine for its chunk checksums. The alternatives are worse
/// in the two available directions: re-implementing DEFLATE inside the ZIP
/// crate is a second copy of the most intricate code in the tree, and moving
/// the archive reader into `filters` puts a container format inside a crate
/// whose entire subject is PDF stream filters.
///
/// The same three properties that made `font -> filters` acceptable hold
/// here. It points from one leaf to another rather than upward, so the
/// layering is not inverted. It cannot cycle, because `filters` depends on
/// nothing. And a sibling workspace crate is not a third-party dependency, so
/// ruling 3 and CONTRIBUTING rule 1 are untouched — which is the whole point:
/// gap 29 exists so that reading a comic archive adds no crate from outside
/// this repository.
///
/// **`zip` is a leaf despite having a dependency**, on the same reading that
/// makes `font` and `color` leaves: what a leaf means here is bytes in,
/// values out, no PDF types, independently fuzzable. `tinker-pdf-zip` knows
/// nothing of documents, pages or objects; it turns an archive into names and
/// byte ranges. Gap 29's page semantics live in the facade for precisely that
/// reason.
///
/// **`xml` is the fourth amendment, and the argument is that it needs
/// nothing.** The other three each added an edge and had to say why the edge
/// was safe; this one adds a node with an empty allow-list, and the thing worth
/// writing down is that the empty list is a *finding* rather than an omission.
/// `tinker-pdf-xml` was checked against what it might have wanted and wants
/// none of it: not `filters`, because nothing in XML is compressed and the five
/// predefined entities cannot expand — a reference is at least four bytes and
/// produces exactly one character, so decoded text is never longer than its
/// source and there is no decoder to reach for; not `zip`, because a part
/// arrives as a byte slice and where it came from is the caller's business
/// (gap 30's package layer lives in the facade for exactly that reason); not
/// `math`, because there is no arithmetic here beyond a checked multiply in a
/// character reference; and not `cos`, which is the edge that would invert the
/// layering. It is the third crate in the workspace with no internal
/// dependency at all, beside `filters` and `crypto`.
///
/// What it does add is a name to the facade's row, and the reason that is
/// listed rather than left to arrive with the code is the commentary directly
/// above this one: a crate appearing in a manifest without its argument is the
/// failure this file's own history records. Gap 31, EPUB, reuses this crate and
/// reuses **none** of gap 30's package layer, because EPUB's container is OCF
/// rather than OPC — which is the argument for the parser being a crate and the
/// package layer not being one, and it is recorded in both places.
///
/// **`css` is the fifth amendment, and it is the second whose argument is that
/// it needs nothing.** `xml` set that register — an empty allow-list is a
/// *finding* rather than an omission — and `tinker-pdf-css` was put through the
/// same interrogation with the same answer. Not `xml`, because a stylesheet is
/// not markup: `css-syntax-3` has its own tokenizer, and a `<style>` element's
/// contents arrive here as a byte slice with no idea what element they came
/// out of. Not `math`, because there is no transcendental in CSS at all — the
/// arithmetic is unit conversion, percentage resolution and `css-color-4` §7's
/// HSL-to-RGB, every one of which is multiply, divide, compare and subtract,
/// so ruling 4's `cargo xtask libm` rule has nothing here to object to. Not
/// `font`, because `@font-face`
/// **names** a face and does not read one, and because the element side of
/// matching arrives through a five-method trait rather than through anything
/// that knows what a glyph is. Not `filters`, because nothing in a stylesheet
/// is compressed and nothing in it expands. Not `zip`, for `xml`'s reason
/// exactly: an `@import` is resolved by a caller-supplied `ImportResolver`,
/// because the container is the caller's business and a leaf that could open
/// one would be a leaf with a direction it did not need. And not `cos`, which
/// is the edge that would invert the layering.
///
/// The empty list is load-bearing in a way the other four were not, and this
/// is the sentence worth keeping: because `tinker-pdf-css` has **no**
/// dependency, internal or third-party, and no build script, the whole crate
/// compiles with a bare `rustc` and no dependency resolution — which is what
/// lets `tests/unimplemented_property_does_not_build.rs` compile the *real*
/// source with a defect injected and assert that the **build** fails. Gap 31's
/// decision 5 is the device its whole reflowable scope was accepted on, and the
/// proof of it is possible here only because this row is empty.
///
/// It adds a name to the facade's row too, ahead of the manifest edge that
/// arrives with gap 31's milestone 8 — the same order gap 30 used for `xml`,
/// and for the same reason the commentary above gives: a crate appearing in a
/// manifest without its argument is the failure this file's own history
/// records.
///
/// **`layout` is the sixth amendment, and it is the first whose argument had to
/// answer a question the plan left open rather than defend an edge somebody
/// wanted.** Gap 31's design section predicts
/// `("tinker-pdf-layout", &["tinker-pdf-math"])` and then says, in as many
/// words, that *"whether layout needs one at all is an open question milestone
/// 7 answers: if it does not, the edge is dropped and the crate joins the
/// empty-list group"*. **It does not, and the edge is dropped.**
///
/// The interrogation, because the answer is only worth as much as the search
/// that produced it. `tinker-pdf-math` exists for ruling 4's reason: a
/// pixel-path crate may not call a platform transcendental, because glibc,
/// musl, the MSVC runtime, Apple's libm and the wasm shim each round `sin`,
/// `exp` and `ln` their own way and a page would then differ by target. Every
/// arithmetic operation in `tinker-pdf-layout` was listed and checked against
/// that rule:
///
/// - **the box model** is addition and subtraction of used widths, and a
///   percentage is one multiply and one divide (§8.3, §10.2);
/// - **margin collapsing** is `max` and `min` over `f64`, which IEEE 754
///   specifies exactly;
/// - **line-height half-leading** is `(line_height - (ascent + descent)) / 2`;
/// - **justification** distributes slack as `slack / spaces`, one divide;
/// - **fragmentation** compares a running `y` against a page height.
///
/// Not one of them is transcendental, and not one is even a `sqrt` — which
/// would have been fine anyway, since IEEE 754 requires `sqrt` to be correctly
/// rounded and every target agrees about it. `cargo xtask libm` has nothing to
/// object to here, as it has nothing to in `css`.
/// Taking the edge anyway would have been the failure this file's own history
/// records from the other direction: an edge in a manifest that nothing needs.
///
/// **What it does take is `tinker-pdf-css`, which the plan did not predict**,
/// and that is the third leaf-to-leaf edge after `font -> filters` and
/// `zip -> filters`. The argument is the plan's own ordering argument read to
/// its conclusion. Gap 31 puts milestone 6 before milestone 7 because *"a
/// layout engine built first has to invent its own input representation, and
/// that representation then becomes what the cascade must produce — which is
/// how a cascade acquires shortcuts"*. A `tinker-pdf-layout` with no edge to
/// `css` would have to declare a second style type and the facade would
/// convert between them, which is exactly the second representation that
/// paragraph refuses; and decision 5's compile-time device would stop at the
/// cascade, because the thing layout matched on would no longer be the
/// parser's own output.
///
/// With the edge, the device goes one level further than the crate that
/// invented it: `style::consume` destructures `ComputedStyle` with **no `..`**,
/// so a property that is parsed, cascaded and then laid out by nobody is
/// `error[E0027]` rather than a page that looks like the book.
/// `tests/uncascaded_field_does_not_build.rs` injects that defect and asserts
/// the build fails.
///
/// The three properties that made the other leaf-to-leaf edges acceptable hold
/// here. It points from one leaf to another rather than upward. It cannot
/// cycle, because `tinker-pdf-css` depends on nothing at all. And a sibling
/// workspace crate is not a third-party dependency, so ruling 3 and
/// CONTRIBUTING rule 1 are untouched — which is the whole point of a gap whose
/// deliverable is that reading a book adds no crate from outside this
/// repository.
///
/// It is a leaf despite having a dependency, on the reading that makes `font`,
/// `zip` and `color` leaves: bytes and plain parameters in, values out, no PDF
/// types, independently fuzzable. A tree of plain structs is plain parameters,
/// and `layout` is the twenty-fourth fuzz target precisely because it can be
/// driven with no file of any kind in front of it.
///
/// **`pki` is the seventh amendment, and it is the fourth leaf-to-leaf edge.**
/// `tinker-pdf-pki` holds ASN.1 DER, X.509 and — from milestone 3 —
/// CMS, and it takes `tinker-pdf-crypto`. Two questions have to be answered
/// separately: why the crate exists at all rather than being part of `crypto`,
/// and why the edge between them is safe.
///
/// **Why it is not inside `tinker-pdf-crypto`, which is where a signature
/// feature would obviously put it.** The two fail differently, and the way a
/// thing fails is what decides how it has to be reviewed. `crypto` is
/// *arithmetic*: its failure mode is a wrong number, and a wrong number is
/// caught completely by published vectors — FIPS 197, RFC 6229, FIPS 180-4 are
/// already merge gates there. ASN.1 is *untrusted-input structure walking*:
/// its failure mode is a panic or a read past the end of a buffer on bytes an
/// attacker chose, which no known-answer vector detects and which ruling 1's
/// per-format fuzzers exist for. Merging them would put the largest new attack
/// surface in the tree inside the one crate whose review story is "small,
/// vector-gated arithmetic", and — the concrete cost — would leave DER
/// reachable by a fuzzer only through `crypto`'s API, so a malformed
/// certificate could be fuzzed only by first constructing a plausible
/// `HandlerParams` around it. Apart, it is the twenty-fifth fuzz target and
/// `fuzz/fuzz_targets/pki_der.rs` points straight at raw DER, which
/// `docs/design/signatures.md`'s risk table names, with the crate a leaf of
/// its own, as the mitigation for the largest new untrusted surface it
/// records.
///
/// **It is a leaf on ruling 8's definition, which is about public APIs.** X.509
/// and CMS are not PDF concepts: bytes and plain parameters in, values out, no
/// COS types, no `/ByteRange`, no signature dictionary. Everything PDF about a
/// signature — which bytes a `/ByteRange` covers, what `/DocMDP` permits, what
/// a verdict says — lives in the facade, the same split that keeps `zip`
/// ignorant of what an archive entry is *for*.
///
/// **The edge itself.** The three properties that made `font -> filters`,
/// `zip -> filters` and `layout -> css` acceptable hold unchanged. It points
/// sideways from one leaf to another rather than upward, so the layering is not
/// inverted. It cannot cycle, because `tinker-pdf-crypto` depends on nothing at
/// all — the same sentence that carried the first two amendments, and it is
/// still the whole of the cycle argument. And a sibling workspace crate is not
/// a third-party dependency, so ruling 3 and CONTRIBUTING rule 1 are untouched.
///
/// What is taken across it *today* is one function: SHA-1, for RFC 5280
/// §4.2.1.2's method (1) key identifier, which is the SHA-1 of a certificate's
/// `subjectPublicKey` bits and which chain building needs when a certificate
/// carries no `subjectKeyIdentifier` of its own. That is deliberately a real
/// use rather than a placeholder, because this file's own history records the
/// failure in the other direction — an edge in a manifest that nothing needs —
/// and because RFC 5280's Appendix C.1 certificate states the identifier its
/// own key produces, so the edge arrives with a published vector behind it.
/// Milestones 4 and 5 of the design widen what crosses to RSA and ECDSA
/// verification; the edge is declared once, here, and does not move when they
/// land.
///
/// **`shape -> font` is the eighth amendment, and the fifth leaf-to-leaf
/// edge.** `docs/design/shaping.md` makes the argument in two halves, and the
/// interesting half is the one about a table that is *not* taken.
///
/// The edge itself is small and obvious. `tinker_pdf_font::Sfnt` already
/// parses the table directory, and `tinker-pdf-shape` needs exactly that —
/// the twelve-byte header and `table(tag)` — to find `GDEF`, `GSUB` and
/// `GPOS`. A second reader of those twelve bytes in this workspace would be a
/// second place for the same bug to live, and the design says so: *"one sfnt
/// parser in the tree rather than two"*.
///
/// **What is not taken is the parsing of the layout tables themselves**, and
/// that is the decision worth recording. The obvious move was to add `GSUB`
/// and `GPOS` to `tinker-pdf-font` beside `cmap` and `hmtx`, and it was
/// refused on the font crate's charter: that crate holds *the tables metrics
/// need*, and a lookup is not a metric. Nothing in `tinker-pdf-content`,
/// `tinker-pdf-render` or the facade asks a font what its ligatures are —
/// they ask how wide a glyph is and what its outline looks like — so putting
/// substitution rules there would widen a crate every layer above depends on,
/// for one caller. It would also put the lookup fuzz target in the wrong
/// crate: `fuzz_targets/shape.rs` drives the code it exercises directly,
/// which it could not if that code lived behind `tinker-pdf-font`'s API.
///
/// The three properties that made the earlier leaf-to-leaf edges acceptable
/// hold here, and the third of them is what makes the direction safe. It
/// points **sideways to a leaf** rather than upward, so the layering is not
/// inverted. It **cannot cycle**: `tinker-pdf-font` depends on
/// `tinker-pdf-filters`, `tinker-pdf-filters` on nothing, and neither has any
/// reason to know that shaping exists — an edge into a subtree with no path
/// back is a tree, whatever else it is. And a sibling workspace crate is not a
/// third-party dependency, so ruling 3 and CONTRIBUTING rule 1 are untouched:
/// setting Arabic adds no crate from outside this repository.
///
/// It is a leaf on ruling 8's definition rather than on any list: face table
/// bytes and glyph indices in, glyph indices and six integers out. There is no
/// PDF vocabulary in its API and no CSS vocabulary either — the consumers in
/// milestones 6 to 8 convert at their own boundaries.
/// **`cos -> pki` is the ninth amendment, and it is not a leaf-to-leaf edge
/// at all** — it is the same shape as `cos -> font`, which this file already
/// argues for, applied to a second leaf.
///
/// ISO 32000-1 7.6.5's public-key security handler derives its file key from a
/// seed sealed inside a CMS `EnvelopedData` in `/Recipients`. Two facts decide
/// where that lives. A security handler is `tinker-pdf-cos`'s charter: it owns
/// `/Encrypt`, `security.rs`, and the decryptor a document installs. And an
/// `EnvelopedData` is DER, which is `tinker-pdf-pki`'s, for the reasons the
/// seventh amendment gives about how structure-walking and arithmetic fail
/// differently.
///
/// The alternative was putting the handler in the facade, which already
/// depends on both. It was rejected on what it would have cost: installing a
/// decryptor is `CosDocument`'s own operation, so a facade-level handler needs
/// `set_decryptor_with_key` to become public — and a public "install this
/// decryptor" on an opened document is a hole with no floor under it, offered
/// so that a dependency edge could be avoided. An edge is cheaper than a
/// footgun.
///
/// It points downward from a non-leaf to a leaf and cannot cycle, because
/// `pki` depends only on `crypto` and `crypto` on nothing.
/// **`svg -> xml`, `svg -> css` and `svg -> math` are the tenth amendment**,
/// and it is the first entry here with three edges. Each one answers a
/// question the others do not, which is why none of them collapses into
/// another.
///
/// `xml`, because an SVG *is* XML and there is one XML parser in this tree.
/// Taking it also inherits what that parser refuses by name — `<!DOCTYPE` with
/// an internal subset, before one byte past it is read — and an SVG is the
/// document type in this repository a caller is most likely to be handed by a
/// stranger, since a book's cover page is somebody else's file. A second
/// parser here would be a second answer to the entity-expansion question, and
/// `deny.toml` already records that reasoning against `html5ever`.
///
/// `css`, for the tokenizer and the colour grammar. An SVG carries
/// presentation attributes, `style=""` and `<style>` elements, and all three
/// are CSS values. What is deliberately **not** taken is `ComputedStyle`: its
/// forty-seven fields are HTML's property set and an SVG wants a different
/// dozen, so this crate resolves its own. The edge buys the parsing and not
/// the model, which is the distinction the sixth amendment drew when
/// `tinker-pdf-layout` took the same edge for the opposite half.
///
/// `math`, and this one is ruling 4 rather than convenience. SVG 1.1 F.6.5's
/// endpoint-to-centre conversion for the elliptical-arc command needs `cos`,
/// `sin` and an `atan2`, and a platform transcendental on a path that decides
/// where ink lands is exactly what `cargo xtask libm` fails a build over. The
/// alternative considered and rejected was refusing `A` with a non-zero
/// x-axis-rotation, which avoids the edge at the price of being unable to read
/// a rotated ellipse that every drawing program emits. **The sixth amendment
/// predicted this edge for `tinker-pdf-layout` and was wrong there** — nothing
/// in a box model is transcendental — so it is worth saying why it is right
/// here: a box has axes and an arc has an angle.
///
/// It is a leaf on ruling 8's definition rather than on its shape: bytes and a
/// plain limits struct in, a display list of plain structs out. Markup in,
/// geometry out, with no PDF vocabulary anywhere — the caller that turns a
/// `Scene` into content-stream operators is the facade.
///
/// The direction is safe for the third amendment's reasons. All three edges
/// point **down to leaves**, and none of `xml`, `css` or `math` has any reason
/// to know that SVG exists, so there is no path back.
///
/// **`archive -> filters` is the eleventh amendment, and it is the eighth
/// leaf-to-leaf edge.** The edge itself is the third copy of an argument this
/// file has already made twice — `font -> filters` and `zip -> filters` — so
/// what needs writing down is not the edge. It is the crate: **why
/// `tinker-pdf-archive` exists at all instead of three modules inside
/// `tinker-pdf-zip`.**
///
/// The answer is a measurement rather than a preference.
/// `tinker_pdf_zip::Archive::read` returns a `Cow` and hands a **stored entry
/// back borrowed**, copied nowhere, and that crate's own test suite pins it
/// with the reason attached: *the moment this copies, a 3.6 GB peak comes
/// back.* The comic path places image bytes into a PDF stream verbatim, so a
/// copy per entry is a copy of the whole archive, and a 200-page scan is the
/// size at which that stops being a detail.
///
/// tar keeps the property and strengthens it — every entry is a contiguous
/// byte range of the input, so `tar::Archive::read` returns a plain `&[u8]`
/// with no `Cow` at all. **7z cannot have it.** A solid block decodes many
/// files from one LZMA stream, so there is no range in the input that is any
/// one file and the read must return owned bytes in the general case. A trait
/// unifying all four containers would therefore have to return the weakest
/// signature of the four, which deletes the exact property that ZIP test
/// exists to hold — in the crate that has it, to give four unrelated readers
/// one name.
///
/// So there is no trait, and the two crates stay two. `tinker-pdf-zip`'s
/// charter is recorded twice as APPNOTE 6.3.10 and nothing else
/// (`docs/architecture.md`, and ruling 8's own example), and a crate whose
/// charter names one specification is not the place to put three more.
///
/// What the new crate is instead: **one crate, three modules, three error
/// enums, three entry types, and no trait over them.** What tar, 7z and RAR
/// share is a negative — the archive containers that are not ZIP — which is
/// weaker than `filters`' "decoders" and is honestly weaker. It is still real,
/// and it buys one node and one edge here instead of three of each. The
/// failure it avoids is visible one layer up and is why the rule is written
/// into the crate's own header: `tinker_pdf::ArchiveRefusal` is a
/// twenty-variant union of three formats' vocabularies of which only seven are
/// reachable from a comic archive, because three formats were once given one
/// enum to fail through.
///
/// The edge points down into `filters` for two things and no third: CRC-32,
/// which 7z and RAR both record per file and which is the whole of this
/// crate's verification argument, and `inflate_raw`, because 7z method 040108
/// is RFC 1951 with no wrapper exactly as ZIP method 8 is. It cannot cycle,
/// because `filters` depends on nothing but `pool`, which depends on nothing.
///
/// **`font -> font-cjk-jp`, `font-cjk-cn`, `font-cjk-tw` and `font-cjk-kr`
/// are the fifteenth amendment**, and the four crates they point at hold no
/// code worth the name: each is one region's CJK fallback face, Source Han
/// Sans in WOFF2, as one `static`, beside the OFL text the face travels with.
/// They are crates rather than files under `font`'s `data/` for one reason,
/// and it is crates.io's: the four faces together pass `CRATES_IO_CEILING`,
/// so ruling 23 answers FT-01.8 with a crate a region
/// (`docs/design/fallback-faces.md`, "Where the faces live").
///
/// They are leaves on ruling 8's definition, bytes and nothing else, and the
/// edges are optional ones behind `cjk-fonts`, so a build without the feature
/// does not link them. Each points down into a crate with nothing under it,
/// so none can cycle, and `font` is the one crate that reads the bytes: it
/// decodes them through its own `woff.rs`, so no crate above it learns that
/// the faces live anywhere else.
///
/// **`layout -> unicode` and `cos -> unicode` are the sixteenth amendment**,
/// and the crate they point at is the twentieth leaf: UAX #14's line breaking,
/// UAX #29's extended grapheme clusters, and the Unicode Character Database
/// tables they read, which until then were modules of `tinker-pdf-layout`.
/// They moved because a second crate needs them. `tinker-pdf-cos` builds a
/// free text annotation's appearance (12.5.6.6) and wraps its `/Contents`
/// inside the box, and wrapping it right is the same two questions a book's
/// lines ask — where UAX #14 lets a line break, and where a word wider than
/// the box may be cut without parting a letter from its marks, a Hangul
/// syllable from its jamo or a flag from its other half. `cos` may not depend
/// on `layout`, which is a CSS layout engine above the CSS crate, and the two
/// had no crate below both; so the algorithms, their vendored data and their
/// two conformance files went down into a leaf of their own rather than into
/// a second copy one crate over. The content crate's own UCD tree is the
/// precedent this does not follow: it holds UAX #29's *word* boundaries,
/// which nothing else asks, where these are asked by two crates.
///
/// It is a leaf on ruling 8's definition: text and plain parameters in, byte
/// offsets and property values out, with no PDF, CSS or font vocabulary —
/// `css-text-3`'s `line-break` and `word-break` values are written in it as
/// UAX #14's tailorings, and `tinker-pdf-layout` converts the computed ones
/// at its own boundary, `style::consume`. It depends on nothing, so neither
/// edge can cycle; both point down into it, which ruling 8 allows without
/// argument; and `layout` re-exports the three modules, so every path to
/// them through it is what it was.
///
/// **`font -> font-fallback-scripts`, `-scripts-limited`, `-scripts-historic`,
/// `-emoji`, `-math`, `-music` and `-symbols` are the seventeenth amendment**,
/// the fifteenth's shape for FT-02's faces: each crate is one fallback
/// group's Noto faces in WOFF2, as one `static`, beside the OFL text they
/// travel with. A group is a crate rather than a tree under `font`'s `data/`
/// because each group is a feature of its own, an opt-in profile's data
/// (ruling 19, `docs/design/fallback-faces.md`, "The storage form, and where
/// the faces live"), so a build carries a group whole or not at all; and every
/// group's faces are under `CRATES_IO_CEILING`, so none is split.
///
/// They are leaves on ruling 8's definition, bytes and nothing else, and the
/// edges are optional ones behind each group's feature, so a build without
/// the feature does not link the crate. Each points down into a crate with
/// nothing under it, so none can cycle, and `font` is the one crate that
/// reads the bytes, through its own `woff.rs`.
const ALLOWED: &[(&str, &[&str])] = &[
    // The bottom: nothing at all, internal or otherwise.
    ("tinker-pdf-math", &[]),
    // Leaves: nothing internal beyond the maths — and the pool. Row P-10: a
    // JPEG 2000 decode hands its code-blocks to an executor beside its
    // request (`docs/design/parallelism.md`, "JPEG 2000: P-10's seam"),
    // which the facade fills with the caller's `Parallelism` and a test with
    // its own threads. The edge goes down into a leaf with nothing under it,
    // which ruling 8 allows without argument, and the pool learns nothing of
    // what it schedules.
    ("tinker-pdf-filters", &["tinker-pdf-pool"]),
    ("tinker-pdf-crypto", &[]),
    // And the four CJK fallback faces, a crate a region behind `cjk-fonts`,
    // and the seven fallback groups' faces, a crate a group behind its
    // feature. See the fifteenth and seventeenth amendments above.
    (
        "tinker-pdf-font",
        &[
            "tinker-pdf-filters",
            "tinker-pdf-font-cjk-jp",
            "tinker-pdf-font-cjk-cn",
            "tinker-pdf-font-cjk-tw",
            "tinker-pdf-font-cjk-kr",
            "tinker-pdf-font-fallback-scripts",
            "tinker-pdf-font-fallback-scripts-limited",
            "tinker-pdf-font-fallback-scripts-historic",
            "tinker-pdf-font-fallback-emoji",
            "tinker-pdf-font-fallback-math",
            "tinker-pdf-font-fallback-music",
            "tinker-pdf-font-fallback-symbols",
        ],
    ),
    // The fourth leaf-to-leaf edge: ASN.1 is structure walking on hostile
    // bytes, `crypto` is vector-gated arithmetic, and they are reviewed and
    // fuzzed differently. See the seventh amendment above.
    ("tinker-pdf-pki", &["tinker-pdf-crypto"]),
    ("tinker-pdf-zip", &["tinker-pdf-filters"]),
    // The fourteenth leaf, and the eighth leaf-to-leaf edge. A second
    // archive crate rather than three more modules in `tinker-pdf-zip`,
    // because that crate hands a stored entry back **borrowed** and a 7z solid
    // block cannot. See the eleventh amendment above.
    //
    // Filed here next to `zip` because that is where it is read from, but
    // numbered last: the ordinals in this table are positions in
    // `docs/architecture.md`'s leaf list, and inserting into the middle of
    // that list renumbers every comment below.
    ("tinker-pdf-archive", &["tinker-pdf-filters"]),
    // The fifteenth leaf, and one more with no internal dependency at all:
    // the engine's own thread pool (row P-15, `docs/design/parallelism.md`).
    // It takes closures and plain values and returns values, so the writer
    // and a decoder take it as a parameter without learning anything of the
    // facade, and with nothing under it no edge into it can cycle. Filed
    // after `archive` for the same reason `archive` is filed where it is: the
    // ordinal is its position in `docs/architecture.md`'s leaf list.
    ("tinker-pdf-pool", &[]),
    // The sixteenth to the nineteenth leaves, with nothing internal under
    // them: the CJK fallback faces, one region's Source Han Sans each, as a
    // `static` of WOFF2 bytes. See the fifteenth amendment above.
    ("tinker-pdf-font-cjk-jp", &[]),
    ("tinker-pdf-font-cjk-cn", &[]),
    ("tinker-pdf-font-cjk-tw", &[]),
    ("tinker-pdf-font-cjk-kr", &[]),
    // The twentieth leaf, with nothing internal under it: UAX #14, UAX #29
    // and the UCD tables they read, below both `layout` and `cos`, which
    // break text by them. See the sixteenth amendment above.
    ("tinker-pdf-unicode", &[]),
    // The twenty-first to the twenty-seventh leaves, with nothing internal
    // under them: the fallback groups' faces, one group's Noto faces each, as
    // a `static` of WOFF2 bytes. See the seventeenth amendment above.
    ("tinker-pdf-font-fallback-scripts", &[]),
    ("tinker-pdf-font-fallback-scripts-limited", &[]),
    ("tinker-pdf-font-fallback-scripts-historic", &[]),
    ("tinker-pdf-font-fallback-emoji", &[]),
    ("tinker-pdf-font-fallback-math", &[]),
    ("tinker-pdf-font-fallback-music", &[]),
    ("tinker-pdf-font-fallback-symbols", &[]),
    // The twenty-eighth leaf, with nothing internal under it: the barcode
    // symbologies (row ED-49, `docs/design/barcodes.md`). Data in and modules
    // out, in whole numbers of a stated unit, so it takes no edge to the
    // maths either; what draws a symbol is above it.
    ("tinker-pdf-barcode", &[]),
    // The twenty-ninth: 3D artwork (row AN-11a, `docs/design/3d.md`). A
    // stream's bytes in and a scene out; the dictionaries round the stream, and
    // the page, are the facade's. The edge is to the pinned maths (ruling 4): a
    // mesh's updates give each normal as a difference from one that is worked
    // out along great circles, so its sines decide what a mesh holds.
    ("tinker-pdf-3d", &["tinker-pdf-math"]),
    // The thirtieth: optical character recognition (tier OC, `docs/design/ocr.md`). A
    // picture's samples in, boxes, angles, text and confidences out; what a page is, and
    // what is made of the words, is the facade's. The edge is to the pinned maths (ruling
    // 4): a page's skew and a recogniser's activations are transcendental, and a word that
    // is read has to be the same word on every target.
    ("tinker-pdf-ocr", &["tinker-pdf-math"]),
    // The eighth leaf, and the first with nothing under it since `crypto`.
    ("tinker-pdf-xml", &[]),
    // The ninth, and the fourth crate here with no internal dependency at all.
    // The empty list is what makes the compile-time proof of decision 5
    // possible; see the fifth amendment above.
    ("tinker-pdf-css", &[]),
    // The tenth, and the third leaf-to-leaf edge. **Not** `tinker-pdf-math`,
    // which gap 31's plan predicted and milestone 7 answered: nothing here is
    // transcendental. See the sixth amendment above.
    (
        "tinker-pdf-layout",
        &["tinker-pdf-css", "tinker-pdf-unicode"],
    ),
    // The eleventh, and the fourth leaf-to-leaf edge. It takes the sfnt table
    // directory and nothing else; the OpenType Layout tables are parsed here
    // rather than in `font` because that crate's charter is the tables
    // metrics need. See the eighth amendment above.
    ("tinker-pdf-shape", &["tinker-pdf-font"]),
    // The thirteenth leaf, and the only one here with three edges. See the
    // tenth amendment above.
    (
        "tinker-pdf-svg",
        &["tinker-pdf-xml", "tinker-pdf-css", "tinker-pdf-math"],
    ),
    ("tinker-pdf-color", &["tinker-pdf-math"]),
    // The sixth leaf-to-leaf edge, and the fourteenth amendment. A `/Lab`
    // transparency group composites in Lab (11.4.7), so `Canvas` needs a
    // buffer whose components are `L*a*b*` and therefore needs to put an sRGB
    // colour *into* that space and read one back out.
    //
    // The alternative was to copy the two XYZ matrices into this crate, and
    // this repository has already watched that pair drift apart once when it
    // existed in two places -- `tinker-pdf-color`'s own comment records it.
    // Ruling 8 admits a leaf-to-leaf edge; a duplicated constant is what it
    // does not admit.
    (
        "tinker-pdf-raster",
        &["tinker-pdf-math", "tinker-pdf-color"],
    ),
    // File syntax and the object model.
    (
        "tinker-pdf-cos",
        &[
            "tinker-pdf-filters",
            "tinker-pdf-crypto",
            "tinker-pdf-font",
            // The public-key security handler's envelope is DER. See the
            // ninth amendment above.
            "tinker-pdf-pki",
            // Shaping milestone 8, and the argument is worth writing out
            // because the obvious alternative was tried on paper first.
            //
            // `src/fill.rs` builds a text field's appearance stream (12.7.4.3)
            // from the field's own `/V`. It is the **only** producing path in
            // this tree whose entry point takes a string and no glyphs:
            // `build.rs`'s `glyph_run` takes glyphs a caller positioned, which
            // is exactly why milestone 7 wired shaping in above this crate and
            // added no edge at all. `DocumentEditor::set_field_value(name,
            // value)` has nowhere to put such a seam.
            //
            // The alternative considered and rejected: a `dyn Shaper` on
            // `DocumentEditor`, supplied from the facade. It fails on its own
            // terms twice. The facade **re-exports** `DocumentEditor`
            // verbatim rather than wrapping it, so a seam only the facade
            // filled would leave `tinker_pdf_cos::DocumentEditor` — a
            // published crate's public API — still writing `?` for Arabic
            // while the identical re-export did not: two answers to one
            // question, which is the failure `metrics.rs` argues against by
            // name. And a seam the *caller* fills leaves the default broken,
            // which is the whole defect milestone 8 exists to close.
            //
            // What the edge does not cost: it points down into a leaf, the
            // direction ruling 8 allows without argument, and this crate hands
            // it face bytes and a `&str`, so `tinker-pdf-shape` learns no PDF
            // vocabulary. The reading half of the non-goal stays structural
            // rather than merely stated: `tinker-pdf-content` and
            // `tinker-pdf-render` have no edge to it, and this crate does not
            // interpret content streams at all — the only text it *writes* is
            // an appearance it built itself, and the only text it reads is a
            // string in an object.
            "tinker-pdf-shape",
            // Row P-15. The writer compresses the streams a save carries side
            // by side on the engine's own pool when `WriteOptions::parallelism`
            // asks for threads. The edge goes down into a leaf with nothing
            // under it, which ruling 8 allows without argument, and the pool
            // learns nothing of what it compresses.
            "tinker-pdf-pool",
            // A free text annotation's appearance wraps its `/Contents` where
            // UAX #14 allows and breaks an overlong word between UAX #29's
            // units. See the sixteenth amendment above.
            "tinker-pdf-unicode",
            // The builder's arcs and sectors: an angle's sine and cosine by
            // the pinned functions, so that a path is the same operators on
            // every target (ruling 4). An edge into the bottom of the graph
            // needs no argument.
            "tinker-pdf-math",
        ],
    ),
    // Content interpretation emits to a `Device`; it never rasterizes. The
    // maths is hOCR's `textangle`, a word-box line's baseline angle by the
    // pinned `atan2`, since this crate is a pixel path for `cargo xtask libm`
    // (ruling 4); an edge into the bottom of the graph needs no argument.
    (
        "tinker-pdf-content",
        &[
            "tinker-pdf-cos",
            "tinker-pdf-font",
            "tinker-pdf-color",
            "tinker-pdf-math",
        ],
    ),
    (
        "tinker-pdf-render",
        &[
            "tinker-pdf-content",
            "tinker-pdf-raster",
            "tinker-pdf-font",
            "tinker-pdf-color",
        ],
    ),
    // The facade may reach anything; it is what users depend on.
    (
        "tinker-pdf",
        &[
            "tinker-pdf-cos",
            "tinker-pdf-font",
            "tinker-pdf-crypto",
            "tinker-pdf-content",
            "tinker-pdf-render",
            "tinker-pdf-raster",
            "tinker-pdf-filters",
            "tinker-pdf-color",
            "tinker-pdf-zip",
            // Tier 4's W-ARCHIVE lane. `src/cbz.rs` reads a `.cbt`, a `.cb7`
            // and a `.cbr` through it, and the facade is where the four
            // containers converge because deciding what a page *is* needs
            // document types and a leaf may not have them (ruling 8). The edge
            // goes down into a leaf, which ruling 8 allows without argument.
            "tinker-pdf-archive",
            "tinker-pdf-xml",
            "tinker-pdf-css",
            "tinker-pdf-layout",
            // Tier 4's SVG lane, milestone 7. `src/epub/svg.rs` turns a
            // `Scene` into content-stream operators, which is what makes an
            // SVG spine item a page that draws. The edge goes down into a
            // leaf, which ruling 8 allows without argument — and it is the
            // facade rather than the leaf that knows what a PDF operator is,
            // which is the whole reason the seam is here.
            "tinker-pdf-svg",
            // Signatures milestone 3. The facade is where a signature verdict
            // is assembled (milestone 6), so it is the one crate that must be
            // able to turn a `/Contents` blob into a `SignedData` — and the
            // edge goes *down* into a leaf, which is the direction ruling 8
            // allows without argument. What needed the argument was the other
            // half: `tinker-pdf-pki` still has no PDF vocabulary and still
            // does not know what a document is, so adding this edge did not
            // buy the leaf a reason to acquire one.
            "tinker-pdf-pki",
            // Shaping milestone 6. The facade is where a *producing* path
            // meets a face: `BookMetrics` implements the layout crate's
            // `Shaper` seam over a book's own `@font-face` faces, and
            // `DocumentBuilder::glyph_run` writes what comes back. The edge
            // goes down into a leaf, which ruling 8 allows without argument,
            // and the direction matters: `tinker-pdf-layout` gains **no** edge
            // for this, because the trait is plain structs and `f64` and a
            // leaf that had acquired a shaper would have stopped being one.
            //
            // Nothing in `tinker-pdf-render` reaches it. Shaping while
            // *reading* a PDF stays the permanent non-goal it was — the
            // producer positioned every glyph and re-shaping them would be
            // wrong — and `docs/features/fonts.md` keeps that row.
            "tinker-pdf-shape",
            // Row P-15. `src/parallel.rs`'s page walks run their pages on the
            // engine's own pool, `Parallelism::Serial` unless a caller asks
            // (ruling 23's answer to H-16). The edge goes down into a leaf with
            // nothing under it, which ruling 8 allows without argument.
            "tinker-pdf-pool",
            // ED-49. `src/barcode.rs` draws the symbols the barcode crate
            // encodes on a builder's page. The edge goes down into a leaf with
            // nothing under it, which ruling 8 allows without argument.
            "tinker-pdf-barcode",
            // AN-11a. `src/three_d.rs` hands the stream of a 3D annotation to
            // the crate that reads it, and its caller the scene it gives. The
            // edge goes down into a leaf with nothing under it but the maths,
            // which ruling 8 allows without argument.
            "tinker-pdf-3d",
            // FT-14.3. Metric matching shears a substituted face by its
            // descriptor's italic angle, and the shear decides where a glyph's
            // ink lands, so its tangent is the pinned one (ruling 4). An edge
            // into the bottom of the graph needs no argument.
            "tinker-pdf-math",
        ],
    ),
    // Ruling 11: bindings sit on the facade only, and on the one crate beside
    // it the ruling names: the host's system-font provider (H-24), which
    // `tpdf_document_use_system_fonts` installs. It is published, after the
    // facade and before this crate.
    //
    // What crosses crosses as a tree of nodes, which `tinker-pdf-values` takes
    // the facade's values apart into and puts together from for all three that
    // are written in Rust. It is on the facade alone and holds no item, no
    // logic and no default of its own (`docs/design/bindings-write.md`), so an
    // edge to it reaches nothing below the facade.
    ("tinker-pdf-values", &["tinker-pdf"]),
    (
        "tinker-pdf-ffi",
        &["tinker-pdf", "tinker-pdf-sysfonts", "tinker-pdf-values"],
    ),
];

/// Crates outside `crates/` and the internal edges each may have, by path from
/// the repository root.
///
/// Paths rather than bare names because `xtask` does not live under `tools/`.
/// It was listed as `"xtask"` and looked for at `tools/xtask/Cargo.toml`,
/// which does not exist, so the manifest read failed, the loop moved on, and
/// xtask's own dependencies were never checked at all — by a check whose
/// entire purpose is that the compiler cannot do this.
///
/// Crates outside `crates/`, and the internal edges each may have.
///
/// The rule is "the facade only", and it exists so that a tool exercises what
/// a user gets rather than reaching past the API into an implementation
/// detail. `xtask` is the one exception and it is spelled out rather than
/// waved through: it is not a tool users get, it is repository automation, and
/// it is the *only* thing here that never touches a PDF. What it needs from
/// the workspace is a SHA-256 to verify a fetched corpus archive against the
/// digit string in the lock, and taking a third-party one — or writing a
/// second one — in a project premised on implementing its own primitives would
/// be the wrong way round twice over.
///
/// It deliberately does not depend on `tinker-pdf`. `cargo xtask check` reads
/// manifests and counts lines; making it link the engine would put a full
/// engine build in front of every dependency-graph check, and the corpus
/// runner does not need it either, because it spawns `tpdf` rather than
/// opening documents itself.
const TOOLS: &[(&str, &[&str])] = &[
    ("tools/pdfcmp", &["tinker-pdf"]),
    // `--fonts system` installs the host's system-font provider (H-24).
    ("tools/tpdf", &["tinker-pdf", "tinker-pdf-sysfonts"]),
    // The service build's check reads its seed archives through the
    // repository's own ZIP reader, and its tests write them with
    // `tinker_pdf_filters::crc32`, the CRC-32 that reader checks.
    (
        "xtask",
        &["tinker-pdf-crypto", "tinker-pdf-zip", "tinker-pdf-filters"],
    ),
    // Ruling 11: a binding projects the facade and reaches nothing below it.
    // Python, over the facade rather than the C ABI, projects the host's
    // system-font provider beside it, the one other crate the ruling names
    // (H-24); JavaScript's target has no font directory (NG-08). Both make
    // their values of the nodes `tinker-pdf-values` has, as the C ABI does.
    ("bindings/js", &["tinker-pdf", "tinker-pdf-values"]),
    (
        "bindings/python",
        &["tinker-pdf", "tinker-pdf-sysfonts", "tinker-pdf-values"],
    ),
    // The host's system-font provider (H-24): outside the engine crates, on
    // the facade alone, so it describes a face through what a user gets.
    ("tools/sysfonts", &["tinker-pdf"]),
];

/// Prints a task's outcome and turns it into an exit code.
fn report(task: &str, outcome: Result<(), Vec<String>>) -> ExitCode {
    match outcome {
        Ok(()) => {
            println!("{task}: ok");
            ExitCode::SUCCESS
        }
        Err(problems) => {
            for problem in &problems {
                eprintln!("{task}: {problem}");
            }
            eprintln!("{task}: {} problem(s)", problems.len());
            ExitCode::FAILURE
        }
    }
}

/// The crates whose output is pixels, and which therefore may not call the
/// platform's transcendental functions.
///
/// Ruling 4 wants byte-identical rendering across targets. `sqrt` and the
/// rounding family are safe — IEEE 754 requires them to be correctly rounded,
/// so every platform agrees. The functions below are not, and glibc, musl,
/// the MSVC runtime, Apple's libm and the wasm shim each round them their own
/// way. `tinker-pdf-math` exists to replace them; this makes sure nobody
/// quietly goes back.
/// **`tinker-pdf-svg` is the fifth, added when it stopped being geometry alone.**
/// Its `Cargo.toml` already argues the `tinker-pdf-math` edge on ruling 4 —
/// F.6.5's endpoint-to-centre conversion needs `cos`, `sin` and an `atan2` and
/// *"a platform transcendental on a path that decides where ink lands is
/// exactly what `cargo xtask libm` fails the build over"*. That sentence was
/// true and this check was not looking, so the rule was a comment rather than a
/// check for as long as the crate had one file in it. It passes on the day it
/// is added, which is the point: a list a crate joins only once it has already
/// broken the rule is a list that ratifies the breakage.
///
/// **`tinker-pdf-font` is the sixth, joining with its TrueType interpreter**
/// (`docs/design/hinting.md`, "`cargo xtask libm`"). A hinted glyph's points
/// are where its pixels land, so the interpreter is a pixel path. Its
/// arithmetic is integer 26.6, and the design's one floating-point step, a
/// unit vector's length, is a `sqrt`, which IEEE 754 rounds correctly. The
/// crate called no transcendental when it joined, so it joined clean.
///
/// **`tinker-pdf-ocr` is the seventh, on the day it was made**
/// (`docs/design/ocr.md`, "The pipeline"). It takes pixels and hands back
/// pixels, and the words it reads off them are as much an output that must not
/// differ by target.
const PIXEL_PATHS: &[&str] = &[
    "tinker-pdf-raster",
    "tinker-pdf-color",
    "tinker-pdf-render",
    "tinker-pdf-content",
    "tinker-pdf-svg",
    "tinker-pdf-font",
    "tinker-pdf-ocr",
];

/// The other crates whose numbers leave the engine, held to the same: what is written into a
/// file, breaks a line or a page, or is told to a caller. A control point or a colour that two
/// targets round apart makes two documents of one, as a pixel makes two pages.
const NUMBER_PATHS: &[&str] = &[
    FACADE,
    "tinker-pdf-3d",
    "tinker-pdf-barcode",
    "tinker-pdf-cos",
    "tinker-pdf-css",
    "tinker-pdf-filters",
    "tinker-pdf-layout",
    "tinker-pdf-shape",
];

/// The crate in which `.cos()` is no cosine: a document hands out its objects under that name.
/// A cosine there is told by the sine beside it.
const FACADE: &str = "tinker-pdf";

/// Method calls that are not correctly rounded, and so differ between
/// platforms. Spelled with the dot so `f.exp()` matches and a local named
/// `exp` does not; [`platform_calls`] looks for `f64::exp` as well.
const FORBIDDEN: &[&str] = &[
    ".sin()",
    ".cos()",
    ".sin_cos()",
    ".tan()",
    ".asin()",
    ".acos()",
    ".atan()",
    ".atan2(",
    ".sinh()",
    ".cosh()",
    ".tanh()",
    ".asinh()",
    ".acosh()",
    ".atanh()",
    ".exp()",
    ".exp2()",
    ".exp_m1()",
    ".ln()",
    ".ln_1p()",
    ".log(",
    ".log2()",
    ".log10()",
    ".powf(",
    ".powi(",
    ".cbrt()",
    ".hypot(",
    ".to_radians()",
    ".to_degrees()",
    ".mul_add(",
];

/// The calls in the shipped code of `text` that a platform rounds in its own way, each with the
/// number of its line. `in_facade` is whether the text is of the [`FACADE`].
///
/// Tests may compare against the platform — that is how the maths crate proves it agrees with
/// one. Only shipped code is bound.
fn platform_calls(text: &str, in_facade: bool) -> Vec<(usize, &'static str)> {
    let shipped = text.split("#[cfg(test)]").next().unwrap_or(text);
    let mut out = Vec::new();
    for (line, code) in shipped.lines().enumerate() {
        let code = code.split("//").next().unwrap_or(code);
        for call in FORBIDDEN.iter().copied() {
            let name = call.trim_matches(|c| "().".contains(c));
            let is_a_method = code.contains(call) && !(in_facade && name == "cos");
            let is_named = ["f64::", "f32::"].iter().any(|of| {
                code.split(of).skip(1).any(|after| {
                    let after = after.strip_prefix(name);
                    after.is_some_and(|after| {
                        !after.starts_with(|c: char| c == '_' || c.is_alphanumeric())
                    })
                })
            });
            if is_a_method || is_named {
                out.push((line + 1, call));
            }
        }
    }
    out
}

/// Whether `file`, a path under a crate's `src`, is a module of its tests: a `tests.rs`, or a
/// file of a folder `tests`.
fn is_of_tests(file: &Path) -> bool {
    file.file_name().is_some_and(|name| name == "tests.rs")
        || file.components().any(|part| part.as_os_str() == "tests")
}

fn check_libm() -> Result<(), Vec<String>> {
    let root = repo_root();
    let mut problems = Vec::new();

    for name in PIXEL_PATHS.iter().chain(NUMBER_PATHS) {
        let mut files = Vec::new();
        collect_rust_files(&root.join("crates").join(name).join("src"), &mut files);

        for file in files {
            let shown = file.strip_prefix(&root).unwrap_or(&file);
            if is_of_tests(shown) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            for (line, call) in platform_calls(&text, *name == FACADE) {
                let shown = shown.display();
                problems.push(format!(
                    "{shown}:{line}: `{call}` is not correctly rounded, so it differs between platforms; use tinker_pdf_math (ruling 4)"
                ));
            }
        }
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Every file permitted to spawn a program, and the reason it may.
///
/// Ruling 13: nothing outside this repository renders, parses, validates or
/// measures a document as evidence. A third-party program may host this code,
/// execute it, fetch bytes for it or generate inputs for it — it may never be
/// the thing that says whether the output is right.
///
/// **The reason is a field, not a comment, and no row opts out.** That is the
/// `bounds_ledger.rs` discipline, for the same reason: a row that opts out of
/// saying why is a row nobody re-reads. Rows below fall into two classes, and
/// the difference is the whole point of this check:
///
/// - **Permanent.** The program supplies or hosts. `curl` and `tar` move
///   bytes this repository then verifies against its own SHA-256; `cargo`
///   builds and publishes; the child the corpus runner spawns is a workspace
///   binary built from the same revision.
/// - **A debt, with a milestone against it.** None remain. The XPS render
///   comparison, the browser and epubcheck were oracles of retired ruling 9,
///   kept until ruling 13's order was met: nothing deleted before the
///   first-party check replacing it existed and had been injection-counted.
///   Each row named the roadmap step that removed it. The four qpdf tests left
///   in step 3 with the strict validator, `xps_mutool.rs` in step 4 with the
///   conservation suite, the browser and epubcheck in step 5 — every row
///   leaving in the same commit as the test it allowed, which is the half of
///   this check that catches a stale allowance. The `DEBT (step N)` spelling
///   stays legal so that a future oracle cannot be filed as a fact of life.
///
/// The check runs both ways. A file that spawns something and is not here is
/// a build failure — that is the boundary. And a row here whose file no
/// longer spawns anything is *also* a failure, because that is what makes an
/// allowance leave in the same commit as the thing it allowed, instead of
/// standing for a year after the debt is paid.
const SPAWNERS: &[(&str, &str)] = &[
    (
        "crates/tinker-pdf-css/tests/unimplemented_property_does_not_build.rs",
        "PERMANENT: spawns `rustc` on a snippet that must fail to compile. It \
         adjudicates nothing about a document — it asks this repository's own \
         compiler whether this repository's own type refuses a state",
    ),
    (
        "crates/tinker-pdf-layout/tests/uncascaded_field_does_not_build.rs",
        "PERMANENT: the same compile-refusal proof for a layout field",
    ),
    (
        "crates/tinker-pdf-cos/tests/display_string_does_not_reach_v.rs",
        "PERMANENT: spawns `rustc` to ask this repository's own compiler \
         whether this repository's own type refuses a state; it adjudicates \
         nothing about a document. The state is a format action's display \
         string reaching `/V` (12.7.3.3), and the four write doors are \
         injected one at a time against the real rlib rather than a copy of \
         the type",
    ),
    (
        "xtask/src/fetch.rs",
        "PERMANENT: `curl`, `tar` and `unzip` fetch and unpack the pinned \
         corpora -- `unzip` since 6 September 2026, because the \
         production corpus is published as a `.zip` and GNU tar does \
         not read one. \
         Supplying, not adjudicating — and nothing fetched is trusted: the \
         archive is verified against this project's own SHA-256 before it is \
         unpacked",
    ),
    (
        "xtask/src/fuzzaudit.rs",
        "PERMANENT: `cargo check` over `fuzz/`, which is its own workspace and          so is stepped past by every `--workspace` command. Build machinery,          which reads no document and adjudicates none",
    ),
    (
        "xtask/src/parts.rs",
        "PERMANENT: `cargo tree` over the facade, which says what crates a build \
         of some of its features has. Build machinery, which reads no document",
    ),
    (
        "xtask/src/remap.rs",
        "PERMANENT: asks `rustc` for its sysroot and commit, which name the \
         toolchain's sources in a release build's remapping. Build machinery, \
         which reads no document",
    ),
    (
        "xtask/src/release.rs",
        "PERMANENT: `cargo`, and the packaging tools, to build and publish. \
         Build machinery, which reads no document",
    ),
    (
        "xtask/src/runner.rs",
        "PERMANENT: spawns the corpus child, which is `tpdf` built from this \
         revision into the same directory as the runner. A workspace binary, \
         resolved as a sibling rather than from PATH for exactly that reason",
    ),
    (
        "xtask/src/corpus.rs",
        "PERMANENT: asks that same sibling `tpdf` what record format it writes, \
         once, before a run spawns it per file. It adjudicates nothing about a \
         document — the question is what this repository's own binary is, and \
         the answer only decides whether to refuse the run",
    ),
    (
        "xtask/src/count.rs",
        "PERMANENT: `git` checks the base and the head out as worktrees of \
         this repository, `cargo` builds each one's release `tpdf` and bench \
         binary, and `valgrind` runs that bench binary in count mode under \
         cachegrind, the host instruction counter ruling 23 admits on the \
         bench machine (H-16). Each builds or executes this repository's own \
         code and adjudicates nothing about a document: a count is the \
         counter's figure for what the bench executed, and holding the \
         head's to the base's is this file's own",
    ),
    (
        "xtask/tests/corpus_diff.rs",
        "PERMANENT: runs this revision's own `xtask` binary, which cargo builds \
         for the test, over two reports the test wrote, to hold what its \
         standard output carries for the script that reads it. It hosts this \
         repository's own code and adjudicates nothing about a document",
    ),
    (
        "crates/tinker-pdf/benches/support/cli.rs",
        "PERMANENT: runs `tpdf`, built from this revision beside the bench \
         binary, as the child of the benchmark set's CLI-marked operations, \
         whose figures include the process. It hosts this repository's own \
         binary and adjudicates nothing: every check on what the child wrote \
         is the bench's own",
    ),
    (
        "crates/tinker-pdf/tests/peak_memory.rs",
        "PERMANENT: re-executes its own test binary, built from this \
         revision, once a case, so that each process performs one operation \
         and its peak resident set is that operation's. It hosts one case a \
         process and adjudicates nothing: the peak is the kernel's figure, \
         and holding it to the committed table is the parent's own",
    ),
    (
        "tools/tpdf/src/doubled_peak.rs",
        "PERMANENT: re-executes `tpdf`'s own unit-test binary, built from \
         this revision, once a generated shape, so that the resident set each \
         child reads is that shape's doubled render's alone. It hosts one \
         shape a process and adjudicates nothing: the resident set is the \
         kernel's figure, and holding the readings to each other is the \
         parent's own",
    ),
    (
        "tools/tpdf/tests/check.rs",
        "PERMANENT: runs this revision's own `tpdf` binary, which cargo builds \
         for the test, over documents this engine wrote and the test damaged, to \
         hold the status that `tpdf check` exits with to the part that is \
         damaged. It hosts this repository's own code and adjudicates nothing: \
         the test knows what it damaged",
    ),
    (
        "tools/tpdf/tests/show.rs",
        "PERMANENT: runs this revision's own `tpdf` binary, which cargo builds \
         for the test, over the documents of `testdata/`, to hold what \
         `tpdf show` prints to what the engine finds at the same paths. It \
         hosts this repository's own code and adjudicates nothing",
    ),
    (
        "tools/tpdf/tests/text_tables.rs",
        "PERMANENT: runs this revision's own `tpdf` binary, which cargo builds \
         for the test, over a document the test wrote, to hold what it prints \
         and the status it exits with. It hosts this repository's own code \
         and adjudicates nothing: what is printed is read back by the test",
    ),
    (
        "tools/tpdf/tests/trace.rs",
        "PERMANENT: runs this revision's own `tpdf` binary, which cargo builds \
         for the test, over the documents of `testdata/`, to hold the trace that \
         it prints to the engine's. It hosts this repository's own code and \
         adjudicates nothing",
    ),
    (
        "tools/tpdf/tests/verbs.rs",
        "PERMANENT: runs this revision's own `tpdf` binary, which cargo builds \
         for the test, once a verb and over no document, to hold the verbs that \
         it lists and runs to the table they are written in. It hosts this \
         repository's own code and adjudicates nothing about a document",
    ),
    (
        "xtask/src/projection/mod.rs",
        "PERMANENT: `rustfmt` lays out the Rust this repository's own generator \
         writes, as the `fmt` gate holds every file to be. Build machinery, \
         which reads no document",
    ),
    (
        "xtask/src/parity.rs",
        "PERMANENT: spawns `cargo`, `cc`, `python`, `node`, `dotnet`, `go`, \
         `ruby` and `java` as *hosts* \
         for this repository's own code. Each loads this engine — as a cargo \
         example, a C library, an installed wheel, an installed npm package, \
         an installed \
         NuGet package — and runs a script this repository wrote. Ruling 13's \
         line is between hosting and adjudicating, and every judgement here is \
         first-party: the bytes are hashed against a number recorded in \
         parity.rs, and each surface re-opens its own artefact through this \
         engine's strict structural validator before reporting one. No \
         third-party program reads, writes or judges a document",
    ),
];

/// Ruling 13's boundary, held by a build failure rather than by habit.
///
/// The rule this enforces is not "do not call `Command::new`". It is that
/// every place this repository starts a program is written down with a reason,
/// in one list, so that adding an outside adjudicator is a diff somebody
/// reviews instead of a line nobody notices. The oracles it is retiring
/// arrived one plausible commit at a time.
///
/// Deliberately a text scan rather than anything cleverer: an `#[ignore]`d
/// test, a `cfg`-ed module and a helper behind three layers of indirection all
/// spawn just as effectively as a plain call, and a check that only sees what
/// compiles on this target is a check with holes on the others.
///
/// **What it does not see, said here rather than discovered later:** Rust is
/// the only language it reads. `bindings/js/demo/verify.mjs` drives a headless
/// browser through Playwright and this check cannot see it — legitimately, as
/// it happens, because that browser *hosts* the wasm demo and reports whether
/// ink landed, which is executing rather than adjudicating. But the reason it
/// passes is a reading of what it does, not a thing this check established,
/// and the same would be true of a `.mjs` that did adjudicate. A gate that
/// covers one language and is described as covering the boundary is the kind
/// of claim ruling 13's own sweep was written to find.
fn check_oracles() -> Result<(), Vec<String>> {
    let root = repo_root();
    let mut problems = Vec::new();

    let mut files = Vec::new();
    for tree in ["crates", "tools", "xtask", "fuzz/fuzz_targets", "bindings"] {
        collect_rust_files(&root.join(tree), &mut files);
    }
    files.sort();

    // Spelled in two pieces so that this function does not match itself. The
    // alternative is to add this file to the allowance list, which would be a
    // lie about what it does — and a scanner that reports its own needle is
    // one nobody trusts the second time.
    let needle = concat!("Command", "::new");

    let mut spawns = Vec::new();
    for file in &files {
        let Ok(text) = std::fs::read_to_string(file) else {
            // Never a silent skip. A file this cannot read is a file this
            // cannot vouch for, and vouching is the entire job.
            problems.push(format!(
                "{}: could not be read, so it cannot be checked",
                shown(&root, file)
            ));
            continue;
        };
        // Comments are stripped so that a doc comment *about* spawning — the
        // one this very function has — does not register as spawning.
        if !text
            .lines()
            .filter_map(|line| line.split("//").next())
            .any(|code| code.contains(needle))
        {
            continue;
        }
        spawns.push(shown(&root, file));
    }

    let allowed: BTreeMap<&str, &str> = SPAWNERS.iter().copied().collect();
    for file in &spawns {
        if !allowed.contains_key(file.as_str()) {
            problems.push(format!(
                "{file}: spawns a program, and ruling 13 says nothing outside \
                 this repository may adjudicate. If it supplies or hosts \
                 rather than adjudicates, add it to `SPAWNERS` in \
                 xtask/src/main.rs with the reason it may",
            ));
        }
    }
    for (file, _) in SPAWNERS {
        if !spawns.iter().any(|found| found == file) {
            problems.push(format!(
                "{file}: is allowed to spawn a program and no longer spawns \
                 one. Remove the row — an allowance that outlives its need is \
                 how the next one gets in",
            ));
        }
    }

    if problems.is_empty() {
        Ok(())
    } else {
        problems.sort();
        Err(problems)
    }
}

/// A path as this repository names it: relative to the root, forward slashes,
/// so a problem reads the same on Windows as in CI.
fn shown(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Vendored data, checked against the two files that are supposed to describe
/// it.
///
/// `cargo deny check licenses` reads the *crate* graph. A directory of text
/// files is not in that graph, so an eight-megabyte BSD-3-Clause asset can sit
/// inside a crate declaring `MIT OR Apache-2.0` and every licence check in the
/// repository passes. That is the code/data distinction, and this is the half
/// of it cargo-deny cannot do.
///
/// Three rules, each of which has been somebody's incident somewhere:
///
/// - a vendored tree that nothing declares — the licence arrives in the
///   repository and no released artefact mentions it;
/// - a declared tree with no licence text beside the data, so the copy is not
///   self-describing once the file it was named in moves;
/// - an SPDX identifier `deny.toml` does not allow, which is the whole point:
///   data the project could not ship must fail the same allowlist a crate
///   licence would.
fn check_vendor() -> Result<(), Vec<String>> {
    let root = repo_root();
    let mut problems = Vec::new();

    let manifest = root.join("THIRDPARTY.md");
    let text = match std::fs::read_to_string(&manifest) {
        Ok(text) => text,
        Err(error) => {
            return Err(vec![format!(
                "THIRDPARTY.md could not be read ({error}); vendored data has \
                 nowhere to be declared"
            )])
        }
    };
    let allowed = allowed_licenses(&root);
    let declared = declared_vendor_trees(&text);

    for (path, spdx) in &declared {
        let dir = root.join(path);
        if !dir.is_dir() {
            problems.push(format!(
                "THIRDPARTY.md declares {path}, which is not a directory"
            ));
            continue;
        }
        if !has_license_file(&dir) {
            problems.push(format!(
                "{path} carries no LICENSE file, so the copy does not describe \
                 its own terms"
            ));
        }
        if !allowed.contains(spdx) {
            problems.push(format!(
                "{path} is {spdx}, which deny.toml does not allow — data is \
                 held to the same allowlist as a crate"
            ));
        }
    }

    for tree in vendor_trees(&root) {
        if !declared.iter().any(|(path, _)| *path == tree) {
            problems.push(format!(
                "{tree} is vendored and not declared in THIRDPARTY.md"
            ));
        }
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Every `crates/<crate>/data/<tree>` directory: one vendored upstream each.
fn vendor_trees(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(crates) = std::fs::read_dir(root.join("crates")) else {
        return out;
    };
    for entry in crates.flatten() {
        let Ok(trees) = std::fs::read_dir(entry.path().join("data")) else {
            continue;
        };
        for tree in trees.flatten() {
            if !tree.path().is_dir() {
                continue;
            }
            if let Ok(rel) = tree.path().strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

fn has_license_file(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("LICENSE")
    })
}

/// The `| path | upstream | SPDX |` rows of THIRDPARTY.md's table.
fn declared_vendor_trees(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().trim_matches('`').trim())
            .collect();
        if cells.len() < 3 {
            continue;
        }
        let (path, spdx) = (cells[0], cells[cells.len() - 1]);
        // The header row and the `---` separator are shaped like data rows.
        if !path.starts_with("crates/") {
            continue;
        }
        out.push((path.to_string(), spdx.to_string()));
    }
    out
}

/// `deny.toml`'s `allow = [...]`, as identifiers.
///
/// Read line by line rather than as TOML for the same reason `package_name`
/// is: adding a dependency in order to check the dependency rules would be
/// its own kind of funny. Entries carry trailing comments, so the identifier
/// is whatever sits inside the quotes.
fn allowed_licenses(root: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(root.join("deny.toml")) else {
        return Vec::new();
    };
    allowed_licenses_in(&text)
}

/// The same reading, over text, so it can be tested on inputs this repository
/// does not happen to contain.
///
/// Split out when the allowlist stopped containing a commented-out entry: the
/// test for "a comment is not an allowance" had been written against
/// `deny.toml`'s own OFL-1.1 line, so the day that line became real the test
/// asserted the project's font policy rather than the parser's behaviour, and
/// failed for the change it should have been indifferent to.
fn allowed_licenses_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_allow = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("allow") && line.contains('[') {
            in_allow = true;
            continue;
        }
        if !in_allow {
            continue;
        }
        if line.starts_with(']') {
            break;
        }
        // A commented-out entry is not an allowance, and this file has one.
        if line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.split_once('"') {
            if let Some((id, _)) = rest.1.split_once('"') {
                out.push(id.to_string());
            }
        }
    }
    out
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every directory a conflict marker could hide in.
///
/// The tree rather than a crate list, because the file that got through was a
/// feature doc: a marker in prose compiles perfectly and reads as a paragraph
/// somebody meant to write.
const CONFLICT_ROOTS: [&str; 7] = [
    "crates", "docs", "fuzz", "xtask", "tools", "bindings", "corpus",
];

/// `cargo xtask conflicts` — no unresolved merge marker is committed.
///
/// This exists because one was. A merge printed four conflicts, the command
/// that ran it truncated the output, two were resolved and two were not, and
/// `git add -A` staged the rest; `crates/tinker-pdf-filters/src/lib.rs` stopped
/// compiling and `docs/features/cbz.md` grew a marker in the middle of a
/// sentence. The compiler caught the first within the minute. **Nothing at all
/// would have caught the second** — `check` does not read prose, and a marker
/// in a paragraph is a paragraph.
///
/// Only `<<<<<<<` and `>>>>>>>` are looked for, each with the space git writes
/// after it. A bare `=======` is deliberately not a marker here: seven equals
/// signs under a line is Markdown's setext H1, and this file's own docs use it.
fn check_conflicts() -> Result<(), Vec<String>> {
    let root = repo_root();
    let mut problems = Vec::new();

    for dir in CONFLICT_ROOTS {
        let mut files = Vec::new();
        collect_text_files(&root.join(dir), &mut files);
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            for (number, line) in text.lines().enumerate() {
                if is_conflict_marker(line) {
                    let shown = file
                        .strip_prefix(&root)
                        .unwrap_or(&file)
                        .display()
                        .to_string();
                    problems.push(format!(
                        "{shown}:{}: an unresolved merge marker",
                        number + 1
                    ));
                }
            }
        }
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Whether a line is one of git's conflict markers.
///
/// The space is load-bearing on both. Git writes `<<<<<<< ` and `>>>>>>> `
/// with a label after them, so the space is always there — and requiring it is
/// what keeps a row of seven angle brackets in an ASCII diagram from being a
/// merge conflict. A bare `=======` is deliberately not a marker: seven equals
/// signs under a line is Markdown's setext H1 and this repository's docs use
/// it, so flagging it would fail on prose that is exactly right.
fn is_conflict_marker(line: &str) -> bool {
    line.starts_with("<<<<<<< ") || line.starts_with(">>>>>>> ")
}

/// Every file worth reading as text, for [`check_conflicts`].
///
/// Extension-led rather than exhaustive: a marker inside a `.png` is not a
/// marker, and reading every byte of the vendored trees to find out would cost
/// more than the check is worth.
fn collect_text_files(dir: &Path, out: &mut Vec<PathBuf>) {
    const TEXT: [&str; 9] = [
        "rs", "toml", "md", "yml", "yaml", "json", "css", "sh", "ps1",
    ];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // `target` is build output and `corpus/cache` is fetched bytes;
            // neither is committed and both are enormous.
            let skip = path
                .file_name()
                .is_some_and(|n| n == "target" || n == "cache" || n == ".git");
            if !skip {
                collect_text_files(&path, out);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| TEXT.contains(&e))
        {
            out.push(path);
        }
    }
}

/// **Every table an engine crate derives is built at first use**, in a
/// `LazyLock`, and none is evaluated at compile time into a `static` or a
/// `const` (P-19.1; `docs/verification.md`, "Tools").
///
/// A table evaluated at compile time is bytes in every binary that links its
/// crate, the wasm module a browser downloads among them; built at first use
/// it costs its loop once a process and nothing in the binary. Every crate
/// under `crates/` is in the wasm or the C ABI, so the check reads them all,
/// a crate added later with them, where a list of crates would let a derived
/// table through in any crate it did not name. It refuses, in every source of
/// every crate, a `static` or `const` whose type is an array — `[T; N]`, a
/// reference to one or a slice, or a `type` alias in its file of one — and
/// whose initialiser is a call, which in a constant is a `const fn`'s, or a
/// block, `const` or not, but for a block of `use` items that ends on the list
/// itself. A table written out as its defining list, a byte string or an
/// included file passes, and so does every constant that is not an array;
/// there is no size under which a derived table is let through and no list of
/// exemptions.
fn check_tables() -> Result<(), Vec<String>> {
    let root = repo_root();
    let mut problems = Vec::new();
    let mut crates: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.join("Cargo.toml").is_file())
                .collect()
        })
        .unwrap_or_default();
    crates.sort();
    if crates.is_empty() {
        problems.push("no crates under crates/ to read".to_string());
    }
    for dir in crates {
        let mut files = Vec::new();
        collect_rust_files(&dir.join("src"), &mut files);
        files.sort();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                problems.push(format!("cannot read {}", file.display()));
                continue;
            };
            let shown = file
                .strip_prefix(&root)
                .unwrap_or(&file)
                .display()
                .to_string();
            for (line, name) in derived_tables(&text) {
                problems.push(format!(
                    "{shown}:{line}: `{name}` is a table evaluated at compile time; build it \
                     in a `LazyLock` at first use and take it once a call, never a byte at a \
                     time (P-19.1)"
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The tables `source` evaluates at compile time, each with its line and its
/// name: [`check_tables`]'s rule, read over the code with its comments taken
/// out.
fn derived_tables(source: &str) -> Vec<(usize, String)> {
    let code = without_comments(source);
    let aliases = array_aliases(&code);
    let mut found = Vec::new();
    let mut offset = 0usize;
    for (number, line) in code.split('\n').enumerate() {
        if let Some((name, after)) = constant_item(line) {
            let rest = code.get(offset + after..).unwrap_or_default();
            let typed = top_level(rest, '=', true).and_then(|equals| {
                let kind = rest.get(..equals)?.trim();
                let value = rest.get(equals + 1..)?;
                let end = top_level(value, ';', false)?;
                Some((kind, value.get(..end)?.trim()))
            });
            if let Some((kind, value)) = typed {
                if is_table(kind, &aliases) && is_derived(value) {
                    found.push((number + 1, name.to_string()));
                }
            }
        }
        offset += line.len() + 1;
    }
    found
}

/// `source` with every `//` and `/* */` comment taken out, its strings, its
/// characters and its line breaks kept, so that a line number means what it
/// did.
fn without_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut at = 0usize;
    let mut depth = 0usize;
    while let Some(&byte) = bytes.get(at) {
        let next = bytes.get(at + 1).copied();
        if depth > 0 {
            if byte == b'*' && next == Some(b'/') {
                depth -= 1;
                at += 2;
            } else if byte == b'/' && next == Some(b'*') {
                depth += 1;
                at += 2;
            } else {
                if byte == b'\n' {
                    out.push('\n');
                }
                at += 1;
            }
            continue;
        }
        if byte == b'/' && next == Some(b'/') {
            at = source[at..].find('\n').map_or(source.len(), |n| at + n);
            continue;
        }
        if byte == b'/' && next == Some(b'*') {
            depth = 1;
            at += 2;
            continue;
        }
        let end = literal_end(source, at).unwrap_or_else(|| {
            // One character, whole: a byte that starts a multi-byte one
            // carries its continuation bytes with it.
            source[at..]
                .chars()
                .next()
                .map_or(at + 1, |c| at + c.len_utf8())
        });
        out.push_str(source.get(at..end).unwrap_or_default());
        at = end;
    }
    out
}

/// Where a string, byte string, raw string or character literal starting at
/// `at` ends, or `None` when none starts there. A lifetime is no literal.
fn literal_end(source: &str, at: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut start = at;
    if bytes.get(start) == Some(&b'b') && matches!(bytes.get(start + 1), Some(b'"' | b'\'' | b'r'))
    {
        start += 1;
    }
    // A literal starts a token: `r` or `b` inside a word is part of it.
    let inside_word = at > 0
        && bytes
            .get(at - 1)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    match bytes.get(start) {
        Some(b'"') => {
            let mut i = start + 1;
            while let Some(&byte) = bytes.get(i) {
                match byte {
                    b'\\' => i += 2,
                    b'"' => return Some(i + 1),
                    _ => i += 1,
                }
            }
            Some(bytes.len())
        }
        Some(b'r') if !inside_word => {
            let hashes = bytes
                .get(start + 1..)?
                .iter()
                .take_while(|&&b| b == b'#')
                .count();
            if bytes.get(start + 1 + hashes) != Some(&b'"') {
                return None;
            }
            let close = format!("\"{}", "#".repeat(hashes));
            let body = start + 2 + hashes;
            Some(
                source
                    .get(body..)?
                    .find(&close)
                    .map_or(bytes.len(), |n| body + n + close.len()),
            )
        }
        Some(b'\'') if !inside_word || start > at => {
            // `'x'`, or an escape such as `'\n'` or `'\u{7F}'`; anything
            // else is a lifetime or a label.
            if bytes.get(start + 1) == Some(&b'\\') {
                let close = source.get(start + 2..)?.find('\'')?;
                Some(start + 2 + close + 1)
            } else {
                let c = source.get(start + 1..)?.chars().next()?;
                let after = start + 1 + c.len_utf8();
                (bytes.get(after) == Some(&b'\'')).then_some(after + 1)
            }
        }
        _ => None,
    }
}

/// The names `code` declares as `type NAME = [...]`: arrays under another
/// name.
fn array_aliases(code: &str) -> Vec<String> {
    code.lines()
        .filter_map(|line| {
            let rest = without_visibility(line.trim_start()).strip_prefix("type ")?;
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let value = rest.split_once('=')?.1.trim_start();
            (!name.is_empty() && value.starts_with('[')).then_some(name)
        })
        .collect()
}

/// `text` past a leading `pub`, `pub(crate)` or other visibility.
fn without_visibility(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("pub") else {
        return text;
    };
    let rest = match rest.strip_prefix('(') {
        Some(inner) => match inner.find(')') {
            Some(close) => &inner[close + 1..],
            None => return text,
        },
        None => rest,
    };
    if rest.starts_with(char::is_whitespace) {
        rest.trim_start()
    } else {
        text
    }
}

/// The name a line's `static` or `const` item declares, and the offset in the
/// line just past the colon before its type; `None` for any other line.
fn constant_item(line: &str) -> Option<(&str, usize)> {
    let trimmed = without_visibility(line.trim_start());
    let rest = trimmed
        .strip_prefix("static")
        .or_else(|| trimmed.strip_prefix("const"))?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let length = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let name = &rest[..length];
    if name.is_empty() || name == "fn" || name == "mut" || name == "unsafe" {
        return None;
    }
    let after = rest[length..].trim_start();
    after.strip_prefix(':')?;
    Some((name, line.len() - after.len() + 1))
}

/// The offset in `text` of the first `stop` outside every bracket, strings
/// and characters skipped, or `None` when a `;` outside them comes first.
///
/// With `angles`, as in a type, `<` and `>` are brackets too, but only where
/// a generic's can stand — outside every `[]`, `()` and `{}` or inside
/// another `<>` — since inside an array's length or a call they are
/// comparisons and shifts, and `1 << 9` there opens nothing; and a `>` after
/// a `-` is an arrow, which closes nothing.
fn top_level(text: &str, stop: char, angles: bool) -> Option<usize> {
    let mut open: Vec<char> = Vec::new();
    let mut previous = ' ';
    let mut at = 0usize;
    while at < text.len() {
        if let Some(end) = literal_end(text, at) {
            at = end;
            previous = ' ';
            continue;
        }
        let c = text[at..].chars().next()?;
        let generic = angles && matches!(open.last(), None | Some('<'));
        match c {
            _ if c == stop && open.is_empty() => return Some(at),
            '(' | '[' | '{' => open.push(c),
            '<' if generic => open.push(c),
            '>' if generic && previous != '-' && open.last() == Some(&'<') => {
                open.pop();
            }
            ')' | ']' | '}' => {
                open.pop();
            }
            ';' if open.is_empty() => return None,
            _ => {}
        }
        previous = c;
        at += c.len_utf8();
    }
    None
}

/// Whether a constant's type is a table: an array, a reference to one or a
/// slice, or one of `aliases`.
fn is_table(kind: &str, aliases: &[String]) -> bool {
    let mut kind = kind.trim();
    if let Some(rest) = kind.strip_prefix('&') {
        kind = rest.trim_start();
        if let Some(lifetime) = kind.strip_prefix('\'') {
            let length = lifetime
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(lifetime.len());
            kind = lifetime[length..].trim_start();
        }
    }
    kind.starts_with('[') || aliases.iter().any(|alias| alias == kind)
}

/// Whether a constant's initialiser derives it: a block, `const` or not, or
/// a call — a path, its turbofish included, then `(` — which in a constant
/// is a `const fn`'s. A macro, a list, a byte string or a dereference is
/// none.
fn is_derived(value: &str) -> bool {
    let value = value.trim_start();
    let mut block = value;
    for keyword in ["const", "unsafe"] {
        if let Some(after) = block.strip_prefix(keyword) {
            if after.trim_start().starts_with('{') {
                block = after.trim_start();
            }
        }
    }
    if block.starts_with('{') {
        return !is_list_with_imports(block);
    }
    let mut rest = value.strip_prefix('&').map_or(value, str::trim_start);
    loop {
        let starts = rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if !starts {
            return false;
        }
        let length = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        rest = rest[length..].trim_start();
        if let Some(generics) = rest.strip_prefix("::<") {
            let Some(close) = top_level(generics, '>', true) else {
                return false;
            };
            rest = generics[close + 1..].trim_start();
        }
        match rest.strip_prefix("::") {
            Some(more) => rest = more.trim_start(),
            None => return rest.starts_with('('),
        }
    }
}

/// Whether `block`, an initialiser that opens with `{`, holds one `use` item
/// or more and then the defining list itself, as
/// `{ use Kind as K; &[(1, K::A)] }`: the block exists only to name the paths
/// the entries are written with, and its value is the list as written. A
/// block of the list alone has no such reason, and stays refused.
fn is_list_with_imports(block: &str) -> bool {
    let Some(inner) = block
        .strip_prefix('{')
        .and_then(|inner| inner.trim_end().strip_suffix('}'))
    else {
        return false;
    };
    let mut rest = inner.trim_start();
    let mut imports = 0;
    while let Some(item) = rest
        .strip_prefix("use")
        .filter(|item| item.starts_with(char::is_whitespace))
    {
        let Some(end) = top_level(item, ';', false) else {
            return false;
        };
        rest = item[end + 1..].trim_start();
        imports += 1;
    }
    if imports == 0 {
        return false;
    }
    let list = rest.trim_end();
    let list = list.strip_prefix('&').map_or(list, str::trim_start);
    list.strip_prefix('[').is_some_and(|items| {
        top_level(items, ']', false).is_some_and(|close| close + 1 == items.len())
    })
}

/// **Every artefact is built under the root's release profile** (P-20.2,
/// ruling 25; `docs/features/bindings.md`).
///
/// Every package is a member of the root workspace, the two bindings among
/// them, and cargo reads a build profile from the workspace root alone: a
/// `[profile]` table in a member's manifest is ignored, with a warning that
/// fails no build. So no member declares one, and the C ABI, the `.wasm` and
/// the wheels are all built under the root's, a table that reads as though it
/// applied to one artefact and does not being refused where it is written.
fn check_profiles() -> Result<(), Vec<String>> {
    let root = repo_root();
    let members = xtask::version::workspace_manifests(&root);
    if members.is_empty() {
        return Err(vec![
            "Cargo.toml lists no member whose manifest could be read".to_string(),
        ]);
    }
    let problems: Vec<String> = members
        .iter()
        .flat_map(|(member, manifest)| member_profile_problems(member, manifest))
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Each build profile table the manifest of `member`, a workspace member,
/// declares, its `[profile.*]` sub-tables among them, by the manifest and the
/// table.
fn member_profile_problems(member: &str, manifest: &str) -> Vec<String> {
    manifest
        .lines()
        .map(|line| toml_code(line).trim())
        .filter(|line| line.starts_with('[') && !line.starts_with("[["))
        .map(|line| {
            line.trim_start_matches('[')
                .trim_end_matches(']')
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
        })
        .filter(|header| header == "profile" || header.starts_with("profile."))
        .map(|header| {
            format!(
                "{member}/Cargo.toml declares [{header}], which cargo ignores: a member is \
                 built under the workspace root's profiles, so the table belongs in the root's \
                 Cargo.toml or nowhere"
            )
        })
        .collect()
}

/// A TOML line before its comment: a `#` outside a quoted string starts one.
fn toml_code(line: &str) -> &str {
    let mut quoted: Option<char> = None;
    for (at, c) in line.char_indices() {
        match (c, quoted) {
            ('"' | '\'', None) => quoted = Some(c),
            (_, Some(open)) if c == open => quoted = None,
            ('#', None) => return &line[..at],
            _ => {}
        }
    }
    line
}

fn check_dag() -> Result<(), Vec<String>> {
    let root = repo_root();
    let crates_dir = root.join("crates");

    let mut problems = Vec::new();
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();

    let entries = match std::fs::read_dir(&crates_dir) {
        Ok(entries) => entries,
        Err(e) => return Err(vec![format!("cannot read {}: {e}", crates_dir.display())]),
    };

    for entry in entries.flatten() {
        let manifest = entry.path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let Some(name) = package_name(&text) else {
            problems.push(format!("{} has no [package] name", manifest.display()));
            continue;
        };
        seen.insert(name, internal_dependencies(&text));
    }

    for (name, deps) in &seen {
        let Some((_, allowed)) = ALLOWED.iter().find(|(n, _)| n == name) else {
            problems.push(format!(
                "{name} is not in the declared graph — add it to ALLOWED with the \
                 reason, or it is an accident"
            ));
            continue;
        };
        for dep in deps {
            if !allowed.contains(&dep.as_str()) {
                problems.push(format!(
                    "{name} -> {dep} is not a declared edge (plan 00, ruling 8)"
                ));
            }
        }
    }

    for (name, _) in ALLOWED {
        if !seen.contains_key(*name) {
            problems.push(format!("{name} is declared but no such crate exists"));
        }
    }

    // The tools and bindings are checked only for the one rule that matters
    // for them: ruling 11 keeps a binding on the facade alone.
    for (tool, allowed) in TOOLS {
        let manifest = root.join(tool).join("Cargo.toml");
        let text = match std::fs::read_to_string(&manifest) {
            Ok(text) => text,
            // Not a skip. A check that quietly passes over what it cannot
            // find is a check that does not run, and this one already spent
            // its whole life doing exactly that to `xtask`.
            Err(error) => {
                problems.push(format!(
                    "{tool}/Cargo.toml could not be read ({error}), so its \
                     dependencies went unchecked"
                ));
                continue;
            }
        };
        for dep in internal_dependencies(&text) {
            if !allowed.contains(&dep.as_str()) {
                problems.push(format!(
                    "{tool} -> {dep} is not one of its declared edges ({}); \
                     tools use the facade, so that they exercise what users get",
                    allowed.join(", ")
                ));
            }
        }
    }

    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call that a platform rounds in its own way is told by its line, as a method and by its
    /// path, in shipped code alone; a document's `cos` is no cosine.
    #[test]
    fn a_call_of_the_platforms_libm_is_told_by_its_line() {
        let text = "let a = x.sqrt().abs(); // not x.sin()\n\
                    let (s, c) = t.sin_cos();\n\
                    let p = f64::powf(x, 2.4) + editor.cos().len() as f64;\n\
                    let e = f64::EPSILON + f64::exp_smooth(x) + xs.map(f32::exp).sum();\n\
                    #[cfg(test)]\n\
                    let q = x.ln();\n";
        let elsewhere = [
            (2, ".sin_cos()"),
            (3, ".cos()"),
            (3, ".powf("),
            (4, ".exp()"),
        ];
        assert_eq!(platform_calls(text, false), elsewhere);
        let facade = [(2, ".sin_cos()"), (3, ".powf("), (4, ".exp()")];
        assert_eq!(platform_calls(text, true), facade);
        assert_eq!(
            platform_calls("let c = f64::cos(x);", true),
            [(1, ".cos()")]
        );
        // A crate is on one of the lists, so that each is read once.
        assert!(PIXEL_PATHS.iter().all(|name| !NUMBER_PATHS.contains(name)));
    }

    /// A crate's tests kept in files of their own are its tests all the same.
    #[test]
    fn a_file_of_tests_is_no_shipped_code() {
        let is_of = |path: &str| is_of_tests(Path::new(path));
        assert!(is_of("crates/tinker-pdf-3d/src/raster/tests.rs"));
        assert!(is_of("crates/tinker-pdf-filters/src/jpx/tests/colour.rs"));
        assert!(!is_of("crates/tinker-pdf/src/geo/georeference.rs"));
        assert!(!is_of("crates/tinker-pdf/src/latest.rs"));
    }

    /// `corpus-run`'s usage text names the timeout `RunArgs::default` sets:
    /// both read [`corpus::DEFAULT_TIMEOUT_SECONDS`], and no placeholder is
    /// left unfilled.
    #[test]
    fn the_usage_text_names_the_default_timeout() {
        let text = usage();
        let seconds = corpus::RunArgs::default().timeout.as_secs();
        assert!(
            text.contains(&format!(
                "seconds per file before the child is killed (default {seconds})"
            )),
            "the usage text does not name the {seconds}-second default"
        );
        assert!(
            !text.contains("{timeout}"),
            "a placeholder is left unfilled"
        );
    }

    /// `fuzz --service-out`'s usage text names the option and the session
    /// timeout the check holds options files to, read from the constant the
    /// check uses, and no placeholder is left unfilled.
    #[test]
    fn the_usage_text_names_the_service_build_check() {
        let text = usage();
        assert!(text.contains("cargo xtask fuzz --service-out DIR"));
        assert!(text.contains(&format!(
            "timeout of {} seconds",
            fuzzservice::SESSION_TIMEOUT_SECONDS
        )));
        assert!(!text.contains("{session}"), "{{session}} is left unfilled");
    }

    /// `bench-count`'s usage text names the task, the directory it checks
    /// the two sides out in and the rise it fails above, both read from the
    /// constants the task uses, and no placeholder is left unfilled.
    #[test]
    fn the_usage_text_names_the_count_gate() {
        let text = usage();
        assert!(text.contains("cargo xtask bench-count --group NAME [--part K/N]"));
        assert!(text.contains(&format!("built under {}, each", count::WORK_DIR)));
        assert!(text.contains(&format!("more than {} % above", count::RISE_PERCENT)));
        for placeholder in ["{work}", "{rise}"] {
            assert!(
                !text.contains(placeholder),
                "{placeholder} is left unfilled"
            );
        }
    }

    /// `doc-examples`' usage text names the task and the list it reads, from
    /// the constant it reads it by.
    #[test]
    fn the_usage_text_names_the_modules_that_owe_examples() {
        let text = usage();
        assert!(text.contains("cargo xtask doc-examples [MODULE...]"));
        assert!(text.contains(doc_examples::OWED));
        assert!(!text.contains("{owed}"), "{{owed}} is left unfilled");
    }

    /// `search-split`'s usage text names the task and its tenth.
    #[test]
    fn the_usage_text_names_the_search_split() {
        let text = usage();
        assert!(text.contains("cargo xtask search-split"));
        assert!(text.contains("within a tenth of their search"));
        assert!((split::TOLERANCE - 0.1).abs() < f64::EPSILON, "a tenth");
    }

    /// `bench-check --wasm`'s usage text names the mode and the three trees
    /// it reads, from the constants it reads them by.
    #[test]
    fn the_usage_text_names_the_wasm_mode_and_its_trees() {
        let text = usage();
        assert!(text.contains("cargo xtask bench-check --wasm"));
        for tree in [bench::NATIVE_TREE, bench::PLAIN_TREE, bench::SIMD_TREE] {
            assert!(text.contains(tree), "the usage text names {tree}");
        }
        for placeholder in ["{native}", "{plain}", "{simd}"] {
            assert!(
                !text.contains(placeholder),
                "{placeholder} is left unfilled"
            );
        }
    }

    /// `bench-check`'s usage text names every relation the committed
    /// baseline holds inside one run, by its floor, the CPU count the one
    /// armed on a count is armed on, and the pinned machine where it is
    /// armed there alone.
    #[test]
    fn the_usage_text_names_every_relation_held_inside_one_run() {
        let root = repo_root();
        let text = std::fs::read_to_string(root.join(bench::BASELINE_PATH))
            .expect("the committed baseline");
        let lists = bench::groups(&text, bench::BASELINE_PATH).expect("it parses");
        let held = bench::in_one_run(&lists, &BTreeMap::new(), &BTreeMap::new(), false);
        assert!(!held.is_empty(), "no relation is held inside one run");
        let text = usage();
        for relation in &held {
            let (bench::Bound::SpeedupAtLeast(floor) | bench::Bound::AtMost(floor)) =
                relation.bound;
            assert!(
                text.contains(&format!("{floor}x")),
                "the usage text does not name `{}`'s floor of {floor}",
                relation.id
            );
            if let Some(cpus) = relation.cpus {
                let named = match cpus {
                    bench::Cpus::Exactly(4) => "four CPUs".to_string(),
                    bench::Cpus::Exactly(other) => format!("{other} CPUs"),
                    bench::Cpus::AtLeast(8) => "eight CPUs or more".to_string(),
                    bench::Cpus::AtLeast(other) => format!("{other} CPUs or more"),
                };
                assert!(
                    text.contains(&named),
                    "the usage text does not name the {named} that arm `{}`",
                    relation.id
                );
            }
            if relation.pinned {
                assert!(
                    text.contains("the pinned machine alone"),
                    "the usage text does not name the pinned machine that arms `{}`",
                    relation.id
                );
            }
        }
    }

    /// The check runs against this repository, which is the point of it.
    ///
    /// Both directions at once: a file that spawns something and is not on
    /// the list fails here, and so does a row on the list whose file has
    /// stopped spawning. The second half is what makes an allowance leave in
    /// the same commit as the oracle it allowed.
    #[test]
    fn this_repository_writes_down_every_program_it_spawns() {
        if let Err(problems) = check_oracles() {
            panic!(
                "ruling 13's boundary has moved:
{problems:#?}"
            );
        }
    }

    /// Every row says why, and says which kind of why.
    ///
    /// The `bounds_ledger.rs` doctrine: a row that opts out of a check is a
    /// row that is not checked. `PERMANENT` means the program supplies or
    /// hosts and stays; `DEBT` means it adjudicates, is on its way out, and
    /// names the roadmap step that removes it. A row that is neither has not
    /// been thought about.
    #[test]
    fn every_spawner_says_why_and_says_which_kind() {
        for (file, reason) in SPAWNERS {
            assert!(
                reason.starts_with("PERMANENT: ") || reason.starts_with("DEBT ("),
                "{file}: a reason must begin `PERMANENT: ` or `DEBT (step N): `, so that a debt cannot be filed as a fact of life: {reason}"
            );
            assert!(
                reason.len() > 40,
                "{file}: `{reason}` does not say enough to be re-read in a year"
            );
        }
    }

    /// A file named twice would let one row be deleted and the allowance
    /// survive, which is precisely the failure the second direction of the
    /// check exists to prevent.
    #[test]
    fn no_spawner_is_listed_twice() {
        let mut seen = std::collections::BTreeSet::new();
        for (file, _) in SPAWNERS {
            assert!(seen.insert(*file), "{file} appears twice in SPAWNERS");
        }
    }

    #[test]
    fn this_repository_obeys_its_own_graph() {
        if let Err(problems) = check_dag() {
            panic!("the declared graph and the manifests disagree:\n{problems:#?}");
        }
    }

    #[test]
    fn a_vendor_row_yields_its_path_and_licence() {
        let text = "| Path | Upstream | SPDX |\n\
                    | --- | --- | --- |\n\
                    | `crates/tinker-pdf-font/data/cmap-resources` | [x](y) | `BSD-3-Clause` |\n";
        assert_eq!(
            declared_vendor_trees(text),
            vec![(
                "crates/tinker-pdf-font/data/cmap-resources".to_string(),
                "BSD-3-Clause".to_string()
            )]
        );
    }

    /// The header and the separator are shaped exactly like data rows, and
    /// prose tables elsewhere in the file are not vendor declarations at all.
    #[test]
    fn only_rows_naming_a_crate_path_are_declarations() {
        let text = "| Data | Source license | Handling |\n| --- | --- | --- |\n\
                    | AGL + AGLFN | BSD-3-Clause | table |\n";
        assert!(declared_vendor_trees(text).is_empty());
    }

    /// A commented-out allowlist entry is not an allowance.
    ///
    /// Reading one as live would let a licence the project has decided against
    /// pass this gate on the strength of a paragraph explaining why it does
    /// not ship — and `deny.toml`'s allowlist is mostly paragraphs.
    #[test]
    fn a_commented_allowlist_entry_does_not_allow() {
        let text = "[licenses]
allow = [
  \"MIT\",
  # \"GPL-3.0\",
                      \"Zlib\",
]
";
        let allowed = allowed_licenses_in(text);
        assert_eq!(allowed, vec!["MIT".to_string(), "Zlib".to_string()]);
    }

    /// And this repository's own allowlist reads as it looks.
    ///
    /// A separate test from the one above, because they answer different
    /// questions: that one is about the parser and stays true whatever is
    /// allowed, this one is about what is allowed and changes when the project
    /// changes its mind. Merging them is how the parser's test came to fail on
    /// the day the fonts arrived.
    #[test]
    fn this_repositorys_allowlist_reads_as_it_looks() {
        let allowed = allowed_licenses(&repo_root());
        for spdx in [
            "MIT",
            "Apache-2.0",
            "BSD-3-Clause",
            "Unicode-3.0",
            "OFL-1.1",
        ] {
            assert!(allowed.contains(&spdx.to_string()), "{spdx}: {allowed:?}");
        }
        assert!(!allowed.iter().any(|id| id.contains("GPL")), "{allowed:?}");
    }

    /// The same rule as the graph check: it runs against this repository.
    #[test]
    fn this_repository_declares_the_data_it_vendors() {
        if let Err(problems) = check_vendor() {
            panic!("vendored data and THIRDPARTY.md disagree:\n{problems:#?}");
        }
    }

    /// **A table a codec derives at compile time is refused**, by its line
    /// and its name: a `static` or `const` array, a reference to one, a
    /// slice or an alias of one, its length a shift or not, initialised by a
    /// `const fn` call — a path, a method or a turbofish, on the item's line
    /// or the next — or by a block, `const` or not: one of the list alone, and
    /// one whose `use` items lead to anything but the list it ends on.
    #[test]
    fn a_derived_static_table_is_refused() {
        let source = r#"//! A codec.

/// One entry a byte.
static TABLE: [u32; 256] = table();

const fn table() -> [u32; 256] {
    [0; 256]
}

pub(crate) const SQUARE: [[i64; 4]; 4] = cosines::<4>();
const DOFFSET: [u32; 25] = {
    let mut out = [0u32; 25];
    out[1] = 1;
    out
};
pub static BYTES: &'static [u8] = &build();
type Codes = [(u16, u8); 30];
const FIXED: Codes = fixed();
const SPLIT: [u8; 4] =
    u32::to_be_bytes(7);
pub(super) const INLINE: [u8; 2] = const { [1, 2] };
const CHAINED: [u8; 8] = Table::<Vec<u8>>::build();
static SLICE: &[u16] = &crate::tables::make(3);
static MODES: [Option<(Mode, u8)>; 1 << MODE_BITS] = mode_table();
static IMPORTED: [u8; 2] = {
    use crate::tables::make;
    make(2)
};
static AFTER: &[u8] = {
    use Kind as K;
    let base = [1, 2];
    &base
};
"#;
        let expected: Vec<(usize, String)> = [
            (4, "TABLE"),
            (10, "SQUARE"),
            (11, "DOFFSET"),
            (16, "BYTES"),
            (18, "FIXED"),
            (19, "SPLIT"),
            (21, "INLINE"),
            (22, "CHAINED"),
            (23, "SLICE"),
            (24, "MODES"),
            (25, "IMPORTED"),
            (29, "AFTER"),
        ]
        .into_iter()
        .map(|(line, name)| (line, name.to_string()))
        .collect();
        assert_eq!(derived_tables(source), expected);
    }

    /// **A table built at first use is admitted**, and so is every constant
    /// the rule does not name: a `LazyLock`, its table's length a shift or
    /// not, a table written out as its list — bare or in a block of `use`
    /// items that name its entries' paths — a byte string, an included file,
    /// a scalar or a struct from a `const fn`, a function pointer, a
    /// compile-time assertion, a thread-local's `const` initialiser, a
    /// `const fn` itself, and anything in a comment or a string.
    #[test]
    fn a_lazily_built_table_is_admitted() {
        let source = r##"//! A codec.

/// `static DOC: [u8; 2] = make();`, in a doc comment.
static TABLE: std::sync::LazyLock<[u32; 256]> = std::sync::LazyLock::new(table);
static KERNEL: LazyLock<Kernel> = LazyLock::new(|| Kernel { k0: 5_793 });
static RUNS: LazyLock<[Run; 1 << RUN_BITS]> = LazyLock::new(|| run_table(&TERM, &MAKEUP));
static BUILD: fn() -> [u8; 4] = make;
const ZIGZAG: [usize; 4] = [0, 1, 8, 16];
const BITS: [u8; 1 << 3] = [0; 1 << 3];
const ZEROS: [u8; 64] = [0; 64];
const ORDER: [usize; 3] =
    [16, 17, 18];
static OVERRIDES: &[(u32, u32, Kind)] = {
    use Kind as K;
    use Kind::{Begin, End};
    &[(0x5B, 0x5B, Begin), (0x5D, 0x5D, End), (0x07EB, 0x07F3, K::Mark([0; 2]))]
};
pub(crate) const SIGNATURE: [u8; 4] = *b"PK\x03\x04";
const DICTIONARY: &[u8] = include_bytes!("dictionary.bin");
static NAMES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/names.bin"));
const CAP: Limits = Limits::new(1 << 20);
const EMPTY: u32 = u32::MAX;
const GDEF: u32 = u32::from_be_bytes(*b"GDEF");
const _: () = {
    assert!(1 < 2);
};
thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
}
const fn table() -> [u32; 256] {
    [0; 256]
}
pub const fn bits() -> u32 {
    3
}
// static OLD: [u32; 256] = table();
/* const GONE: [u8; 4] = { [0; 4] }; */
const TEXT: &str = "static FAKE: [u8; 2] = make();";
const RAW: &str = r#"const FAKE: [u8; 2] = { [0; 2] };"#;
const QUOTE: char = '{';
fn helper<'a>(bytes: &'a [u8]) -> &'a [u8] {
    static_assert(bytes);
    bytes
}
"##;
        assert_eq!(derived_tables(source), Vec::new());
    }

    /// The rule runs against this repository, as the graph check does: every
    /// table an engine crate derives is built at first use.
    #[test]
    fn this_repository_builds_its_derived_tables_at_first_use() {
        if let Err(problems) = check_tables() {
            panic!("a derived table is evaluated at compile time:\n{problems:#?}");
        }
    }

    /// **A member that declares a build profile is refused**, by its manifest
    /// and the table, whatever the table's spacing or comments and whether it
    /// is a profile or one of its sub-tables. A member declaring none passes,
    /// and so does an array of tables or a key that merely names a profile.
    #[test]
    fn a_member_that_declares_a_profile_is_refused() {
        let clean = "[package]\nname = \"a\" # profile.release, in a comment\n\n\
                     [dependencies]\nprofile = \"1\"\n\n[[bench]]\nname = \"profile\"\n";
        assert_eq!(
            member_profile_problems("bindings/js", clean),
            Vec::<String>::new()
        );
        for (manifest, table) in [
            ("[profile.release]\nlto = \"thin\"\n", "profile.release"),
            (
                "[ profile.release ] # the root's\nlto = \"thin\"\n",
                "profile.release",
            ),
            (
                "[profile.dev.build-override]\nopt-level = 2\n",
                "profile.dev.build-override",
            ),
            ("[profile]\nrelease = { lto = \"thin\" }\n", "profile"),
        ] {
            let problems = member_profile_problems("bindings/python", manifest);
            assert_eq!(problems.len(), 1, "{manifest}: {problems:?}");
            assert!(
                problems[0].starts_with(&format!("bindings/python/Cargo.toml declares [{table}]")),
                "{manifest}: {problems:?}"
            );
        }
        // Each table is named on its own.
        let problems = member_profile_problems(
            "crates/tinker-pdf",
            "[profile.release]\nlto = true\n[profile.test]\nopt-level = 1\n",
        );
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    /// The rule runs against this repository: no member declares a build
    /// profile, the two bindings among them.
    #[test]
    fn no_member_of_this_repository_declares_a_profile() {
        if let Err(problems) = check_profiles() {
            panic!("a member declares a build profile:\n{problems:#?}");
        }
    }
}

#[cfg(test)]
mod conflict_tests {
    use super::is_conflict_marker;

    /// The two shapes git writes, and the four that are prose.
    #[test]
    fn a_marker_is_a_marker_and_a_setext_heading_is_not() {
        assert!(is_conflict_marker("<<<<<<< HEAD"));
        assert!(is_conflict_marker(">>>>>>> worktree-agent-abc123"));

        // Markdown's setext H1, which `docs/` uses and which shares the middle
        // marker's bytes exactly. Flagging it would fail on correct prose.
        assert!(!is_conflict_marker("======="));
        assert!(!is_conflict_marker("======================"));
        // No label, so not something git wrote.
        assert!(!is_conflict_marker("<<<<<<<"));
        // Not at the start of the line.
        assert!(!is_conflict_marker("    <<<<<<< HEAD"));
    }
}

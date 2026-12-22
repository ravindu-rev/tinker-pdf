//! One tag, four registries, and a dry run that is the default.
//!
//! Plan 13 specifies the shape — `cargo publish`, then maturin, then
//! wasm-pack, then `dotnet pack`, driven from a tag — and plan 26 specifies
//! the safety property: every step has a dry-run mode and the first exercise
//! of the whole pipeline is a dry run end to end, because **a half-published
//! release cannot be retracted from crates.io**.
//!
//! So the polarity is inverted from the usual. `cargo xtask release` is a dry
//! run; `--execute` is the flag that publishes. A tired operator who types the
//! command without its arguments gets a report, not a release, and there is no
//! spelling of "dry run" that can be forgotten.
//!
//! ## Why the order is not a list somebody maintains
//!
//! crates.io refuses a crate whose path dependency is unpublished, so the
//! Rust crates must go bottom-up. That order is not written down here: it is
//! computed from the manifests by a topological sort, and then *checked*
//! against the same manifests by [`validate_order`]. Both halves exist on
//! purpose. A hand-maintained list goes stale the first time somebody adds an
//! edge — and it fails in the least helpful possible way, halfway through a
//! publish that cannot be undone, with an error naming the crate that came
//! *after* the mistake. Computing it removes the staleness; validating it
//! means a future hand-edit, a sort with a subtle bug, or a `--only` filter
//! that drops something is caught before the first upload rather than after
//! the fifth.
//!
//! ## Why the language packages build against the published facade
//!
//! Plan 26 records the choice and the reason: "building against the workspace
//! keeps a release atomic, building against the published crate proves the
//! published crate works", and it takes the second, for the same reason the
//! tools depend on the facade rather than reaching past it. So the wheel, the
//! npm package and the NuGet package are built after the crates.io stage, from
//! a manifest whose `tinker-pdf` dependency has been switched from a path to a
//! version.
//!
//! In dry-run mode that switch cannot be made — there is nothing on crates.io
//! to switch to — so the pipeline says what it would do instead of pretending
//! it did it. [`Step::registry_note`] carries that text, and every dry run
//! prints it.
//!
//! ## Resumability without a network call
//!
//! Plan 13 asks that re-running a release skip what is already published.
//! There is no registry query here, deliberately: an "is it published?" probe
//! is a second source of truth that can disagree with the first, and it makes
//! the release fail when the network hiccups. Instead the executing path reads
//! the error cargo already gives — crates.io answers a duplicate upload with
//! "already uploaded" — and treats *that one* failure as a completed step.
//! Every other failure halts the chain, which is what plan 13 asks for.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{remap, version};

/// A stage of the release, in the order plan 13 gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The preflight checks. Never publishes anything.
    Preflight,
    /// The Rust crates, bottom-up.
    Crates,
    /// The Python wheel, through maturin.
    Wheel,
    /// The npm package, through wasm-pack.
    Npm,
    /// The NuGet package, through the .NET SDK.
    NuGet,
}

impl Stage {
    /// The name `--only` takes.
    pub fn name(self) -> &'static str {
        match self {
            Stage::Preflight => "preflight",
            Stage::Crates => "crates",
            Stage::Wheel => "wheel",
            Stage::Npm => "npm",
            Stage::NuGet => "nuget",
        }
    }

    fn parse(name: &str) -> Option<Stage> {
        [
            Stage::Preflight,
            Stage::Crates,
            Stage::Wheel,
            Stage::Npm,
            Stage::NuGet,
        ]
        .into_iter()
        .find(|stage| stage.name() == name)
    }
}

/// One command the release would run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Which stage it belongs to.
    pub stage: Stage,
    /// What it is for, in one line.
    pub label: String,
    /// The program and its arguments, as a real run would invoke them.
    pub live: Vec<String>,
    /// The same step with the tool's own dry-run flags, if it has any.
    ///
    /// `None` means the step publishes and has no harmless form, so a dry run
    /// prints it and does not run it. That is the case for every actual upload:
    /// `cargo publish --dry-run` exists, `npm publish --dry-run` exists,
    /// `dotnet nuget push` has none worth trusting, and `maturin publish` has
    /// none at all — for those the dry run substitutes the *build*, which is
    /// the half that can fail for a reason worth knowing about in advance.
    pub dry: Option<Vec<String>>,
    /// Whether the live command uploads to a registry.
    ///
    /// The field exists so a test can state the safety property rather than
    /// infer it: **no step with this set may run its live command in a dry
    /// run.** Preflight and the three build steps are read-only in both
    /// modes, so "the dry command differs from the live one" is not the rule
    /// and asserting it would be asserting the wrong thing.
    pub publishes: bool,
    /// Where to run it, relative to the repository root.
    pub cwd: String,
    /// What a dry run cannot prove about this step, if anything.
    pub registry_note: Option<String>,
}

impl Step {
    /// The command a real run would issue, as one line.
    pub fn live_line(&self) -> String {
        self.live.join(" ")
    }

    /// The command this dry run issues, if it issues one.
    pub fn dry_line(&self) -> Option<String> {
        self.dry.as_ref().map(|args| args.join(" "))
    }
}

/// What the command line said.
///
/// `Default` is the dry run, and that is load-bearing rather than incidental:
/// every path that builds an `Options` without one — the no-argument command
/// line, every test — gets the harmless behaviour, so there is no way to add a
/// caller that publishes by omission.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Publish for real. Absent, the run is a dry run.
    pub execute: bool,
    /// Run only these stages. Empty means all of them.
    pub only: Vec<Stage>,
    /// The tag being released, if one was named.
    pub tag: Option<String>,
    /// Print the plan and run nothing at all, not even the dry-run commands.
    pub plan_only: bool,
    /// Build each crate's dry run against the **packaged** copies of the
    /// crates before it, instead of against crates.io.
    ///
    /// Without it, only the two crates with no internal dependencies can be
    /// dry-run at all: `cargo publish --dry-run` resolves against the live
    /// index, so the other eight fail with `no matching package named
    /// tinker-pdf-crypto` — which reads exactly like a broken manifest and is
    /// not one. The eight have therefore never been exercised.
    pub local_registry: bool,
}

/// Parses `release`'s arguments.
pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            // Accepted and ignored: it is the default, and refusing to spell
            // out what you are doing is a bad trade for a release command.
            "--dry-run" => options.execute = false,
            "--execute" => options.execute = true,
            "--plan" => options.plan_only = true,
            "--local-registry" => options.local_registry = true,
            "--only" => {
                let name = rest
                    .next()
                    .ok_or_else(|| "--only needs a stage name".to_string())?;
                let stage =
                    Stage::parse(name).ok_or_else(|| format!("--only {name}: no such stage"))?;
                options.only.push(stage);
            }
            "--tag" => {
                let tag = rest.next().ok_or_else(|| "--tag needs a tag".to_string())?;
                options.tag = Some(tag.clone());
            }
            other => return Err(format!("release: unknown argument `{other}`")),
        }
    }
    Ok(options)
}

/// The crates that go to crates.io, in an order that publishes every crate
/// after everything it depends on.
///
/// Kahn's algorithm over the internal dependency graph, with ties broken by
/// name so the order is the same on every machine and in every log.
pub fn publish_order(graph: &[(String, Vec<String>)]) -> Result<Vec<String>, String> {
    let names: Vec<&str> = graph.iter().map(|(name, _)| name.as_str()).collect();
    let mut remaining: Vec<(String, Vec<String>)> = graph
        .iter()
        .map(|(name, deps)| {
            let deps = deps
                .iter()
                .filter(|dep| names.contains(&dep.as_str()))
                .cloned()
                .collect();
            (name.clone(), deps)
        })
        .collect();
    remaining.sort_by(|a, b| a.0.cmp(&b.0));

    let mut order: Vec<String> = Vec::new();
    while !remaining.is_empty() {
        let ready: Vec<String> = remaining
            .iter()
            .filter(|(_, deps)| deps.iter().all(|dep| order.contains(dep)))
            .map(|(name, _)| name.clone())
            .collect();
        if ready.is_empty() {
            let stuck: Vec<&str> = remaining.iter().map(|(n, _)| n.as_str()).collect();
            // Two causes, and naming only the first sends the reader looking
            // for a cycle that is not there. Injection found this: dropping a
            // crate from the emitted order strands everything above it, and
            // the first draft of this message called that a cycle.
            return Err(format!(
                "no crate is ready to publish and these are left: {}. Either the graph has a \
                 cycle through them, or the order dropped something they all depend on",
                stuck.join(", ")
            ));
        }
        remaining.retain(|(name, _)| !ready.contains(name));
        order.extend(ready);
    }
    Ok(order)
}

/// Every crate in `order` comes after everything it depends on.
///
/// Separate from [`publish_order`] on purpose. The sort is one implementation
/// of an ordering rule; this is the rule. A sort that is subtly wrong, an
/// order somebody pasted in by hand, and a filter that dropped a crate are all
/// caught here, and this is the function the release calls before it uploads
/// anything.
pub fn validate_order(
    order: &[String],
    graph: &[(String, Vec<String>)],
) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for name in order {
        let Some((_, deps)) = graph.iter().find(|(n, _)| n == name) else {
            problems.push(format!(
                "{name} is in the publish order and is not a crate in this workspace"
            ));
            continue;
        };
        for dep in deps {
            // A dependency outside the released set is somebody else's
            // problem: it is on crates.io already or it is not published at
            // all, and either way this order does not decide it.
            if !graph.iter().any(|(n, _)| n == dep) {
                continue;
            }
            if !seen.contains(&dep.as_str()) {
                problems.push(format!(
                    "{name} is published before {dep}, which it depends on — crates.io rejects a \
                     crate whose dependency is not there yet, so the release would halt at \
                     {name} having already uploaded {} crate(s) that cannot be taken back",
                    seen.len()
                ));
            }
        }
        seen.push(name);
    }
    for (name, _) in graph {
        if !order.contains(name) {
            problems.push(format!(
                "{name} is in the workspace and not in the publish order, so nothing would \
                 publish it and every crate depending on it would fail"
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The dependency graph of the crates that publish, read from the manifests.
///
/// `crates/`, and the crates outside it `version::PUBLISHED_OUTSIDE_CRATES`
/// names. The other tools, `xtask` and the two binding crates carry
/// `publish = false` and are not in the released set at all; `cargo xtask
/// versions` is what keeps that true.
pub fn released_graph(root: &Path) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for (path, text) in version::workspace_manifests(root) {
        let released = path.starts_with("crates/")
            || version::PUBLISHED_OUTSIDE_CRATES
                .iter()
                .any(|(outside, _)| *outside == path);
        if !released || version::is_publish_false(&text) {
            continue;
        }
        if let Some(name) = version::package_name(&text) {
            out.push((name, version::internal_dependencies(&text)));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The crates this one depends on inside the workspace, or `None` for a leaf.
fn internal_dependencies_of<'a>(
    graph: &'a [(String, Vec<String>)],
    name: &str,
) -> Option<&'a Vec<String>> {
    graph
        .iter()
        .find(|(crate_name, _)| crate_name == name)
        .map(|(_, deps)| deps)
        .filter(|deps| !deps.is_empty())
}

/// A dry run that resolves this crate's internal dependencies against the
/// **packaged** copies of them rather than against crates.io.
///
/// `cargo publish --dry-run` packages the crate, then *verifies* it by
/// building the package — and that build resolves `tinker-pdf-cos = "0.0.1"`
/// from the registry, where nothing of that name has ever been published. So
/// no crate with an internal dependency can be dry-run that way at all, and a
/// claim to have exercised the pipeline end to end would cover the leaves
/// alone.
///
/// `[patch.crates-io]`, injected through `--config`, redirects each of those
/// requirements at `target/package/<name>-<version>/` — which is the unpacked
/// `.crate` archive that the *previous* step in the publish order left behind.
/// So each crate is verified against the same bytes its dependents would
/// download, which is nearer to what a real publish does than building against
/// this checkout would be.
///
/// Three things it deliberately does not do:
///
/// - `--locked`, because patching changes what the resolver picks and the
///   lockfile describes the unpatched graph. The real publish keeps it.
/// - `--allow-dirty` is passed, because this is a dry run over a working
///   checkout and refusing to look at uncommitted work is the wrong trade
///   here. The live command has neither flag.
///
/// It patches **everything published before this crate**, which is neither its
/// direct dependencies nor the whole workspace, and both of those were tried
/// first. One level deep is not enough: the packaged copy of
/// `tinker-pdf-color` has `tinker-pdf-math` as a registry dependency of its
/// own, so the level below the patch resolves against an index where nothing
/// of that name exists — a failure eleven steps in. The whole workspace is too
/// much: `target/package/tinker-pdf-0.0.1` does not exist while the first
/// crate is being packaged. The publish order is topological, so every crate
/// this one can reach is already behind it and already packaged, and the cost
/// is an unused-patch *warning* for the ones it does not reach.
fn local_registry_dry_run(
    root: &Path,
    name: &str,
    published: &[String],
    version: &str,
) -> Vec<String> {
    let mut out = vec![
        "cargo".into(),
        "publish".into(),
        "-p".into(),
        name.to_string(),
        "--dry-run".into(),
        "--allow-dirty".into(),
    ];
    for dep in published {
        let at = root.join("target/package").join(format!("{dep}-{version}"));
        out.push("--config".into());
        // Single quotes around the path: it is a TOML string, and a Windows
        // path is full of backslashes that a basic string would read as
        // escapes.
        out.push(format!(
            "patch.crates-io.{dep}.path='{}'",
            at.display().to_string().replace('\\', "/")
        ));
    }
    out
}

/// Every file a crate would upload, and how many bytes of them there are.
///
/// `cargo package --list` is the only part of packaging that works without the
/// registry, which makes it the only part a dry run of a multi-crate release
/// can exercise for the crates above the leaves. It is worth exercising: the
/// file *set* is where a release goes wrong quietly.
pub fn package_contents(root: &Path, crate_name: &str) -> Result<(Vec<String>, u64), String> {
    let output = Command::new("cargo")
        .args(["package", "--list", "--allow-dirty", "-p", crate_name])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo could not be started ({e})"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo package --list -p {crate_name} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().replace('\\', "/"))
        .filter(|line| !line.is_empty())
        .collect();
    // Cargo synthesises three of these, so they are not on disk to measure.
    let mut bytes = 0u64;
    let directory = crate_directory(root, crate_name);
    for entry in &listed {
        if let Ok(meta) = std::fs::metadata(directory.join(entry)) {
            bytes += meta.len();
        }
    }
    Ok((listed, bytes))
}

/// The directory of the workspace member named `crate_name`: `crates/` and
/// its name for an engine crate, and the member's own path for one published
/// from elsewhere (`version::PUBLISHED_OUTSIDE_CRATES`).
fn crate_directory(root: &Path, crate_name: &str) -> std::path::PathBuf {
    version::workspace_manifests(root)
        .into_iter()
        .find(|(_, text)| version::package_name(text).as_deref() == Some(crate_name))
        .map_or_else(
            || root.join("crates").join(crate_name),
            |(path, _)| root.join(path),
        )
}

/// crates.io refuses an upload above this, and says so only at the upload.
pub const CRATES_IO_CEILING: u64 = 10 * 1024 * 1024;

/// Vendored data a build script reads must be inside the package.
///
/// This is a real defect this pipeline found rather than a hypothetical.
/// `tinker-pdf-font` carried `exclude = ["data/"]`, reasoning that Adobe's
/// CMap registry is compiled by `build.rs` and not read at run time — true,
/// and beside the point, because build time is *the consumer's* build time.
/// The excluded crate uploads perfectly and then fails to build for everybody
/// who downloads it, with `no CMaps under ... the vendored data is missing`,
/// and every crate above it in the graph inherits the failure. Every crate
/// before it in the publish order would already be on crates.io by then.
///
/// The rule is narrow and mechanical: a crate with a non-empty `data/`
/// directory must ship files from it. That directory is exactly where this
/// repository puts things a build script reads — `cargo xtask vendor` uses the
/// same convention — so the two checks cover the same tree from two sides.
pub fn vendored_data_reaches_the_package(root: &Path) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    for (name, _) in released_graph(root) {
        let data = crate_directory(root, &name).join("data");
        if !data.is_dir() || std::fs::read_dir(&data).into_iter().flatten().count() == 0 {
            continue;
        }
        match package_contents(root, &name) {
            Ok((listed, _)) => {
                if !listed.iter().any(|path| path.starts_with("data/")) {
                    problems.push(format!(
                        "{name} vendors data/ and would publish none of it. Its build script \
                         reads that directory, so the uploaded crate builds here and nowhere \
                         else — check `exclude` in crates/{name}/Cargo.toml"
                    ));
                }
            }
            Err(why) => problems.push(format!("{name}: {why}")),
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// This machine's .NET runtime identifier, and what a cdylib is called on it.
///
/// A RID is how NuGet carries platform binaries: a package holds
/// `runtimes/<rid>/native/<library>` for every platform it supports, and the
/// .NET host picks one at run time. Nothing in cargo knows the word "RID", so
/// the mapping lives here.
pub fn host_rid() -> Result<(&'static str, String), String> {
    let rid = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "win-x64",
        ("windows", "aarch64") => "win-arm64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64") => "osx-x64",
        ("macos", "aarch64") => "osx-arm64",
        (os, arch) => {
            return Err(format!(
                "no .NET runtime identifier is mapped for {os}/{arch}; add one rather than \
                 guessing, because a wrong RID packs a library the host will never load"
            ))
        }
    };
    let library = format!(
        "{}tinker_pdf_ffi{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    Ok((rid, library))
}

/// Where a RID's native library belongs, relative to the repository root.
pub fn native_path(rid: &str, library: &str) -> String {
    format!("bindings/dotnet/runtimes/{rid}/native/{library}")
}

/// Copies this machine's freshly built cdylib into the per-RID layout.
///
/// The layout is the whole of what makes a NuGet package carry a native
/// library, and until this existed `dotnet pack` produced a perfectly valid
/// managed-only package: `TinkerPdf.dll` resolves, every `DllImport` in it
/// names `tinker_pdf_ffi`, and the first call throws `DllNotFoundException` at
/// run time on the consumer's machine. That is why
/// `bindings/dotnet/tests/Smoke` consumes the *package* rather than the
/// project — a `ProjectReference` finds the cdylib wherever cargo left it and
/// passes on a package that has none.
pub fn stage_native_library(root: &Path) -> Result<String, String> {
    let (rid, library) = host_rid()?;
    let built = root.join("target/release").join(&library);
    if !built.is_file() {
        return Err(format!(
            "{} does not exist; build it with `cargo build --release -p tinker-pdf-ffi` first",
            built.display()
        ));
    }
    let destination = root.join(native_path(rid, &library));
    let directory = destination
        .parent()
        .ok_or_else(|| "the native path has no directory".to_string())?;
    std::fs::create_dir_all(directory).map_err(|e| format!("{}: {e}", directory.display()))?;
    std::fs::copy(&built, &destination).map_err(|e| format!("{}: {e}", destination.display()))?;
    let bytes = std::fs::metadata(&destination)
        .map(|m| m.len())
        .unwrap_or(0);
    Ok(format!(
        "{} ({bytes} bytes) — this machine's RID only; the others come from the release \
         workflow's matrix",
        native_path(rid, &library)
    ))
}

/// Every RID directory that currently holds a native library.
pub fn staged_rids(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root.join("bindings/dotnet/runtimes")) else {
        return out;
    };
    for entry in entries.flatten() {
        let native = entry.path().join("native");
        let populated = std::fs::read_dir(&native)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false);
        if populated {
            out.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

/// The whole pipeline, as the list of commands it is.
pub fn plan(root: &Path, options: &Options) -> Result<Vec<Step>, String> {
    let workspace = version::workspace_version(root)?;
    let graph = released_graph(root);
    let order = publish_order(&graph)?;
    if let Err(problems) = validate_order(&order, &graph) {
        return Err(problems.join("\n"));
    }

    let mut steps = Vec::new();

    steps.push(Step {
        stage: Stage::Preflight,
        label: "the manifests agree with the workspace version, and the graph is legal".into(),
        // `cargo run -p xtask --` rather than `cargo xtask`: this repository
        // defines no cargo alias, so the short form is `no such command:
        // xtask` — which the first end-to-end dry run duly reported, at
        // step 1 of 20.
        live: vec![
            "cargo".into(),
            "run".into(),
            "-p".into(),
            "xtask".into(),
            "--".into(),
            "check".into(),
        ],
        dry: Some(vec![
            "cargo".into(),
            "run".into(),
            "-p".into(),
            "xtask".into(),
            "--".into(),
            "check".into(),
        ]),
        publishes: false,
        cwd: ".".into(),
        registry_note: None,
    });
    steps.push(Step {
        stage: Stage::Preflight,
        label: "the workspace builds and its tests pass on this platform".into(),
        live: vec!["cargo".into(), "test".into(), "--workspace".into()],
        dry: Some(vec!["cargo".into(), "test".into(), "--workspace".into()]),
        publishes: false,
        cwd: ".".into(),
        registry_note: None,
    });

    for (index, name) in order.iter().enumerate() {
        let dry = if options.local_registry {
            local_registry_dry_run(root, name, &order[..index], &workspace)
        } else {
            vec![
                "cargo".into(),
                "publish".into(),
                "-p".into(),
                name.clone(),
                "--locked".into(),
                "--dry-run".into(),
            ]
        };
        let note = if options.local_registry {
            None
        } else {
            internal_dependencies_of(&graph, name).map(|deps| {
                format!(
                    "this crate depends on {} inside the workspace, and `cargo publish                      --dry-run` resolves against the live index — so this step cannot run                      until they are published. Re-run with --local-registry to build it                      against their packaged copies instead",
                    deps.join(", ")
                )
            })
        };
        steps.push(Step {
            stage: Stage::Crates,
            label: format!("{name} to crates.io"),
            live: vec![
                "cargo".into(),
                "publish".into(),
                "-p".into(),
                name.clone(),
                "--locked".into(),
            ],
            dry: Some(dry),
            publishes: true,
            cwd: ".".into(),
            registry_note: note,
        });
    }

    let published_facade = format!(
        "a real run would first rewrite this manifest's `tinker-pdf` dependency from a path to \
         version {workspace}, so the package is built against the crate that was just \
         published rather than against this checkout (plan 26). A dry run cannot: there is no \
         {workspace} on crates.io to build against, so what is exercised here is the same code \
         reached through the path"
    );

    steps.push(Step {
        stage: Stage::Wheel,
        label: "an abi3 wheel for this platform".into(),
        live: vec![
            "maturin".into(),
            "publish".into(),
            "--manifest-path".into(),
            "bindings/python/Cargo.toml".into(),
            "--release".into(),
            "--skip-existing".into(),
        ],
        // maturin has no `--dry-run`, so the dry form is the build. It is the
        // half that can fail for a reason worth knowing in advance; the upload
        // is a POST.
        dry: Some(vec![
            "maturin".into(),
            "build".into(),
            "--manifest-path".into(),
            "bindings/python/Cargo.toml".into(),
            "--release".into(),
            "--out".into(),
            "target/release-dry-run/wheels".into(),
        ]),
        publishes: true,
        cwd: ".".into(),
        registry_note: Some(format!(
            "{published_facade}. The wheel built here is for this machine's platform only; the \
             manylinux, musllinux and macOS wheels come from the release workflow's matrix"
        )),
    });

    steps.push(Step {
        stage: Stage::Npm,
        label: "the wasm package".into(),
        live: vec![
            "wasm-pack".into(),
            "build".into(),
            "--release".into(),
            "--target".into(),
            "web".into(),
            "--out-dir".into(),
            "pkg".into(),
            "bindings/js".into(),
        ],
        dry: Some(vec![
            "wasm-pack".into(),
            "build".into(),
            "--release".into(),
            "--target".into(),
            "web".into(),
            "--out-dir".into(),
            "pkg".into(),
            "bindings/js".into(),
        ]),
        publishes: false,
        cwd: ".".into(),
        registry_note: None,
    });
    steps.push(Step {
        stage: Stage::Npm,
        label: "the wasm package to npm".into(),
        live: vec![
            "npm".into(),
            "publish".into(),
            "--access".into(),
            "public".into(),
        ],
        dry: Some(vec![
            "npm".into(),
            "publish".into(),
            "--dry-run".into(),
            "--access".into(),
            "public".into(),
        ]),
        publishes: true,
        cwd: "bindings/js/pkg".into(),
        registry_note: Some(published_facade.clone()),
    });

    steps.push(Step {
        stage: Stage::NuGet,
        label: "the C ABI cdylib for this machine's RID".into(),
        live: vec![
            "cargo".into(),
            "build".into(),
            "--release".into(),
            "-p".into(),
            "tinker-pdf-ffi".into(),
        ],
        dry: Some(vec![
            "cargo".into(),
            "build".into(),
            "--release".into(),
            "-p".into(),
            "tinker-pdf-ffi".into(),
        ]),
        publishes: false,
        cwd: ".".into(),
        registry_note: None,
    });
    steps.push(Step {
        stage: Stage::NuGet,
        label: "the cdylib into bindings/dotnet/runtimes/<rid>/native/".into(),
        live: vec![
            "cargo".into(),
            "run".into(),
            "-p".into(),
            "xtask".into(),
            "--".into(),
            "nuget-stage".into(),
        ],
        dry: Some(vec![
            "cargo".into(),
            "run".into(),
            "-p".into(),
            "xtask".into(),
            "--".into(),
            "nuget-stage".into(),
        ]),
        publishes: false,
        cwd: ".".into(),
        registry_note: Some(
            "a real run gathers one cdylib per RID from the release workflow's matrix into \
             this layout before packing. A single machine can build only its own, so a package \
             packed here carries one RID and is not the package that ships"
                .into(),
        ),
    });
    steps.push(Step {
        stage: Stage::NuGet,
        label: "the NuGet package, with every RID's native library".into(),
        live: vec![
            "dotnet".into(),
            "pack".into(),
            "bindings/dotnet/TinkerPdf.csproj".into(),
            "-c".into(),
            "Release".into(),
            "-o".into(),
            "target/nuget".into(),
        ],
        dry: Some(vec![
            "dotnet".into(),
            "pack".into(),
            "bindings/dotnet/TinkerPdf.csproj".into(),
            "-c".into(),
            "Release".into(),
            "-o".into(),
            "target/nuget".into(),
        ]),
        publishes: false,
        cwd: ".".into(),
        registry_note: None,
    });
    steps.push(Step {
        stage: Stage::NuGet,
        label: "the NuGet package to nuget.org".into(),
        live: vec![
            "dotnet".into(),
            "nuget".into(),
            "push".into(),
            format!("target/nuget/TinkerPdf.{workspace}.nupkg"),
            "--source".into(),
            "https://api.nuget.org/v3/index.json".into(),
            "--skip-duplicate".into(),
        ],
        // `dotnet nuget push` has no dry-run. There is nothing harmless to
        // substitute, so a dry run prints it and stops.
        publishes: true,
        dry: None,
        cwd: ".".into(),
        registry_note: Some(published_facade),
    });

    if !options.only.is_empty() {
        steps.retain(|step| options.only.contains(&step.stage));
    }
    Ok(steps)
}

/// Runs the pipeline, or reports what it would run.
pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let options = parse(args)?;
    let workspace = version::workspace_version(root)?;
    let steps = plan(root, &options)?;

    if options.execute {
        // The one place that can publish. Everything above this point is
        // arithmetic over manifests.
        println!("release: EXECUTING — this publishes to crates.io, PyPI, npm and NuGet.");
    } else {
        println!("release: DRY RUN — nothing is published. Pass --execute to publish.");
    }
    println!("release: workspace version {workspace}");

    if let Some(tag) = &options.tag {
        let expected = format!("v{workspace}");
        if *tag != expected {
            return Err(format!(
                "tag {tag} does not match the workspace version, which would be {expected}. \
                 One of the two is wrong and this does not guess which"
            ));
        }
        println!("release: tag {tag} matches");
    } else {
        println!("release: no --tag given, so nothing checked that the tag and the version agree");
    }

    let released: Vec<String> = released_graph(root)
        .into_iter()
        .map(|(name, _)| name)
        .collect();

    // Every command a step runs builds with the paths it would write into an
    // artefact remapped (`remap`), beside whatever flags this run was given:
    // the wheel, the wasm and the C ABI it builds are the ones it ships.
    let rustflags = if options.plan_only {
        None
    } else {
        let flags: Vec<String> = remap::for_this_machine(root)?
            .iter()
            .map(remap::Remap::flag)
            .collect();
        let encoded = std::env::var("CARGO_ENCODED_RUSTFLAGS").ok();
        let plain = std::env::var("RUSTFLAGS").ok();
        let (name, value) = remap::joined(encoded.as_deref(), plain.as_deref(), &flags);
        println!(
            "release: every build remaps its paths: {name}={}",
            value.replace('\x1f', " ")
        );
        Some((name, value))
    };

    // Before anything is uploaded, and printed even in a dry run, because the
    // file set is the half of packaging that a dry run of a multi-crate
    // release can still check for every crate rather than only for the leaves.
    if !options.plan_only && steps.iter().any(|step| step.stage == Stage::Crates) {
        println!("\nrelease: what each crate would upload");
        for name in &released {
            match package_contents(root, name) {
                Ok((listed, bytes)) => println!(
                    "release:   {name}: {} files, {} KiB before compression (crates.io refuses \
                     above {} MiB compressed)",
                    listed.len(),
                    bytes / 1024,
                    CRATES_IO_CEILING / 1024 / 1024
                ),
                Err(why) => return Err(why),
            }
        }
        if let Err(problems) = vendored_data_reaches_the_package(root) {
            return Err(problems.join("\n"));
        }
    }

    let mut ran = 0usize;
    let mut skipped = 0usize;
    let mut unprovable = 0usize;
    for (index, step) in steps.iter().enumerate() {
        let number = index + 1;
        println!(
            "\nrelease: step {number}/{} [{}]",
            steps.len(),
            step.stage.name()
        );
        println!("release:   {}", step.label);
        println!("release:   would run: {}", step.live_line());
        if step.cwd != "." {
            println!("release:   in: {}", step.cwd);
        }
        if let Some(note) = &step.registry_note {
            println!("release:   note: {note}");
        }

        let command = if options.execute {
            Some(step.live.clone())
        } else {
            step.dry.clone()
        };
        let Some(command) = command else {
            println!(
                "release:   SKIPPED in a dry run: this step publishes and the tool has no \
                 harmless form"
            );
            skipped += 1;
            continue;
        };
        if options.plan_only {
            println!("release:   --plan: not run");
            skipped += 1;
            continue;
        }
        println!("release:   running: {}", command.join(" "));
        match invoke(
            root,
            &step.cwd,
            &command,
            options.execute,
            &released,
            rustflags.as_ref(),
        ) {
            Outcome::Ok => {
                println!("release:   ok");
                ran += 1;
            }
            Outcome::AlreadyPublished => {
                // Plan 13's resumability, without a registry probe.
                println!("release:   already published at this version; continuing");
                ran += 1;
            }
            Outcome::NotYetPublished(name) => {
                println!(
                    "release:   UNPROVABLE in a dry run: this crate depends on {name}, which \
                     an earlier step of this very release would have published. `cargo publish \
                     --dry-run` resolves against the live index, so it cannot see a crate the \
                     dry run declined to upload. A real run reaches this step with {name} \
                     already on crates.io. Continuing."
                );
                unprovable += 1;
            }
            Outcome::Failed(why) => {
                return Err(format!(
                    "step {number} ({}) failed: {why}\n\
                     The chain halts here, which is the point: {} step(s) had already run.",
                    step.label, ran
                ));
            }
        }
    }

    println!(
        "\nrelease: {} step(s) ran, {} skipped, {} unprovable without publishing, {} planned",
        ran,
        skipped,
        unprovable,
        steps.len()
    );
    if !options.execute {
        println!("release: nothing was published.");
    }
    Ok(())
}

/// How one invocation went.
enum Outcome {
    Ok,
    /// crates.io, PyPI, npm and NuGet all answer a duplicate with a message
    /// rather than a distinct status, so this is read out of the output.
    AlreadyPublished,
    /// A dry run asked crates.io for a crate this same release would have
    /// published a few steps earlier, and it is not there because the dry run
    /// did not upload it. Named so the report can say which.
    NotYetPublished(String),
    Failed(String),
}

fn invoke(
    root: &Path,
    cwd: &str,
    command: &[String],
    execute: bool,
    released: &[String],
    rustflags: Option<&(&str, String)>,
) -> Outcome {
    let Some((program, args)) = command.split_first() else {
        return Outcome::Failed("empty command".into());
    };
    let directory: PathBuf = root.join(cwd);
    let mut output = None;
    let mut last_error = None;
    // Windows does not resolve `wasm-pack` to `wasm-pack.cmd`, and every tool
    // npm installs is a `.cmd` shim. `std::process::Command` appends `.exe`
    // and nothing else, so the first end-to-end dry run halted at step 15 of
    // 20 with "program not found" for a program that was plainly on PATH.
    for candidate in program_candidates(program) {
        let mut spawned = Command::new(&candidate);
        spawned.args(args).current_dir(&directory);
        if let Some((name, value)) = rustflags {
            spawned.env(name, value);
        }
        match spawned.output() {
            Ok(got) => {
                output = Some(got);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let Some(output) = output else {
        return Outcome::Failed(format!(
            "{program} could not be started ({}). It is build tooling, not a dependency, so \
             it is installed separately",
            last_error
                .map(|e| e.to_string())
                .unwrap_or_else(|| "no candidate ran".into())
        ));
    };
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    for line in text.lines() {
        println!("release:     | {line}");
    }
    if output.status.success() {
        return Outcome::Ok;
    }
    if is_already_published(&text) {
        return Outcome::AlreadyPublished;
    }
    // Only in a dry run, and only for a crate this release publishes itself.
    // A real run that cannot find a dependency has a real problem, and a
    // missing *third-party* crate is a real problem in either mode.
    if !execute {
        if let Some(name) = missing_internal_dependency(&text, released) {
            return Outcome::NotYetPublished(name);
        }
    }
    Outcome::Failed(format!("{program} exited with {}", output.status))
}

/// The names to try for one program, in order.
///
/// One on every platform but Windows. There, an npm-installed tool is a
/// `.cmd` shim and a Rust toolchain component may be a `.exe`, and
/// `std::process::Command` tries the bare name and the `.exe` only — so
/// `wasm-pack`, which is on `PATH` as `wasm-pack.cmd`, is "not found".
pub fn program_candidates(program: &str) -> Vec<String> {
    if !cfg!(windows) || program.contains('.') {
        return vec![program.to_string()];
    }
    vec![
        program.to_string(),
        format!("{program}.cmd"),
        format!("{program}.bat"),
    ]
}

/// The crate cargo could not find, if it is one this release publishes.
///
/// This is the single most confusing thing about a dry run of a multi-crate
/// release and it is worth naming precisely rather than swallowing. `cargo
/// publish --dry-run` still resolves dependencies against the real index, so
/// every crate above the leaves fails with `no matching package named X` —
/// which reads exactly like a broken manifest and is not one.
///
/// Narrow on purpose. `X` must be a crate in this workspace's released set; a
/// genuine typo in a third-party dependency name produces the same sentence
/// and must still halt the chain.
pub fn missing_internal_dependency(output: &str, released: &[String]) -> Option<String> {
    for line in output.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("no matching package named `") else {
            continue;
        };
        let Some((name, _)) = rest.split_once('`') else {
            continue;
        };
        if released.iter().any(|crate_name| crate_name == name) {
            return Some(name.to_string());
        }
    }
    None
}

/// Whether a registry refused because this version is already there.
///
/// Matched on text because none of the four tools reports it as a status code
/// of its own. Deliberately narrow: anything not matched here halts the chain,
/// which is the safe direction — a missed match costs a manual re-run, and a
/// loose match would let a real failure be read as "already done" and let the
/// release carry on past it.
pub fn is_already_published(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    [
        "already uploaded",
        "already exists",
        "crate version is already",
        "file name conflict",
        "cannot publish over the previously published version",
        "conflict: package already exists",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_root;

    fn graph(pairs: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        pairs
            .iter()
            .map(|(name, deps)| {
                (
                    (*name).to_string(),
                    deps.iter().map(|d| (*d).to_string()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn a_dependency_is_published_before_what_depends_on_it() {
        let g = graph(&[("facade", &["leaf"]), ("leaf", &[]), ("mid", &["leaf"])]);
        let order = publish_order(&g).expect("acyclic");
        assert_eq!(order.first().map(String::as_str), Some("leaf"));
        validate_order(&order, &g).expect("the computed order is legal");
    }

    /// The order is the same every time, so a log from one machine can be
    /// compared with a log from another.
    #[test]
    fn the_order_is_stable() {
        let g = graph(&[("b", &[]), ("a", &[]), ("c", &["a", "b"])]);
        assert_eq!(publish_order(&g).unwrap(), vec!["a", "b", "c"]);
    }

    #[test]
    fn a_cycle_is_refused_rather_than_ordered() {
        let g = graph(&[("a", &["b"]), ("b", &["a"])]);
        let error = publish_order(&g).expect_err("a cycle has no publish order");
        assert!(error.contains("cycle"), "{error}");
    }

    /// The injection plan 26 asks for: reorder the steps so a crate publishes
    /// before its dependency, and prove something catches it *before* the
    /// first upload.
    #[test]
    fn an_order_that_publishes_a_crate_before_its_dependency_is_refused() {
        let g = graph(&[("facade", &["leaf"]), ("leaf", &[])]);
        let wrong = vec!["facade".to_string(), "leaf".to_string()];
        let problems = validate_order(&wrong, &g).expect_err("facade cannot go first");
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].contains("facade is published before leaf"),
            "{problems:?}"
        );
    }

    /// A crate dropped from the order is as bad as one in the wrong place, and
    /// much quieter: the release simply never publishes it.
    #[test]
    fn a_crate_missing_from_the_order_is_refused() {
        let g = graph(&[("facade", &["leaf"]), ("leaf", &[])]);
        let short = vec!["leaf".to_string()];
        let problems = validate_order(&short, &g).expect_err("facade is missing");
        assert!(
            problems[0].contains("facade is in the workspace"),
            "{problems:?}"
        );
    }

    /// This repository's own graph has an order, and the facade is late in it.
    #[test]
    fn this_repository_has_a_publish_order() {
        let g = released_graph(&repo_root());
        assert!(g.len() >= 10, "{g:?}");
        let order = publish_order(&g).expect("the crate graph is acyclic");
        validate_order(&order, &g).expect("and its order is legal");
        let facade = order
            .iter()
            .position(|n| n == "tinker-pdf")
            .expect("facade");
        let ffi = order
            .iter()
            .position(|n| n == "tinker-pdf-ffi")
            .expect("ffi");
        let math = order
            .iter()
            .position(|n| n == "tinker-pdf-math")
            .expect("math");
        assert!(math < facade, "{order:?}");
        assert!(facade < ffi, "{order:?}");
        // The host's system-font provider is published from `tools/`, after
        // the facade it depends on and before the C ABI that installs it.
        let sysfonts = order
            .iter()
            .position(|n| n == "tinker-pdf-sysfonts")
            .expect("the system-font provider is published");
        assert!(facade < sysfonts, "{order:?}");
        assert!(sysfonts < ffi, "{order:?}");
    }

    /// The default is a dry run, stated by a test rather than by a comment.
    #[test]
    fn nothing_publishes_unless_execute_is_passed() {
        assert!(!Options::default().execute);
        assert!(!parse(&[]).unwrap().execute);
        assert!(!parse(&["--dry-run".to_string()]).unwrap().execute);
        assert!(parse(&["--execute".to_string()]).unwrap().execute);
    }

    /// The safety property of the whole module, as one assertion: **a dry run
    /// never issues a command that uploads.** Every step that publishes either
    /// has a dry form that differs from its live one, or has none and is
    /// skipped. A step marked `publishes` whose dry form equalled its live
    /// form would publish from `cargo xtask release` with no arguments.
    #[test]
    fn a_dry_run_never_issues_a_publishing_command() {
        let steps = plan(&repo_root(), &Options::default()).expect("a plan");
        assert!(steps.iter().any(|step| step.publishes), "{steps:?}");
        for step in &steps {
            if !step.publishes {
                continue;
            }
            if let Some(dry) = &step.dry {
                assert_ne!(
                    dry, &step.live,
                    "{}: a dry run would run the live publish",
                    step.label
                );
            }
        }
    }

    /// **The safety property holds under `--local-registry` too.**
    ///
    /// A separate test rather than a loop over both, because the flag rewrites
    /// exactly the commands the property is about: the crates stage's dry runs.
    /// A `--local-registry` that dropped `--dry-run` while adding its patches
    /// would publish every crate on the first person who tried it, and the
    /// test above would not have noticed because it only builds the default
    /// options.
    #[test]
    fn the_local_registry_dry_run_still_publishes_nothing() {
        let options = Options {
            local_registry: true,
            ..Options::default()
        };
        let steps = plan(&repo_root(), &options).expect("a plan");
        let crates: Vec<&Step> = steps
            .iter()
            .filter(|step| step.stage == Stage::Crates)
            .collect();
        assert!(
            crates.len() >= 15,
            "every crate has a step: {}",
            crates.len()
        );
        for step in &crates {
            let dry = step.dry.as_ref().expect("a dry command");
            assert_ne!(dry, &step.live, "{}: a dry run would publish", step.label);
            assert!(
                dry.contains(&"--dry-run".to_string()),
                "{}: {dry:?}",
                step.label
            );
            assert!(
                !dry.contains(&"--locked".to_string()),
                "{}: patching changes what the resolver picks, so the lockfile                  cannot also be enforced",
                step.label
            );
        }
    }

    /// The patch set is **everything published before this crate**, which is
    /// the only width that works.
    ///
    /// Measured both ways before it was written down. Patching a crate's own
    /// dependencies is too narrow — the packaged `tinker-pdf-color` has
    /// `tinker-pdf-math` as a registry dependency of its own, and the level
    /// below the patch fails eleven steps in. Patching the whole workspace is
    /// too wide — `target/package/tinker-pdf-0.0.1` does not exist yet while
    /// the first crate is being packaged.
    #[test]
    fn each_crate_is_patched_against_the_ones_before_it() {
        let options = Options {
            local_registry: true,
            ..Options::default()
        };
        let steps = plan(&repo_root(), &options).expect("a plan");
        let crates: Vec<&Step> = steps
            .iter()
            .filter(|step| step.stage == Stage::Crates)
            .collect();

        let patched = |step: &Step| -> usize {
            step.dry
                .as_ref()
                .map(|dry| dry.iter().filter(|arg| *arg == "--config").count())
                .unwrap_or(0)
        };

        let first = crates.first().expect("a first crate");
        assert_eq!(
            patched(first),
            0,
            "{}: nothing has been packaged yet",
            first.label
        );
        for (index, step) in crates.iter().enumerate() {
            assert_eq!(
                patched(step),
                index,
                "{}: patched against {} crates, but {index} come before it",
                step.label,
                patched(step)
            );
        }
    }

    /// With the flag, no crate step carries a "cannot be proved" note; without
    /// it, seventeen do.
    ///
    /// The seventeen is the measurement the flag exists for: eighteen of the
    /// thirty-five crates have no internal dependency and can always be
    /// dry-run, and the other seventeen cannot be without it. The eighteen
    /// with none are `math`, `crypto`, `pool`, `xml`, `css`, `unicode`,
    /// `barcode`, the four CJK face crates, `font-cjk-cn`,
    /// `font-cjk-jp`, `font-cjk-kr` and `font-cjk-tw`, and the seven fallback
    /// face crates, `font-fallback-emoji`, `font-fallback-math`,
    /// `font-fallback-music`, `font-fallback-scripts`,
    /// `font-fallback-scripts-historic`, `font-fallback-scripts-limited` and
    /// `font-fallback-symbols`.
    ///
    /// The number moves whenever a crate gains its first internal dependency
    /// (`filters → pool` made `filters` one of the seventeen), and moving it is
    /// the deliberate act this assertion exists to force: two branches that
    /// each add a first edge both read the same number and both set it one
    /// higher, and only running them together gives the sum. A crate that
    /// arrives with several edges is still one crate. It is worth saying which
    /// way this assertion is meant to fail: a new crate with no internal
    /// dependency, such as a face crate, does **not** move it, so a number that
    /// did not need changing is evidence about the crate rather than about the
    /// test.
    #[test]
    fn the_flag_is_what_makes_the_non_leaf_crates_provable() {
        let notes = |local: bool| -> usize {
            let options = Options {
                local_registry: local,
                ..Options::default()
            };
            plan(&repo_root(), &options)
                .expect("a plan")
                .iter()
                .filter(|step| step.stage == Stage::Crates && step.registry_note.is_some())
                .count()
        };
        assert_eq!(notes(false), 17, "the crates a plain dry run cannot reach");
        assert_eq!(notes(true), 0, "and none of them once it can");
    }

    /// And the four uploads are all there. A step silently dropped from the
    /// plan makes the assertion above pass vacuously for whatever is missing.
    #[test]
    fn every_registry_has_an_upload_step() {
        let steps = plan(&repo_root(), &Options::default()).expect("a plan");
        for stage in [Stage::Crates, Stage::Wheel, Stage::Npm, Stage::NuGet] {
            assert!(
                steps
                    .iter()
                    .any(|step| step.stage == stage && step.publishes),
                "nothing uploads for {}",
                stage.name()
            );
        }
    }

    /// The stages come in plan 13's order and the crates come before every
    /// language package, because each of those builds against the published
    /// facade.
    #[test]
    fn the_stages_run_in_dependency_order() {
        let steps = plan(&repo_root(), &Options::default()).expect("a plan");
        let rank = |stage: Stage| match stage {
            Stage::Preflight => 0,
            Stage::Crates => 1,
            Stage::Wheel => 2,
            Stage::Npm => 3,
            Stage::NuGet => 4,
        };
        let mut last = 0;
        for step in &steps {
            let here = rank(step.stage);
            assert!(here >= last, "{} runs out of order", step.label);
            last = here;
        }
    }

    #[test]
    fn only_selects_one_stage() {
        let options = Options {
            only: vec![Stage::Crates],
            ..Options::default()
        };
        let steps = plan(&repo_root(), &options).expect("a plan");
        assert!(steps.iter().all(|s| s.stage == Stage::Crates));
        assert!(steps.len() >= 10);
    }

    /// The defect this pipeline found on its first run, kept as a test so it
    /// cannot come back: `tinker-pdf-font` excluded the CMap registry its own
    /// build script asserts is present, so the published crate would have
    /// built for nobody.
    #[test]
    fn a_crate_that_vendors_data_publishes_it() {
        if let Err(problems) = vendored_data_reaches_the_package(&repo_root()) {
            panic!("vendored data would not reach the package:\n{problems:#?}");
        }
    }

    /// And the registry is really in there, rather than the check passing on a
    /// crate that happens to have one stray file under `data/`.
    #[test]
    fn the_cmap_registry_is_in_the_font_crates_package() {
        let (listed, bytes) =
            package_contents(&repo_root(), "tinker-pdf-font").expect("cargo package --list");
        let data = listed.iter().filter(|p| p.starts_with("data/")).count();
        assert!(data > 200, "only {data} data files: {listed:?}");
        assert!(
            bytes < CRATES_IO_CEILING * 4,
            "{bytes} bytes uncompressed is close enough to the ceiling to want measuring"
        );
    }

    /// **Each CJK face crate publishes its face and its licence, under the
    /// ceiling** (FT-01.8). The four faces are four crates because together
    /// they pass `CRATES_IO_CEILING` (ruling 23), so each crate is held to
    /// the half of that argument it carries: its package lists its WOFF2
    /// file and the OFL text the face travels with, and is under the ceiling.
    ///
    /// The bytes held are an upper bound on the `.crate`, which is a gzipped
    /// tar: a Brotli stream does not shrink under gzip, which stores it at a
    /// few bytes a 64 KiB block, and tar spends at most three 512-byte blocks
    /// a file on its header, a long name and padding, two at the end, and
    /// the files cargo writes itself — its manifest, lockfile and VCS note —
    /// are not on disk to measure and are given 64 KiB.
    #[test]
    fn each_cjk_face_crate_publishes_its_face_under_the_ceiling() {
        let graph = released_graph(&repo_root());
        let faces: Vec<&String> = graph
            .iter()
            .map(|(name, _)| name)
            .filter(|name| name.starts_with("tinker-pdf-font-cjk-"))
            .collect();
        assert_eq!(
            faces,
            [
                "tinker-pdf-font-cjk-cn",
                "tinker-pdf-font-cjk-jp",
                "tinker-pdf-font-cjk-kr",
                "tinker-pdf-font-cjk-tw",
            ],
            "a crate a region"
        );
        for name in faces {
            let (listed, bytes) =
                package_contents(&repo_root(), name).expect("cargo package --list");
            assert!(
                listed
                    .iter()
                    .any(|path| path.starts_with("data/source-han-sans/")
                        && path.ends_with("-Regular.woff2")),
                "{name} publishes its face: {listed:?}"
            );
            assert!(
                listed
                    .iter()
                    .any(|path| path == "data/source-han-sans/LICENSE.txt"),
                "{name} publishes the licence its face travels with: {listed:?}"
            );
            let files = u64::try_from(listed.len()).expect("a count");
            let bound = bytes + bytes / 1000 + files * 1536 + 1024 + (64 << 10);
            assert!(
                bound < CRATES_IO_CEILING,
                "{name}: {bytes} bytes on disk, at most {bound} packaged, against \
                 crates.io's {CRATES_IO_CEILING}"
            );
        }
    }

    /// **Each fallback face crate publishes its faces and their licence,
    /// under the ceiling** (FT-02.4). Each of the seven fallback groups is a
    /// crate of its own because each is a feature of its own, an opt-in
    /// profile's data, and each group's faces are under `CRATES_IO_CEILING`,
    /// so no group is split into numbered crates
    /// (`docs/design/fallback-faces.md`, "The storage form, and where the
    /// faces live"). Each crate is held to that: its package lists its WOFF2
    /// files, the very ones its `data/` tree holds, and the OFL text they
    /// travel with, and is under the ceiling, bounded as the CJK crates' are
    /// above.
    #[test]
    fn each_fallback_face_crate_publishes_its_faces_under_the_ceiling() {
        let graph = released_graph(&repo_root());
        let groups: Vec<&String> = graph
            .iter()
            .map(|(name, _)| name)
            .filter(|name| name.starts_with("tinker-pdf-font-fallback-"))
            .collect();
        assert_eq!(
            groups,
            [
                "tinker-pdf-font-fallback-emoji",
                "tinker-pdf-font-fallback-math",
                "tinker-pdf-font-fallback-music",
                "tinker-pdf-font-fallback-scripts",
                "tinker-pdf-font-fallback-scripts-historic",
                "tinker-pdf-font-fallback-scripts-limited",
                "tinker-pdf-font-fallback-symbols",
            ],
            "a crate a group, and no group split"
        );
        for name in groups {
            let tree = if name == "tinker-pdf-font-fallback-emoji" {
                "data/noto-emoji/"
            } else {
                "data/noto/"
            };
            let mut faces: Vec<String> =
                std::fs::read_dir(crate_directory(&repo_root(), name).join(tree))
                    .unwrap_or_else(|error| panic!("{name}'s {tree}: {error}"))
                    .flatten()
                    .map(|entry| format!("{tree}{}", entry.file_name().to_string_lossy()))
                    .filter(|path| path.ends_with(".woff2"))
                    .collect();
            faces.sort();
            assert!(!faces.is_empty(), "{name} holds faces under {tree}");
            let (listed, bytes) =
                package_contents(&repo_root(), name).expect("cargo package --list");
            let mut published: Vec<String> = listed
                .iter()
                .filter(|path| path.ends_with(".woff2"))
                .cloned()
                .collect();
            published.sort();
            assert_eq!(published, faces, "{name} publishes every face it holds");
            assert!(
                listed.iter().any(|path| *path == format!("{tree}LICENSE")),
                "{name} publishes the licence its faces travel with: {listed:?}"
            );
            let files = u64::try_from(listed.len()).expect("a count");
            let bound = bytes + bytes / 1000 + files * 1536 + 1024 + (64 << 10);
            assert!(
                bound < CRATES_IO_CEILING,
                "{name}: {bytes} bytes on disk, at most {bound} packaged, against \
                 crates.io's {CRATES_IO_CEILING}"
            );
        }
    }

    /// Found by the first end-to-end dry run, at step 15 of 20: `wasm-pack`
    /// was on `PATH` as `wasm-pack.cmd`, and `Command::new` reported "program
    /// not found".
    #[test]
    fn a_windows_shim_is_looked_for_and_a_plain_name_is_not_mangled() {
        let candidates = program_candidates("wasm-pack");
        if cfg!(windows) {
            assert_eq!(
                candidates,
                vec!["wasm-pack", "wasm-pack.cmd", "wasm-pack.bat"]
            );
        } else {
            assert_eq!(candidates, vec!["wasm-pack"]);
        }
        // A name that already carries an extension is taken as written, so a
        // deliberate `foo.exe` is not turned into `foo.exe.cmd`.
        assert_eq!(program_candidates("tool.exe"), vec!["tool.exe"]);
    }

    /// The RID is a NuGet concept and cargo has never heard of it, so the
    /// mapping is the thing that can be wrong — and a wrong RID packs a
    /// library the .NET host will simply never look at, which is a package
    /// that builds, restores, and throws `DllNotFoundException` on first use.
    #[test]
    fn the_host_rid_names_a_library_that_could_exist() {
        let (rid, library) = host_rid().expect("this platform is mapped");
        assert!(
            [
                "win-x64",
                "win-arm64",
                "linux-x64",
                "linux-arm64",
                "osx-x64",
                "osx-arm64"
            ]
            .contains(&rid),
            "{rid}"
        );
        assert!(library.contains("tinker_pdf_ffi"), "{library}");
        // The three platforms use three different shapes, and getting this
        // from `std::env::consts` rather than from an `if cfg!` is what keeps
        // them right.
        match std::env::consts::OS {
            "windows" => assert_eq!(library, "tinker_pdf_ffi.dll"),
            "linux" => assert_eq!(library, "libtinker_pdf_ffi.so"),
            "macos" => assert_eq!(library, "libtinker_pdf_ffi.dylib"),
            other => panic!("unmapped OS {other}"),
        }
        assert_eq!(
            native_path(rid, &library),
            format!("bindings/dotnet/runtimes/{rid}/native/{library}")
        );
    }

    /// The one failure a dry run of a multi-crate release always produces,
    /// and the one that must not be confused with a broken manifest.
    #[test]
    fn an_unpublished_sibling_is_told_apart_from_a_missing_third_party_crate() {
        let released = vec!["tinker-pdf-math".to_string(), "tinker-pdf".to_string()];
        let ours = "error: failed to prepare local package for uploading\n\n\
                    Caused by:\n  no matching package named `tinker-pdf-math` found\n  \
                    location searched: crates.io index\n";
        assert_eq!(
            missing_internal_dependency(ours, &released).as_deref(),
            Some("tinker-pdf-math")
        );
        // Same sentence, and it is somebody's typo. It must still halt.
        let theirs = "Caused by:\n  no matching package named `serde_jsno` found\n";
        assert_eq!(missing_internal_dependency(theirs, &released), None);
    }

    #[test]
    fn a_duplicate_upload_is_recognised_and_a_real_failure_is_not() {
        assert!(is_already_published(
            "error: crate version `0.0.1` is already uploaded"
        ));
        assert!(is_already_published(
            "409 Conflict: package already exists."
        ));
        assert!(!is_already_published(
            "error: failed to verify package tarball\ncould not compile `tinker-pdf`"
        ));
        assert!(!is_already_published("error: no matching package named"));
    }
}

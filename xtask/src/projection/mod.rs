//! `cargo xtask bindings-project`: writes the projections of the facade on
//! every surface (row SU-12, `docs/design/bindings-write.md`, *The rest of
//! the surface*).
//!
//! [`read`] reads the facade's sources, [`spec`] what a person says beside
//! them and [`ledger`] every number given before; [`plan`] gives each item its
//! shape by the rules, and [`emit`] writes each surface's files of the plan.
//! [`script`] reads the scripts of each area, and `program` makes a program of
//! each on every surface. `cargo xtask check` makes them all again and
//! compares.

pub mod emit;
pub mod hand;
mod instances;
pub mod ledger;
pub mod plan;
mod program;
mod reach;
pub mod read;
pub mod script;
pub mod spec;
#[cfg(test)]
mod tests;
pub mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::coverage::{read_tree, Tree};

/// The directories nothing but the generator writes into, whose files it
/// takes away when it has none of their name to write.
const OWN: &[&str] = &[
    "crates/tinker-pdf-values/src/projected/",
    "crates/tinker-pdf-ffi/src/projected/",
    "bindings/dotnet/Projected/",
    "bindings/js/src/projected/",
    "bindings/python/src/projected/",
    "bindings/ruby/lib/tinker_pdf/projected/",
];

/// What the generator reads: the sources `bindings-coverage` does, the spec,
/// the ledger and the scripts the spec names.
fn read_all(root: &Path) -> Result<Tree, Vec<String>> {
    let mut tree = read_tree(root).map_err(|problem| vec![problem])?;
    let mut read = |file: &str| -> Result<String, Vec<String>> {
        let text = std::fs::read_to_string(root.join(file));
        let text = text.map_err(|error| vec![format!("{file}: {error}")])?;
        let text = text.replace("\r\n", "\n");
        tree.insert(file.to_string(), text.clone());
        Ok(text)
    };
    read(ledger::LEDGER)?;
    for script in spec::read(&read(spec::SPEC)?)?.scripts() {
        read(&script_file(script))?;
    }
    Ok(tree)
}

fn script_file(name: &str) -> String {
    format!("{}/{name}.parity", script::SCRIPTS)
}

/// Everything the generator writes, by its path, the ledger among it.
///
/// # Errors
///
/// Each problem of the spec, the ledger, the plan and the scripts.
pub fn files(tree: &Tree) -> Result<BTreeMap<String, String>, Vec<String>> {
    let mut files = written(tree)?;
    for (path, text) in &mut files {
        if path.ends_with(".rs") {
            *text = formatted(text).map_err(|why| vec![format!("{path}: {why}")])?;
        }
    }
    Ok(files)
}

/// The same with its Rust as the emitters lay it out.
fn written(tree: &Tree) -> Result<BTreeMap<String, String>, Vec<String>> {
    let text = |path: &str| tree.get(path).map_or("", String::as_str);
    let spec = spec::read(text(spec::SPEC))?;
    let mut ledger = ledger::Ledger::read(text(ledger::LEDGER)).map_err(|why| vec![why])?;
    let surface = read::read(tree);
    let hand = hand::read(tree);
    let (plan, problems) = plan::plan(&surface, &spec, &hand, &mut ledger);
    if !problems.is_empty() {
        return Err(problems);
    }
    let scripts = scripts(tree, &spec, &plan)?;
    let mut files = emit::values::files(&plan);
    files.extend(emit::c::files(&plan));
    files.extend(emit::dotnet::files(&plan));
    files.extend(emit::go::files(&plan));
    files.extend(emit::java::files(&plan));
    files.extend(emit::ruby::files(&plan));
    files.extend(emit::python::files(&plan));
    files.extend(emit::js::files(&plan));
    files.extend(emit::statuses::files(&plan, tree).map_err(|why| vec![why])?);
    files.extend(program::files(&plan, &scripts));
    files.insert(ledger::LEDGER.to_string(), ledger.write());
    Ok(files)
}

/// The scripts of every area, and that each calls or shows every item of its
/// area between them.
fn scripts<'a>(
    tree: &Tree,
    spec: &'a spec::Spec,
    plan: &'a plan::Plan,
) -> Result<Vec<script::Script<'a>>, Vec<String>> {
    let mut all = Vec::new();
    let mut problems = Vec::new();
    for area in &spec.areas {
        let mut used = BTreeSet::new();
        let before = problems.len();
        for name in &area.scripts {
            let text = tree.get(&script_file(name)).map_or("", String::as_str);
            match script::read((&area.name, name), text, plan) {
                Ok(script) => {
                    used.extend(script.used(plan));
                    all.push(script);
                }
                Err(why) => problems.push(why),
            }
        }
        if problems.len() > before {
            // One that does not read says nothing of what it calls.
            continue;
        }
        let planned = plan.areas.iter().find(|planned| planned.name == area.name);
        for path in planned.into_iter().flat_map(plan::Area::items) {
            if !used.contains(path) {
                problems.push(format!("no script of {} calls `{path}`", area.name));
            }
        }
    }
    if problems.is_empty() {
        Ok(all)
    } else {
        Err(problems)
    }
}

/// `text` as rustfmt has it, which the workspace's `fmt` gate holds every
/// file to.
fn formatted(text: &str) -> Result<String, String> {
    let wrong = |error: std::io::Error| format!("rustfmt could not be run: {error}");
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2021", "--emit", "stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(wrong)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).map_err(wrong)?;
    }
    let output = child.wait_with_output().map_err(wrong)?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    String::from_utf8(output.stdout).map_err(|_| "rustfmt wrote no UTF-8".to_string())
}

/// The files the generator wrote once and does not any more: what stands in
/// its own directories, and what says in its first line that it is generated.
fn left_over(tree: &Tree, files: &BTreeMap<String, String>) -> BTreeSet<String> {
    let is_own = |(path, text): &(&String, &String)| {
        let head = text.lines().next().unwrap_or_default();
        OWN.iter().any(|dir| path.starts_with(dir)) || head.contains(emit::GENERATED)
    };
    let own = tree.iter().filter(is_own).map(|(path, _)| path);
    own.filter(|path| !files.contains_key(*path))
        .cloned()
        .collect()
}

/// What is wrong with what stands in the repository, where `found` has each
/// file's text, beside the `files` the generator writes.
fn differences(
    tree: &Tree,
    files: &BTreeMap<String, String>,
    found: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, text) in files {
        match found(path) {
            None => problems.push(format!(
                "{path} is not there: `cargo xtask bindings-project`"
            )),
            Some(own) if own.replace("\r\n", "\n") != *text => problems.push(format!(
                "{path} is not what `cargo xtask bindings-project` writes"
            )),
            Some(_) => {}
        }
    }
    for path in left_over(tree, files) {
        problems.push(format!("{path} is none of the generator's files any more"));
    }
    problems
}

/// `cargo xtask check`'s part: that what is committed is what the generator
/// writes.
///
/// # Errors
///
/// Each file that differs, is missing or is one too many.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    let tree = read_all(root)?;
    let files = files(&tree)?;
    let found = |path: &str| std::fs::read_to_string(root.join(path)).ok();
    let problems = differences(&tree, &files, found);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// `cargo xtask bindings-project`: writes every file that differs from what
/// stands there, and takes away those of its own it no longer writes.
///
/// # Errors
///
/// What [`files`] says, and a file that could not be written.
pub fn run(root: &Path) -> Result<(), Vec<String>> {
    let tree = read_all(root)?;
    let files = files(&tree)?;
    let wrong = |path: &str, error: std::io::Error| vec![format!("{path}: {error}")];
    for (path, text) in &files {
        let to = root.join(path);
        if std::fs::read_to_string(&to).is_ok_and(|own| own == *text) {
            continue;
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|error| wrong(path, error))?;
        }
        std::fs::write(&to, text).map_err(|error| wrong(path, error))?;
        println!("bindings-project: wrote {path}");
    }
    for path in left_over(&tree, &files) {
        std::fs::remove_file(root.join(&path)).map_err(|error| wrong(&path, error))?;
        println!("bindings-project: took {path} away");
    }
    Ok(())
}

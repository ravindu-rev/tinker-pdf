//! The statuses of the facade's errors, one an arm: written into the enums
//! that have every status, each in a file written by hand, between two marks
//! there; and in Go, whose constants stand in any number of blocks, into a
//! file of their own.

use std::collections::BTreeMap;

use super::super::plan::{snake, Plan, Status};
use super::{code_as, java, said, Out, GENERATED};
use crate::coverage::Tree;

pub const OPENS: &str = "<projected statuses>";
const CLOSES: &str = "</projected statuses>";

/// How one status is written.
type Write = fn(&Status, &mut Out);

/// The files with the marks, and how each has a status.
const FILES: &[(&str, Write)] = &[
    ("crates/tinker-pdf-ffi/src/lib.rs", |status, out| {
        out.lines("/// ", &sentence(status));
        out.line(&format!("{} = {},", status.name, status.number));
    }),
    ("bindings/dotnet/TinkerPdf.cs", |status, out| {
        let text = sentence(status);
        let text: Vec<String> = text
            .iter()
            .map(|line| code_as("<c>", "</c>", line))
            .collect();
        out.line("/// <summary>");
        out.lines("/// ", &text);
        out.line("/// </summary>");
        out.line(&format!("{} = {},", status.name, status.number));
    }),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/TinkerPdf.java",
        |status, out| {
            let text = sentence(status).join(" ");
            out.line(&format!("/** {} */", java::code(&text)));
            out.line(&format!("{},", snake(&status.name).to_uppercase()));
        },
    ),
    ("bindings/ruby/lib/tinker_pdf.rb", |status, out| {
        let name = snake(&status.name).to_uppercase();
        out.lines("# ", &sentence(status));
        out.line(&format!("{name} = {}", status.number));
    }),
];

/// What a status says: the arm, and what the facade says of it.
fn sentence(status: &Status) -> Vec<String> {
    let mut out = vec![format!("`{}`.", status.path)];
    let said = said(&status.doc);
    if let [first, ..] = &said[..] {
        out[0] = format!("`{}`: {first}", status.path);
        out.extend(said.into_iter().skip(1));
    }
    out
}

/// Every status up to the last, a number no arm has any more among them:
/// Java's constants are counted.
fn every(plan: &Plan) -> Vec<Status> {
    let mut out: Vec<Status> = Vec::new();
    for status in &plan.statuses {
        let next = out.last().map_or(status.number, |last| last.number + 1);
        for number in next..status.number {
            out.push(Status {
                path: format!("the facade's no more, {number}"),
                name: format!("Gone{number}"),
                number,
                of: 0,
                arm: 0,
                doc: Vec::new(),
            });
        }
        out.push(status.clone());
    }
    out
}

/// Every file with statuses in it, by its path, as it stands in `tree` but for
/// what is between the marks.
///
/// # Errors
///
/// A file without them.
pub fn files(plan: &Plan, tree: &Tree) -> Result<BTreeMap<String, String>, String> {
    let mut files = BTreeMap::new();
    let all = every(plan);
    for (path, write) in FILES {
        let Some(text) = tree.get(*path) else {
            continue;
        };
        let text = text.replace("\r\n", "\n");
        let mark = |mark: &str| {
            let mut lines = text.lines();
            let at = lines.position(|line| line.trim_end().ends_with(mark));
            at.ok_or_else(|| format!("{path} has no `{mark}`"))
        };
        let (opens, closes) = (mark(OPENS)?, mark(CLOSES)?);
        let lines: Vec<&str> = text.lines().collect();
        let first = lines[opens];
        let indent = &first[..first.len() - first.trim_start().len()];
        let mut out = Out::default();
        lines[..=opens].iter().for_each(|line| out.line(line));
        for status in &all {
            let mut own = Out::default();
            write(status, &mut own);
            for line in own.end().lines() {
                out.line(&format!("{indent}{line}"));
            }
        }
        lines[closes..].iter().for_each(|line| out.line(line));
        files.insert((*path).to_string(), out.end());
    }
    let mut go = Out::new(&format!("// {GENERATED}"));
    go.line("");
    go.line("package tinkerpdf");
    if !all.is_empty() {
        go.line("");
        go.line("// #include \"tinker_pdf.h\"");
        go.line("import \"C\"");
        go.line("");
        go.line("// The facade's errors, a status an arm.");
        go.line("const (");
        for status in &all {
            let name = snake(&status.name).to_uppercase();
            let mut text = sentence(status);
            text[0] = format!("Status{}: {}", status.name, text[0]);
            go.lines("\t// ", &text);
            go.line(&format!(
                "\tStatus{} Status = C.TPDF_STATUS_{name}",
                status.name
            ));
        }
        go.line(")");
    }
    files.insert("bindings/go/projected_statuses.go".to_string(), go.end());
    Ok(files)
}

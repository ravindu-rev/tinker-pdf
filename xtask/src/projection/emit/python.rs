//! Python: `bindings/python/src/projected/`, a module an area, over
//! `values.rs`.

use std::collections::BTreeMap;

use super::super::plan::{snake, Area, Call, Is, Plan, Taken, Type};
use super::super::read::Receiver;
use super::c::receiver;
use super::values::letters;
use super::{answered, lend_receiver, said, Out, GENERATED};

/// Where the files are.
const DIR: &str = "bindings/python/src/projected";

/// Words Python or Rust keeps for itself, and the names the generated code
/// uses.
const RESERVED: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "const",
    "continue", "crate", "def", "del", "dyn", "elif", "else", "enum", "except", "extern", "false",
    "finally", "fn", "for", "from", "global", "if", "impl", "import", "in", "is", "lambda", "let",
    "loop", "match", "mod", "move", "mut", "nonlocal", "not", "or", "pass", "pub", "raise", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "unsafe", "use",
    "where", "while", "with", "yield", "cx", "py", "this", "node", "made", "give", "box", "macro",
    "final", "override", "virtual", "abstract", "do", "priv", "typeof", "unsized",
];

/// Every file of the module the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut root = Out::new(&format!("//! {GENERATED}"));
    root.line("");
    root.line("use pyo3::prelude::*;");
    root.line("");
    let areas = plan
        .areas
        .iter()
        .filter(|area| !area.calls.is_empty() || !area.constants.is_empty());
    let areas: Vec<&Area> = areas.collect();
    for area in &areas {
        root.line(&format!("mod {};", area.name));
        files.insert(format!("{DIR}/{}.rs", area.name), write_area(area, plan));
    }
    root.line("");
    root.line("/// Puts what each area has in the module.");
    root.line("pub fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {");
    for area in &areas {
        root.line(&format!("{}::register(module)?;", area.name));
    }
    root.line("Ok(())");
    root.line("}");
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files
}

pub fn word(name: &str) -> String {
    super::safe(name, RESERVED)
}

/// The Rust function a call is.
fn function(call: &Call, plan: &Plan) -> String {
    let before = match &call.owner {
        Some(owner) => snake(&plan.of(owner).name),
        None => call.module.join("_"),
    };
    if before.is_empty() {
        format!("call_{}", call.name)
    } else {
        format!("{before}_{}", call.name)
    }
}

fn write_area(area: &Area, plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("#![allow(clippy::too_many_arguments)]");
    out.line("");
    out.line("use pyo3::prelude::*;");
    out.line("#[allow(unused_imports)]");
    out.line("use tinker_pdf_values::{Cx, Node};");
    out.line("");
    out.line("#[allow(unused_imports)]");
    out.line("use crate::values::{self as crossing, add, method, static_method};");
    for call in &area.calls {
        write_call(call, plan, &mut out);
    }
    out.line("");
    out.line("/// Puts what the area has in the module.");
    out.line("pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {");
    for call in &area.calls {
        let own = function(call, plan);
        let wrapped = format!("wrap_pyfunction!({own}, module)?.into_any()");
        match &call.owner {
            Some(owner) => {
                let class = class(plan.of(owner));
                let door = if call.receiver == Receiver::None {
                    "static_method"
                } else {
                    "method"
                };
                out.line(&format!(
                    "{door}(module, \"{class}\", \"{}\", {wrapped})?;",
                    call.name
                ));
            }
            None => out.line(&format!(
                "add(module, \"{}\", \"{}\", {wrapped})?;",
                call.module.join("."),
                call.name
            )),
        }
    }
    for constant in &area.constants {
        out.line(&format!(
            "add(module, \"{}\", \"{}\", crossing::give(module.py(), tinker_pdf::{}, \"{}\", &Cx::new())?.into_bound(module.py()))?;",
            constant.module().join("."),
            constant.last(),
            constant.path,
            letters(&constant.is, plan)
        ));
    }
    out.line("Ok(())");
    out.line("}");
    out.end()
}

/// The class of the module the calls on a type hang on.
fn class(ty: &Type) -> String {
    ty.name.clone()
}

/// The lines that make an argument what the facade takes, and what is
/// written for it in the call.
fn argument(
    own: &str,
    name: &str,
    arg: (&Is, Taken),
    made: (&str, &str),
    plan: &Plan,
) -> (Vec<String>, String) {
    let ((is, how), (make, lend)) = (arg, made);
    let changes = if how == Taken::Changed { "mut " } else { "" };
    let lines = vec![
        format!(
            "let {own} = crossing::node({own}, \"{}\", \"{name}\")?;",
            letters(is, plan)
        ),
        format!("let {changes}{own}: {make} = crossing::made(&{own}, \"{name}\", &cx)?;"),
    ];
    (lines, lend.replace("{}", own))
}

fn write_call(call: &Call, plan: &Plan, out: &mut Out) {
    let mut parameters = vec!["py: Python<'_>".to_string()];
    let mut signature = Vec::new();
    let mut lines = Vec::new();
    let mut lent = Vec::new();
    let mut changed = Vec::new();
    if let Some((name, is, how)) = receiver(call, plan) {
        parameters.push("this: &Bound<'_, PyAny>".to_string());
        signature.push("this".to_string());
        let make = match &is {
            Is::Type(path) => plan.of(path).rust(),
            _ => String::new(),
        };
        let lend = lend_receiver(call, how);
        let (own, given) = argument("this", &name, (&is, how), (&make, lend), plan);
        lines.extend(own);
        lent.push(given);
        if how == Taken::Changed {
            changed.push("this".to_string());
        }
    }
    let last = call
        .args
        .iter()
        .rposition(|arg| !matches!(arg.is, Is::Option(_)));
    for (at, arg) in call.args.iter().enumerate() {
        let own = word(&arg.name);
        let left_out = matches!(arg.is, Is::Option(_)) && last.is_none_or(|last| at > last);
        if left_out {
            parameters.push(format!("{own}: Option<&Bound<'_, PyAny>>"));
            signature.push(format!("{own}=None"));
            lines.push(format!(
                "let none = py.None().into_bound(py);\nlet {own} = {own}.unwrap_or(&none);"
            ));
        } else {
            parameters.push(format!("{own}: &Bound<'_, PyAny>"));
            signature.push(own.clone());
        }
        let made = (arg.make.as_str(), arg.lend.as_str());
        let (more, given) = argument(&own, &arg.name, (&arg.is, arg.taken), made, plan);
        lines.extend(more);
        lent.push(given);
        if arg.taken == Taken::Changed {
            changed.push(own);
        }
    }
    out.line("");
    let doc = said(&call.doc);
    out.lines("/// ", &doc);
    out.line("#[pyfunction]");
    out.line(&format!(
        "#[pyo3(name = \"{}\", signature = ({}))]",
        call.name,
        signature.join(", ")
    ));
    out.line(&format!(
        "fn {}({}) -> PyResult<Py<PyAny>> {{",
        function(call, plan),
        parameters.join(", ")
    ));
    out.line("let cx = Cx::new();");
    let (before, answer) = answered(call, &lent, &changed);
    for line in lines.into_iter().chain(before) {
        out.line(&line);
    }
    out.line(&format!(
        "crossing::give(py, {answer}, \"{}\", &cx)",
        letters(&call.answer, plan)
    ));
    out.line("}");
}

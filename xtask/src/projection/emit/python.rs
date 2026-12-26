//! Python: `bindings/python/src/projected/`, a module an area, over
//! `values.rs`.

use std::collections::BTreeMap;

use super::super::plan::{snake, Area, Call, Is, Plan, Side, Taken, Type};
use super::super::read::Receiver;
use super::c::{has_clone, receiver};
use super::values::letters;
use super::{
    answered, arranged, closure, lend_receiver, made_as, said, settled, shared, Door, Out,
    GENERATED,
};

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

/// The words Python keeps for itself, which no attribute can be asked for by.
const KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// Every file of the module the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut root = Out::new(&format!("//! {GENERATED}"));
    root.line("");
    root.line("use pyo3::prelude::*;");
    root.line("");
    let areas = plan.areas.iter().filter(|area| {
        let object = |path: &String| own_object(plan.of(path));
        let has = area.types.iter().any(object);
        has || !area.calls.is_empty() || !area.constants.is_empty()
    });
    let areas: Vec<&Area> = areas.collect();
    for area in &areas {
        root.line(&format!("pub mod {};", area.name));
        files.insert(format!("{DIR}/{}.rs", area.name), write_area(area, plan));
    }
    root.line("pub mod objects;");
    root.line("");
    root.line("/// Puts what each area has in the module.");
    root.line("pub fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {");
    for area in &areas {
        root.line(&format!("{}::register(module)?;", area.name));
    }
    root.line("Ok(())");
    root.line("}");
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files.insert(format!("{DIR}/objects.rs"), objects(plan));
    files
}

/// Whether the type is a live object this binding has no class of by hand.
fn own_object(ty: &Type) -> bool {
    ty.is_object() && !ty.is_carried(Side::Python)
}

/// The Rust type of the class that holds a live object.
fn held(ty: &Type) -> String {
    format!("Py{}", ty.on(Side::Python))
}

/// Where that type is, from a module of an area.
fn path_of(ty: &Type, plan: &Plan) -> String {
    let area = plan.areas.iter().find(|area| area.types.contains(&ty.path));
    match area {
        Some(area) if own_object(ty) => format!("crate::projected::{}::{}", area.name, held(ty)),
        _ => format!("crate::objects::{}", held(ty)),
    }
}

/// `objects.rs`: what holds each live object, by its type's number.
fn objects(plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("use pyo3::prelude::*;");
    out.line("use tinker_pdf_values::Object;");
    out.line("");
    out.line("use crate::values::{self as crossing, Refused};");
    out.line("");
    let mut all: Vec<&Type> = plan.types.values().filter(|ty| ty.is_object()).collect();
    all.sort_by_key(|ty| ty.number);
    out.line("/// An object of the class that holds a live object of the facade.");
    out.line("pub fn holding(py: Python<'_>, object: &Object) -> PyResult<Py<PyAny>> {");
    out.line("match object.of {");
    for ty in &all {
        let class = path_of(ty, plan);
        out.line(&format!(
            "{} => crossing::holding::<{class}>(py, object),",
            ty.number
        ));
    }
    out.line("_ => { let _ = py; Err(crossing::no_class()) }");
    out.line("}");
    out.line("}");
    out.line("");
    out.line("/// The live object `value` holds, to stand in a value as one of the type");
    out.line("/// `of`.");
    out.line("pub fn lent(value: &Bound<'_, PyAny>, of: u16) -> Result<Object, Refused> {");
    out.line("match of {");
    for ty in all.iter().filter(|ty| plan.held.contains(&ty.path)) {
        let door = if ty.clone { "cloned" } else { "moved" };
        out.line(&format!(
            "{} => crossing::{door}::<{}>(value, of, \"{}\"),",
            ty.number,
            path_of(ty, plan),
            ty.on(Side::Python)
        ));
    }
    out.line("_ => { let _ = value; Err(crossing::no_class().into()) }");
    out.line("}");
    out.line("}");
    out.end()
}

pub fn word(name: &str) -> String {
    super::safe(name, RESERVED)
}

/// What a call is asked for by from Python.
pub fn called(call: &Call) -> String {
    super::safe(&call.on(Side::Python), KEYWORDS)
}

/// The Rust function a call is.
fn function(call: &Call, plan: &Plan) -> String {
    let before = match &call.owner {
        Some(owner) => snake(&plan.of(owner).name),
        None => call.module.join("_"),
    };
    if before.is_empty() {
        format!("call_{}", call.on(Side::Python))
    } else {
        format!("{before}_{}", call.on(Side::Python))
    }
}

fn write_area(area: &Area, plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("#![allow(clippy::clone_on_copy, clippy::too_many_arguments)]");
    out.line("");
    out.line("use pyo3::prelude::*;");
    out.line("#[allow(unused_imports)]");
    out.line("use tinker_pdf_values::{Cx, Held, Node, Share, Take};");
    out.line("");
    out.line("#[allow(unused_imports)]");
    out.line("use crate::values::{self as crossing, add, method, static_method};");
    let own = area.types.iter().map(|path| plan.of(path));
    let own: Vec<&Type> = own.filter(|ty| own_object(ty)).collect();
    for ty in &own {
        let (class, rust) = (held(ty), ty.held());
        out.line("");
        let doc = said(&ty.doc);
        out.lines("/// ", &doc);
        out.line(&format!(
            "#[pyclass(name = \"{}\", module = \"tinker_pdf\")]",
            ty.on(Side::Python)
        ));
        out.line(&format!("pub struct {class} {{ held: Held<{rust}> }}"));
        out.line("");
        out.line(&format!("tinker_pdf_values::holds!({class}, {rust});"));
        let mut calls = area.calls.iter();
        let step = calls.find(|call| call.steps && call.owner.as_ref() == Some(&ty.path));
        if let Some(step) = step {
            out.line("");
            out.line("#[pymethods]");
            out.line(&format!("impl {class} {{"));
            out.line("fn __iter__(own: PyRef<'_, Self>) -> PyRef<'_, Self> {");
            out.line("own");
            out.line("}");
            out.line("");
            out.line("fn __next__(own: &Bound<'_, Self>) -> PyResult<Option<Py<PyAny>>> {");
            out.line(&format!(
                "let one = {}(own.py(), own)?;",
                function(step, plan)
            ));
            out.line("Ok((!one.is_none(own.py())).then_some(one))");
            out.line("}");
            out.line("}");
        }
    }
    for call in &area.calls {
        write_call(call, plan, &mut out);
    }
    out.line("");
    out.line("/// Puts what the area has in the module.");
    out.line("pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {");
    for ty in &own {
        out.line(&format!("module.add_class::<{}>()?;", held(ty)));
    }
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
                    called(call)
                ));
            }
            None => out.line(&format!(
                "add(module, \"{}\", \"{}\", {wrapped})?;",
                call.module.join("."),
                called(call)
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
pub fn class(ty: &Type) -> String {
    ty.on(Side::Python)
}

/// How an argument is taken: the parameter's type, the lines that make it what
/// the facade takes, and what is written for it in the call. `by` is what the
/// call is called.
fn argument(
    own: &str,
    name: &str,
    (is, how): (&Is, Taken),
    (make, lend): (&str, &str),
    by: &str,
    plan: &Plan,
) -> (String, Vec<String>, String) {
    if let Is::Function(args, answer) = is {
        let door = if how == Taken::Kept { "kept" } else { "host" };
        let line = format!(
            "let {own} = crossing::{door}({own}, \"{name}\", \"{}\", \"{}\")?;",
            letters(&Is::Tuple(args.clone()), plan),
            letters(answer, plan)
        );
        let given = closure(lend, own, is);
        return ("&Bound<'_, PyAny>".to_string(), vec![line], given);
    }
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let object = match inner {
        Is::Type(path) => Some(plan.of(path)).filter(|ty| ty.is_object()),
        _ => None,
    };
    let Some(object) = object else {
        let changes = if how == Taken::Changed { "mut " } else { "" };
        let lines = vec![
            format!(
                "let {own} = crossing::node({own}, \"{}\", \"{name}\")?;",
                letters(is, plan)
            ),
            format!("let {changes}{own}: {make} = crossing::made(&{own}, \"{name}\", &cx)?;"),
        ];
        let kind = "&Bound<'_, PyAny>".to_string();
        return (kind, lines, lend.replace("{}", own));
    };
    let door = Door::of(how, has_clone(is, plan));
    let kind = format!("&Bound<'_, {}>", path_of(object, plan));
    let (get, by) = match door {
        Door::Lent | Door::Cloned => ("lent", String::new()),
        Door::Changed => ("changed", String::new()),
        Door::Spent => ("spent", format!(", \"{by}\"")),
    };
    let (borrow, own_mut, reference) = if door.writes() {
        ("try_borrow_mut", "mut ", "&mut ")
    } else {
        ("try_borrow", "", "&")
    };
    let clone = match (door, optional) {
        (Door::Cloned, true) => ".cloned()",
        (Door::Cloned, false) => ".clone()",
        _ => "",
    };
    let lines = if optional {
        let through = if door.writes() { "as_mut" } else { "as_ref" };
        vec![
            format!("let {own_mut}{own} = {own}.map(|own| own.{borrow}()).transpose()?;"),
            format!(
                "let {own} = {own}.{through}().map(|own| crossing::{get}({reference}**own, \"{name}\"{by})).transpose()?{clone};"
            ),
        ]
    } else {
        vec![
            format!("let {own_mut}{own} = {own}.{borrow}()?;"),
            format!("let {own} = crossing::{get}({reference}*{own}, \"{name}\"{by})?{clone};"),
        ]
    };
    // What a type is shared by is lent out of the share.
    let given = if optional { lend } else { "{}" };
    (kind, lines, given.replace("{}", own))
}

/// Whether a call runs without the interpreter's lock: any but one on a value
/// alone, which asks nothing of a document.
fn is_apart(call: &Call, plan: &Plan) -> bool {
    let is_object = |is: &Is| match is {
        Is::Type(path) => plan.of(path).is_object(),
        _ => false,
    };
    let owner = call.owner.as_ref().map(|owner| plan.of(owner));
    let takes_one = call.args.iter().any(|arg| match &arg.is {
        Is::Option(of) => is_object(of),
        is => is_object(is),
    });
    owner.is_none_or(Type::is_object) || takes_one
}

fn write_call(call: &Call, plan: &Plan, out: &mut Out) {
    let mut parameters = vec!["py: Python<'_>".to_string()];
    let mut signature = Vec::new();
    let mut lines = Vec::new();
    let mut lent = Vec::new();
    let mut changed = Vec::new();
    let by = match &call.owner {
        Some(owner) => format!("{}.{}", class(plan.of(owner)), called(call)),
        None => [&call.module[..], &[called(call)]].concat().join("."),
    };
    if let Some((name, is, how)) = receiver(call, plan) {
        let make = match &is {
            Is::Type(path) => made_as(plan.of(path)),
            _ => String::new(),
        };
        let lend = lend_receiver(call, how);
        let taken = argument("this", &name, (&is, how), (&make, lend), &by, plan);
        let (kind, own, given) = taken;
        parameters.push(format!("this: {kind}"));
        signature.push("this".to_string());
        lines.push(("this".to_string(), own));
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
        let made = (arg.make.as_str(), arg.lend.as_str());
        let taken = argument(&own, &arg.name, (&arg.is, arg.taken), made, &by, plan);
        let (kind, mut more, given) = taken;
        let is_option = matches!(arg.is, Is::Option(_));
        let left_out = is_option && last.is_none_or(|last| at > last);
        // A value may be None by itself; an object is then none at all.
        let is_object = is_option && arg.taken != Taken::Made;
        if left_out {
            parameters.push(format!("{own}: Option<{kind}>"));
            signature.push(format!("{own}=None"));
            if !is_object {
                let own = format!(
                    "let none = py.None().into_bound(py);\nlet {own} = {own}.unwrap_or(&none);"
                );
                more.insert(0, own);
            }
        } else {
            let kind = if is_object {
                format!("Option<{kind}>")
            } else {
                kind
            };
            parameters.push(format!("{own}: {kind}"));
            signature.push(own.clone());
        }
        lines.push((own.clone(), more));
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
        called(call),
        signature.join(", ")
    ));
    out.line(&format!(
        "fn {}({}) -> PyResult<Py<PyAny>> {{",
        function(call, plan),
        parameters.join(", ")
    ));
    out.line("let cx = Cx::new();");
    let error = call.error.as_ref();
    let error = error.map_or_else(String::new, |error| letters(error, plan));
    let refused = format!("crossing::refused(py, error, \"{error}\", &cx)");
    let within = if is_apart(call, plan) {
        "py.detach(|| {})"
    } else {
        "{}"
    };
    let functions = call.args.iter().filter(|arg| arg.taken == Taken::Called);
    let functions: Vec<String> = functions.map(|arg| word(&arg.name)).collect();
    let own = answered(call, &lent, &changed, &refused, within);
    let (before, answer) = settled(&functions, own);
    let answer = shared(call, answer);
    for line in arranged(call, lines).into_iter().chain(before) {
        out.line(&line);
    }
    out.line(&format!(
        "crossing::give(py, {answer}, \"{}\", &cx)",
        letters(&call.answer, plan)
    ));
    out.line("}");
}

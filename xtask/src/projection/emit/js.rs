//! JavaScript: `bindings/js/src/projected/`, a module an area, over
//! `values.rs`, behind the feature `whole-surface`.

use std::collections::BTreeMap;

use super::super::plan::{
    camel, pascal, snake, Area, Call, Constant, Field, Is, Plan, Shape, Taken, Type,
};
use super::c::receiver;
use super::values::letters;
use super::{answered, lend_receiver, said, Out, GENERATED};

/// Where the files are.
const DIR: &str = "bindings/js/src/projected";

/// Words Rust keeps for itself, and the names the generated code uses.
const RESERVED: &[&str] = &[
    "Self", "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
    "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "cx", "node", "made", "give", "box", "macro", "final",
    "override", "virtual", "abstract", "do", "priv", "typeof", "unsized", "yield", "try",
];

/// Words JavaScript keeps for itself, which a parameter may not have.
const JS_RESERVED: &[&str] = &[
    "arguments",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "eval",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Every file of the module the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut root = Out::new(&format!("//! {GENERATED}"));
    root.line("");
    for area in &plan.areas {
        root.line(&format!("mod {};", area.name));
        files.insert(format!("{DIR}/{}.rs", area.name), write_area(area, plan));
    }
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files
}

fn word(name: &str) -> String {
    super::safe(name, RESERVED)
}

fn write_area(area: &Area, plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("#![allow(clippy::too_many_arguments)]");
    out.line("");
    out.line("use wasm_bindgen::prelude::*;");
    out.line("#[allow(unused_imports)]");
    out.line("use tinker_pdf_values::Cx;");
    out.line("");
    out.line("#[allow(unused_imports)]");
    out.line("use crate::values as crossing;");
    let types: Vec<&Type> = area
        .types
        .iter()
        .map(|path| plan.of(path))
        .filter(|ty| !ty.is_object())
        .collect();
    if !types.is_empty() {
        out.line("");
        out.line("/// The types of the area, for TypeScript.");
        out.line("#[wasm_bindgen(typescript_custom_section)]");
        out.line("const TYPES: &str = r##\"");
        for ty in types {
            interface(ty, plan, &mut out);
        }
        out.line("\"##;");
    }
    for call in &area.calls {
        write_call(call, plan, &mut out);
    }
    for constant in &area.constants {
        write_constant(constant, plan, &mut out);
    }
    out.end()
}

/// The TypeScript type of a value of a kind.
fn of(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "undefined".to_string(),
        Is::Bool => "boolean".to_string(),
        Is::Int(64) | Is::Uint(64) => "bigint".to_string(),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real => "number".to_string(),
        Is::Char | Is::Text => "string".to_string(),
        Is::Bytes => "Uint8Array".to_string(),
        Is::Option(inner) => format!("{} | undefined", of(inner, plan)),
        Is::List(inner) => match &**inner {
            Is::Option(_) | Is::Result(..) => format!("({})[]", of(inner, plan)),
            _ => format!("{}[]", of(inner, plan)),
        },
        Is::Tuple(all) => {
            let all: Vec<String> = all.iter().map(|one| of(one, plan)).collect();
            format!("[{}]", all.join(", "))
        }
        Is::Result(right, wrong) => format!(
            "{{ ok: {}, error?: undefined }} | {{ ok?: undefined, error: {} }}",
            of(right, plan),
            of(wrong, plan)
        ),
        Is::Page => "number".to_string(),
        Is::Type(path) => plan.of(path).name.clone(),
    }
}

fn comment(before: &str, doc: &[String], out: &mut Out) {
    let lines: Vec<String> = said(doc)
        .iter()
        .map(|line| line.replace("*/", "* /"))
        .collect();
    match &lines[..] {
        [] => {}
        [only] => out.line(&format!("{before}/** {only} */")),
        all => {
            out.line(&format!("{before}/**"));
            out.lines(&format!("{before} * "), all);
            out.line(&format!("{before} */"));
        }
    }
}

/// `x0: number`, or `x0?: number` for one that may be absent.
fn member(field: &Field, plan: &Plan) -> String {
    let name = camel(&field.name);
    match &field.is {
        Is::Option(inner) => format!("{name}?: {}", of(inner, plan)),
        is => format!("{name}: {}", of(is, plan)),
    }
}

fn interface(ty: &Type, plan: &Plan, out: &mut Out) {
    let own = &ty.name;
    comment("", &ty.doc, out);
    match &ty.shape {
        Shape::Object => {}
        Shape::Plain(arms) => {
            let all: Vec<String> = arms
                .iter()
                .map(|arm| format!("\"{}\"", snake(&arm.name)))
                .collect();
            out.line(&format!("export type {own} ="));
            for (at, (arm, name)) in arms.iter().zip(&all).enumerate() {
                comment("  ", &arm.doc, out);
                let end = if at + 1 == all.len() { ";" } else { "" };
                out.line(&format!("  | {name}{end}"));
            }
        }
        Shape::Struct(_, fields) => {
            out.line(&format!("export interface {own} {{"));
            for field in fields {
                comment("  ", &field.doc, out);
                out.line(&format!("  {};", member(field, plan)));
            }
            out.line("}");
        }
        Shape::Number(_, _, is) => {
            out.line(&format!("export interface {own} {{"));
            out.line("  /** The number it is. */");
            out.line(&format!("  value: {};", of(is, plan)));
            out.line("}");
        }
        Shape::Arms(arms) => {
            out.line(&format!("export type {own} ="));
            for (at, arm) in arms.iter().enumerate() {
                comment("  ", &arm.doc, out);
                let mut all = vec![format!("kind: \"{}\"", snake(&arm.name))];
                all.extend(arm.fields.iter().map(|field| member(field, plan)));
                let end = if at + 1 == arms.len() { ";" } else { "" };
                out.line(&format!("  | {{ {} }}{end}", all.join("; ")));
            }
        }
    }
}

/// The type a parameter takes: of a type with a default, some of its fields.
fn taken(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Type(path)
            if plan.of(path).default && matches!(plan.of(path).shape, Shape::Struct(..)) =>
        {
            format!("Partial<{}>", plan.of(path).name)
        }
        is => of(is, plan),
    }
}

/// The function a call is, in Rust and in JavaScript.
pub fn names(call: &Call, plan: &Plan) -> (String, String) {
    let (rust, before) = match &call.owner {
        Some(owner) => {
            let name = &plan.of(owner).name;
            (snake(name), camel(&snake(name)))
        }
        None => {
            let all: String = call.module.iter().map(|segment| pascal(segment)).collect();
            (call.module.join("_"), camel(&snake(&all)))
        }
    };
    if before.is_empty() {
        (format!("call_{}", call.name), camel(&call.name))
    } else {
        (
            format!("{rust}_{}", call.name),
            format!("{before}{}", pascal(&call.name)),
        )
    }
}

fn write_call(call: &Call, plan: &Plan, out: &mut Out) {
    let mut parameters = Vec::new();
    let mut lines = Vec::new();
    let mut lent = Vec::new();
    let mut changed = Vec::new();
    let mut take = |name: &str, (is, how): (&Is, Taken), (make, lend): (&str, &str)| {
        let own = word(name);
        let js = super::safe(&camel(name), JS_RESERVED);
        let kind = match is {
            Is::Option(inner) => format!("{} | undefined", taken(inner, plan)),
            is => taken(is, plan),
        };
        parameters.push(format!(
            "#[wasm_bindgen(js_name = {js}, unchecked_param_type = \"{kind}\")] {own}: &JsValue"
        ));
        let changes = if how == Taken::Changed { "mut " } else { "" };
        lines.push(format!(
            "let {own} = crossing::node({own}, \"{}\", \"{js}\")?;",
            letters(is, plan)
        ));
        lines.push(format!(
            "let {changes}{own}: {make} = crossing::made(&{own}, \"{js}\", &cx)?;"
        ));
        lent.push(lend.replace("{}", &own));
        if how == Taken::Changed {
            changed.push(own);
        }
    };
    if let Some((name, is, how)) = receiver(call, plan) {
        let make = match &is {
            Is::Type(path) => plan.of(path).rust(),
            _ => String::new(),
        };
        take(&name, (&is, how), (&make, lend_receiver(call, how)));
    }
    for arg in &call.args {
        take(&arg.name, (&arg.is, arg.taken), (&arg.make, &arg.lend));
    }
    let (rust, js) = names(call, plan);
    out.line("");
    out.lines("/// ", &said(&call.doc));
    out.line(&format!(
        "#[wasm_bindgen(js_name = {js}, unchecked_return_type = \"{}\")]",
        of(&call.answer, plan)
    ));
    out.line(&format!(
        "pub fn {rust}({}) -> Result<JsValue, JsError> {{",
        parameters.join(", ")
    ));
    out.line("let cx = Cx::new();");
    let (before, answer) = answered(call, &lent, &changed);
    for line in lines.into_iter().chain(before) {
        out.line(&line);
    }
    out.line(&format!(
        "crossing::give({answer}, \"{}\", &cx)",
        letters(&call.answer, plan)
    ));
    out.line("}");
}

/// The function a constant is in JavaScript.
pub fn constant_name(constant: &Constant) -> String {
    let module = constant.module();
    let all: String = module.iter().map(|segment| pascal(segment)).collect();
    let own = constant.last().to_lowercase();
    let before = camel(&snake(&all));
    if before.is_empty() {
        camel(&own)
    } else {
        format!("{before}{}", pascal(&own))
    }
}

/// A constant is a function without arguments: a module of wasm-bindgen's
/// exports functions and classes, and no value.
fn write_constant(constant: &Constant, plan: &Plan, out: &mut Out) {
    let js = constant_name(constant);
    out.line("");
    out.lines("/// ", &said(&constant.doc));
    out.line(&format!(
        "#[wasm_bindgen(js_name = {js}, unchecked_return_type = \"{}\")]",
        of(&constant.is, plan)
    ));
    out.line(&format!(
        "pub fn constant_{}() -> Result<JsValue, JsError> {{",
        constant.name
    ));
    out.line(&format!(
        "crossing::give(tinker_pdf::{}, \"{}\", &Cx::new())",
        constant.path,
        letters(&constant.is, plan)
    ));
    out.line("}");
}

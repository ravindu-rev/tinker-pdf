//! JavaScript: `bindings/js/src/projected/`, a module an area, over
//! `values.rs`, behind the feature `whole-surface`.

use std::collections::BTreeMap;

use super::super::plan::{
    camel, pascal, snake, Area, Call, Constant, Field, Hold, Is, Plan, Shape, Side, Taken, Type,
};
use super::super::read::Receiver;
use super::c::receiver;
use super::values::letters;
use super::{
    answered, arranged, beside_kind, closure, lend_receiver, lent_option, made_as, said, settled,
    shared, Door, Out, GENERATED,
};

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
    let areas = plan.areas.iter();
    for area in areas.filter(|area| !area.is_bare(plan, Side::JavaScript)) {
        root.line(&format!("pub mod {};", area.name));
        files.insert(format!("{DIR}/{}.rs", area.name), write_area(area, plan));
    }
    root.line("pub mod objects;");
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files.insert(format!("{DIR}/objects.rs"), objects(plan));
    files
}

/// Whether the type is a live object this binding has no class of by hand.
fn own_object(ty: &Type) -> bool {
    ty.is_object() && !ty.is_carried(Side::JavaScript)
}

/// The class that holds a live object, which is its Rust type's name as well.
pub fn class(ty: &Type) -> String {
    match ty.carried.get(&Side::JavaScript) {
        Some(name) => name.clone(),
        None => match ty.on(Side::JavaScript) {
            // One the spec has named so is not named so twice.
            name if name.starts_with("Pdf") => name,
            name => format!("Pdf{name}"),
        },
    }
}

/// Where that class is, from a module of an area.
fn path_of(ty: &Type, plan: &Plan) -> String {
    let area = plan.areas.iter().find(|area| area.types.contains(&ty.path));
    match area {
        Some(area) if own_object(ty) => format!("crate::projected::{}::{}", area.name, class(ty)),
        _ => format!("crate::objects::{}", class(ty)),
    }
}

/// `objects.rs`: what holds each live object, by its type's number.
fn objects(plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("use tinker_pdf_values::Object;");
    out.line("use wasm_bindgen::prelude::*;");
    out.line("");
    out.line("use crate::values as crossing;");
    let mut all: Vec<&Type> = plan.types.values().filter(|ty| ty.is_object()).collect();
    all.sort_by_key(|ty| ty.number);
    for ty in &all {
        let is_held = plan.held.contains(&ty.path);
        if !ty.clone && !is_held {
            continue;
        }
        out.line("");
        out.line(&format!("use {};", path_of(ty, plan)));
        out.line("");
        out.line("#[wasm_bindgen]");
        out.line(&format!("impl {} {{", class(ty)));
        let (what, own, keep) = if ty.clone {
            (
                "A clone of what it holds, for a value to hold",
                "&self",
                "keep",
            )
        } else {
            (
                "What it holds, which a value has from then on",
                "&mut self",
                "give_up",
            )
        };
        out.line(&format!("/// {what}, by its place."));
        out.line("#[wasm_bindgen(js_name = __held, skip_typescript)]");
        out.line(&format!(
            "pub fn held_for_a_value({own}) -> Result<u32, JsValue> {{"
        ));
        let (number, name) = (ty.number, camel(&snake(&ty.name)));
        out.line(&format!("crossing::{keep}(self, {number}, \"{name}\")"));
        out.line("}");
        out.line("}");
    }
    out.line("");
    out.line("/// An object of the class that holds a live object of the facade.");
    out.line("pub fn holding(object: &Object) -> Result<JsValue, JsValue> {");
    out.line("match object.of {");
    for ty in &all {
        let class = path_of(ty, plan);
        out.line(&format!(
            "{} => crossing::holding::<{class}>(object).map(JsValue::from),",
            ty.number
        ));
    }
    out.line("_ => Err(crossing::no_class()),");
    out.line("}");
    out.line("}");
    out.end()
}

fn word(name: &str) -> String {
    super::safe(name, RESERVED)
}

fn write_area(area: &Area, plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("#![allow(clippy::clone_on_copy, clippy::too_many_arguments)]");
    // A class's call that makes one answers with JavaScript's own value, and one
    // that uses up a clone takes the class as it is.
    out.line("#![allow(clippy::new_ret_no_self, clippy::should_implement_trait, clippy::wrong_self_convention)]");
    out.line("");
    out.line("use wasm_bindgen::prelude::*;");
    out.line("#[allow(unused_imports)]");
    out.line("use tinker_pdf_values::{Cx, Held, Share, Take};");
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
    for ty in area.types.iter().map(|path| plan.of(path)) {
        if own_object(ty) {
            let (class, rust) = (class(ty), ty.held());
            out.line("");
            out.lines("/// ", &said(&ty.doc));
            out.line("#[wasm_bindgen]");
            out.line(&format!("pub struct {class} {{ held: Held<{rust}> }}"));
            out.line("");
            out.line(&format!("tinker_pdf_values::holds!({class}, {rust});"));
        }
    }
    // The calls of a live object are its class's, and any other a function.
    let mut within: Option<&Type> = None;
    for call in &area.calls {
        let owner = call.owner.as_ref().map(|owner| plan.of(owner));
        let owner = owner.filter(|ty| ty.is_object());
        if within.map(|ty| &ty.path) != owner.map(|ty| &ty.path) {
            if within.is_some() {
                out.line("}");
            }
            if let Some(ty) = owner {
                let has = area.types.contains(&ty.path) && own_object(ty);
                out.line("");
                if !has {
                    out.line(&format!("use {};", path_of(ty, plan)));
                    out.line("");
                }
                out.line("#[wasm_bindgen]");
                out.line(&format!("impl {} {{", class(ty)));
            }
            within = owner;
        }
        write_call(call, plan, &mut out);
    }
    if within.is_some() {
        out.line("}");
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
        Is::Type(path) => {
            let ty = plan.of(path);
            if ty.is_object() {
                class(ty)
            } else {
                ty.name.clone()
            }
        }
        Is::Function(args, answer) => {
            let args = args.iter().enumerate();
            let args: Vec<String> = args
                .map(|(at, one)| format!("arg{at}: {}", of(one, plan)))
                .collect();
            let answer = match &**answer {
                Is::Nothing => "void".to_string(),
                answer => of(answer, plan),
            };
            format!("({}) => {answer}", args.join(", "))
        }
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
fn member(name: &str, field: &Field, plan: &Plan) -> String {
    let name = camel(name);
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
                out.line(&format!("  {};", member(&field.name, field, plan)));
            }
            out.line("}");
        }
        Shape::Wraps(whole) => {
            let field = whole.field();
            out.line(&format!("export interface {own} {{"));
            comment("  ", &field.doc, out);
            out.line(&format!("  value: {};", of(&field.is, plan)));
            out.line("}");
        }
        Shape::Arms(arms) => {
            out.line(&format!("export type {own} ="));
            for (at, arm) in arms.iter().enumerate() {
                comment("  ", &arm.doc, out);
                let mut all = vec![format!("kind: \"{}\"", snake(&arm.name))];
                all.extend(arm.fields.iter().map(|field| {
                    // The arm's name is its `kind`.
                    member(beside_kind(&field.name), field, plan)
                }));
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

/// The function a call is, in Rust and in JavaScript: a method's own name,
/// where the call is one of a live object's class.
pub fn names(call: &Call, plan: &Plan) -> (String, String) {
    let owner = call.owner.as_ref().map(|owner| plan.of(owner));
    if owner.is_some_and(Type::is_object) {
        return (
            word(&call.on(Side::JavaScript)),
            camel(&call.on(Side::JavaScript)),
        );
    }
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
        (
            format!("call_{}", call.on(Side::JavaScript)),
            camel(&call.on(Side::JavaScript)),
        )
    } else {
        (
            format!("{rust}_{}", call.on(Side::JavaScript)),
            format!("{before}{}", pascal(&call.on(Side::JavaScript))),
        )
    }
}

/// How a live object is taken: the parameter's type, the line that takes it
/// out of its class, and what is written for it in the call.
fn object(own: &str, js: &str, ty: &Type, door: Door, by: &str, plan: &Plan) -> (String, String) {
    let class = path_of(ty, plan);
    let (kind, get, by) = match door {
        Door::Lent | Door::Cloned => (format!("&{class}"), "lent", String::new()),
        Door::Changed => (format!("&mut {class}"), "changed", String::new()),
        Door::Spent => (format!("&mut {class}"), "spent", format!(", \"{by}\"")),
    };
    let clone = if door == Door::Cloned { ".clone()" } else { "" };
    let line = format!("let {own} = crossing::{get}({own}, \"{js}\"{by})?{clone};");
    (kind, line)
}

fn write_call(call: &Call, plan: &Plan, out: &mut Out) {
    let mut parameters = Vec::new();
    let mut lines = Vec::new();
    let mut lent = Vec::new();
    let mut changed = Vec::new();
    let (rust, js_call) = names(call, plan);
    let owner = call.owner.as_ref().map(|owner| plan.of(owner));
    let owner = owner.filter(|ty| ty.is_object());
    let by = match owner {
        Some(ty) => format!("{}.{js_call}", class(ty)),
        None => js_call.clone(),
    };
    let mut take = |name: &str, (is, how): (&Is, Taken), (make, lend): (&str, &str)| {
        let own = word(name);
        let js = super::safe(&camel(name), JS_RESERVED);
        if let Is::Function(args, answer) = is {
            parameters.push(format!(
                "#[wasm_bindgen(js_name = {js}, unchecked_param_type = \"{}\")] {own}: &JsValue",
                of(is, plan)
            ));
            let door = if how == Taken::Kept { "kept" } else { "host" };
            let line = format!(
                "let {own} = crossing::{door}({own}, \"{js}\", \"{}\", \"{}\")?;",
                letters(&Is::Tuple(args.clone()), plan),
                letters(answer, plan)
            );
            lines.push((own.clone(), vec![line]));
            lent.push(closure(lend, &own, is));
            return;
        }
        if let Is::Type(path) = is {
            let ty = plan.of(path);
            if ty.is_object() {
                let door = Door::of(how, ty.clone);
                let (kind, line) = object(&own, &js, ty, door, &by, plan);
                parameters.push(format!("#[wasm_bindgen(js_name = {js})] {own}: {kind}"));
                lines.push((own.clone(), vec![line]));
                lent.push(own);
                return;
            }
        }
        let kind = match is {
            Is::Option(inner) => format!("{} | undefined", taken(inner, plan)),
            is => taken(is, plan),
        };
        parameters.push(format!(
            "#[wasm_bindgen(js_name = {js}, unchecked_param_type = \"{kind}\")] {own}: &JsValue"
        ));
        let changes = if how == Taken::Changed { "mut " } else { "" };
        let node = format!(
            "let {own} = crossing::node({own}, \"{}\", \"{js}\")?;",
            letters(is, plan)
        );
        // One that may be left out is a clone of what the class holds.
        let of_object = how != Taken::Made && how != Taken::Changed;
        let (make, lend) = match (of_object, how) {
            (true, Taken::Spent) => (format!("Option<{make}>"), "{}".to_string()),
            (true, _) => {
                let lend = lent_option("{}.as_ref()", lend);
                (format!("Option<{make}>"), lend)
            }
            _ => (make.to_string(), lend.to_string()),
        };
        let is_share = match is {
            Is::Option(of) => matches!(&**of, Is::Type(path) if plan.of(path).hold != Hold::Own),
            _ => false,
        };
        let line = if is_share {
            format!("let {own}: {make} = crossing::share(&{own}, \"{js}\")?;")
        } else {
            format!("let {changes}{own}: {make} = crossing::made(&{own}, \"{js}\", &cx)?;")
        };
        lines.push((own.clone(), vec![node, line]));
        lent.push(lend.replace("{}", &own));
        if how == Taken::Changed {
            changed.push(own);
        }
    };
    if let Some((name, is, how)) = receiver(call, plan) {
        if owner.is_none() {
            let make = match &is {
                Is::Type(path) => made_as(plan.of(path)),
                _ => String::new(),
            };
            take(&name, (&is, how), (&make, lend_receiver(call, how)));
        }
    }
    for arg in &call.args {
        take(&arg.name, (&arg.is, arg.taken), (&arg.make, &arg.lend));
    }
    if let (Some(ty), true) = (owner, call.receiver != Receiver::None) {
        let (name, how) =
            receiver(call, plan).map_or_else(Default::default, |(name, _, how)| (name, Some(how)));
        let door = Door::of(how.unwrap_or(Taken::Lent), ty.clone);
        let (kind, line) = object("self", &camel(&name), ty, door, &by, plan);
        // `self` is no name to bind again.
        let own = line.replacen("let self", "let own", 1);
        parameters.insert(
            0,
            if kind.starts_with("&mut") {
                "&mut self"
            } else {
                "&self"
            }
            .to_string(),
        );
        lines.insert(0, ("own".to_string(), vec![own]));
        lent.insert(0, "own".to_string());
    }
    out.line("");
    out.lines("/// ", &said(&call.doc));
    out.line(&format!(
        "#[wasm_bindgen(js_name = {js_call}, unchecked_return_type = \"{}\")]",
        of(&call.answer, plan)
    ));
    out.line(&format!(
        "pub fn {rust}({}) -> Result<JsValue, JsValue> {{",
        parameters.join(", ")
    ));
    out.line("let cx = Cx::new();");
    let error = call.error.as_ref();
    let error = error.map_or_else(String::new, |error| letters(error, plan));
    let refused = format!("crossing::refused(error, \"{error}\", &cx)");
    let functions = call.args.iter().filter(|arg| arg.taken == Taken::Called);
    let functions: Vec<String> = functions.map(|arg| word(&arg.name)).collect();
    let own = answered(call, &lent, &changed, &refused, "{}");
    let (before, answer) = settled(&functions, own);
    let answer = shared(call, answer);
    for line in arranged(call, lines).into_iter().chain(before) {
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
        "pub fn constant_{}() -> Result<JsValue, JsValue> {{",
        constant.name
    ));
    out.line(&format!(
        "crossing::give(tinker_pdf::{}, \"{}\", &Cx::new())",
        constant.path,
        letters(&constant.is, plan)
    ));
    out.line("}");
}

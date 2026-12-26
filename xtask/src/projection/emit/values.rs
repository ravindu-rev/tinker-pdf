//! `crates/tinker-pdf-values/src/projected/`: each type taken apart and put
//! together, and the table of what each is made of.

use std::collections::BTreeMap;

use super::super::plan::{Answers, Field, Hold, Is, Plan, Shape, Type};
use super::super::read::Form;
use super::{beside_kind, Out, GENERATED};

/// Where the files are.
const DIR: &str = "crates/tinker-pdf-values/src/projected";

/// Every file of the crate the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut root = Out::new(&format!("//! {GENERATED}"));
    root.line("");
    root.line("mod table;");
    for area in plan.areas.iter().filter(|area| !area.types.is_empty()) {
        root.line(&format!("mod {};", area.name));
        let mut out = Out::new(&format!("//! {GENERATED}"));
        out.line("");
        out.line("use super::prelude::*;");
        for path in &area.types {
            out.line("");
            write_type(plan.of(path), &mut out);
        }
        files.insert(format!("{DIR}/{}.rs", area.name), out.end());
    }
    root.line("");
    root.line("pub use table::TYPES;");
    root.line("");
    root.line("/// The owners of what a value of the facade's lends, each with the value's name.");
    root.line("pub mod lend {");
    for area in &plan.areas {
        let twins = area.types.iter().map(|path| plan.of(path));
        let twins: Vec<&str> = twins
            .filter(|ty| ty.twin)
            .map(|ty| ty.name.as_str())
            .collect();
        if !twins.is_empty() {
            let twins = twins.join(", ");
            root.line(&format!("pub use super::{}::{{{twins}}};", area.name));
        }
    }
    root.line("}");
    root.line("");
    root.line("/// The facade's default of the type numbered `of`, where it has one a host");
    root.line("/// may take.");
    root.line("#[must_use]");
    root.line("pub fn default_of(of: u16, cx: &crate::Cx) -> Option<crate::Node> {");
    root.line("#[allow(unused_imports)]");
    root.line("use crate::Take;");
    let mut defaults: Vec<&Type> = plan.types.values().collect();
    defaults
        .retain(|ty| ty.default && ty.made && !matches!(ty.shape, Shape::Plain(_) | Shape::Object));
    defaults.sort_by_key(|ty| ty.number);
    if defaults.is_empty() {
        root.line("let _ = (of, cx);");
        root.line("None");
    } else {
        root.line("Some(match of {");
        for ty in defaults {
            root.line(&format!(
                "{} => <{}>::default().take(cx),",
                ty.number,
                ty.rust()
            ));
        }
        root.line("_ => return None,");
        root.line("})");
    }
    root.line("}");
    root.line("");
    root.line("#[allow(unused_imports)]");
    root.line("mod prelude {");
    root.line("pub(super) use crate::parts::{lasting, no_arm, object, object_out, over, plain, record, set, set_lasting, unfit};");
    root.line("pub(super) use crate::{field, Cx, Make, Mistake, Node, Object, Take};");
    root.line("}");
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files.insert(format!("{DIR}/table.rs"), table(plan));
    files
}

fn write_type(ty: &Type, out: &mut Out) {
    let number = ty.number;
    // A share of an object of any type is one already.
    let rust = match ty.hold {
        Hold::Dyn => ty.held(),
        _ => ty.rust(),
    };
    out.line(&format!("impl Take for {rust} {{"));
    match &ty.shape {
        Shape::Object => {
            out.line("fn take(self, _: &Cx) -> Node {");
            let make = if ty.clone { "cloneable" } else { "new" };
            let own = match ty.hold {
                Hold::Shared => "std::sync::Arc::new(self)",
                _ => "self",
            };
            out.line(&format!("Node::Object(Object::{make}({number}, {own}))"));
        }
        Shape::Wraps(whole) => {
            out.line("fn take(self, cx: &Cx) -> Node {");
            let read = whole.read.replace("{}", "self");
            out.line(&format!("let value = {read};"));
            out.line(&format!(
                "Node::Record {{ of: {number}, arm: 0, fields: vec![Take::take(value, cx)] }}"
            ));
        }
        Shape::Struct(_, fields) => {
            out.line("fn take(self, cx: &Cx) -> Node {");
            let each: Vec<String> = fields
                .iter()
                .map(|field| format!("Take::take(self.{}, cx)", field.rust))
                .collect();
            if each.is_empty() {
                out.line("let _ = cx;");
            }
            out.line(&format!(
                "Node::Record {{ of: {number}, arm: 0, fields: vec![{}] }}",
                each.join(", ")
            ));
        }
        Shape::Plain(arms) => {
            out.line("fn take(self, _: &Cx) -> Node {");
            out.line("let arm = match self {");
            for arm in arms {
                out.line(&format!(
                    "tinker_pdf::{}::{} => {},",
                    ty.base, arm.name, arm.number
                ));
            }
            if ty.open {
                out.line("_ => return Node::Nothing,");
            }
            out.line("};");
            out.line(&format!("Node::Arm {{ of: {number}, arm }}"));
        }
        Shape::Arms(arms) => {
            out.line("fn take(self, cx: &Cx) -> Node {");
            out.line("let (arm, fields) = match self {");
            for arm in arms {
                let names: Vec<String> = arm
                    .fields
                    .iter()
                    .map(|field| format!("a{}", field.place))
                    .collect();
                let pattern = pattern(arm.form, &arm.fields, &names, arm.open);
                let each: Vec<String> = names
                    .iter()
                    .map(|name| format!("Take::take({name}, cx)"))
                    .collect();
                out.line(&format!(
                    "tinker_pdf::{}::{}{pattern} => ({}, vec![{}]),",
                    ty.base,
                    arm.name,
                    arm.number,
                    each.join(", ")
                ));
            }
            if ty.open {
                out.line("_ => return Node::Nothing,");
            }
            out.line("};");
            out.line(&format!("Node::Record {{ of: {number}, arm, fields }}"));
        }
    }
    out.line("}");
    out.line("}");
    if ty.twin {
        out.line("");
        write_twin(ty, out);
    }
    // A value hands a share in whole, and no more than that.
    if ty.made && ty.hold != Hold::Shared {
        out.line("");
        write_make(ty, out);
    }
}

/// `{ a: a0, b: a1 }` or `(a0, a1)`, in the facade's own order.
///
/// One of what may gain fields is `open`, and leaves room for them.
fn pattern(form: Form, fields: &[Field], names: &[String], open: bool) -> String {
    let rest = if open { ", .." } else { "" };
    let mut each: Vec<(&Field, &String)> = fields.iter().zip(names).collect();
    match form {
        Form::Unit => String::new(),
        Form::Named => {
            let all: Vec<String> = each
                .iter()
                .map(|(field, name)| format!("{}: {name}", field.rust))
                .collect();
            format!(" {{ {}{rest} }}", all.join(", "))
        }
        Form::Tuple => {
            each.sort_by_key(|(field, _)| field.rust.parse::<usize>().unwrap_or(usize::MAX));
            let all: Vec<String> = each.iter().map(|(_, name)| (*name).clone()).collect();
            format!("({}{rest})", all.join(", "))
        }
    }
}

/// The type that owns what a value lends, and lends the value out of it.
fn write_twin(ty: &Type, out: &mut Out) {
    let own = |field: &Field| field.twin.as_ref().map_or("()", |(own, _)| own).to_string();
    let lent = |field: &Field| {
        let (_, lent) = field.twin.as_ref()?;
        Some(lent.replace("{}", &format!("a{}", field.place)))
    };
    let names = |fields: &[Field]| -> Vec<String> {
        let each = fields.iter().map(|field| format!("a{}", field.place));
        each.collect()
    };
    let lent = |fields: &[Field]| -> Vec<String> { fields.iter().filter_map(lent).collect() };
    let owned = |fields: &[Field]| -> Vec<String> { fields.iter().map(own).collect() };
    let (name, base) = (&ty.name, &ty.base);
    out.line(&format!(
        "/// Owns what a [`{name}`](tinker_pdf::{base}) lends."
    ));
    out.line("#[allow(missing_docs)]");
    out.line("#[derive(Clone)]");
    let mut arms = Vec::new();
    match &ty.shape {
        Shape::Struct(form, fields) => {
            let body = pattern(*form, fields, &owned(fields), false);
            let end = if *form == Form::Named { "" } else { ";" };
            let body = body.replace(", ", ", pub ").replacen("{ ", "{ pub ", 1);
            out.line(&format!("pub struct {name}<'a>{body}{end}"));
            arms.push((String::new(), *form, fields));
        }
        Shape::Plain(all) | Shape::Arms(all) => {
            out.line(&format!("pub enum {name}<'a> {{"));
            for arm in all {
                let body = pattern(arm.form, &arm.fields, &owned(&arm.fields), false);
                out.line(&format!("{}{body},", arm.name));
                arms.push((format!("::{}", arm.name), arm.form, &arm.fields));
            }
            out.line("}");
        }
        Shape::Wraps(_) | Shape::Object => {}
    }
    out.line("");
    out.line(&format!("impl {name}<'_> {{"));
    out.line(&format!("/// The [`{name}`](tinker_pdf::{base}) of them."));
    out.line("#[must_use]");
    out.line(&format!("pub fn lent(&self) -> tinker_pdf::{base}<'_> {{"));
    let is_struct = matches!(ty.shape, Shape::Struct(..));
    if !is_struct {
        out.line("match self {");
    }
    for (arm, form, fields) in arms {
        let from = pattern(form, fields, &names(fields), false);
        let to = pattern(form, fields, &lent(fields), false);
        if is_struct {
            out.line(&format!("let {name}{from} = self;"));
            out.line(&format!("tinker_pdf::{base}{to}"));
        } else {
            out.line(&format!(
                "{name}{arm}{from} => tinker_pdf::{base}{arm}{to},"
            ));
        }
    }
    if !is_struct {
        out.line("}");
    }
    out.line("}");
    out.line("}");
}

fn write_make(ty: &Type, out: &mut Out) {
    let rust = if ty.twin {
        format!("{}<'a>", ty.name)
    } else if ty.borrows && !ty.keeps && !ty.is_object() {
        format!("tinker_pdf::{}<'a>", ty.base)
    } else {
        ty.held()
    };
    let base = if ty.twin {
        ty.name.clone()
    } else {
        format!("tinker_pdf::{}", ty.base)
    };
    let number = ty.number;
    out.line(&format!("impl<'a> Make<'a> for {rust} {{"));
    let asks = matches!(ty.shape, Shape::Wraps(_)) || ty.fields().iter().any(|one| !one.lasts);
    let cx = if asks { "cx" } else { "_" };
    out.line(&format!(
        "fn make(node: &'a Node, {cx}: &'a Cx) -> Result<Self, Mistake> {{"
    ));
    match &ty.shape {
        Shape::Object => {
            let get = if ty.clone { "object" } else { "object_out" };
            out.line(&format!("{get}(node, {number}, \"a {}\")", ty.name));
        }
        Shape::Wraps(whole) => {
            out.line(&format!(
                "let (_, fields) = record(node, {number}, \"a {}\")?;",
                ty.name
            ));
            let of = &whole.of;
            out.line(&format!(
                "let value: {of} = field(fields, 0, \"value\", cx, None)?;"
            ));
            let made = whole.made.replace("{}", "value");
            out.line(&answered(&made, whole.answers, &ty.name, "Ok("));
        }
        Shape::Struct(form, fields) => {
            out.line(&format!(
                "let (_, fields) = record(node, {number}, \"a {}\")?;",
                ty.name
            ));
            out.line(&format!("over(fields, {})?;", fields.len()));
            if ty.default {
                out.line(&format!("let mut own = <{rust}>::default();"));
                for field in fields {
                    let (place, name, own) = (field.place, &field.name, &field.rust);
                    out.line(&if field.lasts {
                        format!("set_lasting(fields, {place}, \"{name}\", &mut own.{own})?;")
                    } else {
                        format!("set(fields, {place}, \"{name}\", cx, &mut own.{own})?;")
                    });
                }
                out.line("Ok(own)");
            } else if let Some(maker) = &ty.maker {
                let mut args = Vec::new();
                for (place, make, lend) in &maker.args {
                    let name = fields.iter().find(|field| field.place == *place);
                    let name = name.map_or("", |field| &field.name);
                    out.line(&format!(
                        "let a{place}: {make} = field(fields, {place}, \"{name}\", cx, None)?;"
                    ));
                    args.push(lend.replace("{}", &format!("a{place}")));
                }
                let made = format!("{}({})", maker.call, args.join(", "));
                let made = answered(&made, maker.answers, &ty.name, "");
                let is_set = |field: &&Field| maker.args.iter().any(|(at, ..)| *at == field.place);
                let mut rest = fields.iter().filter(|field| !is_set(field)).peekable();
                let changes = if rest.peek().is_some() { "mut " } else { "" };
                out.line(&format!("let {changes}own = {made};"));
                for field in rest {
                    let (place, name, own) = (field.place, &field.name, &field.rust);
                    out.line(&if field.lasts {
                        format!("set_lasting(fields, {place}, \"{name}\", &mut own.{own})?;")
                    } else {
                        format!("set(fields, {place}, \"{name}\", cx, &mut own.{own})?;")
                    });
                }
                out.line("Ok(own)");
            } else {
                let made: Vec<String> = fields.iter().map(make_field).collect();
                let pattern = pattern(*form, fields, &made, false);
                out.line(&format!("Ok({base}{pattern})"));
            }
        }
        Shape::Plain(arms) => {
            out.line(&format!(
                "Ok(match plain(node, {number}, \"a {}\")? {{",
                ty.name
            ));
            for arm in arms {
                out.line(&format!(
                    "{} => tinker_pdf::{}::{},",
                    arm.number, ty.base, arm.name
                ));
            }
            out.line(&format!(
                "other => return Err(no_arm(other, \"a {}\")),",
                ty.name
            ));
            out.line("})");
        }
        Shape::Arms(arms) => {
            out.line(&format!(
                "let (arm, fields) = record(node, {number}, \"a {}\")?;",
                ty.name
            ));
            out.line("Ok(match arm {");
            for arm in arms {
                let made: Vec<String> = arm.fields.iter().map(make_field).collect();
                out.line(&format!("{} => {{", arm.number));
                out.line(&format!("over(fields, {})?;", arm.fields.len()));
                if let Some(blank) = &arm.blank {
                    let places = arm.fields.iter().map(|field| format!("a{}", field.place));
                    let places: Vec<String> = places.collect();
                    let pattern = pattern(arm.form, &arm.fields, &places, true);
                    out.line(&format!("let mut own = {blank};"));
                    out.line(&format!(
                        "if let tinker_pdf::{}::{}{pattern} = &mut own {{",
                        ty.base, arm.name
                    ));
                    for (place, made) in places.iter().zip(&made) {
                        out.line(&format!("*{place} = {made};"));
                    }
                    out.line("}");
                    out.line("own");
                } else {
                    let pattern = pattern(arm.form, &arm.fields, &made, false);
                    out.line(&format!("{base}::{}{pattern}", arm.name));
                }
                out.line("}");
            }
            out.line(&format!(
                "other => return Err(no_arm(other, \"a {}\")),",
                ty.name
            ));
            out.line("})");
        }
    }
    out.line("}");
    out.line("}");
}

/// `made`, a call that makes a type the surfaces call `name`, as what it makes
/// and as a mistake where it refuses; within `Ok(` where it is the last of a
/// function.
fn answered(made: &str, answers: Answers, name: &str, within: &str) -> String {
    let own = match answers {
        Answers::Value if within.is_empty() => made.to_string(),
        Answers::Value => format!("Ok({made})"),
        Answers::Option => {
            format!("{made}.ok_or_else(|| unfit(\"a {name}\", \"none is made of it\"))")
        }
        Answers::Result => {
            format!("{made}.map_err(|error| unfit(\"a {name}\", &error.to_string()))")
        }
    };
    if within.is_empty() && answers != Answers::Value {
        format!("{own}?")
    } else {
        own
    }
}

fn make_field(field: &Field) -> String {
    if field.lasts {
        return format!("lasting(fields, {}, \"{}\")?", field.place, field.name);
    }
    format!(
        "field(fields, {}, \"{}\", cx, None)?",
        field.place, field.name
    )
}

/// The table of every type, in the order of their numbers.
fn table(plan: &Plan) -> String {
    let mut out = Out::new(&format!("//! {GENERATED}"));
    out.line("");
    out.line("#[allow(unused_imports)]");
    out.line("use crate::table::{a, f, Shape, Type};");
    out.line("");
    out.line("/// Every type that crosses, in the order of their numbers.");
    out.line("pub static TYPES: &[Type] = &[");
    let mut types: Vec<&Type> = plan.types.values().collect();
    types.sort_by_key(|ty| ty.number);
    for ty in types {
        let is_arm = matches!(ty.shape, Shape::Arms(_));
        let fields = |fields: &[Field]| -> String {
            let each: Vec<String> = fields
                .iter()
                .map(|field| {
                    let is = letters(&field.is, plan);
                    let name = if is_arm {
                        beside_kind(&field.name)
                    } else {
                        &field.name
                    };
                    format!("f(\"{name}\", \"{is}\")")
                })
                .collect();
            format!("&[{}]", each.join(", "))
        };
        let shape = match &ty.shape {
            Shape::Object => "Shape::Object".to_string(),
            Shape::Wraps(whole) => {
                let is = letters(&whole.is, plan);
                format!("Shape::Struct(&[f(\"value\", \"{is}\")])")
            }
            Shape::Struct(_, all) => format!("Shape::Struct({})", fields(all)),
            Shape::Plain(arms) => {
                let each: Vec<String> = arms
                    .iter()
                    .map(|arm| format!("a({}, \"{}\")", arm.number, arm.name))
                    .collect();
                format!("Shape::Plain(&[{}])", each.join(", "))
            }
            Shape::Arms(arms) => {
                let each: Vec<String> = arms
                    .iter()
                    .map(|arm| {
                        let fields = fields(&arm.fields);
                        format!("(a({}, \"{}\"), {fields})", arm.number, arm.name)
                    })
                    .collect();
                format!("Shape::Arms(&[{}])", each.join(", "))
            }
        };
        out.line(&format!(
            "Type::new({}, \"{}\", {shape}),",
            ty.number, ty.name
        ));
    }
    out.line("];");
    out.end()
}

/// What `is` says in `tinker_pdf_values::table`'s letters.
pub fn letters(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "n".to_string(),
        Is::Bool => "b".to_string(),
        Is::Int(bits) => format!("i{bits}"),
        Is::Uint(bits) => format!("u{bits}"),
        Is::Size => "z".to_string(),
        Is::Real => "r".to_string(),
        Is::Char => "c".to_string(),
        Is::Text => "t".to_string(),
        Is::Bytes => "y".to_string(),
        Is::Option(of) => format!("?{}", letters(of, plan)),
        Is::List(of) => format!("[{}", letters(of, plan)),
        Is::Tuple(all) => {
            let all: String = all.iter().map(|of| letters(of, plan)).collect();
            format!("({all})")
        }
        Is::Result(right, wrong) => {
            format!("={}{}", letters(right, plan), letters(wrong, plan))
        }
        Is::Type(path) => format!("#{};", plan.of(path).number),
        // It stands in no value.
        Is::Function(..) => String::new(),
    }
}

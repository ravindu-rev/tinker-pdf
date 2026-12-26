//! `crates/tinker-pdf-values/src/projected/`: each type taken apart and put
//! together, and the table of what each is made of.

use std::collections::BTreeMap;

use super::super::plan::{Field, Is, Plan, Shape, Type};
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
    root.line("pub(super) use crate::parts::{lasting, no_arm, object, object_out, over, plain, record, set, set_lasting};");
    root.line("pub(super) use crate::{field, Cx, Make, Mistake, Node, Object, Take};");
    root.line("}");
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files.insert(format!("{DIR}/table.rs"), table(plan));
    files
}

fn write_type(ty: &Type, out: &mut Out) {
    let rust = ty.rust();
    let number = ty.number;
    out.line(&format!("impl Take for {rust} {{"));
    match &ty.shape {
        Shape::Object => {
            out.line("fn take(self, _: &Cx) -> Node {");
            let make = if ty.clone { "cloneable" } else { "new" };
            out.line(&format!("Node::Object(Object::{make}({number}, self))"));
        }
        Shape::Number(read, ..) => {
            out.line("fn take(self, cx: &Cx) -> Node {");
            out.line(&format!(
                "let value = tinker_pdf::{}::{read}(self);",
                ty.path
            ));
            out.line(&format!(
                "Node::Record {{ of: {number}, arm: 0, fields: vec![value.take(cx)] }}"
            ));
        }
        Shape::Struct(_, fields) => {
            out.line("fn take(self, cx: &Cx) -> Node {");
            let each: Vec<String> = fields
                .iter()
                .map(|field| format!("self.{}.take(cx)", field.rust))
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
                    ty.path, arm.name, arm.number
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
                let pattern = pattern(arm.form, &arm.fields, &names);
                let each: Vec<String> = names
                    .iter()
                    .map(|name| format!("{name}.take(cx)"))
                    .collect();
                out.line(&format!(
                    "tinker_pdf::{}::{}{pattern} => ({}, vec![{}]),",
                    ty.path,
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
    if ty.made {
        out.line("");
        write_make(ty, out);
    }
}

/// `{ a: a0, b: a1 }` or `(a0, a1)`, in the facade's own order.
fn pattern(form: Form, fields: &[Field], names: &[String]) -> String {
    let mut each: Vec<(&Field, &String)> = fields.iter().zip(names).collect();
    match form {
        Form::Unit => String::new(),
        Form::Named => {
            let all: Vec<String> = each
                .iter()
                .map(|(field, name)| format!("{}: {name}", field.rust))
                .collect();
            format!(" {{ {} }}", all.join(", "))
        }
        Form::Tuple => {
            each.sort_by_key(|(field, _)| field.rust.parse::<usize>().unwrap_or(usize::MAX));
            let all: Vec<String> = each.iter().map(|(_, name)| (*name).clone()).collect();
            format!("({})", all.join(", "))
        }
    }
}

fn write_make(ty: &Type, out: &mut Out) {
    let rust = if ty.borrows {
        format!("tinker_pdf::{}<'a>", ty.path)
    } else {
        ty.rust()
    };
    let number = ty.number;
    out.line(&format!("impl<'a> Make<'a> for {rust} {{"));
    let asks = matches!(ty.shape, Shape::Number(..)) || ty.fields().iter().any(|one| !one.lasts);
    let cx = if asks { "cx" } else { "_" };
    out.line(&format!(
        "fn make(node: &'a Node, {cx}: &'a Cx) -> Result<Self, Mistake> {{"
    ));
    match &ty.shape {
        Shape::Object => {
            let get = if ty.clone { "object" } else { "object_out" };
            out.line(&format!("{get}(node, {number}, \"a {}\")", ty.name));
        }
        Shape::Number(_, make, _) => {
            out.line(&format!(
                "let (_, fields) = record(node, {number}, \"a {}\")?;",
                ty.name
            ));
            out.line(&format!(
                "Ok(tinker_pdf::{}::{make}(field(fields, 0, \"value\", cx, None)?))",
                ty.path
            ));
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
            } else {
                let made: Vec<String> = fields.iter().map(make_field).collect();
                let pattern = pattern(*form, fields, &made);
                out.line(&format!("Ok(tinker_pdf::{}{pattern})", ty.path));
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
                    arm.number, ty.path, arm.name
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
                let pattern = pattern(arm.form, &arm.fields, &made);
                out.line(&format!("{} => {{", arm.number));
                out.line(&format!("over(fields, {})?;", arm.fields.len()));
                out.line(&format!("tinker_pdf::{}::{}{pattern}", ty.path, arm.name));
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
            Shape::Number(_, _, is) => {
                format!("Shape::Struct(&[f(\"value\", \"{}\")])", letters(is, plan))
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
    }
}

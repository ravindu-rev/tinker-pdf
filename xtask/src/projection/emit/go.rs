//! Go: `bindings/go/projected_<area>.go`, over `values.go`.

use std::collections::BTreeMap;

use super::super::plan::{camel, pascal, Arm, Call, Constant, Field, Is, Plan, Shape, Type};
use super::super::read::Receiver;
use super::{c, said, Out, GENERATED};

/// Where the files are, and what each is called by.
const DIR: &str = "bindings/go";

/// Words Go keeps for itself, and the names the generated code uses.
const RESERVED: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
    "c",
    "v",
    "w",
    "r",
    "out",
    "has",
    "err",
    "answer",
    "bool",
    "string",
    "len",
    "append",
    "nil",
    "true",
    "false",
    "error",
    "call",
    "copy",
    "new",
    "make",
    "real",
    "any",
];

/// Every file of the package the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    for area in &plan.areas {
        let mut body = Out::default();
        for path in &area.types {
            declare(plan.of(path), plan, &mut body);
        }
        for call in &area.calls {
            write_call(call, plan, &mut body);
        }
        for constant in &area.constants {
            write_constant(constant, plan, &mut body);
        }
        let mut out = Out::new(&format!("// {GENERATED}"));
        out.line("");
        out.line("package tinkerpdf");
        out.line("");
        out.line("/*");
        out.line("#include \"tinker_pdf.h\"");
        out.line("*/");
        out.line("import \"C\"");
        let mut text = out.end();
        text.push_str(&body.end());
        files.insert(format!("{DIR}/projected_{}.go", area.name), text);
    }
    files
}

fn word(name: &str) -> String {
    let name = camel(name);
    if RESERVED.contains(&name.as_str()) {
        format!("{name}_")
    } else {
        name
    }
}

/// A doc comment, which begins with the name of what it is on, as Go's do.
fn comment(before: &str, name: &str, doc: &[String], otherwise: &str, out: &mut Out) {
    let mut lines = said(doc);
    if lines.is_empty() {
        lines.push(otherwise.to_string());
    }
    lines[0] = format!("{name}: {}", lines[0]);
    out.lines(&format!("{before}// "), &lines);
}

/// Whether a value of the kind has a nil of its own, by which it is absent.
pub fn nilable(is: &Is, plan: &Plan) -> bool {
    match is {
        Is::Bytes | Is::List(_) => true,
        Is::Type(path) => matches!(plan.of(path).shape, Shape::Arms(_) | Shape::Object),
        _ => false,
    }
}

/// The type of a tuple's parts, where they are all of one.
pub fn uniform(all: &[Is]) -> Option<&Is> {
    let first = all.first()?;
    all.iter().all(|one| one == first).then_some(first)
}

/// The type a value of a kind has here.
pub fn of(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "struct{}".to_string(),
        Is::Bool => "bool".to_string(),
        Is::Int(bits) => format!("int{bits}"),
        Is::Uint(bits) => format!("uint{bits}"),
        Is::Page => "uint32".to_string(),
        Is::Size => "uint64".to_string(),
        Is::Real => "float64".to_string(),
        Is::Char => "rune".to_string(),
        Is::Text => "string".to_string(),
        Is::Bytes => "[]byte".to_string(),
        Is::Option(inner) if nilable(inner, plan) => of(inner, plan),
        Is::Option(inner) => format!("*{}", of(inner, plan)),
        Is::List(inner) => format!("[]{}", of(inner, plan)),
        Is::Tuple(all) => match uniform(all) {
            Some(one) => format!("[{}]{}", all.len(), of(one, plan)),
            None => {
                let parts: Vec<String> = all.iter().map(|one| of(one, plan)).collect();
                format!("Tuple{}[{}]", all.len(), parts.join(", "))
            }
        },
        Is::Result(right, wrong) => {
            format!("Result[{}, {}]", of(right, plan), of(wrong, plan))
        }
        Is::Type(path) => plan.of(path).name.clone(),
    }
}

/// What reads a value of the kind out of the block reader `r`.
fn read(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "struct{}{}".to_string(),
        Is::Bool => "r.bool()".to_string(),
        Is::Int(_) => format!("readInt[{}](r)", of(is, plan)),
        Is::Uint(_) | Is::Size | Is::Page => format!("readUint[{}](r)", of(is, plan)),
        Is::Real => "r.real()".to_string(),
        Is::Char => "readRune(r)".to_string(),
        Is::Text => "r.text()".to_string(),
        Is::Bytes => "r.data()".to_string(),
        Is::Option(inner) if nilable(inner, plan) => {
            format!("readNilable(r, {})", reads(inner, plan))
        }
        Is::Option(inner) => format!("readOption(r, {})", reads(inner, plan)),
        Is::List(inner) => format!("readList(r, {})", reads(inner, plan)),
        Is::Tuple(_) => format!("({})(r)", reads(is, plan)),
        Is::Result(right, wrong) => {
            format!(
                "readResult(r, {}, {})",
                reads(right, plan),
                reads(wrong, plan)
            )
        }
        Is::Type(path) => {
            let ty = plan.of(path);
            match ty.shape {
                Shape::Plain(_) => format!("readArm[{}](r, {})", ty.name, ty.number),
                _ => format!("read{}(r)", ty.name),
            }
        }
    }
}

/// A function that does.
fn reads(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Bool => "(*blockReader).bool".to_string(),
        Is::Int(_) => format!("readInt[{}]", of(is, plan)),
        Is::Uint(_) | Is::Size => format!("readUint[{}]", of(is, plan)),
        Is::Real => "(*blockReader).real".to_string(),
        Is::Char => "readRune".to_string(),
        Is::Text => "(*blockReader).text".to_string(),
        Is::Bytes => "(*blockReader).data".to_string(),
        Is::Type(path) if !matches!(plan.of(path).shape, Shape::Plain(_)) => {
            format!("read{}", plan.of(path).name)
        }
        Is::Tuple(all) => {
            let kind = of(is, plan);
            let parts: Vec<String> = all.iter().map(|one| read(one, plan)).collect();
            format!(
                "func(r *blockReader) {kind} {{ r.parts({}); return {kind}{{{}}} }}",
                all.len(),
                parts.join(", ")
            )
        }
        _ => format!(
            "func(r *blockReader) {} {{ return {} }}",
            of(is, plan),
            read(is, plan)
        ),
    }
}

/// The statements that write the value `one` of the kind into the block
/// writer `w`.
fn write(is: &Is, one: &str, plan: &Plan) -> Vec<String> {
    let only = |line: String| vec![line];
    match is {
        Is::Nothing => only("w.nothing()".to_string()),
        Is::Bool => only(format!("w.bool({one})")),
        Is::Int(64) => only(format!("w.int({one})")),
        Is::Int(_) => only(format!("w.int(int64({one}))")),
        Is::Uint(64) | Is::Size => only(format!("w.uint({one})")),
        Is::Uint(_) | Is::Char | Is::Page => only(format!("w.uint(uint64({one}))")),
        Is::Real => only(format!("w.real({one})")),
        Is::Text => only(format!("w.text({one})")),
        Is::Bytes => only(format!("w.data({one})")),
        Is::Option(inner) if nilable(inner, plan) => match &**inner {
            Is::Type(_) => write(inner, one, plan),
            _ => {
                let write = write(inner, one, plan).join("; ");
                only(format!(
                    "if {one} == nil {{ w.nothing() }} else {{ {write} }}"
                ))
            }
        },
        Is::Option(inner) => only(format!("writeOption(w, {one}, {})", writes(inner, plan))),
        Is::List(inner) => only(format!("writeList(w, {one}, {})", writes(inner, plan))),
        Is::Tuple(all) => {
            let mut lines = vec![format!("w.parts({})", all.len())];
            let array = uniform(all).is_some();
            for (at, part) in all.iter().enumerate() {
                let one = if array {
                    format!("{one}[{at}]")
                } else {
                    format!("{one}.V{at}")
                };
                lines.extend(write(part, &one, plan));
            }
            lines
        }
        Is::Result(right, wrong) => only(format!(
            "writeResult(w, {one}, {}, {})",
            writes(right, plan),
            writes(wrong, plan)
        )),
        Is::Type(path) => {
            let ty = plan.of(path);
            only(match ty.shape {
                Shape::Plain(_) => format!("w.arm({}, int({one}))", ty.number),
                Shape::Arms(_) => format!("w.value({one})"),
                _ => format!("{one}.write(w)"),
            })
        }
    }
}

/// A function that does.
fn writes(is: &Is, plan: &Plan) -> String {
    format!(
        "func(w *blockWriter, v {}) {{ {} }}",
        of(is, plan),
        write(is, "v", plan).join("; ")
    )
}

fn declare(ty: &Type, plan: &Plan, out: &mut Out) {
    let own = &ty.name;
    let otherwise = format!("the facade's {}.", ty.path);
    match &ty.shape {
        Shape::Object => {}
        Shape::Plain(arms) => {
            out.line("");
            comment("", own, &ty.doc, &otherwise, out);
            out.line(&format!("type {own} int"));
            out.line("");
            out.line(&format!("// The arms of {own}."));
            out.line("const (");
            for arm in arms {
                let name = format!("{own}{}", arm.name);
                comment("\t", &name, &arm.doc, &format!("{}.", arm.name), out);
                out.line(&format!("\t{name} {own} = {}", arm.number));
            }
            out.line(")");
        }
        Shape::Struct(_, fields) => {
            out.line("");
            comment("", own, &ty.doc, &otherwise, out);
            structure(own, fields, plan, out);
            codec(own, (ty.number, 0), fields, plan, out);
            read_struct(own, ty.number, fields, plan, out);
        }
        Shape::Number(_, _, is) => {
            let field = Field {
                rust: String::new(),
                name: "value".to_string(),
                place: 0,
                is: is.clone(),
                doc: vec!["The number it is.".to_string()],
            };
            let fields = [field];
            out.line("");
            comment("", own, &ty.doc, &otherwise, out);
            structure(own, &fields, plan, out);
            codec(own, (ty.number, 0), &fields, plan, out);
            read_struct(own, ty.number, &fields, plan, out);
        }
        Shape::Arms(arms) => {
            out.line("");
            comment("", own, &ty.doc, &otherwise, out);
            let names: Vec<String> = arms
                .iter()
                .map(|arm| format!("{own}{}", arm.name))
                .collect();
            out.line("//");
            out.line(&format!("// It is one of {}.", names.join(", ")));
            out.line(&format!("type {own} interface {{"));
            out.line("\tValue");
            out.line(&format!("\tis{own}()"));
            out.line("}");
            for arm in arms {
                write_arm(ty, arm, plan, out);
            }
            out.line("");
            out.line(&format!("func read{own}(r *blockReader) {own} {{"));
            out.line(&format!("\tarm, fields := r.arms({})", ty.number));
            out.line("\tswitch arm {");
            for arm in arms {
                out.line(&format!("\tcase {}:", arm.number));
                out.line(&format!(
                    "\t\tv := {own}{}{{{}}}",
                    arm.name,
                    each(&arm.fields, plan)
                ));
                out.line(&format!("\t\tr.skip(fields - {})", arm.fields.len()));
                out.line("\t\treturn v");
            }
            out.line("\t}");
            out.line(&format!("\tpanic(r.unknown(\"{own}\", arm))"));
            out.line("}");
        }
    }
    if ty.default && ty.made && !matches!(ty.shape, Shape::Plain(_) | Shape::Object) {
        let function = format!("tpdf_{}_default", super::super::plan::snake(own));
        out.line("");
        out.line(&format!(
            "// Default{own} is the facade's default {own}, to set the fields of."
        ));
        out.line(&format!("func Default{own}() (answer {own}, err error) {{"));
        out.line(&format!("\tvar out *C.Tpdf{own}"));
        out.line(&format!(
            "\tif err = call(func() C.enum_TpdfStatus {{ return C.{function}(&out) }}); err != nil {{"
        ));
        out.line("\t\treturn");
        out.line("\t}");
        out.line(&format!("\treturn takeValue(out, read{own})"));
        out.line("}");
    }
}

fn structure(own: &str, fields: &[Field], plan: &Plan, out: &mut Out) {
    if fields.is_empty() {
        out.line(&format!("type {own} struct{{}}"));
        return;
    }
    out.line(&format!("type {own} struct {{"));
    for field in fields {
        let name = pascal(&field.name);
        // Each with a comment, between which gofmt aligns nothing.
        comment(
            "\t",
            &name,
            &field.doc,
            &format!("the facade's {}.", field.name),
            out,
        );
        out.line(&format!("\t{name} {}", of(&field.is, plan)));
    }
    out.line("}");
}

/// `X0: r.real(), Y0: r.real()`.
fn each(fields: &[Field], plan: &Plan) -> String {
    let all: Vec<String> = fields
        .iter()
        .map(|field| format!("{}: {}", pascal(&field.name), read(&field.is, plan)))
        .collect();
    all.join(", ")
}

fn read_struct(own: &str, number: u16, fields: &[Field], plan: &Plan, out: &mut Out) {
    out.line("");
    out.line(&format!("func read{own}(r *blockReader) {own} {{"));
    out.line(&format!("\tmore := r.record({number}, {})", fields.len()));
    out.line(&format!("\tv := {own}{{{}}}", each(fields, plan)));
    out.line("\tr.skip(more)");
    out.line("\treturn v");
    out.line("}");
}

/// The method that writes a struct or an arm.
fn codec(own: &str, (number, arm): (u16, u16), fields: &[Field], plan: &Plan, out: &mut Out) {
    out.line("");
    out.line(&format!("func (v {own}) write(w *blockWriter) {{"));
    out.line(&format!("\tw.record({number}, {arm}, {})", fields.len()));
    for field in fields {
        let one = format!("v.{}", pascal(&field.name));
        for line in write(&field.is, &one, plan) {
            statement(&line, out);
        }
    }
    out.line("}");
}

/// A statement as gofmt lays it out: the one that is not a single call has
/// two branches.
fn statement(line: &str, out: &mut Out) {
    let Some(rest) = line.strip_prefix("if ") else {
        out.line(&format!("\t{line}"));
        return;
    };
    let (condition, rest) = rest.split_once(" { ").unwrap_or((rest, ""));
    let (then, rest) = rest.split_once(" } else { ").unwrap_or((rest, ""));
    let otherwise = rest.strip_suffix(" }").unwrap_or(rest);
    out.line(&format!("\tif {condition} {{"));
    out.line(&format!("\t\t{then}"));
    out.line("\t} else {");
    out.line(&format!("\t\t{otherwise}"));
    out.line("\t}");
}

fn write_arm(ty: &Type, arm: &Arm, plan: &Plan, out: &mut Out) {
    let own = format!("{}{}", ty.name, arm.name);
    out.line("");
    comment(
        "",
        &own,
        &arm.doc,
        &format!("the facade's {}::{}.", ty.path, arm.name),
        out,
    );
    structure(&own, &arm.fields, plan, out);
    out.line("");
    out.line(&format!("func ({own}) is{}() {{}}", ty.name));
    codec(&own, (ty.number, arm.number), &arm.fields, plan, out);
}

/// What an argument is handed over as: the lines before the call, and what
/// stands in it.
fn hand(name: &str, is: &Is, plan: &Plan) -> (Vec<String>, Vec<String>) {
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let own = name.to_string();
    let number = |kind: &str, one: &str| match inner {
        Is::Bool => format!("cBool({one})"),
        _ => format!("C.{kind}({one})"),
    };
    let kind = match inner {
        Is::Bool => Some("int"),
        Is::Int(8) => Some("int8_t"),
        Is::Int(16) => Some("int16_t"),
        Is::Int(32) => Some("int32_t"),
        Is::Int(_) => Some("int64_t"),
        Is::Uint(8) => Some("uint8_t"),
        Is::Uint(16) => Some("uint16_t"),
        Is::Uint(32) | Is::Char => Some("uint32_t"),
        Is::Uint(_) | Is::Size => Some("uint64_t"),
        Is::Real => Some("double"),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => Some("int"),
        _ => None,
    };
    if let Some(kind) = kind {
        if optional {
            let lines = vec![format!("has_{own}, one_{own} := optional({own})")];
            return (
                lines,
                vec![format!("has_{own}"), number(kind, &format!("one_{own}"))],
            );
        }
        return (Vec::new(), vec![number(kind, &own)]);
    }
    let c = format!("c_{own}");
    match inner {
        Is::Text if optional => (
            vec![format!("{c} := c.optionalText(\"{name}\", {own})")],
            vec![c],
        ),
        Is::Text => (vec![format!("{c} := c.text(\"{name}\", {own})")], vec![c]),
        Is::Bytes => {
            let function = if optional {
                "optionalBytes"
            } else {
                "bytesArg"
            };
            (
                vec![format!("{c}, {c}_len := {function}({own})")],
                vec![c.clone(), format!("{c}_len")],
            )
        }
        _ => {
            let write = |one: &str| write(inner, one, plan).join("; ");
            let value = |one: &str| format!("c.value(func(w *blockWriter) {{ {} }})", write(one));
            let lines = if optional {
                let one = if nilable(inner, plan) {
                    own.clone()
                } else {
                    format!("(*{own})")
                };
                vec![
                    format!("var {c} *C.TpdfValue"),
                    format!("if {own} != nil {{"),
                    format!("\t{c} = {}", value(&one)),
                    "}".to_string(),
                ]
            } else {
                vec![format!("{c} := {}", value(&own))]
            };
            (lines, vec![c])
        }
    }
}

/// The function a call is, and whether it is a method of its type. An
/// interface has none but its arms': a function takes one.
pub fn function(call: &Call, plan: &Plan) -> (String, bool) {
    let own = pascal(&call.name);
    let Some(ty) = call.owner.as_ref().map(|owner| plan.of(owner)) else {
        let module: String = call.module.iter().map(|segment| pascal(segment)).collect();
        let name = format!("{module}{own}");
        // A package has one name for a function and a type.
        let is_type = plan.types.values().any(|ty| ty.name == name);
        return (if is_type { format!("Get{name}") } else { name }, false);
    };
    let is_method = call.receiver != Receiver::None && !matches!(ty.shape, Shape::Arms(_));
    if is_method {
        (own, true)
    } else {
        (format!("{}{own}", ty.name), false)
    }
}

fn write_call(call: &Call, plan: &Plan, out: &mut Out) {
    let owner = call.owner.as_ref().map(|owner| plan.of(owner));
    let mut parameters = Vec::new();
    let mut lines = Vec::new();
    let mut handed = Vec::new();
    let (name, is_method) = function(call, plan);
    let mut receiver = String::new();
    if let (Some(ty), true) = (owner, call.receiver != Receiver::None) {
        if is_method {
            receiver = format!("(v {}) ", ty.name);
        } else {
            parameters.push(format!("v {}", ty.name));
        }
    }
    if let (Some(ty), true) = (owner, call.receiver != Receiver::None) {
        let (before, own) = hand("v", &Is::Type(ty.path.clone()), plan);
        lines.extend(before);
        handed.extend(own);
    }
    for arg in &call.args {
        let own = word(&arg.name);
        parameters.push(format!("{own} {}", of(&arg.is, plan)));
        let (before, given) = hand(&own, &arg.is, plan);
        lines.extend(before);
        handed.extend(given);
    }
    let (outs, given, result) = answered(&call.answer, plan);
    handed.extend(given);
    let results = if call.answer == Is::Nothing {
        "(err error)".to_string()
    } else {
        format!("(answer {}, err error)", of(&call.answer, plan))
    };
    let c_function = c::function(call, plan);
    out.line("");
    comment(
        "",
        &name,
        &call.doc,
        &format!("the facade's {}.", call.path),
        out,
    );
    out.line(&format!(
        "func {receiver}{name}({}) {results} {{",
        parameters.join(", ")
    ));
    let crosses = lines.iter().any(|line| line.contains("c."));
    let run = if crosses {
        out.line("\tc := new(crossing)");
        out.line("\tdefer c.free()");
        "c.run"
    } else {
        "call"
    };
    out.lines("\t", &lines);
    out.lines("\t", &outs);
    let run = format!(
        "{run}(func() C.enum_TpdfStatus {{ return C.{c_function}({}) }})",
        handed.join(", ")
    );
    match result {
        None => out.line(&format!("\treturn {run}")),
        Some(result) => {
            out.line(&format!("\tif err = {run}; err != nil {{"));
            out.line("\t\treturn");
            out.line("\t}");
            out.lines("\t", &result);
        }
    }
    out.line("}");
}

/// The variables an answer is written to, how they are handed over, and what
/// makes it of them.
fn answered(is: &Is, plan: &Plan) -> (Vec<String>, Vec<String>, Option<Vec<String>>) {
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let own = of(inner, plan);
    let out = || vec!["&out".to_string()];
    let number = match inner {
        Is::Nothing => return (Vec::new(), Vec::new(), None),
        Is::Bool => Some(("int", "out != 0".to_string())),
        Is::Int(bits) => Some((
            ["int8_t", "int16_t", "int32_t", "int64_t"][width(*bits)],
            format!("{own}(out)"),
        )),
        Is::Uint(bits) => Some((
            ["uint8_t", "uint16_t", "uint32_t", "uint64_t"][width(*bits)],
            format!("{own}(out)"),
        )),
        Is::Size => Some(("uint64_t", "uint64(out)".to_string())),
        Is::Real => Some(("double", "float64(out)".to_string())),
        Is::Char => Some(("uint32_t", "rune(out)".to_string())),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => {
            Some(("int", format!("{own}(out)")))
        }
        _ => None,
    };
    if let Some((kind, one)) = number {
        if !optional {
            return (
                vec![format!("var out C.{kind}")],
                out(),
                Some(vec![format!("return {one}, nil")]),
            );
        }
        return (
            vec!["var has C.int".to_string(), format!("var out C.{kind}")],
            vec!["&has".to_string(), "&out".to_string()],
            Some(vec![
                "if has != 0 {".to_string(),
                format!("\tone := {one}"),
                "\tanswer = &one".to_string(),
                "}".to_string(),
                "return".to_string(),
            ]),
        );
    }
    match inner {
        Is::Text => (
            vec!["var out *C.char".to_string()],
            out(),
            Some(vec![if optional {
                "return takeString(out), nil".to_string()
            } else {
                "return *takeString(out), nil".to_string()
            }]),
        ),
        Is::Bytes => (
            vec!["var out *C.TpdfBuffer".to_string()],
            out(),
            Some(vec!["return takeBuffer(out), nil".to_string()]),
        ),
        _ => {
            let kind = match inner {
                Is::Type(path) => c::c_type(plan.of(path)),
                _ => "TpdfValue".to_string(),
            };
            // An absent value is a null pointer, which encodes as nothing.
            (
                vec![format!("var out *C.{kind}")],
                out(),
                Some(vec![format!("return takeValue(out, {})", reads(is, plan))]),
            )
        }
    }
}

fn width(bits: u8) -> usize {
    match bits {
        8 => 0,
        16 => 1,
        32 => 2,
        _ => 3,
    }
}

fn write_constant(constant: &Constant, plan: &Plan, out: &mut Out) {
    let mut name: String = constant
        .module()
        .iter()
        .map(|segment| pascal(segment))
        .collect();
    name.push_str(&pascal(&constant.last().to_lowercase()));
    out.line("");
    comment(
        "",
        &name,
        &constant.doc,
        &format!("the facade's {}.", constant.path),
        out,
    );
    let kind = of(&constant.is, plan);
    let function = format!("C.tpdf_{}", constant.name);
    match constant.is {
        Is::Text | Is::Bytes => {
            out.line(&format!("func {name}() {kind} {{"));
            out.line("\tvar length C.size_t");
            out.line(&format!("\tdata := {function}(&length)"));
            out.line(if constant.is == Is::Text {
                "\treturn C.GoStringN(data, C.int(length))"
            } else {
                "\treturn borrowed(data, length)"
            });
            out.line("}");
        }
        Is::Bool => out.line(&format!(
            "func {name}() bool {{ return {function}() != 0 }}"
        )),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real | Is::Char => {
            out.line(&format!(
                "func {name}() {kind} {{ return {kind}({function}()) }}"
            ));
        }
        _ => {
            out.line(&format!("func {name}() (answer {kind}, err error) {{"));
            out.line("\tvar out *C.TpdfValue");
            out.line(&format!(
                "\tif err = call(func() C.enum_TpdfStatus {{ return {function}(&out) }}); err != nil {{"
            ));
            out.line("\t\treturn");
            out.line("\t}");
            out.line(&format!(
                "\treturn takeValue(out, {})",
                reads(&constant.is, plan)
            ));
            out.line("}");
        }
    }
}

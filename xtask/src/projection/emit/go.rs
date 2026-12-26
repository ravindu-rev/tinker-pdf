//! Go: `bindings/go/projected_<area>.go`, over `values.go`.

use std::collections::BTreeMap;

use super::super::plan::{
    camel, pascal, Arm, Call, Constant, Field, Is, Plan, Shape, Side, Taken, Type,
};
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
        let body = body.end();
        if body.contains("runtime.") {
            out.line("");
            out.line("import \"runtime\"");
        }
        let text = format!("{}{body}", out.end());
        files.insert(format!("{DIR}/projected_{}.go", area.name), laid_out(&text));
    }
    files.insert(format!("{DIR}/projected_errors.go"), errors(plan));
    files
}

/// The most letters a function on one line has to gofmt, and the most
/// statements.
const LINE: usize = 100;
const STATEMENTS: usize = 5;

/// `text` as gofmt lays it out where it is not a declaration, whose lines are
/// written so: a function literal that is too long for one line has one for
/// each of its statements, and so has an `if`.
pub fn laid_out(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let own = line.trim_start_matches('\t');
        let depth = line.len() - own.len();
        if own.starts_with("//") {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        for (deeper, line) in broken(own) {
            for _ in 0..depth + deeper {
                out.push('\t');
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// How long the token at the front of `text` is, as far as a layout asks: a
/// whole text in quotes, or one letter.
fn token(text: &str) -> usize {
    let first = text.chars().next().unwrap_or(' ');
    if !matches!(first, '"' | '\'') {
        return first.len_utf8();
    }
    let mut escaped = false;
    for (at, letter) in text.char_indices().skip(1) {
        if letter == first && !escaped {
            return at + 1;
        }
        escaped = letter == '\\' && !escaped;
    }
    text.len()
}

/// Where the bracket at the front of `text` closes.
fn closed(text: &str) -> Option<usize> {
    let mut open = 0usize;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with(['(', '[', '{']) {
            open += 1;
        } else if rest.starts_with([')', ']', '}']) {
            open = open.saturating_sub(1);
            if open == 0 {
                return Some(at);
            }
        }
        at += token(rest);
    }
    None
}

/// The pieces of `text` between each `by` that no bracket and no text holds.
fn parted<'a>(text: &'a str, by: &str) -> Vec<&'a str> {
    let mut all = Vec::new();
    let (mut from, mut at) = (0, 0);
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with(by) {
            all.push(&text[from..at]);
            at += by.len();
            from = at;
        } else if rest.starts_with(['(', '[', '{']) {
            at += closed(rest).map_or(rest.len(), |close| close + 1);
        } else {
            at += token(rest);
        }
    }
    all.push(&text[from..]);
    all
}

/// The first function in `text` that has its body there: where it begins,
/// where its body does, and where that ends.
fn function_in(text: &str) -> Option<(usize, usize, usize)> {
    for (at, _) in text.match_indices("func") {
        let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
        let after = &text[at + 4..];
        if text[..at].ends_with(is_word) || !after.starts_with(['(', ' ']) {
            continue;
        }
        // Its parameters and its results, up to a brace that is no type's.
        let mut end = at + 4;
        while let Some(letter) = text[end..].chars().next() {
            let rest = &text[end..];
            match letter {
                '{' if !text[..end].ends_with("struct") && !text[..end].ends_with("interface") => {
                    if let Some(close) = closed(rest) {
                        return Some((at, end, end + close));
                    }
                    break;
                }
                '(' | '[' | '{' => match closed(rest) {
                    Some(close) => end += close + 1,
                    None => break,
                },
                ',' | ')' | ']' | ';' | '}' => break,
                other => end += other.len_utf8(),
            }
        }
    }
    None
}

/// The lines of one line, each with how much deeper it stands.
fn broken(line: &str) -> Vec<(usize, String)> {
    if let Some(all) = branches(line) {
        return all;
    }
    let mut out = vec![(0, String::new())];
    let mut rest = line;
    let push = |out: &mut Vec<(usize, String)>, text: &str| {
        if let Some((_, last)) = out.last_mut() {
            last.push_str(text);
        }
    };
    while let Some((from, open, close)) = function_in(rest) {
        let body = rest[open + 1..close].trim();
        let statements = parted(body, "; ");
        let head = rest[from..open].trim_end().chars().count();
        let is_if = statements.iter().any(|one| branches(one).is_some());
        let size = head + body.chars().count();
        if size <= LINE && statements.len() <= STATEMENTS && !is_if {
            push(&mut out, &rest[..=close]);
        } else {
            push(&mut out, &rest[..=open]);
            for one in statements.iter().filter(|one| !one.is_empty()) {
                let inside = broken(one).into_iter();
                out.extend(inside.map(|(deeper, line)| (deeper + 1, line)));
            }
            out.push((0, "}".to_string()));
        }
        rest = &rest[close + 1..];
    }
    push(&mut out, rest);
    out
}

/// The lines of an `if` that is whole on one line.
fn branches(line: &str) -> Option<Vec<(usize, String)>> {
    let mut out = Vec::new();
    let mut rest = line.strip_prefix("if ")?;
    let mut head = "if ".to_string();
    loop {
        let open = parted(rest, " {").first()?.len() + 1;
        let close = open + closed(rest.get(open..)?)?;
        head.push_str(&rest[..=open]);
        out.push((0, head));
        for one in parted(rest[open + 1..close].trim(), "; ") {
            out.extend(broken(one).into_iter().map(|(at, line)| (at + 1, line)));
        }
        rest = &rest[close + 1..];
        if rest.is_empty() {
            out.push((0, "}".to_string()));
            return Some(out);
        }
        if !rest.starts_with(" else") {
            return None;
        }
        head = "}".to_string();
    }
}

/// `projected_errors.go`: the facade's errors by their types' numbers, for the
/// [`Error`] that carries one.
fn errors(plan: &Plan) -> String {
    let mut out = Out::new(&format!("// {GENERATED}"));
    out.line("");
    out.line("package tinkerpdf");
    out.line("");
    out.line("// readError is the error a value is, or nil for one this package does not");
    out.line("// know.");
    out.line("func readError(r *blockReader) any {");
    let all = plan.errors();
    if !all.is_empty() {
        out.line("\tswitch r.typeOf() {");
        for ty in all {
            out.line(&format!("\tcase {}:", ty.number));
            let read = read(&Is::Type(ty.path.clone()), plan);
            out.line(&format!("\t\treturn {read}"));
        }
        out.line("\t}");
    }
    out.line("\treturn nil");
    out.line("}");
    out.end()
}

/// The type a facade type is here.
pub fn type_name(ty: &Type) -> String {
    ty.on(Side::Go)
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
        Is::Type(path) => {
            let ty = plan.of(path);
            let pointer = if ty.is_object() { "*" } else { "" };
            format!("{pointer}{}", type_name(ty))
        }
        Is::Function(args, answer) => {
            let args: Vec<String> = args.iter().map(|one| of(one, plan)).collect();
            let answer = match &**answer {
                Is::Nothing => String::new(),
                answer => format!(" {}", of(answer, plan)),
            };
            format!("func({}){answer}", args.join(", "))
        }
    }
}

/// What reads a value of the kind out of the block reader `r`.
fn read(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "struct{}{}".to_string(),
        Is::Bool => "r.bool()".to_string(),
        Is::Int(_) => format!("readInt[{}](r)", of(is, plan)),
        Is::Uint(_) | Is::Size => format!("readUint[{}](r)", of(is, plan)),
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
                Shape::Plain(_) => format!("readArm[{}](r, {})", type_name(ty), ty.number),
                _ => format!("read{}(r)", type_name(ty)),
            }
        }
        // It stands in no value.
        Is::Function(..) => String::new(),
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
            format!("read{}", type_name(plan.of(path)))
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
        Is::Uint(_) | Is::Char => only(format!("w.uint(uint64({one}))")),
        Is::Real => only(format!("w.real({one})")),
        Is::Text => only(format!("w.text({one})")),
        Is::Bytes => only(format!("w.data({one})")),
        Is::Option(inner) if nilable(inner, plan) => match &**inner {
            Is::Type(path) if !plan.of(path).is_object() => write(inner, one, plan),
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
        // It stands in no value.
        Is::Function(..) => Vec::new(),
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

/// A live object: the type that holds it, unless that is written by hand, and
/// what the generated calls take it by and make it with.
fn object(ty: &Type, plan: &Plan, out: &mut Out) {
    let own = &type_name(ty);
    let (native, of) = (c::prefix(ty), c::c_type(ty));
    let is_own = !ty.is_carried(Side::Go);
    if is_own {
        out.line("");
        comment("", own, &ty.doc, &format!("the facade's {}.", ty.path), out);
        out.line("//");
        out.line("// It is the engine's own, released by Close, or by the garbage collector");
        out.line("// where nobody did.");
        out.line(&format!("type {own} struct {{"));
        out.line(&format!("\tptr *C.{of}"));
        out.line("}");
        out.line("");
        out.line("// Close releases it. A second call does nothing.");
        out.line(&format!("func (v *{own}) Close() {{"));
        out.line("\tif v != nil && v.ptr != nil {");
        out.line(&format!("\t\tC.tpdf_{native}_free(v.ptr)"));
        out.line("\t\tv.ptr = nil");
        out.line("\t\truntime.SetFinalizer(v, nil)");
        out.line("\t}");
        out.line("}");
    }
    out.line("");
    out.line(&format!("func own{own}(ptr *C.{of}) *{own} {{"));
    out.line("\tif ptr == nil {");
    out.line("\t\treturn nil");
    out.line("\t}");
    if is_own {
        out.line(&format!("\tv := &{own}{{ptr: ptr}}"));
        out.line(&format!("\truntime.SetFinalizer(v, (*{own}).Close)"));
        out.line("\treturn v");
    } else {
        out.line(&format!("\treturn &{own}{{ptr: ptr}}"));
    }
    out.line("}");
    out.line("");
    out.line("// lent is the engine's own, nil for none, which a call refuses by its name.");
    out.line(&format!("func (v *{own}) lent() *C.{of} {{"));
    out.line("\tif v == nil {");
    out.line("\t\treturn nil");
    out.line("\t}");
    out.line("\treturn v.ptr");
    out.line("}");
    if plan.held.contains(&ty.path) {
        out.line("");
        out.line(&format!("func read{own}(r *blockReader) *{own} {{"));
        out.line(&format!("\tvar out *C.{of}"));
        out.line(&format!(
            "\tr.object(func(value *C.TpdfValue, place C.uint32_t) C.enum_TpdfStatus {{ return C.tpdf_{native}_take(value, place, &out) }})"
        ));
        out.line(&format!("\treturn own{own}(out)"));
        out.line("}");
        out.line("");
        out.line(&format!("func (v *{own}) write(w *blockWriter) {{"));
        out.line("\tdefer runtime.KeepAlive(v)");
        out.line(&format!(
            "\tw.object(func(out **C.TpdfValue) C.enum_TpdfStatus {{ return C.tpdf_{native}_value(v.lent(), out) }})"
        ));
        out.line("}");
    }
}

fn declare(ty: &Type, plan: &Plan, out: &mut Out) {
    if ty.is_object() {
        object(ty, plan, out);
        return;
    }
    if ty.is_carried(Side::Go) {
        return;
    }
    let own = &type_name(ty);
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
        Shape::Wraps(whole) => {
            let fields = [whole.field()];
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
        let function = format!("tpdf_{}_default", c::prefix(ty));
        out.line("");
        out.line(&format!(
            "// Default{own} is the facade's default {own}, to set the fields of."
        ));
        out.line(&format!("func Default{own}() (answer {own}, err error) {{"));
        out.line(&format!("\tvar out *C.{}", c::c_type(ty)));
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
            out.line(&format!("\t{line}"));
        }
    }
    out.line("}");
}

fn write_arm(ty: &Type, arm: &Arm, plan: &Plan, out: &mut Out) {
    let own = format!("{}{}", type_name(ty), arm.name);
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
    out.line(&format!("func ({own}) is{}() {{}}", type_name(ty)));
    codec(&own, (ty.number, arm.number), &arm.fields, plan, out);
}

/// What an argument is handed over as: the lines before the call, and what
/// stands in it.
fn hand(name: &str, (is, how): (&Is, Taken), plan: &Plan) -> (Vec<String>, Vec<String>) {
    if let Is::Function(args, answer) = is {
        let each: Vec<String> = args.iter().map(|one| read(one, plan)).collect();
        let made = format!("{name}({})", each.join(", "));
        let (door, pointers) = if how == Taken::Kept {
            ("keptCall", ["keptCallPointer()", "keptFreePointer()"])
        } else {
            ("c.host", ["hostCallPointer()", ""])
        };
        let mut lines = vec![
            format!("c_{name} := {door}(func(r *blockReader) func(*blockWriter) {{"),
            format!("\tr.parts({})", args.len()),
        ];
        if **answer == Is::Nothing {
            lines.push(format!("\t{made}"));
            lines.push("\treturn nil".to_string());
        } else {
            lines.push(format!("\tanswer := {made}"));
            let write = write(answer, "answer", plan).join("; ");
            lines.push(format!("\treturn func(w *blockWriter) {{ {write} }}"));
        }
        lines.push("})".to_string());
        let mut given = vec![pointers[0].to_string(), format!("c_{name}")];
        given.extend(
            pointers[1..]
                .iter()
                .filter(|own| !own.is_empty())
                .map(ToString::to_string),
        );
        return (lines, given);
    }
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
        Is::Type(path) if plan.of(path).is_object() => (
            vec![format!("defer runtime.KeepAlive({own})")],
            vec![format!("{own}.lent()")],
        ),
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
    let own = pascal(&call.on(Side::Go));
    // A package has one name for a function and a type, an arm's among them.
    let free = |name: String| {
        let is = |ty: &Type| {
            let own = type_name(ty);
            let of_arm = name.strip_prefix(own.as_str());
            let is_arm = |arm: &Arm| of_arm == Some(arm.name.as_str());
            name == own || matches!(&ty.shape, Shape::Arms(arms) if arms.iter().any(is_arm))
        };
        if plan.types.values().any(is) {
            format!("Get{name}")
        } else {
            name
        }
    };
    let Some(ty) = call.owner.as_ref().map(|owner| plan.of(owner)) else {
        let module: String = call.module.iter().map(|segment| pascal(segment)).collect();
        return (free(format!("{module}{own}")), false);
    };
    let is_method = call.receiver != Receiver::None && !matches!(ty.shape, Shape::Arms(_));
    if is_method {
        (own, true)
    } else {
        (free(format!("{}{own}", type_name(ty))), false)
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
        let pointer = if ty.is_object() { "*" } else { "" };
        if is_method {
            receiver = format!("(v {pointer}{}) ", type_name(ty));
        } else {
            parameters.push(format!("v {pointer}{}", type_name(ty)));
        }
    }
    if let (Some(ty), true) = (owner, call.receiver != Receiver::None) {
        let (before, own) = hand("v", (&Is::Type(ty.path.clone()), Taken::Made), plan);
        lines.extend(before);
        handed.extend(own);
    }
    for arg in &call.args {
        let own = word(&arg.name);
        parameters.push(format!("{own} {}", of(&arg.is, plan)));
        let (before, given) = hand(&own, (&arg.is, arg.taken), plan);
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
    let crosses = lines.iter().any(|line| line.contains(" c."));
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
        Is::Type(path) if plan.of(path).is_object() => {
            let ty = plan.of(path);
            (
                vec![format!("var out *C.{}", c::c_type(ty))],
                out(),
                Some(vec![format!("return own{}(out), nil", type_name(ty))]),
            )
        }
        Is::Text => (
            vec![
                "var out *C.char".to_string(),
                "var outLen C.size_t".to_string(),
            ],
            vec!["&out".to_string(), "&outLen".to_string()],
            Some(vec![if optional {
                "return takeText(out, outLen), nil".to_string()
            } else {
                "return *takeText(out, outLen), nil".to_string()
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

/// A declared function of one statement, on one line where gofmt has it so:
/// one is a letter shorter there than a function literal is.
fn declared(head: &str, body: &str, out: &mut Out) {
    if head.chars().count() + body.chars().count() < LINE {
        out.line(&format!("{head} {{ {body} }}"));
    } else {
        out.lines(
            "",
            &[format!("{head} {{"), format!("\t{body}"), "}".to_string()],
        );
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
        Is::Bool => declared(
            &format!("func {name}() bool"),
            &format!("return {function}() != 0"),
            out,
        ),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real | Is::Char => declared(
            &format!("func {name}() {kind}"),
            &format!("return {kind}({function}())"),
            out,
        ),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_function_is_one_line_as_long_as_gofmt_has_it_so() {
        let body = |letters: usize| format!("return {}", "x".repeat(letters));
        let written = |letters: usize| {
            let mut out = Out::default();
            declared("func ABC() uint64", &body(letters), &mut out);
            out.end()
        };
        assert_eq!(
            written(75),
            format!("func ABC() uint64 {{ {} }}\n", body(75))
        );
        assert_eq!(
            written(76),
            format!("func ABC() uint64 {{\n\t{}\n}}\n", body(76))
        );
    }

    #[test]
    fn a_long_function_has_a_line_for_each_statement() {
        for (one, all) in [
            (
                "\tw.option(v, func(w *blockWriter, v int32) { w.int(int64(v)) })",
                "\tw.option(v, func(w *blockWriter, v int32) { w.int(int64(v)) })\n",
            ),
            (
                "\tx := f(func(r *blockReader) Tuple2[uint32, uint64] { r.parts(2); return Tuple2[uint32, uint64]{readUint[uint32](r), r.uint()} })(r)",
                "\tx := f(func(r *blockReader) Tuple2[uint32, uint64] {\n\t\tr.parts(2)\n\t\treturn \
                 Tuple2[uint32, uint64]{readUint[uint32](r), r.uint()}\n\t})(r)\n",
            ),
            (
                "if v == nil { w.nothing() } else { w.text(\"; }\") }",
                "if v == nil {\n\tw.nothing()\n} else {\n\tw.text(\"; }\")\n}\n",
            ),
            // One that goes on below, and one that is no function.
            ("if err = call(func() int { return 0 }); err != nil {", "if err = call(func() int { return 0 }); err != nil {\n"),
            ("type F struct { f func(a int) string }", "type F struct { f func(a int) string }\n"),
            ("func (X) isY() {}", "func (X) isY() {}\n"),
        ] {
            assert_eq!(laid_out(one), all);
        }
    }
}

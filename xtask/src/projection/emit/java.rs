//! Java: `bindings/java/src/…/tinkerpdf/`, a file a public type and a file of
//! declarations an area, over `Crossing`, `BlockReader` and `BlockWriter`.

use std::collections::{BTreeMap, BTreeSet};

use super::super::plan::{
    camel, pascal, snake, Arm, Call, Constant, Field, Is, Plan, Shape, Side, Taken, Type,
};
use super::super::read::Receiver;
use super::{c, holder, named, said, Out, GENERATED};

/// Where the files are.
const DIR: &str = "bindings/java/src/io/github/ravindu_rev/tinkerpdf";
const PACKAGE: &str = "io.github.ravindu_rev.tinkerpdf";

/// Words Java keeps for itself, names every object has, and those the
/// generated code uses.
const RESERVED: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "call",
    "out",
    "has",
    "r",
    "w",
    "v",
    "getClass",
    "hashCode",
    "notify",
    "notifyAll",
    "toString",
    "wait",
    "clone",
    "finalize",
    "write",
    "read",
    "show",
];

/// The constants and the calls of a module, each with the class that declares
/// its C function.
type Module<'a> = (Vec<(&'a Constant, String)>, Vec<(&'a Call, String)>);

/// Every file of the package the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut file = |name: &str, out: Out| {
        files.insert(format!("{DIR}/{name}.java"), out.end());
    };
    // A class is one file, so a type's calls come together from every area.
    for area in &plan.areas {
        for path in &area.types {
            let ty = plan.of(path);
            let calls: Vec<(&Call, String)> = plan
                .areas
                .iter()
                .flat_map(|area| {
                    area.calls
                        .iter()
                        .map(move |call| (call, native(&area.name)))
                })
                .filter(|(call, _)| call.owner.as_deref() == Some(path.as_str()))
                .collect();
            let default = native(&area.name);
            let (name, out) = if ty.is_carried(Side::Java) {
                (format!("{}Calls", last(ty)), carried(ty, &calls, plan))
            } else {
                (name(ty), declare(ty, &calls, &default, plan))
            };
            if let Some(out) = out {
                file(&name, out);
            }
        }
        if !area.is_bare(plan, Side::Java) {
            file(&native(&area.name), declarations(area, plan));
        }
    }
    // The functions and the constants of each module, a class each.
    let mut modules: BTreeMap<Vec<String>, Module<'_>> = BTreeMap::new();
    for area in &plan.areas {
        for constant in &area.constants {
            let own = modules.entry(constant.module()).or_default();
            own.0.push((constant, native(&area.name)));
        }
        for call in area.calls.iter().filter(|call| call.owner.is_none()) {
            let own = modules.entry(call.module.clone()).or_default();
            own.1.push((call, native(&area.name)));
        }
    }
    for (module, (constants, calls)) in modules {
        let (name, what) = if module.is_empty() {
            (
                "Facade".to_string(),
                "What the facade has beside its types.".to_string(),
            )
        } else {
            (
                holder(&module, plan),
                format!("The facade's {{@code {}}}.", module.join("::")),
            )
        };
        let mut out = head();
        out.line(&format!("/** {what} */"));
        out.line(&format!("public final class {name} {{"));
        out.line(&format!("    private {name}() {{}}"));
        for (constant, native) in constants {
            write_constant(constant, &native, plan, &mut out);
        }
        for (call, native) in calls {
            method(call, None, &native, plan, &mut out);
        }
        out.line("}");
        file(&name, out);
    }
    file("FacadeErrors", errors(plan));
    files
}

/// What a type is called here, and the last of it, of one nested in another.
pub fn name(ty: &Type) -> String {
    ty.on(Side::Java)
}

fn last(ty: &Type) -> String {
    let name = name(ty);
    name.rsplit('.').next().unwrap_or(&name).to_string()
}

/// The class that declares the C functions of a type beside its calls.
fn native_of(ty: &Type, plan: &Plan) -> String {
    let area = plan.areas.iter().find(|area| area.types.contains(&ty.path));
    native(area.map_or("", |area| &area.name))
}

/// `FacadeErrors.java`: the facade's errors by their types' numbers, for the
/// exception that carries one.
fn errors(plan: &Plan) -> Out {
    let mut out = head();
    out.line("/** The facade's errors, by the numbers of their types. */");
    out.line("final class FacadeErrors {");
    out.line("    private FacadeErrors() {}");
    out.line("");
    out.line("    /** The error a value is, or null for one this build does not know. */");
    out.line("    static Object read(BlockReader r) {");
    out.line("        return switch (r.type()) {");
    for ty in plan.errors() {
        let read = read(&Is::Type(ty.path.clone()), plan);
        out.line(&format!("            case {} -> {read};", ty.number));
    }
    out.line("            default -> null;");
    out.line("        };");
    out.line("    }");
    out.line("}");
    out
}

/// The calls on a type that is written by hand: the class one that holds a
/// live object extends, and for an enum, which can extend none, a class of its
/// own whose calls take it.
fn carried(ty: &Type, calls: &[(&Call, String)], plan: &Plan) -> Option<Out> {
    let own = last(ty);
    let mut out = head();
    if ty.is_object() {
        out.line(&format!(
            "/** The projected calls of {{@link {}}}. */",
            name(ty)
        ));
        out.line(&format!("abstract class {own}Calls extends Held {{"));
        out.line(&format!("    {own}Calls() {{}}"));
    } else if calls.is_empty() {
        return None;
    } else {
        out.line(&format!("/** The calls of {{@link {}}}. */", name(ty)));
        out.line(&format!("public final class {own}Calls {{"));
        out.line(&format!("    private {own}Calls() {{}}"));
    }
    for (call, native) in calls {
        method(call, Some(ty), native, plan, &mut out);
    }
    out.line("}");
    Some(out)
}

fn head() -> Out {
    let mut out = Out::new(&format!("// {GENERATED}"));
    out.line("");
    out.line(&format!("package {PACKAGE};"));
    out.line("");
    out
}

/// The class of an area's declarations.
fn native(area: &str) -> String {
    format!("Native{}", pascal(area))
}

/// A name in the language's own case, none it keeps.
pub fn word(name: &str) -> String {
    let name = camel(name);
    if RESERVED.contains(&name.as_str()) {
        format!("{name}_")
    } else {
        name
    }
}

/// An enum's constant.
pub fn constant(name: &str) -> String {
    snake(name).to_uppercase()
}

/// The type a value of a kind has, as itself and where only an object may
/// stand.
pub fn of(is: &Is, plan: &Plan, boxed: bool) -> String {
    let own = |name: &str| named(&format!("{PACKAGE}."), name);
    let either = |plain: &str, whole: &str| {
        if boxed {
            named("java.lang.", whole)
        } else {
            plain.to_string()
        }
    };
    match is {
        Is::Nothing => either("void", "Void"),
        Is::Bool => either("boolean", "Boolean"),
        Is::Int(64) | Is::Uint(32 | 64) | Is::Size => either("long", "Long"),
        Is::Int(_) | Is::Uint(_) | Is::Char => either("int", "Integer"),
        Is::Real => either("double", "Double"),
        Is::Text => named("java.lang.", "String"),
        Is::Bytes => "byte[]".to_string(),
        Is::Option(inner) => of(inner, plan, true),
        Is::List(inner) => format!("java.util.List<{}>", of(inner, plan, true)),
        Is::Tuple(all) => {
            let parts: Vec<String> = all.iter().map(|one| of(one, plan, true)).collect();
            let tuple = own(&format!("Tuple{}", all.len()));
            format!("{tuple}<{}>", parts.join(", "))
        }
        Is::Result(right, wrong) => {
            let [right, wrong] = [right, wrong].map(|one| of(one, plan, true));
            format!("{}<{right}, {wrong}>", own("Result"))
        }
        Is::Type(path) => own(&name(plan.of(path))),
        Is::Function(args, answer) => {
            let mut all: Vec<String> = args.iter().map(|one| of(one, plan, true)).collect();
            let answers = **answer != Is::Nothing;
            if answers {
                all.push(of(answer, plan, true));
            }
            let all = match &all[..] {
                [] => String::new(),
                all => format!("<{}>", all.join(", ")),
            };
            format!("{}{all}", functional(args.len(), answers).0)
        }
    }
}

/// Java's interface of a function of so many arguments, which answers or not,
/// and what calls it. Above two the package has its own.
pub fn functional(count: usize, answers: bool) -> (String, &'static str) {
    let own = match (count, answers) {
        (0, false) => return ("Runnable".to_string(), "run"),
        (0, true) => return ("java.util.function.Supplier".to_string(), "get"),
        (1, false) => "java.util.function.Consumer".to_string(),
        (1, true) => "java.util.function.Function".to_string(),
        (2, false) => "java.util.function.BiConsumer".to_string(),
        (2, true) => "java.util.function.BiFunction".to_string(),
        (count, false) => format!("{PACKAGE}.Consumer{count}"),
        (count, true) => format!("{PACKAGE}.Function{count}"),
    };
    (own, if answers { "apply" } else { "accept" })
}

/// What reads a value of the kind out of the block reader `r`.
fn read(is: &Is, plan: &Plan) -> String {
    read_in(is, plan, 0)
}

/// The same inside `depth` lambdas, whose parameters are told apart by it,
/// since a lambda inside a lambda may not name its own again. The reader is
/// one object, so what is read names the outermost.
fn read_in(is: &Is, plan: &Plan, depth: usize) -> String {
    match is {
        Is::Nothing => format!("r.option(x{depth} -> null)"),
        Is::Bool => "r.bool()".to_string(),
        Is::Int(64) => "r.signed()".to_string(),
        Is::Int(_) => "Math.toIntExact(r.signed())".to_string(),
        Is::Uint(32 | 64) | Is::Size => "r.unsigned()".to_string(),
        Is::Uint(_) | Is::Char => "Math.toIntExact(r.unsigned())".to_string(),
        Is::Real => "r.real()".to_string(),
        Is::Text => "r.text()".to_string(),
        Is::Bytes => "r.data()".to_string(),
        Is::Option(inner) => format!("r.option({})", reads(inner, plan, depth)),
        Is::List(inner) => format!("r.list({})", reads(inner, plan, depth)),
        Is::Tuple(all) => {
            let parts = all.iter().map(|one| read_in(one, plan, depth + 1));
            let parts: Vec<String> = parts.collect();
            format!(
                "r.parts({}, x{depth} -> new Tuple{}<>({}))",
                all.len(),
                all.len(),
                parts.join(", ")
            )
        }
        Is::Result(right, wrong) => {
            let [right, wrong] = [right, wrong].map(|is| reads(is, plan, depth));
            format!("r.result({right}, {wrong})")
        }
        Is::Type(path) => {
            let ty = plan.of(path);
            let own = of(is, plan, true);
            match ty.shape {
                Shape::Plain(_) => format!("r.arm({}, {own}.values())", ty.number),
                Shape::Object => format!(
                    "{own}.own(r.object({}.tpdf_{}_take))",
                    native_of(ty, plan),
                    c::prefix(ty)
                ),
                _ => format!("{own}.read(r)"),
            }
        }
        // It stands in no value.
        Is::Function(..) => String::new(),
    }
}

/// A function that does.
fn reads(is: &Is, plan: &Plan, depth: usize) -> String {
    match is {
        Is::Bool => "BlockReader::bool".to_string(),
        Is::Real => "BlockReader::real".to_string(),
        Is::Text => "BlockReader::text".to_string(),
        Is::Bytes => "BlockReader::data".to_string(),
        Is::Type(path) if plan.of(path).is_record() => {
            format!("{}::read", of(is, plan, true))
        }
        _ => format!("x{depth} -> {}", read_in(is, plan, depth + 1)),
    }
}

/// The statements that write the value `one` of the kind into the block
/// writer `w`.
fn write(is: &Is, one: &str, plan: &Plan, depth: usize) -> Vec<String> {
    let only = |line: String| vec![line];
    match is {
        Is::Nothing => only("w.nothing()".to_string()),
        Is::Bool => only(format!("w.bool({one})")),
        Is::Int(_) => only(format!("w.signed({one})")),
        Is::Uint(64) | Is::Size => only(format!("w.unsigned({one})")),
        Is::Uint(_) | Is::Char => only(format!("w.small({one})")),
        Is::Real => only(format!("w.real({one})")),
        Is::Text => only(format!("w.text({one})")),
        Is::Bytes => only(format!("w.data({one})")),
        Is::Option(inner) => match &**inner {
            Is::Text | Is::Bytes | Is::List(_) => write(inner, one, plan, depth),
            Is::Type(_) => write(inner, one, plan, depth),
            inner => only(format!("w.option({one}, {})", writes(inner, plan, depth))),
        },
        Is::List(inner) => only(format!("w.list({one}, {})", writes(inner, plan, depth))),
        Is::Tuple(all) => {
            let mut lines = vec![format!("w.parts({})", all.len())];
            for (at, part) in all.iter().enumerate() {
                lines.extend(write(part, &format!("{one}.v{at}()"), plan, depth));
            }
            lines
        }
        Is::Result(right, wrong) => only(format!(
            "w.result({one}, {}, {})",
            writes(right, plan, depth),
            writes(wrong, plan, depth)
        )),
        Is::Type(path) => {
            let ty = plan.of(path);
            only(match ty.shape {
                Shape::Plain(_) => format!("w.arm({}, {one})", ty.number),
                Shape::Object => format!(
                    "w.object({one}, {}.tpdf_{}_value)",
                    native_of(ty, plan),
                    c::prefix(ty)
                ),
                _ => format!("w.value({one})"),
            })
        }
        // It stands in no value.
        Is::Function(..) => Vec::new(),
    }
}

/// A function that does. Its parameters are told apart by `depth`, since a
/// lambda inside a lambda may not name its own again; the writer is one
/// object, so what is written names the outermost.
fn writes(is: &Is, plan: &Plan, depth: usize) -> String {
    let one = format!("v{depth}");
    let lines = write(is, &one, plan, depth + 1);
    let own = format!("x{depth}");
    match &lines[..] {
        [only] => format!("({own}, {one}) -> {only}"),
        _ => format!("({own}, {one}) -> {{ {}; }}", lines.join("; ")),
    }
}

fn comment(
    before: &str,
    doc: &[String],
    otherwise: &str,
    params: &[(String, String)],
    out: &mut Out,
) {
    let mut lines: Vec<String> = said(doc).iter().map(|line| code(line)).collect();
    if lines.is_empty() {
        lines.push(otherwise.to_string());
    }
    if let ([only], true) = (&lines[..], params.is_empty()) {
        out.line(&format!("{before}/** {only} */"));
        return;
    }
    out.line(&format!("{before}/**"));
    out.lines(&format!("{before} * "), &lines);
    if !params.is_empty() {
        out.line(&format!("{before} *"));
        for (name, what) in params {
            out.line(&format!("{before} * @param {name} {what}"));
        }
    }
    out.line(&format!("{before} */"));
}

/// Text of a doc comment as Javadoc has it.
pub fn code(text: &str) -> String {
    let text = super::code_as("<code>", "</code>", text);
    // `\u` begins a character's number anywhere in Java, a comment included.
    let text = text.replace("*/", "*&#47;").replace('@', "&#64;");
    text.replace("\\u", "&#92;u")
}

fn declare(ty: &Type, calls: &[(&Call, String)], native: &str, plan: &Plan) -> Option<Out> {
    let own = &name(ty);
    let otherwise = format!("The facade's {{@code {}}}.", ty.path);
    let mut out = head();
    match &ty.shape {
        Shape::Object => {
            comment("", &ty.doc, &otherwise, &[], &mut out);
            let each = calls.iter().find_map(|(call, _)| call.each());
            let each = each.map_or_else(String::new, |is| {
                format!(" implements Iterable<{}>", of(is, plan, true))
            });
            out.line(&format!("public final class {own} extends Live{each} {{"));
            out.line(&format!(
                "    private {own}(java.lang.foreign.MemorySegment pointer) {{"
            ));
            out.line(&format!(
                "        super(pointer, {native}.tpdf_{}_free);",
                c::prefix(ty)
            ));
            out.line("    }");
            out.line("");
            out.line(&format!(
                "    static {own} own(java.lang.foreign.MemorySegment pointer) {{"
            ));
            out.line(&format!("        return new {own}(pointer);"));
            out.line("    }");
            for (call, native) in calls {
                method(call, Some(ty), native, plan, &mut out);
            }
            out.line("}");
        }
        Shape::Plain(arms) => {
            comment("", &ty.doc, &otherwise, &[], &mut out);
            out.line(&format!("public enum {own} {{"));
            let mut next = 0;
            let mut constants = Vec::new();
            for arm in arms {
                // An arm the facade has no more keeps its place.
                while next < arm.number {
                    constants.push((format!("GONE_{next}"), Vec::new()));
                    next += 1;
                }
                constants.push((constant(&arm.name), arm.doc.clone()));
                next += 1;
            }
            let last = constants.len().saturating_sub(1);
            for (at, (name, doc)) in constants.iter().enumerate() {
                let what = format!("{{@code {name}}}.");
                comment("    ", doc, &what, &[], &mut out);
                out.line(&format!("    {name}{}", if at == last { ";" } else { "," }));
            }
            for (call, native) in calls {
                method(call, Some(ty), native, plan, &mut out);
            }
            out.line("}");
        }
        Shape::Struct(_, fields) => {
            comment("", &ty.doc, &otherwise, &params(fields), &mut out);
            let head = components(fields, plan);
            out.line(&format!("public record {own}({head}) implements Value {{"));
            read_struct(own, ty.number, fields, plan, &mut out);
            write_struct("    ", (ty.number, 0), fields, plan, &mut out);
            if ty.default && ty.made {
                default(ty, native, &mut out);
            }
            // A record is changed by a copy: what a host has of one, by the facade's
            // default, by a call or by itself, is another of the same.
            if ty.made && (ty.default || ty.maker.is_some() || fields.len() > 1) {
                let taken = calls.iter().map(|(call, _)| camel(&call.name));
                changes(ty, fields, &taken.collect(), plan, &mut out);
            }
            for (call, native) in calls {
                method(call, Some(ty), native, plan, &mut out);
            }
            out.line("}");
        }
        Shape::Wraps(whole) => {
            let fields = [whole.field()];
            comment("", &ty.doc, &otherwise, &params(&fields), &mut out);
            let head = components(&fields, plan);
            out.line(&format!("public record {own}({head}) implements Value {{"));
            read_struct(own, ty.number, &fields, plan, &mut out);
            write_struct("    ", (ty.number, 0), &fields, plan, &mut out);
            if ty.default && ty.made {
                default(ty, native, &mut out);
            }
            for (call, native) in calls {
                method(call, Some(ty), native, plan, &mut out);
            }
            out.line("}");
        }
        Shape::Arms(arms) => {
            comment("", &ty.doc, &otherwise, &[], &mut out);
            out.line(&format!("public sealed interface {own} extends Value {{"));
            out.hide(arms.iter().map(|arm| arm_name(&arm.name, own)));
            for (at, arm) in arms.iter().enumerate() {
                if at > 0 {
                    out.line("");
                }
                write_arm(ty, arm, plan, &mut out);
            }
            out.line("");
            out.line("    /** Reads one, which a call that answers with it does. */");
            out.line(&format!("    static {own} read(BlockReader r) {{"));
            out.line(&format!("        int arm = r.record({});", ty.number));
            out.line("        return switch (arm) {");
            for arm in arms {
                out.line(&format!(
                    "            case {} -> r.done(r.more({}), new {}({}));",
                    arm.number,
                    arm.fields.len(),
                    arm_name(&arm.name, own),
                    each(&arm.fields, plan)
                ));
            }
            out.line(&format!(
                "            default -> throw BlockReader.unknown(\"{own}\", arm);"
            ));
            out.line("        };");
            out.line("    }");
            if ty.default && ty.made {
                default(ty, native, &mut out);
            }
            for (call, native) in calls {
                method(call, Some(ty), native, plan, &mut out);
            }
            out.line("}");
        }
    }
    Some(out)
}

/// An arm's record, whose name is not its enum's.
pub fn arm_name(arm: &str, within: &str) -> String {
    if arm == within {
        format!("{arm}Arm")
    } else {
        arm.to_string()
    }
}

fn params(fields: &[Field]) -> Vec<(String, String)> {
    let each = fields.iter().map(|field| {
        let what = code(&said(&field.doc).join(" "));
        let name = word(&field.name);
        let what = if what.is_empty() { name.clone() } else { what };
        (name, what)
    });
    each.collect()
}

/// A record's components.
fn components(fields: &[Field], plan: &Plan) -> String {
    let each = fields.iter().map(|field| {
        let kind = of(&field.is, plan, false);
        format!("{kind} {}", word(&field.name))
    });
    each.collect::<Vec<_>>().join(", ")
}

fn each(fields: &[Field], plan: &Plan) -> String {
    let all: Vec<String> = fields.iter().map(|field| read(&field.is, plan)).collect();
    all.join(", ")
}

fn read_struct(own: &str, number: u16, fields: &[Field], plan: &Plan, out: &mut Out) {
    out.line(&format!("    static {own} read(BlockReader r) {{"));
    out.line(&format!("        r.record({number});"));
    out.line(&format!(
        "        return r.done(r.more({}), new {own}({}));",
        fields.len(),
        each(fields, plan)
    ));
    out.line("    }");
    out.line("");
}

fn write_struct(
    before: &str,
    (number, arm): (u16, u16),
    fields: &[Field],
    plan: &Plan,
    out: &mut Out,
) {
    out.line(&format!("{before}@Override"));
    out.line(&format!("{before}public void write(BlockWriter w) {{"));
    out.line(&format!(
        "{before}    w.record({number}, {arm}, {});",
        fields.len()
    ));
    for field in fields {
        for line in write(&field.is, &word(&field.name), plan, 0) {
            out.line(&format!("{before}    {line};"));
        }
    }
    out.line(&format!("{before}}}"));
}

fn write_arm(ty: &Type, arm: &Arm, plan: &Plan, out: &mut Out) {
    let own = arm_name(&arm.name, &name(ty));
    comment(
        "    ",
        &arm.doc,
        &format!("{{@code {}}}.", arm.name),
        &params(&arm.fields),
        out,
    );
    let head = components(&arm.fields, plan);
    out.line(&format!(
        "    record {own}({head}) implements {} {{",
        name(ty)
    ));
    write_struct("        ", (ty.number, arm.number), &arm.fields, plan, out);
    out.line("    }");
}

/// The facade's default.
fn default(ty: &Type, native: &str, out: &mut Out) {
    let own = &name(ty);
    out.line("");
    out.line("    /** The facade's default, to set the fields of. */");
    out.line(&format!("    public static {own} defaults() {{"));
    out.line("        try (Crossing call = new Crossing()) {");
    out.line("            java.lang.foreign.MemorySegment out = call.out(Native.ADDRESS);");
    out.line(&format!(
        "            Native.check({native}.tpdf_{}_default, out);",
        c::prefix(ty)
    ));
    out.line(&format!("            return call.take(out, {own}::read);"));
    out.line("        }");
    out.line("    }");
}

/// For each of `fields` a copy with another, where the type has no call of that
/// name.
fn changes(ty: &Type, fields: &[Field], taken: &BTreeSet<String>, plan: &Plan, out: &mut Out) {
    let own = &name(ty);
    for field in fields {
        if taken.contains(&format!("with{}", pascal(&field.name))) {
            continue;
        }
        let name = word(&field.name);
        let kind = of(&field.is, plan, false);
        let all: Vec<String> = fields.iter().map(|field| word(&field.name)).collect();
        out.line("");
        out.line(&format!(
            "    /** The same with another {{@link #{name}}}. */"
        ));
        out.line(&format!(
            "    public {own} with{}({kind} {name}) {{",
            pascal(&field.name)
        ));
        out.line(&format!("        return new {own}({});", all.join(", ")));
        out.line("    }");
    }
}

/// How an argument is handed over.
fn hand(name: &str, (is, how): (&Is, Taken), plan: &Plan) -> Vec<String> {
    if let Is::Function(args, answer) = is {
        let each: Vec<String> = args.iter().map(|one| read_in(one, plan, 1)).collect();
        let answers = **answer != Is::Nothing;
        let (_, run) = functional(args.len(), answers);
        let made = format!("{name}.{run}({})", each.join(", "));
        let body = if answers {
            let kind = of(answer, plan, false);
            let write = write(answer, "answer", plan, 1).join("; ");
            format!("{kind} answer = {made}; return w -> {{ {write}; }};")
        } else {
            format!("{made}; return null;")
        };
        let count = args.len();
        let run = format!("r -> r.parts({count}, x0 -> {{ {body} }})");
        return if how == Taken::Kept {
            vec![
                "KeptCall.FUNCTION".to_string(),
                format!("KeptCall.context({name}, {run})"),
                "KeptCall.FREE".to_string(),
            ]
        } else {
            vec!["HostCall.FUNCTION".to_string(), format!("call.host({run})")]
        };
    }
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let one = if optional {
        format!("({name} == null ? {} : {name})", zero(inner))
    } else {
        name.to_string()
    };
    let number = match inner {
        Is::Bool => Some(format!("Native.flag({one})")),
        Is::Int(64) => Some(one.clone()),
        Is::Int(32) => Some(one.clone()),
        Is::Int(16) => Some(format!(
            "(short) Crossing.signed(\"{name}\", {one}, Short.MIN_VALUE, Short.MAX_VALUE)"
        )),
        Is::Int(_) => Some(format!(
            "(byte) Crossing.signed(\"{name}\", {one}, Byte.MIN_VALUE, Byte.MAX_VALUE)"
        )),
        Is::Uint(8) => Some(format!("(byte) Crossing.unsigned(\"{name}\", {one}, 0xFF)")),
        Is::Uint(16) => Some(format!(
            "(short) Crossing.unsigned(\"{name}\", {one}, 0xFFFF)"
        )),
        Is::Uint(32) => Some(format!(
            "(int) Crossing.unsigned(\"{name}\", {one}, 0xFFFFFFFFL)"
        )),
        Is::Uint(_) | Is::Size => Some(one.clone()),
        Is::Char => Some(one.clone()),
        Is::Real => Some(one.clone()),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => Some(if optional {
            format!("({name} == null ? 0 : {name}.ordinal())")
        } else {
            format!("{name}.ordinal()")
        }),
        _ => None,
    };
    if let Some(number) = number {
        return if optional {
            vec![format!("Native.flag({name} != null)"), number]
        } else {
            vec![number]
        };
    }
    match inner {
        Is::Text => vec![format!("call.text(\"{name}\", {name})")],
        Is::Bytes => vec![
            format!("call.bytes({name})"),
            format!("Crossing.length({name})"),
        ],
        Is::Type(path) if plan.of(path).is_object() => vec![format!("call.lend({name})")],
        Is::Type(_) if optional => {
            vec![format!("call.optional({name}, v -> v::write)")]
        }
        Is::Type(_) => vec![format!("call.value({name}::write)")],
        _ if optional => {
            let lines = write(inner, "v", plan, 1);
            vec![format!(
                "call.optional({name}, v -> w -> {{ {}; }})",
                lines.join("; ")
            )]
        }
        _ => {
            let lines = write(inner, name, plan, 0);
            vec![format!("call.value(w -> {{ {}; }})", lines.join("; "))]
        }
    }
}

/// A value of a number's type where there is none.
fn zero(is: &Is) -> &'static str {
    match is {
        Is::Bool => "false",
        Is::Int(64) | Is::Uint(32 | 64) | Is::Size => "0L",
        Is::Real => "0.0",
        _ => "0",
    }
}

fn method(call: &Call, owner: Option<&Type>, native: &str, plan: &Plan, out: &mut Out) {
    let mut handed = Vec::new();
    let mut parameters = Vec::new();
    // An enum written by hand has its calls in a class beside it.
    let is_beside = owner.is_some_and(|ty| ty.is_carried(Side::Java) && !ty.is_object());
    if let (Some(owner), true) = (owner, call.receiver != Receiver::None) {
        handed.push(match owner.shape {
            Shape::Plain(_) if is_beside => {
                parameters.push(format!("{} own", name(owner)));
                "own.ordinal()".to_string()
            }
            Shape::Plain(_) => "ordinal()".to_string(),
            Shape::Object => "call.lend(this)".to_string(),
            _ => "call.value(this::write)".to_string(),
        });
    }
    for arg in &call.args {
        let own = word(&arg.name);
        parameters.push(format!("{} {own}", of(&arg.is, plan, false)));
        handed.extend(hand(&own, (&arg.is, arg.taken), plan));
    }
    let interface = owner.is_some_and(|ty| matches!(ty.shape, Shape::Arms(_)));
    let modifier = match (call.receiver == Receiver::None || is_beside, interface) {
        (true, true) => "static ",
        (true, false) => "public static ",
        (false, true) => "default ",
        (false, false) => "public ",
    };
    out.line("");
    comment(
        "    ",
        &call.doc,
        &format!("The facade's {{@code {}}}.", call.path),
        &[],
        out,
    );
    out.line(&format!(
        "    {modifier}{} {}({}) {{",
        of(&call.answer, plan, false),
        word(&call.on(Side::Java)),
        parameters.join(", ")
    ));
    out.line("        try (Crossing call = new Crossing()) {");
    let (outs, given, result) = answered(&call.answer, plan);
    out.lines("            ", &outs);
    handed.extend(given);
    let function = c::function(call, plan);
    let all: Vec<String> = [vec![format!("{native}.{function}")], handed].concat();
    let check = if call.calls_back() { "call" } else { "Native" };
    out.line(&format!("            {check}.check({});", all.join(", ")));
    if let Some(result) = result {
        out.line(&format!("            return {result};"));
    }
    out.line("        }");
    out.line("    }");
    if let Some(is) = call.each() {
        out.line("");
        out.line("    /** What is left of it, one after another. */");
        out.line("    @Override");
        out.line(&format!(
            "    public java.util.Iterator<{}> iterator() {{",
            of(is, plan, true)
        ));
        out.line(&format!(
            "        return new Steps<>(this::{});",
            word(&call.on(Side::Java))
        ));
        out.line("    }");
    }
}

/// The layout of a number in memory.
fn layout(is: &Is) -> &'static str {
    match is {
        Is::Int(8) | Is::Uint(8) => "BYTE",
        Is::Int(16) | Is::Uint(16) => "SHORT",
        Is::Int(64) | Is::Uint(64) | Is::Size => "LONG",
        Is::Real => "DOUBLE",
        _ => "INT",
    }
}

/// The places an answer is written to, how they are handed over, and what
/// makes it of them.
fn answered(is: &Is, plan: &Plan) -> (Vec<String>, Vec<String>, Option<String>) {
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let segment = "java.lang.foreign.MemorySegment";
    let place = |name: &str, layout: &str| format!("{segment} {name} = call.out(Native.{layout});");
    let layout = layout(inner);
    let get = format!("out.get(Native.{layout}, 0)");
    let number = match inner {
        Is::Nothing => return (Vec::new(), Vec::new(), None),
        Is::Bool => Some(format!("{get} != 0")),
        Is::Uint(8) => Some(format!("Byte.toUnsignedInt({get})")),
        Is::Uint(16) => Some(format!("Short.toUnsignedInt({get})")),
        Is::Uint(32) => Some(format!("Integer.toUnsignedLong({get})")),
        Is::Int(8 | 16) => Some(format!("(int) {get}")),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real | Is::Char => Some(get),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => {
            Some(format!("{}.values()[{get}]", name(plan.of(path))))
        }
        _ => None,
    };
    if let Some(one) = number {
        if !optional {
            return (
                vec![place("out", layout)],
                vec!["out".to_string()],
                Some(one),
            );
        }
        return (
            vec![place("has", "INT"), place("out", layout)],
            vec!["has".to_string(), "out".to_string()],
            Some(match inner {
                // One of two that are objects is one.
                Is::Type(_) => format!("has.get(Native.INT, 0) == 0 ? null : {one}"),
                _ => format!(
                    "has.get(Native.INT, 0) == 0 ? null : ({}) ({one})",
                    of(inner, plan, true)
                ),
            }),
        );
    }
    let result = match inner {
        Is::Type(path) if plan.of(path).is_object() => {
            let own = of(inner, plan, true);
            let get = "out.get(Native.ADDRESS, 0)";
            if optional {
                format!("Native.isNull({get}) ? null : {own}.own({get})")
            } else {
                format!("{own}.own({get})")
            }
        }
        Is::Text => {
            return (
                vec![place("out", "ADDRESS"), place("outLength", "LONG")],
                vec!["out".to_string(), "outLength".to_string()],
                Some("Native.takeText(out, outLength)".to_string()),
            )
        }
        Is::Bytes => "Native.takeBuffer(out.get(Native.ADDRESS, 0))".to_string(),
        _ if optional => format!("call.takeOptional(out, {})", reader(inner, plan)),
        _ => format!("call.take(out, {})", reader(inner, plan)),
    };
    (
        vec![place("out", "ADDRESS")],
        vec!["out".to_string()],
        Some(result),
    )
}

/// A function that reads a whole value, whose reader is its `r`.
fn reader(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Type(_) => reads(is, plan, 0),
        _ => format!("r -> {}", read(is, plan)),
    }
}

fn write_constant(constant: &Constant, native: &str, plan: &Plan, out: &mut Out) {
    let kind = of(&constant.is, plan, false);
    let own = constant.last().to_uppercase();
    let function = format!("{native}.tpdf_{}", constant.name);
    out.line("");
    comment(
        "    ",
        &constant.doc,
        &format!("The facade's {{@code {}}}.", constant.path),
        &[],
        out,
    );
    let one = match constant.is {
        Is::Bool => format!("Native.callInt({function}) != 0"),
        Is::Uint(8) => format!("Byte.toUnsignedInt((byte) Native.call({function}))"),
        Is::Uint(16) => format!("Short.toUnsignedInt((short) Native.call({function}))"),
        Is::Uint(32) => format!("Integer.toUnsignedLong(Native.callInt({function}))"),
        Is::Int(8) => format!("(byte) Native.call({function})"),
        Is::Int(16) => format!("(short) Native.call({function})"),
        Is::Int(32) | Is::Char => format!("Native.callInt({function})"),
        Is::Int(_) | Is::Uint(_) | Is::Size => format!("Native.callLong({function})"),
        Is::Real => format!("(double) Native.call({function})"),
        Is::Text => format!("Crossing.lentText({function})"),
        Is::Bytes => format!("Crossing.lent({function})"),
        _ => format!(
            "Crossing.constant({function}, {})",
            reader(&constant.is, plan)
        ),
    };
    out.line(&format!("    public static final {kind} {own} = {one};"));
}

/// The declarations of the C functions an area calls, each linked at its
/// first call.
fn declarations(area: &super::super::plan::Area, plan: &Plan) -> Out {
    let mut out = head();
    let own = native(&area.name);
    let functions = c::declared(area, plan);
    let layout = |kind: &c::Kind| match kind {
        c::Kind::Number(number) => match *number {
            "c_int" | "i32" | "u32" => "Native.INT",
            "i8" | "u8" => "Native.BYTE",
            "i16" | "u16" => "Native.SHORT",
            "f64" => "Native.DOUBLE",
            _ => "Native.LONG",
        },
        c::Kind::Size => "Native.LONG",
        c::Kind::Status => "Native.INT",
        _ => "Native.ADDRESS",
    };
    out.line(&format!(
        "/** The C functions of the area {{@code {}}}. */",
        area.name
    ));
    out.line(&format!("final class {own} {{"));
    out.line(&format!("    private {own}() {{}}"));
    for function in functions {
        let mut all = vec![
            format!("\"{}\"", function.name),
            layout(&function.result).to_string(),
        ];
        all.extend(
            function
                .parameters
                .iter()
                .map(|(_, kind)| layout(kind).to_string()),
        );
        out.line("");
        out.line(&format!(
            "    static final Native.Function {} =",
            function.name
        ));
        out.line(&format!("            Native.lazy({});", all.join(", ")));
    }
    out.line("}");
    out
}

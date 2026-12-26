//! .NET: `bindings/dotnet/Projected/`, a file an area, over
//! `TinkerPdf.Values.cs`.

use std::collections::{BTreeMap, BTreeSet};

use super::super::plan::{pascal, Arm, Call, Constant, Field, Is, Plan, Shape, Side, Taken, Type};
use super::super::read::Receiver;
use super::{c, holder, named, said, Out, GENERATED};

/// Where the files are.
const DIR: &str = "bindings/dotnet/Projected";

/// Words C# keeps for itself, which `@` makes names of.
const RESERVED: &[&str] = &[
    "abstract",
    "as",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "false",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "goto",
    "if",
    "implicit",
    "in",
    "int",
    "interface",
    "internal",
    "is",
    "lock",
    "long",
    "namespace",
    "new",
    "null",
    "object",
    "operator",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "return",
    "sbyte",
    "sealed",
    "short",
    "sizeof",
    "stackalloc",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unsafe",
    "ushort",
    "using",
    "virtual",
    "void",
    "volatile",
    "while",
    "call",
    "answer",
];

/// Where a type of the binding is, for one an arm hides.
const ROOT: &str = "global::TinkerPdf.";

/// One of the binding's own classes, which an arm may be called as well, or a
/// member ([`hidden`]).
fn helper(name: &str) -> String {
    named(ROOT, name)
}

/// Of the binding's own classes those that a field or a call of a type is called
/// as, so that the type's calls name them whole.
fn hidden(ty: &Type, calls: &[&Call]) -> Vec<String> {
    let own = name(ty);
    let fields = match &ty.shape {
        Shape::Struct(_, fields) => &fields[..],
        _ => &[],
    };
    let fields = fields
        .iter()
        .map(|field| member(&field.name, std::slice::from_ref(&own)));
    let calls = calls.iter().map(|call| pascal(&call.on(Side::DotNet)));
    let is_own = |name: &String| ["Codec", "Crossing", "Native"].contains(&name.as_str());
    fields.chain(calls).filter(is_own).collect()
}

/// Every file of the binding the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let areas = plan.areas.iter();
    for area in areas.filter(|area| !area.is_bare(plan, Side::DotNet)) {
        let mut out = Out::new(&format!("// {GENERATED}"));
        out.line("");
        out.line("using System;");
        out.line("using System.Collections.Generic;");
        out.line("using System.Runtime.InteropServices;");
        out.line("");
        out.line("namespace TinkerPdf;");
        let mut written = BTreeSet::new();
        for path in &area.types {
            let calls = methods(&area.calls, path);
            written.insert(path.clone());
            declare(plan.of(path), &calls, plan, &mut out);
        }
        // Calls of a type another area declares, and calls of none.
        let mut others: BTreeMap<String, Vec<&Call>> = BTreeMap::new();
        for call in &area.calls {
            if call
                .owner
                .as_ref()
                .is_some_and(|owner| written.contains(owner))
            {
                continue;
            }
            let holder = match &call.owner {
                Some(owner) => owner.clone(),
                None => String::new(),
            };
            others.entry(holder).or_default().push(call);
        }
        for (owner, calls) in others.into_iter().filter(|(owner, _)| !owner.is_empty()) {
            more(plan.of(&owner), &calls, plan, &mut out);
        }
        modules(area, plan, &mut out);
        codec(area, plan, &mut out);
        native(area, plan, &mut out);
        files.insert(format!("{DIR}/{}.cs", pascal(&area.name)), out.end());
    }
    files.insert(format!("{DIR}/Errors.cs"), errors(plan));
    files
}

/// `Errors.cs`: the facade's errors by their types' numbers, for the exception
/// that carries one.
fn errors(plan: &Plan) -> String {
    let mut out = Out::new(&format!("// {GENERATED}"));
    out.line("");
    out.line("namespace TinkerPdf;");
    out.line("");
    out.line("internal static partial class Codec");
    out.line("{");
    out.line("    /// <summary>The error a value is, or null for one this build does not know.</summary>");
    out.line("    internal static object? ReadError(BlockReader r) => r.Type() switch");
    out.line("    {");
    for ty in plan.errors() {
        let read = read(&Is::Type(ty.path.clone()), plan);
        out.line(&format!("        {} => {read},", ty.number));
    }
    out.line("        _ => null,");
    out.line("    };");
    out.line("}");
    out.end()
}

/// The calls on the type at `path`.
fn methods<'a>(calls: &'a [Call], path: &str) -> Vec<&'a Call> {
    let own = |call: &&Call| call.owner.as_deref() == Some(path);
    calls.iter().filter(own).collect()
}

/// A type's name in this language, and an argument's.
pub fn name(ty: &Type) -> String {
    ty.on(Side::DotNet)
}

fn word(name: &str) -> String {
    let name = super::super::plan::camel(name);
    if RESERVED.contains(&name.as_str()) {
        format!("@{name}")
    } else {
        name
    }
}

/// A member's name where it may be none of the types `within`: the one it is
/// of, and for an arm's field the enum's other arms, whose records it has
/// within reach.
pub fn member(name: &str, within: &[String]) -> String {
    let name = pascal(name);
    if within.contains(&name) {
        format!("{name}Value")
    } else {
        name
    }
}

/// The type a value of a kind has here.
pub fn of(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "void".to_string(),
        Is::Bool => "bool".to_string(),
        Is::Int(8) => "sbyte".to_string(),
        Is::Int(16) => "short".to_string(),
        Is::Int(32) => "int".to_string(),
        Is::Int(_) => "long".to_string(),
        Is::Uint(8) => "byte".to_string(),
        Is::Uint(16) => "ushort".to_string(),
        Is::Uint(32) => "uint".to_string(),
        Is::Uint(_) | Is::Size => "ulong".to_string(),
        Is::Real => "double".to_string(),
        Is::Char => "System.Text.Rune".to_string(),
        Is::Text => "string".to_string(),
        Is::Bytes => "byte[]".to_string(),
        Is::Option(inner) => format!("{}?", of(inner, plan)),
        Is::List(inner) => format!("IReadOnlyList<{}>", of(inner, plan)),
        Is::Tuple(all) => {
            let all: Vec<String> = all.iter().map(|one| of(one, plan)).collect();
            format!("({})", all.join(", "))
        }
        Is::Result(right, wrong) => {
            let own = named(ROOT, "Result");
            format!("{own}<{}, {}>", of(right, plan), of(wrong, plan))
        }
        Is::Type(path) => named(ROOT, &name(plan.of(path))),
        Is::Function(args, answer) => {
            let mut all: Vec<String> = args.iter().map(|one| of(one, plan)).collect();
            let kind = if **answer == Is::Nothing {
                "Action"
            } else {
                all.push(of(answer, plan));
                "Func"
            };
            match &all[..] {
                [] => kind.to_string(),
                all => format!("{kind}<{}>", all.join(", ")),
            }
        }
    }
}

/// Whether a value of the kind is one of C#'s structs, whose absence is a
/// `Nullable`.
pub fn scalar(is: &Is, plan: &Plan) -> bool {
    match is {
        Is::Text | Is::Bytes | Is::List(_) => false,
        Is::Type(path) => matches!(plan.of(path).shape, Shape::Plain(_)),
        _ => true,
    }
}

/// What reads a value of the kind out of the block reader `r`.
fn read(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Nothing => "r.Nothing()".to_string(),
        Is::Bool => "r.Bool()".to_string(),
        Is::Int(64) => "r.Int()".to_string(),
        Is::Uint(64) | Is::Size => "r.Uint()".to_string(),
        Is::Int(_) => format!("checked(({})r.Int())", of(is, plan)),
        Is::Uint(_) => format!("checked(({})r.Uint())", of(is, plan)),
        Is::Real => "r.Real()".to_string(),
        Is::Char => "r.Rune()".to_string(),
        Is::Text => "r.Text()".to_string(),
        Is::Bytes => "r.Data()".to_string(),
        Is::Option(inner) if scalar(inner, plan) => {
            format!("r.OptionValue({})", reads(inner, plan))
        }
        Is::Option(inner) => format!("r.Option({})", reads(inner, plan)),
        Is::List(inner) => format!("r.List({})", reads(inner, plan)),
        Is::Tuple(all) => {
            let each: Vec<String> = all.iter().map(|one| read(one, plan)).collect();
            format!("r.Parts({}, r => ({}))", all.len(), each.join(", "))
        }
        Is::Result(right, wrong) => {
            format!("r.Result({}, {})", reads(right, plan), reads(wrong, plan))
        }
        Is::Type(path) => {
            let ty = plan.of(path);
            match ty.shape {
                Shape::Plain(_) => format!("({})r.Arm({})", of(is, plan), ty.number),
                _ => format!("{}.Read{}(r)", helper("Codec"), ty.name),
            }
        }
        // It stands in no value.
        Is::Function(..) => String::new(),
    }
}

/// A function that does.
fn reads(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Type(path) if !matches!(plan.of(path).shape, Shape::Plain(_)) => {
            format!("{}.Read{}", helper("Codec"), plan.of(path).name)
        }
        _ => format!("r => {}", read(is, plan)),
    }
}

/// What writes the value `one` of the kind into the block writer `w`.
fn write(is: &Is, one: &str, plan: &Plan) -> String {
    match is {
        Is::Nothing => "w.Nothing()".to_string(),
        Is::Bool => format!("w.Bool({one})"),
        Is::Int(_) => format!("w.Int({one})"),
        Is::Uint(_) | Is::Size => format!("w.Uint({one})"),
        Is::Real => format!("w.Real({one})"),
        Is::Char => format!("w.Rune({one})"),
        Is::Text => format!("w.Text({one})"),
        Is::Bytes => format!("w.Data({one})"),
        Is::Option(inner) if scalar(inner, plan) => {
            format!("w.OptionValue({one}, {})", writes(inner, plan))
        }
        Is::Option(inner) => format!("w.Option({one}, {})", writes(inner, plan)),
        Is::List(inner) => format!("w.List({one}, {})", writes(inner, plan)),
        Is::Tuple(all) => {
            let mut each = vec![format!("w.Parts({})", all.len())];
            for (at, part) in all.iter().enumerate() {
                each.push(write(part, &format!("{one}.Item{}", at + 1), plan));
            }
            each.join("; ")
        }
        Is::Result(right, wrong) => {
            format!(
                "w.Result({one}, {}, {})",
                writes(right, plan),
                writes(wrong, plan)
            )
        }
        Is::Type(path) => {
            let ty = plan.of(path);
            match ty.shape {
                Shape::Plain(_) => format!("w.Arm({}, (int){one})", ty.number),
                _ => format!("{}.Write(w, {one})", helper("Codec")),
            }
        }
        // It stands in no value.
        Is::Function(..) => String::new(),
    }
}

/// A function that does.
fn writes(is: &Is, plan: &Plan) -> String {
    match is {
        Is::Type(path) if !matches!(plan.of(path).shape, Shape::Plain(_)) => {
            format!("{}.Write", helper("Codec"))
        }
        Is::Tuple(_) => format!("(w, v) => {{ {}; }}", write(is, "v", plan)),
        _ => format!("(w, v) => {}", write(is, "v", plan)),
    }
}

/// Text of a doc comment as XML documentation has it.
fn code(text: &str) -> String {
    super::code_as("<c>", "</c>", text)
}

fn summary(before: &str, doc: &[String], otherwise: &str, out: &mut Out) {
    let mut lines = said(doc);
    if lines.is_empty() {
        lines.push(otherwise.to_string());
    }
    let text: Vec<String> = lines.iter().map(|line| code(line)).collect();
    if let [only] = &text[..] {
        out.line(&format!("{before}/// <summary>{only}</summary>"));
        return;
    }
    out.line(&format!("{before}/// <summary>"));
    out.lines(&format!("{before}/// "), &text);
    out.line(&format!("{before}/// </summary>"));
}

/// The parameters of a record, with a line of documentation each.
fn parameters(
    before: &str,
    fields: &[Field],
    within: &[String],
    plan: &Plan,
    out: &mut Out,
) -> String {
    let mut all = Vec::new();
    for field in fields {
        let own = member(&field.name, within);
        let what = code(&said(&field.doc).join(" "));
        let what = if what.is_empty() { &own } else { &what };
        out.line(&format!("{before}/// <param name=\"{own}\">{what}</param>"));
        all.push(format!("{} {own}", of(&field.is, plan)));
    }
    format!("({})", all.join(", "))
}

fn declare(ty: &Type, calls: &[&Call], plan: &Plan, out: &mut Out) {
    let own = name(ty);
    if ty.is_carried(Side::DotNet) {
        if !calls.is_empty() {
            more(ty, calls, plan, out);
        }
        return;
    }
    out.line("");
    summary("", &ty.doc, &format!("The facade's {}.", ty.path), out);
    out.hide(hidden(ty, calls).into_iter());
    match &ty.shape {
        Shape::Object => {
            let native = c::prefix(ty);
            let each = calls.iter().find_map(|call| call.each());
            let each =
                each.map_or_else(String::new, |is| format!(", IEnumerable<{}>", of(is, plan)));
            out.line(&format!(
                "public sealed partial class {own} : IDisposable{each}"
            ));
            out.line("{");
            out.line(&format!(
                "    private {own}(IntPtr raw) => Handle = new LiveHandle(raw, Native.tpdf_{native}_free);"
            ));
            out.line("");
            out.line("    internal SafeHandle Handle { get; }");
            out.line("");
            out.line(&format!(
                "    internal static {own} Own(IntPtr raw) => new(raw);"
            ));
            out.line("");
            out.line("    /// <summary>Releases it. A second call does nothing.</summary>");
            out.line("    public void Dispose() => Handle.Dispose();");
            for call in calls {
                method(call, Some(ty), plan, out);
            }
            out.line("}");
        }
        Shape::Plain(arms) => {
            out.line(&format!("public enum {own}"));
            out.line("{");
            for arm in arms {
                summary("    ", &arm.doc, &arm.name, out);
                out.line(&format!("    {} = {},", arm.name, arm.number));
            }
            out.line("}");
            if !calls.is_empty() {
                more(ty, calls, plan, out);
            }
        }
        Shape::Struct(_, fields) => {
            let head = parameters("", fields, std::slice::from_ref(&own), plan, out);
            out.line(&format!(
                "public sealed partial record {own}{head} : IValue"
            ));
            body(ty, calls, plan, out);
        }
        Shape::Wraps(whole) => {
            let head = parameters("", &[whole.field()], std::slice::from_ref(&own), plan, out);
            out.line(&format!(
                "public sealed partial record {own}{head} : IValue"
            ));
            body(ty, calls, plan, out);
        }
        Shape::Arms(arms) => {
            let within = arm_names(arms, &own);
            out.hide(within.iter().cloned().chain(hidden(ty, calls)));
            out.line(&format!("public abstract partial record {own} : IValue"));
            out.line("{");
            out.line(&format!("    private {own}() {{ }}"));
            for arm in arms {
                out.line("");
                summary("    ", &arm.doc, &arm.name, out);
                let arm_name = arm_name(&arm.name, &own);
                let head = parameters("    ", &arm.fields, &within, plan, out);
                out.line(&format!(
                    "    public sealed record {arm_name}{head} : {own};"
                ));
            }
            out.line("");
            default(ty, out);
            out.line(&format!(
                "    void IValue.Write(BlockWriter w) => {}.Write(w, this);",
                helper("Codec")
            ));
            for call in calls {
                method(call, Some(ty), plan, out);
            }
            out.line("}");
        }
    }
    out.hide(std::iter::empty());
}

/// An arm's record, whose name is not its enum's.
pub fn arm_name(arm: &str, within: &str) -> String {
    if arm == within {
        format!("{arm}Arm")
    } else {
        arm.to_string()
    }
}

/// Every arm's.
fn arm_names(arms: &[Arm], within: &str) -> Vec<String> {
    let each = arms.iter().map(|arm| arm_name(&arm.name, within));
    each.collect()
}

/// What the facade's default of a type is called: an arm may be called so.
pub fn default_name(ty: &Type) -> &'static str {
    match &ty.shape {
        Shape::Arms(arms) if arms.iter().any(|arm| arm.name == "Default") => "DefaultValue",
        _ => "Default",
    }
}

/// The facade's default, where it has one.
fn default(ty: &Type, out: &mut Out) {
    if ty.default && ty.made {
        out.line("    /// <summary>The facade's default, to set the fields of.</summary>");
        out.line(&format!(
            "    public static {} {}",
            name(ty),
            default_name(ty)
        ));
        out.line("    {");
        out.line("        get");
        out.line("        {");
        out.line(&format!(
            "            Native.Check(Native.tpdf_{}_default(out var answer));",
            c::prefix(ty)
        ));
        out.line(&format!(
            "            return Crossing.Take(answer, {}.Read{});",
            helper("Codec"),
            ty.name
        ));
        out.line("        }");
        out.line("    }");
        out.line("");
    }
}

fn body(ty: &Type, calls: &[&Call], plan: &Plan, out: &mut Out) {
    out.line("{");
    default(ty, out);
    out.line(&format!(
        "    void IValue.Write(BlockWriter w) => {}.Write(w, this);",
        helper("Codec")
    ));
    for call in calls {
        method(call, Some(ty), plan, out);
    }
    out.line("}");
}

/// Calls on a type declared elsewhere: a part of its record, or, for an
/// enum, which has no methods, extensions of it.
fn more(ty: &Type, calls: &[&Call], plan: &Plan, out: &mut Out) {
    let own = name(ty);
    out.line("");
    out.hide(hidden(ty, calls).into_iter());
    match ty.shape {
        Shape::Plain(_) => {
            out.line(&format!(
                "/// <summary>The calls of <see cref=\"{own}\"/>.</summary>"
            ));
            out.line(&format!("public static partial class {own}Calls"));
        }
        Shape::Arms(ref arms) => {
            let arms = arms.iter().map(|arm| arm_name(&arm.name, &own));
            out.hide(arms.chain(hidden(ty, calls)));
            out.line(&format!("public abstract partial record {own}"));
        }
        Shape::Object => out.line(&format!("public sealed partial class {own}")),
        _ => out.line(&format!("public sealed partial record {own}")),
    }
    out.line("{");
    for (at, call) in calls.iter().enumerate() {
        method_after(call, Some(ty), at > 0, plan, out);
    }
    out.line("}");
    out.hide(std::iter::empty());
}

/// The functions and the constants of each module, a static class each.
fn modules(area: &super::super::plan::Area, plan: &Plan, out: &mut Out) {
    let mut all: BTreeMap<Vec<String>, (Vec<&Constant>, Vec<&Call>)> = BTreeMap::new();
    for constant in &area.constants {
        all.entry(constant.module()).or_default().0.push(constant);
    }
    for call in area.calls.iter().filter(|call| call.owner.is_none()) {
        all.entry(call.module.clone()).or_default().1.push(call);
    }
    for (module, (constants, calls)) in all {
        out.line("");
        let own = if module.is_empty() {
            out.line("/// <summary>What the facade has beside its types.</summary>");
            "Facade".to_string()
        } else {
            let path = module.join("::");
            out.line(&format!(
                "/// <summary>The facade's <c>{path}</c>.</summary>"
            ));
            holder(&module, plan)
        };
        out.line(&format!("public static partial class {own}"));
        out.line("{");
        let mut first = true;
        for constant in constants {
            if !first {
                out.line("");
            }
            first = false;
            write_constant(constant, plan, out);
        }
        for call in calls {
            method_after(call, None, !first, plan, out);
            first = false;
        }
        out.line("}");
    }
}

fn write_constant(constant: &Constant, plan: &Plan, out: &mut Out) {
    summary("    ", &constant.doc, &constant.path, out);
    let kind = of(&constant.is, plan);
    let own = pascal(&constant.last().to_lowercase());
    let native = format!("Native.tpdf_{}", constant.name);
    let line = match constant.is {
        Is::Text => format!(
            "    public static {kind} {own} => Native.Lent({native}(out var len), len, System.Text.Encoding.UTF8.GetString);"
        ),
        Is::Bytes => format!(
            "    public static {kind} {own} => Native.Lent({native}(out var len), len, bytes => bytes);"
        ),
        Is::Bool => format!("    public static {kind} {own} => {native}() != 0;"),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real => {
            format!("    public static {kind} {own} => {native}();")
        }
        Is::Char => format!("    public static {kind} {own} => new({native}());"),
        _ => {
            out.line(&format!("    public static {kind} {own}"));
            out.line("    {");
            out.line("        get");
            out.line("        {");
            out.line(&format!("            Native.Check({native}(out var answer));"));
            out.line(&format!(
                "            return Crossing.Take(answer, {});",
                reads(&constant.is, plan)
            ));
            out.line("        }");
            "    }".to_string()
        }
    };
    out.line(&line);
}

fn method(call: &Call, owner: Option<&Type>, plan: &Plan, out: &mut Out) {
    method_after(call, owner, true, plan, out);
}

/// How a value of a kind is handed to the C ABI: what is written for it, as
/// one argument or several.
fn hand(name: &str, (is, how): (&Is, Taken), plan: &Plan) -> String {
    if let Is::Function(args, answer) = is {
        let each: Vec<String> = args.iter().map(|one| read(one, plan)).collect();
        let made = format!("{name}({})", each.join(", "));
        let run = if **answer == Is::Nothing {
            format!("{{ {made}; return null; }}")
        } else {
            let write = braced(&write(answer, "answer", plan));
            format!("{{ var answer = {made}; return w => {write}; }}")
        };
        let run = format!(
            "r => r.Parts<Action<BlockWriter>?>({}, r => {run})",
            args.len()
        );
        return if how == Taken::Kept {
            format!("KeptCall.Pointer, KeptCall.Context({name}, {run}), KeptCall.Free")
        } else {
            format!("HostCall.Pointer, call.Host({run})")
        };
    }
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let one = if optional && scalar(inner, plan) {
        format!("{name}.GetValueOrDefault()")
    } else {
        name.to_string()
    };
    let has = if optional {
        format!("{name} is null ? 0 : 1, ")
    } else {
        String::new()
    };
    let native = helper("Native");
    match inner {
        Is::Bool => format!("{has}{one} ? 1 : 0"),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real => format!("{has}{one}"),
        Is::Char => format!("{has}(uint){one}.Value"),
        Is::Text if optional => {
            format!("{name} is null ? null : {native}.Text({name}, nameof({name}))")
        }
        Is::Text => format!("{native}.Text({name}, nameof({name}))"),
        Is::Bytes if optional => {
            format!("{native}.Pinned({name}), (nuint)({name}?.Length ?? 0)")
        }
        Is::Bytes => format!("{native}.Pinned({name}), (nuint){name}.Length"),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => {
            format!("{has}(int){one}")
        }
        Is::Type(path) if plan.of(path).is_object() => {
            let sure = if optional { "?" } else { "" };
            format!("call.Lend({name}{sure}.Handle)")
        }
        _ if optional => {
            let write = write(inner, &one, plan);
            format!(
                "{name} is null ? IntPtr.Zero : call.Value(w => {})",
                braced(&write)
            )
        }
        _ => format!("call.Value(w => {})", braced(&write(inner, name, plan))),
    }
}

/// Several statements in braces, and one as it is.
fn braced(statements: &str) -> String {
    if statements.contains("; ") {
        format!("{{ {statements}; }}")
    } else {
        statements.to_string()
    }
}

fn method_after(call: &Call, owner: Option<&Type>, blank: bool, plan: &Plan, out: &mut Out) {
    if blank {
        out.line("");
    }
    summary("    ", &call.doc, &call.path, out);
    let within = owner.map(name).unwrap_or_default();
    let is_enum = owner.is_some_and(|ty| matches!(ty.shape, Shape::Plain(_)));
    let is_object = owner.is_some_and(Type::is_object);
    let mut parameters = Vec::new();
    let mut handed = Vec::new();
    let mut crosses = false;
    if let (Some(owner), true) = (owner, call.receiver != Receiver::None) {
        let is = Is::Type(owner.path.clone());
        if is_enum {
            parameters.push(format!("this {within} self"));
        }
        let own = if is_enum { "self" } else { "this" };
        let text = if is_object {
            "call.Lend(Handle)".to_string()
        } else {
            hand(own, (&is, Taken::Made), plan)
        };
        crosses |= text.contains("call.");
        handed.push(text);
    }
    for arg in &call.args {
        let own = word(&arg.name);
        parameters.push(format!("{} {own}", of(&arg.is, plan)));
        let text = hand(&own, (&arg.is, arg.taken), plan);
        crosses |= text.contains("call.");
        handed.push(text);
    }
    let is_static = is_enum || call.receiver == Receiver::None;
    let answer = of(&call.answer, plan);
    out.line(&format!(
        "    public {}{answer} {}({})",
        if is_static { "static " } else { "" },
        member(&call.on(Side::DotNet), &[within]),
        parameters.join(", ")
    ));
    out.line("    {");
    if crosses {
        out.line(&format!(
            "        using var call = new {}();",
            helper("Crossing")
        ));
    }
    let (outs, result) = answered(&call.answer, plan);
    handed.extend(outs);
    let function = c::function(call, plan);
    let native = helper("Native");
    let check = if call.calls_back() { "call" } else { &native };
    out.line(&format!(
        "        {check}.Check({native}.{function}({}));",
        handed.join(", ")
    ));
    if let Some(result) = result {
        out.line(&format!("        return {result};"));
    }
    out.line("    }");
    if let Some(is) = call.each() {
        out.line("");
        out.line("    /// <summary>What is left of it, one after another.</summary>");
        out.line(&format!(
            "    public IEnumerator<{}> GetEnumerator()",
            of(is, plan)
        ));
        out.line("    {");
        out.line(&format!(
            "        while ({}() is {{ }} one)",
            pascal(&call.name)
        ));
        out.line("        {");
        out.line("            yield return one;");
        out.line("        }");
        out.line("    }");
        out.line("");
        out.line("    System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() => GetEnumerator();");
    }
}

/// The out parameters an answer is written to, and what makes it of them.
fn answered(is: &Is, plan: &Plan) -> (Vec<String>, Option<String>) {
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let own = of(inner, plan);
    let answer = "out var answer".to_string();
    let (outs, one) = match inner {
        Is::Nothing => return (Vec::new(), None),
        Is::Bool => (vec![answer], "answer != 0".to_string()),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real => (vec![answer], "answer".to_string()),
        Is::Char => (vec![answer], "new System.Text.Rune(answer)".to_string()),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => {
            (vec![answer], format!("({own})answer"))
        }
        Is::Type(path) if plan.of(path).is_object() => {
            // A call of the same name would hide it.
            let own = name(plan.of(path));
            let one = if optional {
                format!("answer == IntPtr.Zero ? null : {ROOT}{own}.Own(answer)")
            } else {
                format!("{ROOT}{own}.Own(answer)")
            };
            return (vec![answer], Some(one));
        }
        Is::Text => {
            let end = if optional { "" } else { " ?? string.Empty" };
            return (
                vec![answer, "out var answerLength".to_string()],
                Some(format!(
                    "{}.TakeText(answer, answerLength){end}",
                    helper("Native")
                )),
            );
        }
        Is::Bytes => {
            let one = if optional {
                "answer == IntPtr.Zero ? null : Buffers.Take(answer)"
            } else {
                "Buffers.Take(answer)"
            };
            return (vec![answer], Some(one.to_string()));
        }
        _ => {
            let crossing = helper("Crossing");
            let read = format!("{crossing}.Take(answer, {})", reads(inner, plan));
            let one = if optional {
                format!("answer == IntPtr.Zero ? null : {read}")
            } else {
                read
            };
            return (vec![answer], Some(one));
        }
    };
    if optional {
        let outs = [vec!["out var has".to_string()], outs].concat();
        (outs, Some(format!("has == 0 ? null : {one}")))
    } else {
        (outs, Some(one))
    }
}

/// `Codec`: what reads and writes each type.
fn codec(area: &super::super::plan::Area, plan: &Plan, out: &mut Out) {
    let types: Vec<&Type> = area.types.iter().map(|path| plan.of(path)).collect();
    let types: Vec<&&Type> = types
        .iter()
        .filter(|ty| match ty.shape {
            Shape::Plain(_) => false,
            Shape::Object => plan.held.contains(&ty.path),
            _ => !ty.is_carried(Side::DotNet),
        })
        .collect();
    if types.is_empty() {
        return;
    }
    out.line("");
    out.line("internal static partial class Codec");
    out.line("{");
    for (at, ty) in types.iter().enumerate() {
        if at > 0 {
            out.line("");
        }
        let own = name(ty);
        if ty.is_object() {
            let native = c::prefix(ty);
            out.line(&format!(
                "    internal static {own} Read{}(BlockReader r) => {own}.Own(r.Object(Native.tpdf_{native}_take));",
                ty.name
            ));
            out.line("");
            out.line(&format!(
                "    internal static void Write(BlockWriter w, {own} v) => w.Object(v.Handle, Native.tpdf_{native}_value);"
            ));
            continue;
        }
        let known = ty.number;
        let each = |fields: &[Field]| -> String {
            let all: Vec<String> = fields.iter().map(|field| read(&field.is, plan)).collect();
            all.join(", ")
        };
        out.line(&format!(
            "    internal static {own} Read{}(BlockReader r)",
            ty.name
        ));
        let fields_of = |fields: &[Field], within: &[String], one: &str| -> Vec<String> {
            let of = fields.iter();
            of.map(|field| {
                let member = member(&field.name, within);
                write(&field.is, &format!("{one}.{member}"), plan)
            })
            .collect()
        };
        match &ty.shape {
            Shape::Struct(_, fields) => {
                let count = fields.len();
                out.line(&format!(
                    "        => r.Done(r.Record({known}) - {count}, new {own}({}));",
                    each(fields)
                ));
                out.line("");
                out.line(&format!(
                    "    internal static void Write(BlockWriter w, {own} v)"
                ));
                out.line("    {");
                out.line(&format!("        w.Record({known}, 0, {count});"));
                for line in fields_of(fields, std::slice::from_ref(&own), "v") {
                    out.line(&format!("        {line};"));
                }
                out.line("    }");
            }
            Shape::Wraps(whole) => {
                let is = &whole.is;
                out.line(&format!(
                    "        => r.Done(r.Record({known}) - 1, new {own}({}));",
                    read(is, plan)
                ));
                out.line("");
                out.line(&format!(
                    "    internal static void Write(BlockWriter w, {own} v)"
                ));
                out.line("    {");
                out.line(&format!("        w.Record({known}, 0, 1);"));
                out.line(&format!("        {};", write(is, "v.Value", plan)));
                out.line("    }");
            }
            Shape::Arms(arms) => {
                out.line("    {");
                out.line(&format!("        var (arm, fields) = r.Arms({known});"));
                out.line("        return arm switch");
                out.line("        {");
                for arm in arms {
                    out.line(&format!(
                        "            {} => r.Done<{own}>(fields - {}, new {own}.{}({})),",
                        arm.number,
                        arm.fields.len(),
                        arm_name(&arm.name, &own),
                        each(&arm.fields)
                    ));
                }
                out.line(&format!(
                    "            _ => throw r.Unknown(\"{own}\", arm),"
                ));
                out.line("        };");
                out.line("    }");
                out.line("");
                out.line(&format!(
                    "    internal static void Write(BlockWriter w, {own} v)"
                ));
                out.line("    {");
                out.line("        switch (v)");
                out.line("        {");
                let within = arm_names(arms, &own);
                for arm in arms {
                    let arm_name = arm_name(&arm.name, &own);
                    out.line(&format!("            case {own}.{arm_name} arm:"));
                    out.line(&format!(
                        "                w.Record({known}, {}, {});",
                        arm.number,
                        arm.fields.len()
                    ));
                    for line in fields_of(&arm.fields, &within, "arm") {
                        out.line(&format!("                {line};"));
                    }
                    out.line("                break;");
                }
                out.line("        }");
                out.line("    }");
            }
            Shape::Plain(_) | Shape::Object => {}
        }
    }
    out.line("}");
}

/// The declarations of the C functions the area calls.
fn native(area: &super::super::plan::Area, plan: &Plan, out: &mut Out) {
    out.line("");
    out.line("internal static partial class Native");
    out.line("{");
    let mut first = true;
    for function in c::declared(area, plan) {
        if !first {
            out.line("");
        }
        first = false;
        let parameters: Vec<String> = function
            .parameters
            .iter()
            .map(|(name, kind)| {
                // An argument of the facade's own called as the answer is.
                let name = match name.as_str() {
                    "out_" => "given".to_string(),
                    _ => word(name),
                };
                format!("{} {name}", parameter(kind))
            })
            .collect();
        out.line("    [DllImport(Library)]");
        out.line(&format!(
            "    internal static extern {} {}({});",
            result(&function.result),
            function.name,
            parameters.join(", ")
        ));
    }
    out.line("}");
}

/// A C parameter's type as P/Invoke has it.
fn parameter(kind: &c::Kind) -> String {
    match kind {
        c::Kind::Number(number) => number_of(number).to_string(),
        c::Kind::Size => "nuint".to_string(),
        c::Kind::Text | c::Kind::Bytes => "byte[]?".to_string(),
        c::Kind::Handle(_)
        | c::Kind::Changed(_)
        | c::Kind::Function
        | c::Kind::Context
        | c::Kind::Free => "IntPtr".to_string(),
        c::Kind::OutNumber(number) => format!("out {}", number_of(number)),
        c::Kind::OutSize => "out nuint".to_string(),
        c::Kind::OutPointer(_) => "out IntPtr".to_string(),
        c::Kind::Status => "int".to_string(),
        c::Kind::Nothing => "void".to_string(),
    }
}

fn result(kind: &c::Kind) -> String {
    match kind {
        c::Kind::Number(number) => number_of(number).to_string(),
        c::Kind::Size => "nuint".to_string(),
        c::Kind::Status => "int".to_string(),
        c::Kind::Nothing => "void".to_string(),
        _ => "IntPtr".to_string(),
    }
}

/// A C number's type here, by its Rust name.
fn number_of(number: &str) -> &'static str {
    match number {
        "c_int" | "i32" => "int",
        "i8" => "sbyte",
        "i16" => "short",
        "i64" => "long",
        "u8" => "byte",
        "u16" => "ushort",
        "u32" => "uint",
        "u64" => "ulong",
        _ => "double",
    }
}

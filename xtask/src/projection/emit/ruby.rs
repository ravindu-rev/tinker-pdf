//! Ruby: `bindings/ruby/lib/tinker_pdf/projected/`, a file an area, over
//! `values.rb`.

use std::collections::BTreeMap;

use super::super::plan::{snake, Area, Call, Constant, Field, Is, Plan, Shape, Side, Taken, Type};
use super::super::read::Receiver;
use super::values::letters;
use super::{c, holder, said, Out, GENERATED};

/// Where the files are.
const DIR: &str = "bindings/ruby/lib/tinker_pdf/projected";

/// Words Ruby keeps for itself, and the names the generated code uses.
const RESERVED: &[&str] = &[
    "alias",
    "and",
    "begin",
    "break",
    "case",
    "class",
    "def",
    "defined",
    "do",
    "else",
    "elsif",
    "end",
    "ensure",
    "false",
    "for",
    "if",
    "in",
    "module",
    "next",
    "nil",
    "not",
    "or",
    "redo",
    "rescue",
    "retry",
    "return",
    "self",
    "super",
    "then",
    "true",
    "undef",
    "unless",
    "until",
    "when",
    "while",
    "yield",
    "call",
    "out",
    "out_length",
    "has",
];

/// Every file of the library the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut all = Out::new("# frozen_string_literal: true");
    all.line("");
    all.line(&format!("# {GENERATED}"));
    all.line("");
    for area in &plan.areas {
        all.line(&format!("require_relative 'projected/{}'", area.name));
        let mut out = Out::new("# frozen_string_literal: true");
        out.line("");
        out.line(&format!("# {GENERATED}"));
        out.line("");
        out.line("module TinkerPdf");
        native(area, plan, &mut out);
        for path in &area.types {
            declare(plan.of(path), plan, &mut out);
        }
        calls(area, plan, &mut out);
        out.line("end");
        files.insert(format!("{DIR}/{}.rb", area.name), out.end());
    }
    files.insert(
        "bindings/ruby/lib/tinker_pdf/projected.rb".to_string(),
        all.end(),
    );
    files
}

fn word(name: &str) -> String {
    super::safe(name, RESERVED)
}

/// An enum's constant.
pub fn constant(name: &str) -> String {
    let name = snake(name).to_uppercase();
    // Words Ruby keeps for itself, with an underscore after them.
    match name.as_str() {
        "BEGIN" | "END" => format!("{name}_"),
        _ => name,
    }
}

fn comment(before: &str, doc: &[String], otherwise: &str, out: &mut Out) {
    let mut lines = said(doc);
    if lines.is_empty() {
        lines.push(otherwise.to_string());
    }
    out.lines(&format!("{before}# "), &lines);
}

/// The fields of a record, each with a line of documentation.
fn documented(fields: &[Field], out: &mut Out) {
    if fields.is_empty() {
        return;
    }
    out.line("  #");
    for field in fields {
        let what = said(&field.doc).join(" ");
        out.line(&format!("  # {}:: {what}", self::field(&field.name)));
    }
}

/// What every object of Ruby's has, which Ruby and the binding ask of one: a
/// field of that name is `_value` after its own.
const ASKED: &[&str] = &[
    "class",
    "dup",
    "each",
    "freeze",
    "hash",
    "inspect",
    "members",
    "object_id",
    "send",
    "to_a",
    "to_s",
];

/// What a field is called.
pub fn field(name: &str) -> String {
    if ASKED.contains(&name) {
        format!("{name}_value")
    } else {
        name.to_string()
    }
}

/// `x0: 'r', y0: 'r'`.
fn made_of(fields: &[Field], plan: &Plan) -> String {
    let each = fields.iter().map(|field| {
        let is = letters(&field.is, plan);
        format!("{}: '{is}'", self::field(&field.name))
    });
    each.collect::<Vec<_>>().join(", ")
}

/// What a type is called here.
pub fn name(ty: &Type) -> String {
    ty.on(Side::Ruby)
}

fn declare(ty: &Type, plan: &Plan, out: &mut Out) {
    let own = &name(ty);
    let otherwise = format!("The facade's {}.", ty.path);
    if ty.is_object() {
        let native = c::prefix(ty);
        let mut with = Vec::new();
        if plan.held.contains(&ty.path) {
            with.push(format!("take: :tpdf_{native}_take"));
            with.push(format!("value: :tpdf_{native}_value"));
        }
        let number = ty.number;
        if ty.is_carried(Side::Ruby) {
            let with: String = with.iter().map(|one| format!(", {one}")).collect();
            out.line("");
            out.line(&format!("  Values.carried({number}, {own}{with})"));
            return;
        }
        with.insert(0, format!("free: :tpdf_{native}_free"));
        out.line("");
        comment("  ", &ty.doc, &otherwise, out);
        out.line(&format!(
            "  {own} = Values.object({number}, {})",
            with.join(", ")
        ));
        return;
    }
    if ty.is_carried(Side::Ruby) {
        return;
    }
    match &ty.shape {
        Shape::Object => {}
        Shape::Plain(arms) => {
            out.line("");
            comment("  ", &ty.doc, &otherwise, out);
            out.line("  #");
            for arm in arms {
                let what = said(&arm.doc).join(" ");
                out.line(&format!("  # {}:: {what}", constant(&arm.name)));
            }
            out.line(&format!("  {own} = Values.constants("));
            let last = arms.len().saturating_sub(1);
            for (at, arm) in arms.iter().enumerate() {
                let comma = if at == last { "" } else { "," };
                out.line(&format!(
                    "    {}: {}{comma}",
                    constant(&arm.name),
                    arm.number
                ));
            }
            out.line("  )");
        }
        Shape::Struct(_, fields) => {
            out.line("");
            comment("  ", &ty.doc, &otherwise, out);
            documented(fields, out);
            let fields = made_of(fields, plan);
            let comma = if fields.is_empty() { "" } else { ", " };
            out.line(&format!(
                "  {own} = Values.struct({}, '{own}'{comma}{fields})",
                ty.number
            ));
        }
        Shape::Wraps(whole) => {
            let field = whole.field();
            out.line("");
            comment("  ", &ty.doc, &otherwise, out);
            out.line("  #");
            out.line(&format!("  # value:: {}", field.doc.join(" ")));
            out.line(&format!(
                "  {own} = Values.struct({}, '{own}', value: '{}')",
                ty.number,
                letters(&field.is, plan)
            ));
        }
        Shape::Arms(arms) => {
            out.line("");
            comment("  ", &ty.doc, &otherwise, out);
            out.line("  #");
            for arm in arms {
                let what = said(&arm.doc).join(" ");
                out.line(&format!("  # {}:: {what}", arm.name));
            }
            out.line(&format!("  {own} = Values.arms("));
            out.line(&format!("    {}, '{own}',", ty.number));
            let last = arms.len().saturating_sub(1);
            for (at, arm) in arms.iter().enumerate() {
                let comma = if at == last { "" } else { "," };
                let fields = made_of(&arm.fields, plan);
                let fields = if fields.is_empty() {
                    "{}".to_string()
                } else {
                    format!("{{ {fields} }}")
                };
                out.line(&format!(
                    "    {}: [{}, {fields}]{comma}",
                    arm.name, arm.number
                ));
            }
            out.line("  )");
        }
    }
}

/// What a class or a module holds: the type whose default it hands over, its
/// constants and its calls.
type Holder<'a> = (Option<&'a Type>, Vec<&'a Constant>, Vec<&'a Call>);

/// The calls and the constants, those of a type in its class and the others
/// in their module.
fn calls(area: &Area, plan: &Plan, out: &mut Out) {
    let mut holders: BTreeMap<String, Holder<'_>> = BTreeMap::new();
    let module = |segments: &[String]| holder(segments, plan);
    for ty in area.types.iter().map(|path| plan.of(path)) {
        if ty.default && ty.made && !matches!(ty.shape, Shape::Plain(_) | Shape::Object) {
            holders
                .entry(name(ty))
                .or_insert((Some(ty), Vec::new(), Vec::new()));
        }
    }
    for constant in &area.constants {
        let own = holders.entry(module(&constant.module())).or_default();
        own.1.push(constant);
    }
    for call in &area.calls {
        let (name, ty) = match &call.owner {
            Some(owner) => (name(plan.of(owner)), Some(plan.of(owner))),
            None => (module(&call.module), None),
        };
        let own = holders.entry(name).or_insert((ty, Vec::new(), Vec::new()));
        own.2.push(call);
    }
    for (name, (ty, constants, calls)) in holders {
        out.line("");
        let before = if name.is_empty() {
            "  "
        } else {
            // A struct is a class, which each arm of an enum is too, in a
            // module of the enum's name.
            let is_class =
                ty.is_some_and(|ty| !matches!(ty.shape, Shape::Plain(_) | Shape::Arms(_)));
            out.line(&format!(
                "  {} {name}",
                if is_class { "class" } else { "module" }
            ));
            "    "
        };
        let mut first = true;
        let default = ty.filter(|ty| {
            let own = area.types.contains(&ty.path);
            own && ty.default && ty.made && !matches!(ty.shape, Shape::Plain(_) | Shape::Object)
        });
        if let Some(ty) = default {
            first = false;
            out.line(&format!(
                "{before}# The facade's default, to set the fields of."
            ));
            out.line(&format!("{before}def self.default"));
            out.line(&format!(
                "{before}  Crossing.open {{ |call| call.answer('#{};') {{ |out| Native.tpdf_{}_default(out) }} }}",
                ty.number,
                c::prefix(ty)
            ));
            out.line(&format!("{before}end"));
        }
        for constant in constants {
            if !first {
                out.line("");
            }
            first = false;
            write_constant(before, constant, plan, out);
        }
        for call in calls {
            if !first {
                out.line("");
            }
            first = false;
            method(before, call, ty, plan, out);
        }
        if !name.is_empty() {
            out.line("  end");
        }
    }
}

fn write_constant(before: &str, constant: &Constant, plan: &Plan, out: &mut Out) {
    comment(
        before,
        &constant.doc,
        &format!("The facade's {}.", constant.path),
        out,
    );
    let own = constant.last().to_uppercase();
    let function = format!("Native.tpdf_{}", constant.name);
    let one = match constant.is {
        Is::Bool => format!("!{function}.zero?"),
        Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real => function,
        Is::Char => format!("[{function}].pack('U').freeze"),
        Is::Text => format!(
            "Values.lent {{ |length| {function}(length) }}.force_encoding(Encoding::UTF_8).freeze"
        ),
        Is::Bytes => format!("Values.lent {{ |length| {function}(length) }}.freeze"),
        _ => format!(
            "Crossing.open {{ |call| call.answer('{}') {{ |out| {function}(out) }} }}.freeze",
            letters(&constant.is, plan)
        ),
    };
    out.line(&format!("{before}{own} = {one}"));
}

/// How an argument is handed over.
fn hand(own: &str, name: &str, (is, how): (&Is, Taken), plan: &Plan) -> Vec<String> {
    if let Is::Function(args, answer) = is {
        let args = letters(&Is::Tuple(args.clone()), plan);
        let answer = letters(answer, plan);
        return if how == Taken::Kept {
            vec![
                "KeptCall::FUNCTION".to_string(),
                format!("KeptCall.keep({own}, '{args}', '{answer}', '{name}')"),
                "KeptCall::FREE".to_string(),
            ]
        } else {
            vec![
                "HostCall::FUNCTION".to_string(),
                format!("call.host({own}, '{args}', '{answer}', '{name}')"),
            ]
        };
    }
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let letters = letters(inner, plan);
    let number = match inner {
        Is::Bool => Some(format!("({own} ? 1 : 0)")),
        Is::Int(_) | Is::Uint(_) | Is::Size if optional => {
            Some(format!("call.integer({own} || 0, '{letters}', '{name}')"))
        }
        Is::Int(_) | Is::Uint(_) | Is::Size => {
            Some(format!("call.integer({own}, '{letters}', '{name}')"))
        }
        Is::Real if optional => Some(format!("({own} || 0.0)")),
        Is::Real => Some(own.to_string()),
        Is::Char if optional => Some(format!("({own} || \"\\0\").ord")),
        Is::Char => Some(format!("{own}.ord")),
        Is::Type(path) if matches!(plan.of(path).shape, Shape::Plain(_)) => {
            let one = if optional {
                format!("{own} || 0")
            } else {
                own.to_string()
            };
            Some(format!("call.integer({one}, 'i32', '{name}')"))
        }
        _ => None,
    };
    if let Some(number) = number {
        return if optional {
            vec![format!("({own}.nil? ? 0 : 1)"), number]
        } else {
            vec![number]
        };
    }
    match inner {
        Is::Type(path) if plan.of(path).is_object() => {
            let number = plan.of(path).number;
            vec![format!("call.lend({own}, {number}, '{name}')")]
        }
        Is::Text => vec![format!("call.text({own}, '{name}')")],
        Is::Bytes if optional => {
            vec![
                format!("call.bytes({own}, '{name}')"),
                format!("{own}.to_s.bytesize"),
            ]
        }
        Is::Bytes => vec![
            format!("call.bytes({own}, '{name}')"),
            format!("{own}.bytesize"),
        ],
        _ if optional => vec![format!("call.optional({own}, '{letters}', '{name}')")],
        _ => vec![format!("call.value({own}, '{letters}', '{name}')")],
    }
}

fn method(before: &str, call: &Call, owner: Option<&Type>, plan: &Plan, out: &mut Out) {
    let mut parameters = Vec::new();
    let mut handed = Vec::new();
    let mut before_it: Vec<String> = Vec::new();
    let last = call
        .args
        .last()
        .map_or(std::ptr::null(), std::ptr::from_ref);
    // An enum's arm is a number, which has no methods: its module has them.
    let is_enum = owner.is_some_and(|ty| matches!(ty.shape, Shape::Plain(_)));
    let on_self = call.receiver != Receiver::None;
    if let (Some(owner), true) = (owner, on_self) {
        let name = c::prefix(owner);
        let is = Is::Type(owner.path.clone());
        let own = if is_enum { "arm" } else { "self" };
        if is_enum {
            parameters.push("arm".to_string());
        }
        handed.extend(hand(own, &name, (&is, Taken::Made), plan));
    }
    for arg in &call.args {
        let own = word(&arg.name);
        // The last function a call takes may be its block.
        let is_function = matches!(arg.taken, Taken::Called | Taken::Kept);
        let is_block = is_function && std::ptr::eq(arg, last);
        let left_out = if matches!(arg.is, Is::Option(_)) || is_block {
            " = nil"
        } else {
            ""
        };
        parameters.push(format!("{own}{left_out}"));
        if is_block {
            before_it.push(format!("{own} ||= block"));
        }
        // One Ruby did not start may call nothing of it.
        if call.on_workers && matches!(&arg.is, Is::Type(path) if path == "Parallelism") {
            before_it.push(format!(
                "{own} = Parallelism::Serial.new if {own}.is_a?(Parallelism)"
            ));
        }
        handed.extend(hand(&own, &arg.name, (&arg.is, arg.taken), plan));
    }
    // A null byte may stand inside a text.
    let with_length = || {
        let outs = vec!["out".to_string(), "out_length".to_string()];
        (outs, "|out, out_length| ".to_string())
    };
    let (outs, block) = match &call.answer {
        Is::Nothing => (vec![], String::new()),
        Is::Option(inner) if is_number(inner, plan) => (
            vec!["has".to_string(), "out".to_string()],
            "|has, out| ".to_string(),
        ),
        Is::Text => with_length(),
        Is::Option(inner) if **inner == Is::Text => with_length(),
        _ => (vec!["out".to_string()], "|out| ".to_string()),
    };
    handed.extend(outs);
    let is_static = !on_self || is_enum;
    let mut parameters = optional_last(&parameters);
    if before_it.iter().any(|line| line.ends_with(" ||= block")) {
        parameters.push("&block".to_string());
    }
    let parameters = if parameters.is_empty() {
        String::new()
    } else {
        format!("({})", parameters.join(", "))
    };
    comment(
        before,
        &call.doc,
        &format!("The facade's {}.", call.path),
        out,
    );
    out.line(&format!(
        "{before}def {}{}{parameters}",
        if is_static { "self." } else { "" },
        call.on(Side::Ruby)
    ));
    let function = c::function(call, plan);
    out.lines(&format!("{before}  "), &before_it);
    out.line(&format!("{before}  Crossing.open do |call|"));
    out.line(&format!(
        "{before}    call.answer('{}') {{ {block}Native.{function}({}) }}",
        letters(&call.answer, plan),
        handed.join(", ")
    ));
    out.line(&format!("{before}  end"));
    out.line(&format!("{before}end"));
    if call.steps {
        let lines = [
            "",
            "include Enumerable",
            "",
            "# What is left of it, one after another.",
            "def each",
            "  return to_enum unless block_given?",
            "",
            "  until (one = self.next).nil?",
            "    yield one",
            "  end",
            "  self",
            "end",
        ];
        for line in lines {
            out.line(format!("{before}{line}").trim_end());
        }
    }
}

/// Parameters with a default only where nothing without one follows.
fn optional_last(all: &[String]) -> Vec<String> {
    let last = all.iter().rposition(|one| !one.ends_with(" = nil"));
    let each = all.iter().enumerate().map(|(at, one)| {
        if last.is_some_and(|last| at < last) {
            one.trim_end_matches(" = nil").to_string()
        } else {
            one.clone()
        }
    });
    each.collect()
}

fn is_number(is: &Is, plan: &Plan) -> bool {
    match is {
        Is::Bool | Is::Int(_) | Is::Uint(_) | Is::Size | Is::Real | Is::Char => true,
        Is::Type(path) => matches!(plan.of(path).shape, Shape::Plain(_)),
        _ => false,
    }
}

/// The declarations of the C functions the area calls.
fn native(area: &Area, plan: &Plan, out: &mut Out) {
    let functions = c::declared(area, plan);
    if functions.is_empty() {
        return;
    }
    out.line("  module Native");
    for function in functions {
        let parameters: Vec<String> = function
            .parameters
            .iter()
            .map(|(name, kind)| match kind {
                c::Kind::Number(number) => format!("{} {name}", number_of(number)),
                c::Kind::Size => format!("size_t {name}"),
                c::Kind::Text => format!("const char *{name}"),
                c::Kind::Bytes => format!("const uint8_t *{name}"),
                c::Kind::Handle(_)
                | c::Kind::Changed(_)
                | c::Kind::Function
                | c::Kind::Context
                | c::Kind::Free => {
                    format!("void *{name}")
                }
                c::Kind::OutNumber(number) => format!("{} *{name}", number_of(number)),
                c::Kind::OutSize => format!("size_t *{name}"),
                c::Kind::OutPointer(_) => format!("void **{name}"),
                c::Kind::Status | c::Kind::Nothing => format!("int {name}"),
            })
            .collect();
        let parameters = if parameters.is_empty() {
            "void".to_string()
        } else {
            parameters.join(", ")
        };
        let result = match &function.result {
            c::Kind::Number(number) => format!("{} ", number_of(number)),
            c::Kind::Status => "int ".to_string(),
            c::Kind::Nothing => "void ".to_string(),
            _ => "void *".to_string(),
        };
        out.line(&format!(
            "    extern '{result}{}({parameters})'",
            function.name
        ));
    }
    out.line("  end");
}

/// A C number's type, by its Rust name.
fn number_of(number: &str) -> &'static str {
    match number {
        "c_int" | "i32" => "int",
        "i8" => "int8_t",
        "i16" => "int16_t",
        "i64" => "int64_t",
        "u8" => "uint8_t",
        "u16" => "uint16_t",
        "u32" => "uint32_t",
        "u64" => "uint64_t",
        _ => "double",
    }
}

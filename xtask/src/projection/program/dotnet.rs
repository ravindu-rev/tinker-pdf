//! .NET's leg, beside `Smoke`'s other scripts.

use super::{function, object, quoted, real, speak, utf16, Speaks};
use crate::projection::emit::dotnet::{
    arm_name, default_name, member, name as type_of, of, scalar,
};
use crate::projection::emit::{self, Out, GENERATED};
use crate::projection::plan::{pascal, Is, Plan, Shape, Side};
use crate::projection::read::Receiver;
use crate::projection::script::{Expr, Rest, Script, What};

pub const FILE: &str = "bindings/dotnet/tests/Smoke/Projected.cs";

struct CSharp<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
    made: usize,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = CSharp {
        plan,
        out: Out::new(&format!("// {GENERATED}")),
        depth: 0,
        made: 0,
    };
    for line in [
        "",
        "using System;",
        "using System.Collections.Generic;",
        "using TinkerPdf;",
        "",
        "internal static class Projected",
        "{",
        "    /// <summary>Every script by its name.</summary>",
        "    internal static readonly (string Name, Action<Shown> Run)[] Scripts =",
        "    {",
    ] {
        own.out.line(line);
    }
    for script in scripts {
        let name = method(&script.name);
        own.out
            .line(&format!("        (\"{}\", {name}),", script.name));
    }
    own.out.line("    };");
    for script in scripts {
        speak(&mut own, script);
    }
    own.out.line("}");
    own.out.end()
}

impl CSharp<'_> {
    fn line(&mut self, line: &str) {
        let before = "    ".repeat(self.depth);
        self.out.line(&format!("{before}{line}"));
    }

    fn expr(&self, expr: &Expr<'_>) -> String {
        match &expr.what {
            What::Var(name) => word(name),
            What::Bool(one) => one.to_string(),
            What::Int(one) => match &expr.is {
                Is::Uint(8) => format!("(byte){one}"),
                Is::Uint(16) => format!("(ushort){one}"),
                Is::Uint(32) => format!("{one}u"),
                Is::Uint(_) | Is::Size => format!("{one}UL"),
                Is::Int(8) => format!("(sbyte)({one})"),
                Is::Int(16) => format!("(short)({one})"),
                Is::Int(64) => format!("{one}L"),
                _ => one.to_string(),
            },
            What::Real(one) => real(*one, odd),
            What::Char(one) => format!("new System.Text.Rune({})", u32::from(*one)),
            What::Text(text) => quoted(text, utf16),
            What::Bytes(bytes) => {
                let all: Vec<String> = bytes.iter().map(u8::to_string).collect();
                format!("new byte[] {{ {} }}", all.join(", "))
            }
            What::File(path) => format!("Shown.File(\"{path}\")"),
            What::None => format!("({})null", of(&expr.is, self.plan)),
            What::Some(one) => self.expr(one),
            What::List(all) => {
                let kind = match &expr.is {
                    Is::List(inner) => of(inner, self.plan),
                    _ => String::new(),
                };
                let all: Vec<String> = all.iter().map(|one| self.expr(one)).collect();
                format!("new {kind}[] {{ {} }}", all.join(", "))
            }
            What::Tuple(all) => {
                let all: Vec<String> = all.iter().map(|one| self.expr(one)).collect();
                format!("({})", all.join(", "))
            }
            What::Struct(ty, set, Rest::None) => {
                let all: Vec<String> = set.iter().map(|(_, one)| self.expr(one)).collect();
                format!("new {}({})", type_of(ty), all.join(", "))
            }
            What::Struct(ty, set, rest) => {
                let from = match rest.of() {
                    Some(one) => self.expr(one),
                    None => format!("{}.{}", type_of(ty), default_name(ty)),
                };
                if set.is_empty() {
                    return from;
                }
                let all = set.iter().map(|(field, one)| {
                    format!(
                        "{} = {}",
                        member(&field.name, &[type_of(ty)]),
                        self.expr(one)
                    )
                });
                let all: Vec<String> = all.collect();
                format!("({from} with {{ {} }})", all.join(", "))
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let all: Vec<String> = set.iter().map(|(_, one)| self.expr(one)).collect();
                    let arm = arm_name(&arms[*at].name, &type_of(ty));
                    format!("new {}.{arm}({})", type_of(ty), all.join(", "))
                }
                Shape::Plain(arms) => format!("{}.{}", type_of(ty), arms[*at].name),
                _ => String::new(),
            },
            What::Constant(constant) => format!(
                "{}.{}",
                holder(&constant.module(), self.plan),
                pascal(&constant.last().to_lowercase())
            ),
            What::Given(name, args) => {
                let args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                format!("Shown.Given{}({})", pascal(name), args.join(", "))
            }
            What::Call(call, on, args) => {
                let args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                let owner = call.owner.as_ref().map(|owner| self.plan.of(owner));
                let within = owner.map(type_of).unwrap_or_default();
                let before = match (on, owner) {
                    (Some(on), _) => self.expr(on),
                    (None, Some(ty)) if matches!(ty.shape, Shape::Plain(_)) => {
                        format!("{}Calls", type_of(ty))
                    }
                    (None, Some(ty)) => type_of(ty),
                    (None, None) => holder(&call.module, self.plan),
                };
                debug_assert!(on.is_some() || call.receiver == Receiver::None);
                format!(
                    "{before}.{}({})",
                    member(&call.on(Side::DotNet), &[within]),
                    args.join(", ")
                )
            }
            What::Field(one, field) => {
                let within = match &one.is {
                    Is::Type(path) => type_of(self.plan.of(path)),
                    _ => String::new(),
                };
                format!("{}.{}", self.expr(one), member(&field.name, &[within]))
            }
            What::Part(one, at) => match &one.is {
                Is::Tuple(_) => format!("{}.Item{}", self.expr(one), at + 1),
                _ => format!("{}[{at}]", self.expr(one)),
            },
            What::Held(one) => match &one.is {
                Is::Option(inner) if scalar(inner, self.plan) => {
                    format!("{}!.Value", self.expr(one))
                }
                _ => format!("{}!", self.expr(one)),
            },
            What::Function(args, answer) => {
                let each = args.iter().enumerate();
                let names: Vec<String> = (0..args.len()).map(|at| format!("p{at}")).collect();
                let mut lines: Vec<String> = each
                    .map(|(at, is)| format!("shown.Line({});", self.text(is, &names[at])))
                    .collect();
                lines.extend(
                    answer
                        .iter()
                        .map(|one| format!("return {};", self.expr(one))),
                );
                format!("({}) => {{ {} }}", names.join(", "), lines.join(" "))
            }
        }
    }

    /// The text of the value `one`.
    fn text(&self, is: &Is, one: &str) -> String {
        match is {
            Is::Nothing => "\"none\"".to_string(),
            Is::Bool => format!("Shown.Bool({one})"),
            Is::Int(_) => format!("Shown.Int({one})"),
            Is::Uint(_) | Is::Size => format!("Shown.Uint({one})"),
            Is::Real => format!("Shown.Real({one})"),
            Is::Char => format!("Shown.Uint((ulong){one}.Value)"),
            Is::Text => format!("Shown.Text({one})"),
            Is::Bytes => format!("Shown.Bytes({one})"),
            Is::Option(inner) if scalar(inner, self.plan) => {
                format!("Shown.OptionValue({one}, {})", self.texts(inner))
            }
            Is::Option(inner) => format!("Shown.Option({one}, {})", self.texts(inner)),
            Is::List(inner) => format!("Shown.List({one}, {})", self.texts(inner)),
            Is::Tuple(all) => {
                let all: Vec<String> = all
                    .iter()
                    .enumerate()
                    .map(|(at, part)| self.text(part, &format!("{one}.Item{}", at + 1)))
                    .collect();
                format!("Shown.Parts({})", all.join(", "))
            }
            Is::Result(right, wrong) => format!(
                "Shown.Result({one}, {}, {})",
                self.texts(right),
                self.texts(wrong)
            ),
            Is::Type(path) => {
                let ty = self.plan.of(path);
                match ty.shape {
                    Shape::Plain(_) => format!("Shown.Arm({}, (int){one})", ty.number),
                    Shape::Object => format!("Shown.Object({})", ty.number),
                    _ => format!("Value.Show({one})"),
                }
            }
            Is::Function(..) => String::new(),
        }
    }

    fn texts(&self, is: &Is) -> String {
        format!("v => {}", self.text(is, "v"))
    }
}

/// The static class of a module's functions.
fn holder(module: &[String], plan: &Plan) -> String {
    if module.is_empty() {
        return "Facade".to_string();
    }
    emit::holder(module, plan)
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "double.NaN".to_string()
    } else if one > 0.0 {
        "double.PositiveInfinity".to_string()
    } else {
        "double.NegativeInfinity".to_string()
    }
}

fn word(name: &str) -> String {
    format!("@{name}")
}

/// What a script's method is called, which no type is: C# has the two in one
/// place.
fn method(script: &str) -> String {
    format!("Run{}", pascal(&function(script)))
}

impl Speaks for CSharp<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.depth = 1;
        self.out.line("");
        let name = method(&script.name);
        self.line(&format!("private static void {name}(Shown shown)"));
        self.line("{");
        self.depth = 2;
    }

    fn end(&mut self) {
        self.close();
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let is_object = matches!(&expr.is, Is::Type(path) if self.plan.of(path).is_object());
        let own = self.expr(expr);
        let using = if is_object { "using " } else { "" };
        self.line(&format!("{using}var {} = {own};", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        if expr.is == Is::Nothing {
            self.run(expr);
            self.line("shown.Line(\"none\");");
            return;
        }
        if let Some(number) = object(expr, self.plan) {
            self.run(expr);
            self.line(&format!("shown.Line(Shown.Object({number}));"));
            return;
        }
        // What a call answers is asked for once, however often its text names
        // it.
        if matches!((&expr.is, &expr.what), (Is::Tuple(_), What::Call(..))) {
            self.line("{");
            self.line(&format!("    var once = {};", self.expr(expr)));
            let text = self.text(&expr.is, "once");
            self.line(&format!("    shown.Line({text});"));
            self.line("}");
            return;
        }
        let text = self.text(&expr.is, &self.expr(expr));
        self.line(&format!("shown.Line({text});"));
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        let line = if expr.is == Is::Nothing {
            format!("{own};")
        } else {
            format!("_ = {own};")
        };
        self.line(&line);
    }

    fn fails(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let run = if expr.is == Is::Nothing {
            own
        } else {
            format!("_ = {own}")
        };
        let kind = of(error, self.plan);
        let text = self.text(error, &format!("(({kind})e)"));
        self.line(&format!("shown.Fails(() => {{ {run}; }}, e => {text});"));
    }

    fn tries(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let kind = of(error, self.plan);
        let text = self.text(error, &format!("(({kind})e)"));
        let run = if expr.is == Is::Nothing {
            format!("{own}; return \"none\";")
        } else {
            format!("var v = {own}; return {};", self.text(&expr.is, "v"))
        };
        self.line(&format!("shown.Tries(() => {{ {run} }}, e => {text});"));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("foreach (var {} in {own})", word(name)));
        self.line("{");
        self.depth += 1;
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.made += 1;
        self.line(&format!("if ({own} is {{ }} {})", word(name)));
        self.line("{");
        self.depth += 1;
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }
}

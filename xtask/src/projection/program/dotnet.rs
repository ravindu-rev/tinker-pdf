//! .NET's leg, beside `Smoke`'s other scripts.

use super::{function, quoted, real, speak, utf16, Speaks};
use crate::projection::emit::dotnet::{arm_name, member, of, scalar};
use crate::projection::emit::{Out, GENERATED};
use crate::projection::plan::{pascal, Is, Plan, Shape};
use crate::projection::read::Receiver;
use crate::projection::script::{Expr, Script, What};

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
        let name = pascal(&function(&script.name));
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
            What::Struct(ty, set, false) => {
                let all: Vec<String> = set.iter().map(|(_, one)| self.expr(one)).collect();
                format!("new {}({})", ty.name, all.join(", "))
            }
            What::Struct(ty, set, true) => {
                if set.is_empty() {
                    return format!("{}.Default", ty.name);
                }
                let all = set.iter().map(|(field, one)| {
                    format!("{} = {}", member(&field.name, &ty.name), self.expr(one))
                });
                let all: Vec<String> = all.collect();
                format!("({}.Default with {{ {} }})", ty.name, all.join(", "))
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let all: Vec<String> = set.iter().map(|(_, one)| self.expr(one)).collect();
                    let arm = arm_name(&arms[*at].name, &ty.name);
                    format!("new {}.{arm}({})", ty.name, all.join(", "))
                }
                Shape::Plain(arms) => format!("{}.{}", ty.name, arms[*at].name),
                _ => String::new(),
            },
            What::Constant(constant) => format!(
                "{}.{}",
                holder(&constant.module()),
                pascal(&constant.last().to_lowercase())
            ),
            What::Call(call, on, args) => {
                let args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                let owner = call.owner.as_ref().map(|owner| self.plan.of(owner));
                let within = owner.map(|ty| ty.name.clone()).unwrap_or_default();
                let before = match (on, owner) {
                    (Some(on), _) => self.expr(on),
                    (None, Some(ty)) if matches!(ty.shape, Shape::Plain(_)) => {
                        format!("{}Calls", ty.name)
                    }
                    (None, Some(ty)) => ty.name.clone(),
                    (None, None) => holder(&call.module),
                };
                debug_assert!(on.is_some() || call.receiver == Receiver::None);
                format!(
                    "{before}.{}({})",
                    member(&call.name, &within),
                    args.join(", ")
                )
            }
            What::Field(one, field) => {
                let within = match &one.is {
                    Is::Type(path) => self.plan.of(path).name.clone(),
                    _ => String::new(),
                };
                format!("{}.{}", self.expr(one), member(&field.name, &within))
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
        }
    }

    /// The text of the value `one`.
    fn text(&self, is: &Is, one: &str) -> String {
        match is {
            Is::Nothing => "\"none\"".to_string(),
            Is::Bool => format!("Shown.Bool({one})"),
            Is::Int(_) => format!("Shown.Int({one})"),
            Is::Uint(_) | Is::Size | Is::Page => format!("Shown.Uint({one})"),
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
        }
    }

    fn texts(&self, is: &Is) -> String {
        format!("v => {}", self.text(is, "v"))
    }
}

/// The static class of a module's functions.
fn holder(module: &[String]) -> String {
    if module.is_empty() {
        return "Facade".to_string();
    }
    module.iter().map(|segment| pascal(segment)).collect()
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

impl Speaks for CSharp<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.depth = 1;
        self.out.line("");
        let name = pascal(&function(&script.name));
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

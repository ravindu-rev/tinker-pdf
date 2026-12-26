//! Ruby's leg, beside `write_parity.rb`.

use super::{function, object, perhaps_object, quoted, real, speak, Speaks};
use crate::projection::emit::ruby::{constant, field as called, name as type_of};
use crate::projection::emit::values::letters;
use crate::projection::emit::{self, Out, GENERATED};
use crate::projection::plan::{Field, Is, Plan, Shape, Side};
use crate::projection::script::{Expr, Rest, Script, What};

pub const FILE: &str = "bindings/ruby/test/projected.rb";

/// What a field is called here.
fn named(field: &Field) -> String {
    called(&field.name)
}

struct Ruby<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = Ruby {
        plan,
        out: Out::new("# frozen_string_literal: true"),
        depth: 0,
    };
    own.out.line("");
    own.out.line(&format!("# {GENERATED}"));
    own.out.line("");
    own.out
        .line("# The scripts of bindings/parity, by their names.");
    own.out.line("module Projected");
    own.out.line("  SCRIPTS = {");
    for script in scripts {
        own.out.line(&format!(
            "    '{}' => :{},",
            script.name,
            function(&script.name)
        ));
    }
    own.out.line("  }.freeze");
    for script in scripts {
        speak(&mut own, script);
    }
    own.out.line("end");
    own.out.end()
}

impl Ruby<'_> {
    fn line(&mut self, line: &str) {
        let before = "  ".repeat(self.depth);
        self.out.line(&format!("{before}{line}"));
    }

    fn expr(&self, expr: &Expr<'_>) -> String {
        let all = |all: &[Expr<'_>]| -> String {
            all.iter()
                .map(|one| self.expr(one))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match &expr.what {
            What::Var(name) => word(name),
            What::Bool(one) => one.to_string(),
            What::Int(one) => one.to_string(),
            What::Real(one) => real(*one, odd),
            What::Char(one) => quoted(&one.to_string(), escape),
            What::Text(text) => quoted(text, escape),
            What::Bytes(bytes) => {
                let all: String = bytes.iter().map(|byte| format!("\\x{byte:02x}")).collect();
                format!("\"{all}\".b")
            }
            What::File(path) => format!("Shown.file('{path}')"),
            What::None => "nil".to_string(),
            What::Some(one) => self.expr(one),
            What::List(parts) | What::Tuple(parts) => format!("[{}]", all(parts)),
            What::Struct(ty, set, Rest::None) => {
                let set: Vec<String> = set
                    .iter()
                    .map(|(field, one)| format!("{}: {}", named(field), self.expr(one)))
                    .collect();
                format!("TinkerPdf::{}.new({})", type_of(ty), set.join(", "))
            }
            What::Struct(ty, set, rest) => {
                let set: Vec<String> = set
                    .iter()
                    .map(|(field, one)| format!("v.{} = {}", named(field), self.expr(one)))
                    .collect();
                let from = match rest.of() {
                    // One that a name stands for stays as it is.
                    Some(one) => format!("{}.dup", self.expr(one)),
                    None => format!("TinkerPdf::{}.default", type_of(ty)),
                };
                if set.is_empty() {
                    return from;
                }
                format!("{from}.tap {{ |v| {} }}", set.join("; "))
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let set: Vec<String> = set
                        .iter()
                        .map(|(field, one)| format!("{}: {}", named(field), self.expr(one)))
                        .collect();
                    let set = if set.is_empty() {
                        String::new()
                    } else {
                        format!("({})", set.join(", "))
                    };
                    format!("TinkerPdf::{}::{}.new{set}", type_of(ty), arms[*at].name)
                }
                Shape::Plain(arms) => {
                    format!("TinkerPdf::{}::{}", type_of(ty), constant(&arms[*at].name))
                }
                _ => String::new(),
            },
            What::Constant(constant) => {
                format!(
                    "{}::{}",
                    holder(&constant.module(), self.plan),
                    constant.last().to_uppercase()
                )
            }
            What::Given(name, args) => {
                let args = match all(args) {
                    none if none.is_empty() => none,
                    some => format!("({some})"),
                };
                format!("Shown.given_{name}{args}")
            }
            What::Call(call, on, args) => {
                let owner = call.owner.as_ref().map(|owner| self.plan.of(owner));
                let is_enum = owner.is_some_and(|ty| matches!(ty.shape, Shape::Plain(_)));
                let mut args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                let before = match (on, owner) {
                    (Some(on), Some(ty)) if is_enum => {
                        args.insert(0, self.expr(on));
                        format!("TinkerPdf::{}", type_of(ty))
                    }
                    (Some(on), _) => self.expr(on),
                    (None, Some(ty)) => format!("TinkerPdf::{}", type_of(ty)),
                    (None, None) => holder(&call.module, self.plan),
                };
                let args = if args.is_empty() {
                    String::new()
                } else {
                    format!("({})", args.join(", "))
                };
                format!("{before}.{}{args}", call.on(Side::Ruby))
            }
            What::Field(one, field) => format!("{}.{}", self.expr(one), named(field)),
            What::Part(one, at) => format!("{}[{at}]", self.expr(one)),
            What::Held(one) => self.expr(one),
            What::Function(args, answer) => {
                let names: Vec<String> = (0..args.len()).map(|at| format!("p{at}")).collect();
                let each = names.iter().zip(args).map(|(name, is)| {
                    let letters = letters(is, self.plan);
                    format!("shown.line(TinkerPdf::Values.show({name}, '{letters}'))")
                });
                let mut lines: Vec<String> = each.collect();
                lines.extend(answer.iter().map(|one| self.expr(one)));
                format!("->({}) {{ {} }}", names.join(", "), lines.join("; "))
            }
        }
    }
}

/// The module of a module's functions.
fn holder(module: &[String], plan: &Plan) -> String {
    if module.is_empty() {
        "TinkerPdf".to_string()
    } else {
        format!("TinkerPdf::{}", emit::holder(module, plan))
    }
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "Float::NAN".to_string()
    } else if one > 0.0 {
        "Float::INFINITY".to_string()
    } else {
        "-Float::INFINITY".to_string()
    }
}

/// `#` begins what is put into a text of Ruby's, so it is escaped too.
fn escape(letter: char) -> String {
    format!("\\u{{{:x}}}", u32::from(letter))
}

/// A variable's name, none of which is a word of Ruby's.
fn word(name: &str) -> String {
    format!("the_{name}")
}

impl Speaks for Ruby<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.depth = 1;
        self.line(&format!("def self.{}(shown)", function(&script.name)));
        self.depth = 2;
    }

    fn end(&mut self) {
        self.close();
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("{} = {own}", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        if let Some(number) = object(expr, self.plan) {
            if !matches!(expr.what, What::Var(_)) {
                self.line(&own);
            }
            self.line(&format!("shown.line('object {number}')"));
            return;
        }
        if let Some(number) = perhaps_object(expr, self.plan) {
            self.line(&format!(
                "shown.line({own}.nil? ? 'none' : 'object {number}')"
            ));
            return;
        }
        let letters = letters(&expr.is, self.plan);
        self.line(&format!(
            "shown.line(TinkerPdf::Values.show({own}, '{letters}'))"
        ));
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&own);
    }

    fn fails(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let letters = letters(error, self.plan);
        self.line(&format!("shown.fails('{letters}') {{ {own} }}"));
    }

    fn tries(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let answer = match object(expr, self.plan) {
            Some(number) => number.to_string(),
            None => format!("'{}'", letters(&expr.is, self.plan)),
        };
        let error = letters(error, self.plan);
        self.line(&format!("shown.tries({answer}, '{error}') {{ {own} }}"));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("{own}.each do |{}|", word(name)));
        self.depth += 1;
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("unless ({} = {own}).nil?", word(name)));
        self.depth += 1;
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("end");
    }
}

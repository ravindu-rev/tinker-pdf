//! Python's leg, beside `write_parity.py`.

use super::{function, object, perhaps_object, quoted, real, speak, Speaks};
use crate::projection::emit::python::{called, word as argument};
use crate::projection::emit::values::letters;
use crate::projection::emit::{beside_kind, Out, GENERATED};
use crate::projection::plan::{snake, Is, Plan, Shape, Side};
use crate::projection::script::{Expr, Script, What};

pub const FILE: &str = "bindings/python/tests/projected.py";

struct Python<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
    made: usize,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = Python {
        plan,
        out: Out::new(&format!("# {GENERATED}")),
        depth: 0,
        made: 0,
    };
    own.out
        .line("\"\"\"The scripts of bindings/parity, by their names.\"\"\"");
    own.out.line("");
    own.out.line("import tinker_pdf");
    for script in scripts {
        speak(&mut own, script);
    }
    own.out.line("");
    own.out.line("");
    own.out.line("SCRIPTS = {");
    for script in scripts {
        own.out.line(&format!(
            "    \"{}\": {},",
            script.name,
            function(&script.name)
        ));
    }
    own.out.line("}");
    own.out.end()
}

impl Python<'_> {
    fn line(&mut self, line: &str) {
        let before = "    ".repeat(self.depth);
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
            What::Bool(true) => "True".to_string(),
            What::Bool(false) => "False".to_string(),
            What::Int(one) => one.to_string(),
            What::Real(one) => real(*one, odd),
            What::Char(one) => quoted(&one.to_string(), escape),
            What::Text(text) => quoted(text, escape),
            What::Bytes(bytes) => {
                let all: String = bytes.iter().map(|byte| format!("\\x{byte:02x}")).collect();
                format!("b\"{all}\"")
            }
            What::File(path) => format!("shown.file(\"{path}\")"),
            What::None => "None".to_string(),
            What::Some(one) => self.expr(one),
            What::List(parts) => format!("[{}]", all(parts)),
            What::Tuple(parts) if parts.len() == 1 => format!("({},)", all(parts)),
            What::Tuple(parts) => format!("({})", all(parts)),
            What::Struct(ty, set, rest) => {
                let set: Vec<String> = set
                    .iter()
                    .map(|(field, one)| keyword(&field.name, &self.expr(one)))
                    .collect();
                match rest.of() {
                    Some(one) => format!("{}._replace({})", self.expr(one), set.join(", ")),
                    None => format!("tinker_pdf.{}({})", ty.on(Side::Python), set.join(", ")),
                }
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let mut all = vec![format!("\"{}\"", snake(&arms[*at].name))];
                    let set = set.iter();
                    all.extend(
                        set.map(|(field, one)| keyword(beside_kind(&field.name), &self.expr(one))),
                    );
                    format!("tinker_pdf.{}({})", ty.on(Side::Python), all.join(", "))
                }
                Shape::Plain(arms) => format!("\"{}\"", snake(&arms[*at].name)),
                _ => String::new(),
            },
            What::Constant(constant) => {
                format!("{}.{}", holder(&constant.module()), constant.last())
            }
            What::Given(name, args) => format!("shown.given_{name}({})", all(args)),
            What::Call(call, on, args) => {
                let owner = call.owner.as_ref().map(|owner| self.plan.of(owner));
                let is_enum = owner.is_some_and(|ty| matches!(ty.shape, Shape::Plain(_)));
                let mut args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                let before = match (on, owner) {
                    (Some(on), Some(ty)) if is_enum => {
                        args.insert(0, self.expr(on));
                        format!("tinker_pdf.{}", ty.on(Side::Python))
                    }
                    (Some(on), _) => self.expr(on),
                    (None, Some(ty)) => format!("tinker_pdf.{}", ty.on(Side::Python)),
                    (None, None) => holder(&call.module),
                };
                format!("{before}.{}({})", called(call), args.join(", "))
            }
            What::Field(one, field) => match field.name.as_str() {
                name if argument(name) == name => format!("{}.{name}", self.expr(one)),
                name => format!("getattr({}, \"{name}\")", self.expr(one)),
            },
            What::Part(one, at) => format!("{}[{at}]", self.expr(one)),
            What::Held(one) => self.expr(one),
            What::Function(args, answer) => {
                let names: Vec<String> = (0..args.len()).map(|at| format!("p{at}")).collect();
                let each = names.iter().zip(args).map(|(name, is)| {
                    let letters = letters(is, self.plan);
                    format!("shown.line(tinker_pdf.show_value({name}, \"{letters}\"))")
                });
                let mut parts: Vec<String> = each.collect();
                let answer = answer.as_ref();
                parts.push(answer.map_or("None".to_string(), |one| self.expr(one)));
                format!("lambda {}: ({})[-1]", names.join(", "), parts.join(", "))
            }
        }
    }
}

/// `name=one`, in a way a word of Python's may be a name too.
fn keyword(name: &str, one: &str) -> String {
    if argument(name) == name {
        format!("{name}={one}")
    } else {
        format!("**{{\"{name}\": {one}}}")
    }
}

fn holder(module: &[String]) -> String {
    let mut all = vec!["tinker_pdf".to_string()];
    all.extend(module.iter().cloned());
    all.join(".")
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "float(\"nan\")".to_string()
    } else if one > 0.0 {
        "float(\"inf\")".to_string()
    } else {
        "float(\"-inf\")".to_string()
    }
}

fn escape(letter: char) -> String {
    let code = u32::from(letter);
    if code > 0xFFFF {
        format!("\\U{code:08x}")
    } else {
        format!("\\u{code:04x}")
    }
}

/// A variable's name, none of which is a word of Python's.
fn word(name: &str) -> String {
    format!("the_{name}")
}

impl Speaks for Python<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.out.line("");
        self.out
            .line(&format!("def {}(shown):", function(&script.name)));
        self.depth = 1;
    }

    fn end(&mut self) {
        self.depth = 0;
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("{} = {own}", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        if let Some(number) = object(expr, self.plan) {
            self.line(&own);
            self.line(&format!("shown.line(\"object {number}\")"));
            return;
        }
        if let Some(number) = perhaps_object(expr, self.plan) {
            self.line(&format!(
                "shown.line(\"none\" if {own} is None else \"object {number}\")"
            ));
            return;
        }
        let letters = letters(&expr.is, self.plan);
        self.line(&format!(
            "shown.line(tinker_pdf.show_value({own}, \"{letters}\"))"
        ));
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&own);
    }

    fn fails(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let letters = letters(error, self.plan);
        self.line(&format!("shown.fails(lambda: {own}, \"{letters}\")"));
    }

    fn tries(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let answer = match object(expr, self.plan) {
            Some(number) => number.to_string(),
            None => format!("\"{}\"", letters(&expr.is, self.plan)),
        };
        let error = letters(error, self.plan);
        self.line(&format!(
            "shown.tries(lambda: {own}, {answer}, \"{error}\")"
        ));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("for {} in {own}:", word(name)));
        self.depth += 1;
        // So that a block without a statement is one.
        self.line("pass");
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.made += 1;
        self.line(&format!("{} = {own}", word(name)));
        self.line(&format!("if {} is not None:", word(name)));
        self.depth += 1;
        self.line("pass");
    }

    fn close(&mut self) {
        self.depth -= 1;
    }
}

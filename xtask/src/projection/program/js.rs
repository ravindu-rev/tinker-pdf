//! JavaScript's leg, beside `write_parity.mjs`.

use super::{function, object, perhaps_object, quoted, real, speak, utf16, Speaks};
use crate::projection::emit::js::{class, constant_name, names};
use crate::projection::emit::values::letters;
use crate::projection::emit::{beside_kind, Out, GENERATED};
use crate::projection::plan::{camel, pascal, snake, Is, Plan, Shape, Type};
use crate::projection::script::{Expr, Script, What};

pub const FILE: &str = "bindings/js/tests/projected.mjs";

struct JavaScript<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = JavaScript {
        plan,
        out: Out::new(&format!("// {GENERATED}")),
        depth: 0,
    };
    own.out.line("");
    own.out
        .line("// The scripts of bindings/parity, by their names, over the module `pdf` that");
    own.out.line("// has the whole surface.");
    own.out.line("export const SCRIPTS = {");
    for script in scripts {
        own.out.line(&format!(
            "  \"{}\": {},",
            script.name,
            function(&script.name)
        ));
    }
    own.out.line("};");
    for script in scripts {
        speak(&mut own, script);
    }
    own.out.end()
}

impl JavaScript<'_> {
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
            What::Int(one) => match &expr.is {
                Is::Int(64) | Is::Uint(64) => format!("{one}n"),
                _ => one.to_string(),
            },
            What::Real(one) => real(*one, odd),
            What::Char(one) => quoted(&one.to_string(), utf16),
            What::Text(text) => quoted(text, utf16),
            What::Bytes(bytes) => {
                let all: Vec<String> = bytes.iter().map(u8::to_string).collect();
                format!("new Uint8Array([{}])", all.join(", "))
            }
            What::File(path) => format!("shown.file(\"{path}\")"),
            What::None => "undefined".to_string(),
            What::Some(one) => self.expr(one),
            What::List(parts) | What::Tuple(parts) => format!("[{}]", all(parts)),
            What::Struct(_, set, rest) => {
                let from = rest.of().map(|one| format!("...{}", self.expr(one)));
                let set = set
                    .iter()
                    .map(|(field, one)| format!("{}: {}", camel(&field.name), self.expr(one)));
                let set: Vec<String> = from.into_iter().chain(set).collect();
                if set.is_empty() {
                    return "{}".to_string();
                }
                format!("{{ {} }}", set.join(", "))
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let mut all = vec![format!("kind: \"{}\"", snake(&arms[*at].name))];
                    let set = set.iter();
                    all.extend(set.map(|(field, one)| {
                        let name = camel(beside_kind(&field.name));
                        format!("{name}: {}", self.expr(one))
                    }));
                    format!("{{ {} }}", all.join(", "))
                }
                Shape::Plain(arms) => format!("\"{}\"", snake(&arms[*at].name)),
                _ => String::new(),
            },
            What::Constant(constant) => format!("pdf.{}()", constant_name(constant)),
            What::Given(name, args) => {
                format!("shown.given{}({})", pascal(name), all(args))
            }
            What::Call(call, on, args) => {
                let (_, name) = names(call, self.plan);
                let owner = call.owner.as_ref().map(|owner| self.plan.of(owner));
                // The calls of a live object are its class's.
                if let Some(ty) = owner.filter(|ty: &&Type| ty.is_object()) {
                    let before = match on {
                        Some(on) => self.expr(on),
                        None => format!("pdf.{}", class(ty)),
                    };
                    return format!("{before}.{name}({})", all(args));
                }
                let mut given: Vec<String> = on.iter().map(|on| self.expr(on)).collect();
                given.extend(args.iter().map(|one| self.expr(one)));
                format!("pdf.{name}({})", given.join(", "))
            }
            What::Field(one, field) => format!("{}.{}", self.expr(one), camel(&field.name)),
            What::Part(one, at) => format!("{}[{at}]", self.expr(one)),
            What::Held(one) => self.expr(one),
            What::Function(args, answer) => {
                let names: Vec<String> = (0..args.len()).map(|at| format!("p{at}")).collect();
                let each = names.iter().zip(args).map(|(name, is)| {
                    let letters = letters(is, self.plan);
                    format!("shown.line(pdf.showValue({name}, \"{letters}\"));")
                });
                let mut lines: Vec<String> = each.collect();
                lines.extend(
                    answer
                        .iter()
                        .map(|one| format!("return {};", self.expr(one))),
                );
                format!("({}) => {{ {} }}", names.join(", "), lines.join(" "))
            }
        }
    }
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "NaN".to_string()
    } else if one > 0.0 {
        "Infinity".to_string()
    } else {
        "-Infinity".to_string()
    }
}

/// A variable's name, none of which is a word of JavaScript's.
fn word(name: &str) -> String {
    format!("{}_", camel(name))
}

impl Speaks for JavaScript<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.out.line(&format!(
            "function {}(pdf, shown) {{",
            function(&script.name)
        ));
        self.depth = 1;
    }

    fn end(&mut self) {
        self.close();
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("const {} = {own};", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        if let Some(number) = object(expr, self.plan) {
            self.line(&format!("{own};"));
            self.line(&format!("shown.line(\"object {number}\");"));
            return;
        }
        if let Some(number) = perhaps_object(expr, self.plan) {
            self.line(&format!(
                "shown.line({own} === undefined ? \"none\" : \"object {number}\");"
            ));
            return;
        }
        let letters = letters(&expr.is, self.plan);
        self.line(&format!("shown.line(pdf.showValue({own}, \"{letters}\"));"));
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("{own};"));
    }

    fn fails(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let letters = letters(error, self.plan);
        self.line(&format!("shown.fails(() => {own}, \"{letters}\");"));
    }

    fn tries(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let answer = letters(&expr.is, self.plan);
        let error = letters(error, self.plan);
        self.line(&format!(
            "shown.tries(() => {own}, \"{answer}\", \"{error}\");"
        ));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("for (const {} of {own}) {{", word(name)));
        self.depth += 1;
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        // An array of what is there, so that the name ends with the block.
        self.line(&format!(
            "for (const {} of shown.there({own})) {{",
            word(name)
        ));
        self.depth += 1;
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }
}

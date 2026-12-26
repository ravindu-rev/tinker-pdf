//! Go's leg, beside `cmd/parity`'s other scripts, which has the package's
//! names as its own.

use super::{function, object, quoted, real, speak, Speaks};
use crate::projection::emit::go::{
    function as go_function, laid_out, nilable, of, type_name as type_of, uniform,
};
use crate::projection::emit::{Out, GENERATED};
use crate::projection::plan::{camel, pascal, Is, Plan, Shape, Side};
use crate::projection::script::{Expr, Rest, Script, What};

pub const FILE: &str = "bindings/go/cmd/parity/projected.go";

struct Go<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = Go {
        plan,
        out: Out::new(&format!("// {GENERATED}")),
        depth: 0,
    };
    for line in [
        "",
        "package main",
        "",
        "import . \"github.com/ravindu-rev/tinker-pdf/bindings/go\"",
        "",
        "// projected is every script by its name.",
        "var projected = []struct {",
        "\tname string",
        "\trun  func(*shown)",
        "}{",
    ] {
        own.out.line(line);
    }
    for script in scripts {
        let name = camel(&function(&script.name));
        own.out.line(&format!("\t{{\"{}\", {name}}},", script.name));
    }
    own.out.line("}");
    for script in scripts {
        speak(&mut own, script);
    }
    laid_out(&own.out.end())
}

impl Go<'_> {
    fn line(&mut self, line: &str) {
        let before = "\t".repeat(self.depth);
        self.out.line(&format!("{before}{line}"));
    }

    fn expr(&self, expr: &Expr<'_>) -> String {
        let kind = || of(&expr.is, self.plan);
        match &expr.what {
            What::Var(name) => word(name),
            What::Bool(one) => one.to_string(),
            What::Int(one) => format!("{}({one})", kind()),
            What::Real(one) if *one == 0.0 && one.is_sign_negative() => "negativeZero".to_string(),
            What::Real(one) => format!("float64({})", real(*one, odd)),
            What::Char(one) => format!("rune({})", u32::from(*one)),
            What::Text(text) => quoted(text, escape),
            What::Bytes(bytes) => {
                let all: String = bytes.iter().map(|byte| format!("\\x{byte:02x}")).collect();
                format!("[]byte(\"{all}\")")
            }
            What::File(path) => format!("file(\"{path}\")"),
            What::None => "nil".to_string(),
            What::Some(one) if nilable(&one.is, self.plan) => self.expr(one),
            What::Some(one) => format!("ptr({})", self.expr(one)),
            What::List(all) => {
                let all: Vec<String> = all.iter().map(|one| self.expr(one)).collect();
                format!("{}{{{}}}", kind(), all.join(", "))
            }
            What::Tuple(all) => {
                let is_array = matches!(&expr.is, Is::Tuple(all) if uniform(all).is_some());
                let each = all.iter().enumerate().map(|(at, one)| {
                    let place = if is_array {
                        String::new()
                    } else {
                        format!("V{at}: ")
                    };
                    format!("{place}{}", self.expr(one))
                });
                let all: Vec<String> = each.collect();
                format!("{}{{{}}}", kind(), all.join(", "))
            }
            What::Struct(ty, set, rest) => {
                if !matches!(rest, Rest::None) {
                    let set: Vec<String> = set
                        .iter()
                        .map(|(field, one)| {
                            format!("v.{} = {}", pascal(&field.name), self.expr(one))
                        })
                        .collect();
                    let own = &type_of(ty);
                    let from = match rest.of() {
                        Some(one) => self.expr(one),
                        None => format!("got(Default{own}())"),
                    };
                    if set.is_empty() {
                        return from;
                    }
                    let set = set.join("; ");
                    return format!("with({from}, func(v *{own}) {{ {set} }})");
                }
                let set: Vec<String> = set
                    .iter()
                    .map(|(field, one)| format!("{}: {}", pascal(&field.name), self.expr(one)))
                    .collect();
                format!("{}{{{}}}", type_of(ty), set.join(", "))
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let set: Vec<String> = set
                        .iter()
                        .map(|(field, one)| format!("{}: {}", pascal(&field.name), self.expr(one)))
                        .collect();
                    format!("{}{}{{{}}}", type_of(ty), arms[*at].name, set.join(", "))
                }
                // By its number, whatever its constant is called by hand.
                Shape::Plain(arms) if ty.is_carried(Side::Go) => {
                    format!("{}({})", type_of(ty), arms[*at].number)
                }
                Shape::Plain(arms) => format!("{}{}", type_of(ty), arms[*at].name),
                _ => String::new(),
            },
            What::Constant(constant) => {
                let module = constant.module();
                let name: String = module.iter().map(|segment| pascal(segment)).collect();
                let own = format!("{name}{}()", pascal(&constant.last().to_lowercase()));
                // One that is neither a number nor text is read as a value,
                // which may be refused.
                match constant.is {
                    Is::Bool | Is::Int(_) | Is::Uint(_) | Is::Size => own,
                    Is::Real | Is::Char | Is::Text | Is::Bytes => own,
                    _ => format!("got({own})"),
                }
            }
            What::Given(name, args) => {
                let args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                format!("given{}({})", pascal(name), args.join(", "))
            }
            What::Call(call, ..) => {
                let made = self.call(expr);
                if call.answer == Is::Nothing {
                    format!("done({made})")
                } else {
                    format!("got({made})")
                }
            }
            What::Field(one, field) => format!("{}.{}", self.expr(one), pascal(&field.name)),
            What::Part(one, at) => match &one.is {
                Is::Tuple(all) if uniform(all).is_none() => format!("{}.V{at}", self.expr(one)),
                _ => format!("{}[{at}]", self.expr(one)),
            },
            What::Held(one) if nilable(&expr.is, self.plan) => self.expr(one),
            What::Held(one) => format!("(*{})", self.expr(one)),
            What::Function(args, answer) => {
                let each = args.iter().enumerate();
                let taken: Vec<String> = each
                    .clone()
                    .map(|(at, is)| format!("p{at} {}", of(is, self.plan)))
                    .collect();
                let mut lines: Vec<String> = each
                    .map(|(at, is)| format!("out.line({})", self.text(is, &format!("p{at}"))))
                    .collect();
                let mut kind = String::new();
                if let Some(answer) = answer {
                    kind = format!(" {}", of(&answer.is, self.plan));
                    lines.push(format!("return {}", self.expr(answer)));
                }
                format!(
                    "func({}){kind} {{ {} }}",
                    taken.join(", "),
                    lines.join("; ")
                )
            }
        }
    }

    /// The call an expression is, with the error it answers beside.
    fn call(&self, expr: &Expr<'_>) -> String {
        match &expr.what {
            What::Call(call, on, args) => {
                let mut args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                let (name, is_method) = go_function(call, self.plan);
                let before = match on {
                    Some(on) if is_method => format!("{}.", self.expr(on)),
                    Some(on) => {
                        args.insert(0, self.expr(on));
                        String::new()
                    }
                    None => String::new(),
                };
                format!("{before}{name}({})", args.join(", "))
            }
            _ => String::new(),
        }
    }

    /// The text of the value `one`.
    fn text(&self, is: &Is, one: &str) -> String {
        match is {
            Is::Nothing => "\"none\"".to_string(),
            Is::Bool => format!("showBool({one})"),
            Is::Int(_) => format!("showInt({one})"),
            Is::Uint(_) | Is::Size => format!("showUint({one})"),
            Is::Char => format!("showUint(uint32({one}))"),
            Is::Real => format!("showReal({one})"),
            Is::Text => format!("showText({one})"),
            Is::Bytes => format!("showBytes({one})"),
            Is::Option(inner) if nilable(inner, self.plan) => {
                format!("showNilable({one}, {one} == nil, {})", self.texts(inner))
            }
            Is::Option(inner) => format!("showOption({one}, {})", self.texts(inner)),
            Is::List(inner) => format!("showList({one}, {})", self.texts(inner)),
            Is::Tuple(all) => {
                let is_array = uniform(all).is_some();
                let all: Vec<String> = all
                    .iter()
                    .enumerate()
                    .map(|(at, part)| {
                        let one = if is_array {
                            format!("{one}[{at}]")
                        } else {
                            format!("{one}.V{at}")
                        };
                        self.text(part, &one)
                    })
                    .collect();
                format!("showParts({})", all.join(", "))
            }
            Is::Result(right, wrong) => format!(
                "showResult({one}, {}, {})",
                self.texts(right),
                self.texts(wrong)
            ),
            Is::Type(path) => {
                let ty = self.plan.of(path);
                match ty.shape {
                    Shape::Plain(_) => format!("showArm({}, int({one}))", ty.number),
                    Shape::Object => format!("showObject({})", ty.number),
                    _ => format!("got(ShowValue({one}))"),
                }
            }
            Is::Function(..) => String::new(),
        }
    }

    fn texts(&self, is: &Is) -> String {
        format!(
            "func(v {}) string {{ return {} }}",
            of(is, self.plan),
            self.text(is, "v")
        )
    }
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "nan".to_string()
    } else if one > 0.0 {
        "inf".to_string()
    } else {
        "-inf".to_string()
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

/// A variable's name, none of which is a word of Go's or the harness's.
fn word(name: &str) -> String {
    format!("{}_", camel(name))
}

impl Speaks for Go<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.out.line(&format!(
            "func {}(out *shown) {{",
            camel(&function(&script.name))
        ));
        self.depth = 1;
    }

    fn end(&mut self) {
        self.close();
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("{} := {own}", word(name)));
        self.line(&format!("_ = {}", word(name)));
        if matches!(&expr.is, Is::Type(path) if self.plan.of(path).is_object()) {
            self.line(&format!("defer {}.Close()", word(name)));
        }
    }

    fn show(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        if expr.is == Is::Nothing {
            self.line(&own);
            self.line("out.line(\"none\")");
            return;
        }
        if let Some(number) = object(expr, self.plan) {
            self.line(&format!("_ = {own}"));
            self.line(&format!("out.line(showObject({number}))"));
            return;
        }
        // Named once, however often its text asks for it.
        self.line("{");
        self.depth += 1;
        self.line(&format!("v := {own}"));
        let text = self.text(&expr.is, "v");
        self.line(&format!("out.line({text})"));
        self.close();
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        let line = if expr.is == Is::Nothing {
            own
        } else {
            format!("_ = {own}")
        };
        self.line(&line);
    }

    fn fails(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.call(expr);
        let run = if expr.is == Is::Nothing {
            format!("return {own}")
        } else {
            format!("_, err := {own}; return err")
        };
        let text = self.text(error, &format!("v.({})", of(error, self.plan)));
        self.line(&format!(
            "out.fails(func() error {{ {run} }}, func(v any) string {{ return {text} }})"
        ));
    }

    fn tries(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.call(expr);
        let run = if expr.is == Is::Nothing {
            format!("return \"none\", {own}")
        } else {
            let text = self.text(&expr.is, "v");
            // What is no more than an object is shown by its type alone.
            format!(
                "v, err := {own}; _ = v; if err != nil {{ return \"\", err }}; return {text}, nil"
            )
        };
        let text = self.text(error, &format!("v.({})", of(error, self.plan)));
        self.line(&format!(
            "out.tries(func() (string, error) {{ {run} }}, func(v any) string {{ return {text} }})"
        ));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("for _, {} := range {own} {{", word(name)));
        self.depth += 1;
        self.line(&format!("_ = {}", word(name)));
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("if v := {own}; v != nil {{"));
        self.depth += 1;
        let is_nilable = matches!(&expr.is, Is::Option(inner) if nilable(inner, self.plan));
        let star = if is_nilable { "" } else { "*" };
        self.line(&format!("{} := {star}v", word(name)));
        self.line(&format!("_ = {}", word(name)));
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }
}

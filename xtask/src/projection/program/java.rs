//! Java's leg, beside `WriteParity`.

use super::{function, object, quoted, real, speak, utf16, Speaks};
use crate::projection::emit::java::{arm_name, constant, name as type_of, of, word as member};
use crate::projection::emit::{self, Out, GENERATED};
use crate::projection::plan::{camel, pascal, Is, Plan, Shape, Side};
use crate::projection::read::Receiver;
use crate::projection::script::{Expr, Rest, Script, What};

pub const FILE: &str = "bindings/java/test/Projected.java";

struct Java<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = Java {
        plan,
        out: Out::new(&format!("// {GENERATED}")),
        depth: 0,
    };
    for line in [
        "",
        "import io.github.ravindu_rev.tinkerpdf.*;",
        "",
        "/** The scripts of {@code bindings/parity}, by their names. */",
        "final class Projected {",
        "    private Projected() {}",
        "",
        "    static void run(java.util.function.BiConsumer<String, java.util.function.Consumer<Shown>> each) {",
    ] {
        own.out.line(line);
    }
    for script in scripts {
        let name = camel(&function(&script.name));
        own.out.line(&format!(
            "        each.accept(\"{}\", Projected::{name});",
            script.name
        ));
    }
    own.out.line("    }");
    for script in scripts {
        speak(&mut own, script);
    }
    own.out.line("}");
    own.out.end()
}

impl Java<'_> {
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
            What::Bool(one) => one.to_string(),
            What::Int(one) => match of(&expr.is, self.plan, false).as_str() {
                // The bits of an unsigned one past a long's range.
                "long" => format!("{}L", *one as i64),
                _ => one.to_string(),
            },
            What::Real(one) => real(*one, odd),
            What::Char(one) => u32::from(*one).to_string(),
            What::Text(text) => quoted(text, escape),
            What::Bytes(bytes) => {
                let all: Vec<String> = bytes
                    .iter()
                    .map(|byte| format!("{}", *byte as i8))
                    .collect();
                format!("new byte[] {{{}}}", all.join(", "))
            }
            What::File(path) => format!("Shown.file(\"{path}\")"),
            What::None => "null".to_string(),
            What::Some(one) => self.expr(one),
            What::List(parts) => match &expr.is {
                // `List.of` takes no null, and a null alone is no list to it.
                Is::List(inner) if matches!(**inner, Is::Option(_)) => {
                    let boxed = of(inner, self.plan, true);
                    let parts = parts.iter().map(|part| match part.what {
                        What::None => format!("({boxed}) null"),
                        _ => self.expr(part),
                    });
                    let parts: Vec<String> = parts.collect();
                    format!("java.util.Arrays.<{boxed}>asList({})", parts.join(", "))
                }
                _ => format!("java.util.List.of({})", all(parts)),
            },
            What::Tuple(parts) => format!("new Tuple{}<>({})", parts.len(), all(parts)),
            What::Struct(ty, set, Rest::None) => {
                let set: Vec<String> = set.iter().map(|(_, one)| self.expr(one)).collect();
                format!("new {}({})", type_of(ty), set.join(", "))
            }
            What::Struct(ty, set, rest) => {
                let set: String = set
                    .iter()
                    .map(|(field, one)| format!(".with{}({})", pascal(&field.name), self.expr(one)))
                    .collect();
                match rest.of() {
                    Some(one) => format!("{}{set}", self.expr(one)),
                    None => format!("{}.defaults(){set}", type_of(ty)),
                }
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let set: Vec<String> = set.iter().map(|(_, one)| self.expr(one)).collect();
                    let arm = arm_name(&arms[*at].name, &type_of(ty));
                    format!("new {}.{arm}({})", type_of(ty), set.join(", "))
                }
                Shape::Plain(arms) => {
                    format!("{}.{}", type_of(ty), constant(&arms[*at].name))
                }
                _ => String::new(),
            },
            What::Constant(constant) => format!(
                "{}.{}",
                holder(&constant.module(), self.plan),
                constant.last().to_uppercase()
            ),
            What::Given(name, args) => {
                format!("Shown.given{}({})", pascal(name), all(args))
            }
            What::Call(call, on, args) => {
                let owner = call.owner.as_ref().map(|owner| self.plan.of(owner));
                // An enum written by hand has its calls in a class beside it.
                let beside = owner.filter(|ty| ty.is_carried(Side::Java) && !ty.is_object());
                debug_assert!(on.is_some() || call.receiver == Receiver::None);
                if let Some(ty) = beside {
                    let own = type_of(ty);
                    let class = own.rsplit('.').next().unwrap_or(&own);
                    let on = on.iter().map(|on| self.expr(on));
                    let args = on.chain(args.iter().map(|one| self.expr(one)));
                    let args: Vec<String> = args.collect();
                    let name = member(&call.on(Side::Java));
                    return format!("{class}Calls.{name}({})", args.join(", "));
                }
                let before = match (on, owner) {
                    (Some(on), _) => self.expr(on),
                    (None, Some(ty)) => type_of(ty),
                    (None, None) => holder(&call.module, self.plan),
                };
                format!("{before}.{}({})", member(&call.on(Side::Java)), all(args))
            }
            What::Field(one, field) => format!("{}.{}()", self.expr(one), member(&field.name)),
            What::Part(one, at) => match &one.is {
                Is::Tuple(_) => format!("{}.v{at}()", self.expr(one)),
                _ => format!("{}.get({at})", self.expr(one)),
            },
            What::Held(one) => self.expr(one),
            What::Function(args, answer) => {
                let each = args.iter().enumerate();
                let names: Vec<String> = (0..args.len()).map(|at| format!("p{at}")).collect();
                let mut lines: Vec<String> = each
                    .map(|(at, is)| format!("shown.line({});", self.text(is, &names[at], 0)))
                    .collect();
                lines.extend(
                    answer
                        .iter()
                        .map(|one| format!("return {};", self.expr(one))),
                );
                format!("({}) -> {{ {} }}", names.join(", "), lines.join(" "))
            }
        }
    }

    /// The text of the value `one`; `depth` tells a lambda's parameter from
    /// that of one around it.
    fn text(&self, is: &Is, one: &str, depth: usize) -> String {
        match is {
            Is::Nothing => "\"none\"".to_string(),
            Is::Bool => format!("Shown.bool({one})"),
            Is::Int(_) => format!("Shown.signed({one})"),
            Is::Uint(64) | Is::Size => format!("Shown.unsigned({one})"),
            Is::Uint(_) | Is::Char => format!("Shown.signed({one})"),
            Is::Real => format!("Shown.real({one})"),
            Is::Text => format!("Shown.text({one})"),
            Is::Bytes => format!("Shown.bytes({one})"),
            Is::Option(inner) => format!("Shown.option({one}, {})", self.texts(inner, depth)),
            Is::List(inner) => format!("Shown.list({one}, {})", self.texts(inner, depth)),
            Is::Tuple(all) => {
                let all: Vec<String> = all
                    .iter()
                    .enumerate()
                    .map(|(at, part)| self.text(part, &format!("{one}.v{at}()"), depth))
                    .collect();
                format!("Shown.parts({})", all.join(", "))
            }
            Is::Result(right, wrong) => format!(
                "Shown.result({one}, {}, {})",
                self.texts(right, depth),
                self.texts(wrong, depth)
            ),
            Is::Type(path) => {
                let ty = self.plan.of(path);
                match ty.shape {
                    Shape::Plain(_) => format!("Shown.arm({}, {one})", ty.number),
                    Shape::Object => format!("Shown.object({})", ty.number),
                    _ => format!("{one}.show()"),
                }
            }
            Is::Function(..) => String::new(),
        }
    }

    fn texts(&self, is: &Is, depth: usize) -> String {
        let one = format!("v{depth}");
        format!("{one} -> {}", self.text(is, &one, depth + 1))
    }
}

/// The class of a module's functions.
fn holder(module: &[String], plan: &Plan) -> String {
    if module.is_empty() {
        return "Facade".to_string();
    }
    emit::holder(module, plan)
}

/// A character that is no printable ASCII. Java reads `\u000a` before it reads
/// the line it stands in, so a control character is written in octal.
fn escape(letter: char) -> String {
    match u32::from(letter) {
        code @ 0..=0x7f => format!("\\{code:03o}"),
        _ => utf16(letter),
    }
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "Double.NaN".to_string()
    } else if one > 0.0 {
        "Double.POSITIVE_INFINITY".to_string()
    } else {
        "Double.NEGATIVE_INFINITY".to_string()
    }
}

/// A variable's name, none of which is a word of Java's.
fn word(name: &str) -> String {
    format!("{}_", camel(name))
}

impl Speaks for Java<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.depth = 1;
        let name = camel(&function(&script.name));
        self.line(&format!("private static void {name}(Shown shown) {{"));
        self.depth = 2;
    }

    fn end(&mut self) {
        self.close();
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        let kind = of(&expr.is, self.plan, false);
        self.line(&format!("{kind} {} = {own};", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        if expr.is == Is::Nothing {
            self.line(&format!("{own};"));
            self.line("shown.line(\"none\");");
            return;
        }
        if let Some(number) = object(expr, self.plan) {
            if !matches!(expr.what, What::Var(_)) {
                self.line(&format!("{own};"));
            }
            self.line(&format!("shown.line(Shown.object({number}));"));
            return;
        }
        // What a call answers is asked for once, however often its text names
        // it.
        if matches!((&expr.is, &expr.what), (Is::Tuple(_), What::Call(..))) {
            self.line("{");
            self.line(&format!("    var once = {own};"));
            let text = self.text(&expr.is, "once", 0);
            self.line(&format!("    shown.line({text});"));
            self.line("}");
            return;
        }
        let text = self.text(&expr.is, &own, 0);
        self.line(&format!("shown.line({text});"));
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("{own};"));
    }

    fn fails(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let kind = of(error, self.plan, true);
        let text = self.text(error, &format!("(({kind}) e)"), 0);
        self.line(&format!("shown.fails(() -> {own}, e -> {text});"));
    }

    fn tries(&mut self, expr: &Expr<'_>, error: &Is) {
        let own = self.expr(expr);
        let kind = of(error, self.plan, true);
        let text = self.text(error, &format!("(({kind}) e)"), 0);
        let run = if expr.is == Is::Nothing {
            format!("{own}; return \"none\";")
        } else {
            format!("var v = {own}; return {};", self.text(&expr.is, "v", 0))
        };
        self.line(&format!("shown.tries(() -> {{ {run} }}, e -> {text});"));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        let kind = match &expr.is {
            Is::List(inner) => of(inner, self.plan, true),
            _ => String::new(),
        };
        self.line(&format!("for ({kind} {} : {own}) {{", word(name)));
        self.depth += 1;
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        let kind = of(&expr.is, self.plan, true);
        let name = word(name);
        // A block of its own, so that the name ends with it.
        self.line(&format!("for ({kind} {name} : Shown.there({own})) {{"));
        self.depth += 1;
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }
}

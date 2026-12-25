//! The facade's own leg: an example of `tinker-pdf-values`, which calls the
//! facade and shows its answers with nothing between.
//!
//! Every value is the nodes it crosses as, so that a call is made of what a
//! host would hand in.

use super::{function, quoted, real, speak, Speaks};
use crate::projection::emit::c::receiver;
use crate::projection::emit::{answered, lend_receiver, Out, GENERATED};
use crate::projection::plan::{Is, Plan, Shape, Taken, Type};
use crate::projection::script::{Expr, Script, What};

pub const FILE: &str = "crates/tinker-pdf-values/examples/projected/scripts.rs";

struct Rust<'a> {
    plan: &'a Plan,
    out: Out,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = Rust {
        plan,
        out: Out::new(&format!("//! {GENERATED}")),
    };
    own.out.line("");
    own.out
        .line("#[allow(clippy::wildcard_imports, unused_imports)]");
    own.out.line("use super::harness::*;");
    own.out.line("");
    own.out.line("/// Every script by its name.");
    own.out.line("pub const SCRIPTS: &[Script] = &[");
    for script in scripts {
        own.out.line(&format!(
            "(\"{}\", {}),",
            script.name,
            function(&script.name)
        ));
    }
    own.out.line("];");
    for script in scripts {
        speak(&mut own, script);
    }
    own.out.end()
}

impl Rust<'_> {
    /// An expression that is a `&Node`.
    fn lent(&self, expr: &Expr<'_>) -> String {
        match &expr.what {
            What::Var(name) => word(name),
            What::Field(of, field) => format!("field({}, {})", self.lent(of), field.place),
            What::Part(of, at) => format!("field({}, {at})", self.lent(of)),
            What::Held(of) => format!("held({})", self.lent(of)),
            _ => format!("&{}", self.own(expr)),
        }
    }

    /// An expression that is a `Node`.
    fn own(&self, expr: &Expr<'_>) -> String {
        match &expr.what {
            What::Var(_) | What::Field(..) | What::Part(..) | What::Held(_) => {
                format!("copy({})", self.lent(expr))
            }
            What::Bool(one) => format!("Node::Bool({one})"),
            What::Int(one) if *one < 0 => format!("Node::Int({one})"),
            What::Int(one) => format!("Node::Uint({one})"),
            What::Real(one) => format!("Node::Real({})", real(*one, odd)),
            What::Char(one) => format!("Node::Uint({})", u32::from(*one)),
            What::Text(text) => format!("Node::Text({}.to_owned())", quoted(text, escape)),
            What::Bytes(bytes) => format!("Node::Bytes(vec!{bytes:?})"),
            What::File(path) => format!("Node::Bytes(file(\"{path}\"))"),
            What::None => "Node::Nothing".to_string(),
            What::Some(of) => self.own(of),
            What::List(all) | What::Tuple(all) => {
                let all: Vec<String> = all.iter().map(|one| self.own(one)).collect();
                format!("Node::List(vec![{}])", all.join(", "))
            }
            What::Struct(ty, set, true) => {
                let set = set
                    .iter()
                    .map(|(field, one)| format!("({}, {})", field.place, self.own(one)));
                let set: Vec<String> = set.collect();
                format!("defaulted::<{}>(vec![{}])", ty.rust(), set.join(", "))
            }
            What::Struct(ty, set, false) => {
                let set: Vec<String> = set.iter().map(|(_, one)| self.own(one)).collect();
                format!("record({}, 0, vec![{}])", ty.number, set.join(", "))
            }
            What::Arm(ty, at, set) => self.arm(ty, *at, set.iter().map(|(_, one)| one)),
            What::Constant(constant) => {
                format!("answer(|cx| tinker_pdf::{}.take(cx))", constant.path)
            }
            What::Call(call, on, args) => {
                let mut lines = Vec::new();
                let mut lent = Vec::new();
                let mut changed = Vec::new();
                let mut take = |own: &str, how: Taken, made: (&str, &str), one: &Expr<'_>| {
                    let (make, lend) = made;
                    let changes = if how == Taken::Changed { "mut " } else { "" };
                    let one = self.lent(one);
                    lines.push(format!("let {changes}{own}: {make} = made({one}, cx);"));
                    lent.push(lend.replace("{}", own));
                    if how == Taken::Changed {
                        changed.push(own.to_string());
                    }
                };
                if let (Some(on), Some((_, is, how))) = (on, receiver(call, self.plan)) {
                    let make = match &is {
                        Is::Type(path) => self.plan.of(path).rust(),
                        _ => String::new(),
                    };
                    take("on", how, (&make, lend_receiver(call, how)), on);
                }
                for (at, (arg, one)) in call.args.iter().zip(args).enumerate() {
                    take(&format!("a{at}"), arg.taken, (&arg.make, &arg.lend), one);
                }
                let (before, answer) = answered(call, &lent, &changed);
                lines.extend(before);
                format!("answer(|cx| {{ {} {answer}.take(cx) }})", lines.join(" "))
            }
        }
    }

    fn arm<'e>(&self, ty: &Type, at: usize, set: impl Iterator<Item = &'e Expr<'e>>) -> String {
        match &ty.shape {
            Shape::Plain(arms) => {
                format!(
                    "Node::Arm {{ of: {}, arm: {} }}",
                    ty.number, arms[at].number
                )
            }
            Shape::Arms(arms) => {
                let set: Vec<String> = set.map(|one| self.own(one)).collect();
                format!(
                    "record({}, {}, vec![{}])",
                    ty.number,
                    arms[at].number,
                    set.join(", ")
                )
            }
            _ => String::new(),
        }
    }
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "f64::NAN".to_string()
    } else if one > 0.0 {
        "f64::INFINITY".to_string()
    } else {
        "f64::NEG_INFINITY".to_string()
    }
}

fn escape(letter: char) -> String {
    format!("\\u{{{:x}}}", u32::from(letter))
}

/// A variable's name, none of which is the harness's.
fn word(name: &str) -> String {
    format!("the_{name}")
}

impl Speaks for Rust<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.out.line(&format!(
            "fn {}(out: &mut Shown) {{",
            function(&script.name)
        ));
    }

    fn end(&mut self) {
        self.out.line("}");
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.own(expr);
        self.out.line(&format!("let {} = &{own};", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        let lent = self.lent(expr);
        self.out.line(&format!("out.show({lent});"));
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.own(expr);
        self.out.line(&format!("let _ = {own};"));
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let lent = self.lent(expr);
        self.out
            .line(&format!("for {} in entries({lent}) {{", word(name)));
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let lent = self.lent(expr);
        self.out
            .line(&format!("if let Some({}) = there({lent}) {{", word(name)));
    }

    fn close(&mut self) {
        self.out.line("}");
    }
}

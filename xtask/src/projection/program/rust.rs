//! The facade's own leg: an example of `tinker-pdf-values`, which calls the
//! facade and shows its answers with nothing between.
//!
//! Every value is the nodes it crosses as, so that a call is made of what a
//! host would hand in.

use super::{function, quoted, real, speak, Speaks};
use crate::projection::emit::c::receiver;
use crate::projection::emit::{
    answered, arranged, closure, lend_receiver, lent_option, made_as, shared, Door, Out, GENERATED,
};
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
    // A call or a field is written the same whatever it answers.
    own.out
        .line("#![allow(clippy::clone_on_copy, clippy::unit_arg)]");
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
                format!(
                    "answer(|cx| Ok(Take::take(tinker_pdf::{}, cx)))",
                    constant.path
                )
            }
            What::Given(name, args) => {
                let args: Vec<String> = args.iter().map(|one| self.lent(one)).collect();
                format!(
                    "answer(|cx| Ok(Take::take({name}({}), cx)))",
                    args.join(", ")
                )
            }
            What::Call(..) => format!("answer({})", self.call(expr)),
            // It stands among a call's arguments alone.
            What::Function(..) => String::new(),
        }
    }

    /// The closure that makes a call and takes its answer apart.
    fn call(&self, expr: &Expr<'_>) -> String {
        let What::Call(call, on, args) = &expr.what else {
            return String::new();
        };
        let mut lines = Vec::new();
        let mut lent = Vec::new();
        let mut changed = Vec::new();
        let mut kept = Vec::new();
        let mut take = |own: &str, how: Taken, made: (&str, &str), one: &Expr<'_>| {
            let (make, lend) = made;
            if let What::Function(_, answer) = &one.what {
                let answer = answer.as_ref();
                let answer = answer.map_or("Node::Nothing".to_string(), |one| self.own(one));
                lines.push((
                    own.to_string(),
                    vec![format!("let {own} = told({answer});")],
                ));
                lent.push(lend.replace("{}", &closure(own, &one.is)));
                return;
            }
            if let Some((ty, optional)) = object(&one.is, self.plan) {
                let one = self.lent(one);
                let door = Door::of(how, ty.clone);
                let (line, given) = held(own, ty, door, optional, &one);
                let is_copy = door == Door::Cloned || door == Door::Lent && ty.clone;
                if !is_copy {
                    kept.push(line.clone());
                }
                lines.push((own.to_string(), vec![line]));
                lent.push(if optional {
                    lent_option(&given, lend)
                } else {
                    given
                });
                return;
            }
            let changes = if how == Taken::Changed { "mut " } else { "" };
            let one = self.lent(one);
            let line = format!("let {changes}{own}: {make} = made({one}, cx);");
            lines.push((own.to_string(), vec![line]));
            lent.push(lend.replace("{}", own));
            if how == Taken::Changed {
                changed.push(own.to_string());
            }
        };
        if let (Some(on), Some((_, is, how))) = (on, receiver(call, self.plan)) {
            let make = match &is {
                Is::Type(path) => made_as(self.plan.of(path)),
                _ => String::new(),
            };
            take("on", how, (&make, lend_receiver(call, how)), on);
        }
        for (at, (arg, one)) in call.args.iter().zip(args).enumerate() {
            take(&format!("a{at}"), arg.taken, (&arg.make, &arg.lend), one);
        }
        let (before, answer) = answered(call, &lent, &changed, "refused(error, cx)", "{}");
        let answer = shared(call, answer);
        // What another is made of may ask the object the call holds or uses
        // up, so that is taken last, but where the others are made by it.
        let first = call.names.is_some() || !call.tables.is_empty();
        let is_first = |line: &String| first || !kept.contains(line);
        let (lines, last): (Vec<_>, Vec<_>) = arranged(call, lines).into_iter().partition(is_first);
        let lines = [lines, last, before].concat();
        format!(
            "|cx| {{ {} Ok(Take::take({answer}, cx)) }}",
            lines.join(" ")
        )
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

/// The live object a kind is, and whether it may be left out.
fn object<'a>(is: &Is, plan: &'a Plan) -> Option<(&'a Type, bool)> {
    let (inner, optional) = match is {
        Is::Option(inner) => (&**inner, true),
        is => (is, false),
    };
    let Is::Type(path) = inner else { return None };
    let ty = plan.of(path);
    ty.is_object().then_some((ty, optional))
}

/// The line that takes a live object out of the node `one`, and what is
/// written for it in the call. One that has a clone is read by it, so that a
/// call may read one object twice.
fn held(own: &str, ty: &Type, door: Door, optional: bool, one: &str) -> (String, String) {
    let rust = ty.held();
    let (changes, get, plain, there) = match door {
        Door::Lent if ty.clone => ("", "cloned", "&{}", "{}.as_ref()"),
        Door::Lent => ("", "hold", "&{}", "{}.as_deref()"),
        Door::Cloned => ("", "cloned", "{}", "{}"),
        Door::Changed => ("mut ", "hold", "&mut {}", "{}.as_deref_mut()"),
        Door::Spent => ("", "taken", "{}", "{}"),
    };
    if optional {
        let line = format!("let {changes}{own} = there({one}).map({get}::<{rust}>);");
        (line, there.replace("{}", own))
    } else {
        let line = format!("let {changes}{own} = {get}::<{rust}>({one});");
        (line, plain.replace("{}", own))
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
        self.out.line(&format!("out.ran({own});"));
    }

    fn fails(&mut self, expr: &Expr<'_>, _: &Is) {
        let call = self.call(expr);
        self.out.line(&format!("out.fails({call});"));
    }

    fn tries(&mut self, expr: &Expr<'_>, _: &Is) {
        let call = self.call(expr);
        self.out.line(&format!("out.tries({call});"));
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

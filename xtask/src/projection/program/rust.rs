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
use crate::projection::script::{Expr, Rest, Script, What};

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

    /// The same, where working it out makes a call: that is made first, by the
    /// lines beside it, and stands in `own_of`. What another call is asked of
    /// an object, it is asked before this one holds the object.
    fn settled(&self, own: &str, expr: &Expr<'_>) -> (Vec<String>, String) {
        let within = |of: &Expr<'_>, wrap: &dyn Fn(String) -> String| {
            let (lines, of) = self.settled(own, of);
            (lines, wrap(of))
        };
        match &expr.what {
            _ if !makes_a_call(expr) => (Vec::new(), self.lent(expr)),
            What::Field(of, field) => within(of, &|of| format!("field({of}, {})", field.place)),
            What::Part(of, at) => within(of, &|of| format!("field({of}, {at})")),
            What::Held(of) => within(of, &|of| format!("held({of})")),
            _ => {
                let line = format!("let {own}_of = {};", self.own(expr));
                (vec![line], format!("&{own}_of"))
            }
        }
    }

    /// An expression that is a `Node`.
    fn own(&self, expr: &Expr<'_>) -> String {
        match &expr.what {
            // What a call has just answered with is nobody else's.
            What::Held(of) if matches!(of.what, What::Call(..) | What::Given(..)) => {
                format!("held_out({})", self.own(of))
            }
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
            What::Struct(ty, set, rest @ (Rest::Default | Rest::Of(_))) => {
                let set = set
                    .iter()
                    .map(|(field, one)| format!("({}, {})", field.place, self.own(one)));
                let set: Vec<String> = set.collect();
                match rest.of() {
                    Some(one) => format!("changed({}, vec![{}])", self.own(one), set.join(", ")),
                    None => format!("defaulted::<{}>(vec![{}])", ty.rust(), set.join(", ")),
                }
            }
            What::Struct(ty, set, Rest::None) => {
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
        let mut nodes = Vec::new();
        let mut take = |own: &str, how: Taken, made: (&str, &str), one: &Expr<'_>| {
            let (make, lend) = made;
            if let What::Function(_, answer) = &one.what {
                let answer = answer.as_ref();
                let answer = answer.map_or("Node::Nothing".to_string(), |one| self.own(one));
                lines.push((
                    own.to_string(),
                    vec![format!("let {own} = told({answer});")],
                ));
                lent.push(closure(lend, own, &one.is));
                return;
            }
            if let Some((ty, optional)) = object(&one.is, self.plan) {
                let (before, one) = self.settled(own, one);
                nodes.extend(before);
                let (line, given) = held(own, ty, Door::of(how, ty.clone), optional, &one);
                lines.push((own.to_string(), vec![line]));
                lent.push(if optional {
                    lent_option(&given, lend)
                } else {
                    given
                });
                return;
            }
            let changes = if how == Taken::Changed { "mut " } else { "" };
            let (before, one) = self.settled(own, one);
            nodes.extend(before);
            // What nothing else has is the call's for good.
            let made = match one.strip_prefix('&') {
                Some(own) => format!("moved({own}, cx)"),
                None => format!("made({one}, cx)"),
            };
            let line = format!("let {changes}{own}: {make} = {made};");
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
        let lines = [nodes, arranged(call, lines), before].concat();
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

/// Whether working an expression out makes a call.
fn makes_a_call(expr: &Expr<'_>) -> bool {
    match &expr.what {
        What::Call(..) | What::Given(..) => true,
        What::Some(of) | What::Held(of) | What::Field(of, _) | What::Part(of, _) => {
            makes_a_call(of)
        }
        What::List(all) | What::Tuple(all) => all.iter().any(makes_a_call),
        What::Struct(_, set, rest) => {
            set.iter().any(|(_, one)| makes_a_call(one)) || rest.of().is_some_and(makes_a_call)
        }
        What::Arm(_, _, set) => set.iter().any(|(_, one)| makes_a_call(one)),
        _ => false,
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

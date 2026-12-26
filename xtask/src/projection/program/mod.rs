//! A script as a program of each surface, a function a script beside a
//! harness written by hand.

use std::collections::BTreeMap;

use super::plan::{Is, Plan};
use super::script::{Expr, Script, Statement, What};

mod c;
mod dotnet;
mod go;
mod java;
mod js;
mod python;
mod ruby;
mod rust;

/// A language a script is written out in: one statement at a time, in
/// functions of their own.
trait Speaks {
    fn begin(&mut self, script: &Script<'_>);
    fn end(&mut self);
    fn bind(&mut self, name: &str, expr: &Expr<'_>);
    fn show(&mut self, expr: &Expr<'_>);
    fn run(&mut self, expr: &Expr<'_>);
    /// Makes a call that is refused with an error of the kind `error`.
    fn fails(&mut self, expr: &Expr<'_>, error: &Is);
    /// Makes a call that may be, and shows which it was.
    fn tries(&mut self, expr: &Expr<'_>, error: &Is);
    /// Opens a block that is run for each entry of a list, each called
    /// `name`.
    fn each(&mut self, name: &str, expr: &Expr<'_>);
    /// Opens a block that is run where an optional is there, called `name`.
    fn with(&mut self, name: &str, expr: &Expr<'_>);
    fn close(&mut self);
}

/// Every program's generated file, by its path.
pub fn files(plan: &Plan, scripts: &[Script<'_>]) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut put = |path: &str, text: String| {
        files.insert(path.to_string(), text);
    };
    put(rust::FILE, rust::write(plan, scripts));
    put(c::FILE, c::write(plan, scripts));
    put(dotnet::FILE, dotnet::write(plan, scripts));
    put(go::FILE, go::write(plan, scripts));
    put(java::FILE, java::write(plan, scripts));
    put(ruby::FILE, ruby::write(plan, scripts));
    put(python::FILE, python::write(plan, scripts));
    put(js::FILE, js::write(plan, scripts));
    files
}

/// Writes `script` out in a language.
fn speak(language: &mut dyn Speaks, script: &Script<'_>) {
    fn all(language: &mut dyn Speaks, statements: &[Statement<'_>]) {
        for statement in statements {
            match statement {
                Statement::Let(name, expr) => language.bind(name, expr),
                Statement::Show(expr) => language.show(expr),
                Statement::Do(expr) => language.run(expr),
                Statement::Fails(expr) => {
                    if let What::Call(call, ..) = &expr.what {
                        let error = call.error.as_ref();
                        language.fails(expr, error.unwrap_or(&Is::Nothing));
                    }
                }
                Statement::Tries(expr) => match &expr.what {
                    What::Call(call, ..) if call.error.is_some() => {
                        let error = call.error.as_ref();
                        language.tries(expr, error.unwrap_or(&Is::Nothing));
                    }
                    _ => language.show(expr),
                },
                Statement::Each(name, expr, inside) => {
                    language.each(name, expr);
                    all(language, inside);
                    language.close();
                }
                Statement::With(name, expr, inside) => {
                    language.with(name, expr);
                    all(language, inside);
                    language.close();
                }
            }
        }
    }
    language.begin(script);
    all(language, &script.statements);
    language.end();
}

/// The number of the live object an expression is, if it is one: it has no text
/// but that.
fn object(expr: &Expr<'_>, plan: &Plan) -> Option<u16> {
    let Is::Type(path) = &expr.is else {
        return None;
    };
    let ty = plan.of(path);
    ty.is_object().then_some(ty.number)
}

/// The number of the live object an expression may have, and may have none of.
fn perhaps_object(expr: &Expr<'_>, plan: &Plan) -> Option<u16> {
    let Is::Option(of) = &expr.is else {
        return None;
    };
    let Is::Type(path) = &**of else { return None };
    let ty = plan.of(path);
    ty.is_object().then_some(ty.number)
}

/// A script's name as a function's: `first-values` is `first_values`.
fn function(script: &str) -> String {
    // JavaScript keeps `export` for itself.
    format!("{}_script", script.replace('-', "_"))
}

/// `text` between double quotes, in the escapes C, C#, Go, Java, Ruby,
/// Python, JavaScript and Rust all read alike: what is no printable ASCII is
/// written by `escape`.
fn quoted(text: &str, escape: fn(char) -> String) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ' '..='~' => out.push(letter),
            other => out.push_str(&escape(other)),
        }
    }
    out.push('"');
    out
}

/// `\u1234`, and two of them for a character past `\uFFFF`, as C#, Java and
/// JavaScript write one.
fn utf16(letter: char) -> String {
    let mut units = [0; 2];
    let units = letter.encode_utf16(&mut units);
    units.iter().map(|unit| format!("\\u{unit:04x}")).collect()
}

/// A double as every one of the languages reads it, but for what is no
/// number, which `odd` writes: a NaN, and an infinity by its sign.
fn real(one: f64, odd: fn(f64) -> String) -> String {
    if one.is_finite() {
        // `{:?}` has a point or an exponent, and reads back as it was.
        format!("{one:?}")
    } else {
        odd(one)
    }
}

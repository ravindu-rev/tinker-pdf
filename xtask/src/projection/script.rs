//! `bindings/parity/<name>.parity`: a script that makes the calls of an area
//! and shows what they answer, written once and made a program on every
//! surface (`docs/design/bindings-write.md`, *Parity scripts*).
//!
//! It is written as Rust is, in the facade's own names, a statement a line:
//!
//! ```text
//! let page = Rect { x0: 0, y0: 0, x1: 595, y1: 842 }
//! show page.width()
//! let doc = open(@testdata/form-fields.pdf)
//! each found in doc.pages() {
//!     show found.media_box()
//! }
//! fails doc.readable()
//! ```
//!
//! `show` writes a value down, `do` makes a call for what it does, `fails`
//! writes down the sentence and the error of a call that is refused, `try` what
//! a call answers or that, and `with name = …` runs its block where what is
//! optional is there. `x!` is
//! what an optional `x` holds, `@` a file of the repository as bytes, `none`
//! what is absent, and `..` in a struct the facade's default of the fields
//! left out. `every(T)` is a list of one `T` an arm, or of two where it is a
//! struct, each field of them told from every other by what stands in it, and
//! the statement `every T U` shows those with what each call on them answers.
//! `tour x` makes each call on a live object `x` but those that use it up, and
//! `tour x but a b` leaves out two more. `rest` does what is left of the
//! script's area: a tour of each live object the script has, `every` of each
//! type and a call of each function, of those nothing above it calls or shows,
//! and `rest but a T::b` leaves some out. All three make the calls of the
//! script's own area alone, by arguments as `every` makes them, a live object
//! one of the script's own; a call no argument can be made for is the script's
//! to write.
//!
//! A function of the host's is written `shown`: one that writes down what it is
//! called with, a value a line, and `shown(one)` answers with that.
//!
//! What every surface has by hand is asked of each program's harness
//! ([`GIVEN`]): a document opened, edited, built and saved.

use std::collections::{BTreeMap, BTreeSet};

use super::plan::{Arm, Call, Constant, Field, Is, Plan, Shape, Taken, Type};
use super::read::Receiver;

/// Where the scripts are.
pub const SCRIPTS: &str = "bindings/parity";

/// A script, every name in it resolved and every expression given its kind.
#[derive(Debug)]
pub struct Script<'a> {
    pub name: String,
    pub statements: Vec<Statement<'a>>,
}

/// What a script asks of a program's harness: its name, what each argument is
/// and what it answers. A capital is a type of the facade, which some surface
/// has by hand.
pub const GIVEN: &[(&str, &[&str], &str)] = &[
    // A document of these bytes, and one of an open that needs a password.
    ("open", &["bytes"], "Document"),
    ("unlock", &["Document", "text"], "bool"),
    // An editor of a document, and what it saves by the facade's defaults.
    ("edit", &["Document"], "DocumentEditor"),
    ("saved", &["DocumentEditor"], "bytes"),
    // A document built: a page begun on it, pushed, and all of it finished.
    ("build", &[], "DocumentBuilder"),
    // One of PDF 2.0.
    ("build20", &[], "DocumentBuilder"),
    ("begin", &["DocumentBuilder", "real", "real"], "PageBuilder"),
    ("push", &["DocumentBuilder", "PageBuilder"], "nothing"),
    ("finish", &["DocumentBuilder"], "bytes"),
    // An element of the structure of a type, which a page has from `opened` to
    // the `closed` that is its own.
    ("tag", &["bytes"], "Tag"),
    ("opened", &["PageBuilder", "Tag"], "nothing"),
    ("closed", &["PageBuilder"], "nothing"),
    // A certificate that is trusted, and no other.
    ("trusting", &["bytes"], "TrustAnchors"),
];

#[derive(Clone, Debug)]
pub enum Statement<'a> {
    Let(String, Expr<'a>),
    Show(Expr<'a>),
    Do(Expr<'a>),
    /// A call that is refused, whose error is written down.
    Fails(Expr<'a>),
    /// A call that may be.
    Tries(Expr<'a>),
    Each(String, Expr<'a>, Vec<Statement<'a>>),
    /// Where an optional is there.
    With(String, Expr<'a>, Vec<Statement<'a>>),
}

/// An expression and what it is.
#[derive(Clone, Debug)]
pub struct Expr<'a> {
    pub is: Is,
    pub what: What<'a>,
}

/// Where the fields of a struct are from that a script does not set.
#[derive(Clone, Debug)]
pub enum Rest<'a> {
    /// It sets each.
    None,
    /// The facade's default of the type.
    Default,
    /// This one of the type.
    Of(Box<Expr<'a>>),
}

impl<'a> Rest<'a> {
    /// The one that has them, where the script says it.
    pub fn of(&self) -> Option<&Expr<'a>> {
        match self {
            Rest::Of(one) => Some(one),
            Rest::None | Rest::Default => None,
        }
    }
}

/// Fields, each with what it is set to.
pub type Set<'a> = Vec<(&'a Field, Expr<'a>)>;

#[derive(Clone, Debug)]
pub enum What<'a> {
    Var(String),
    Bool(bool),
    Int(i128),
    Real(f64),
    Char(char),
    Text(String),
    Bytes(Vec<u8>),
    /// A file of the repository, by its path from the root.
    File(String),
    /// Nothing, where something may be.
    None,
    /// Something, where nothing may be.
    Some(Box<Expr<'a>>),
    List(Vec<Expr<'a>>),
    Tuple(Vec<Expr<'a>>),
    /// A struct with each of its fields, or those set in another of the type.
    Struct(&'a Type, Set<'a>, Rest<'a>),
    /// An arm of an enum, by its place among them.
    Arm(&'a Type, usize, Set<'a>),
    Constant(&'a Constant),
    Call(&'a Call, Option<Box<Expr<'a>>>, Vec<Expr<'a>>),
    /// One of [`GIVEN`].
    Given(&'static str, Vec<Expr<'a>>),
    /// A field of a struct.
    Field(Box<Expr<'a>>, &'a Field),
    /// A part of a tuple, or an entry of a list.
    Part(Box<Expr<'a>>, usize),
    /// What an optional holds.
    Held(Box<Expr<'a>>),
    /// A function that shows what it is called with, which is of these kinds,
    /// and answers with one value where anything is asked of it.
    Function(Vec<Is>, Option<Box<Expr<'a>>>),
}

/// Reads the script `name` of an area, whose text is `text`.
///
/// # Errors
///
/// The first thing in it that is not right, with its line.
pub fn read<'a>(
    (area, name): (&'a str, &str),
    text: &str,
    plan: &'a Plan,
) -> Result<Script<'a>, String> {
    let mut reader = Reader {
        plan,
        area,
        tokens: tokens(text).map_err(|(line, why)| place(name, line, &why))?,
        at: 0,
        known: BTreeMap::new(),
    };
    let statements = reader.statements(false);
    let line = reader.line();
    Ok(Script {
        name: name.to_string(),
        statements: statements.map_err(|why| place(name, line, &why))?,
    })
}

fn place(name: &str, line: usize, why: &str) -> String {
    format!("{SCRIPTS}/{name}.parity:{line}: {why}")
}

impl Script<'_> {
    /// The path of every item the script calls or shows.
    pub fn used(&self, plan: &Plan) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut waiting: Vec<&Statement<'_>> = self.statements.iter().collect();
        while let Some(statement) = waiting.pop() {
            match statement {
                Statement::Let(_, expr)
                | Statement::Show(expr)
                | Statement::Do(expr)
                | Statement::Tries(expr)
                | Statement::Fails(expr) => {
                    used(expr, plan, &mut found);
                }
                Statement::Each(_, expr, inside) | Statement::With(_, expr, inside) => {
                    used(expr, plan, &mut found);
                    waiting.extend(inside);
                }
            }
        }
        found
    }
}

/// Adds every item `expr` names, and every type what it is holds.
fn used(expr: &Expr<'_>, plan: &Plan, found: &mut BTreeSet<String>) {
    types(&expr.is, plan, found);
    match &expr.what {
        What::Some(of) | What::Field(of, _) | What::Part(of, _) | What::Held(of) => {
            used(of, plan, found);
        }
        What::List(all) | What::Tuple(all) => all.iter().for_each(|one| used(one, plan, found)),
        What::Function(_, answer) => answer.iter().for_each(|one| used(one, plan, found)),
        What::Struct(_, fields, rest) => {
            fields.iter().for_each(|(_, one)| used(one, plan, found));
            rest.of().into_iter().for_each(|one| used(one, plan, found));
        }
        What::Arm(_, _, fields) => fields.iter().for_each(|(_, one)| used(one, plan, found)),
        What::Constant(constant) => {
            found.insert(constant.path.clone());
        }
        What::Given(_, args) => args.iter().for_each(|one| used(one, plan, found)),
        What::Call(call, on, args) => {
            found.insert(call.path.clone());
            call.error
                .iter()
                .for_each(|error| types(error, plan, found));
            on.iter().for_each(|on| used(on, plan, found));
            args.iter().for_each(|one| used(one, plan, found));
        }
        _ => {}
    }
}

/// Adds every type a value of the kind holds.
fn types(is: &Is, plan: &Plan, found: &mut BTreeSet<String>) {
    match is {
        Is::Option(of) | Is::List(of) => types(of, plan, found),
        Is::Tuple(all) => all.iter().for_each(|of| types(of, plan, found)),
        Is::Result(right, wrong) => {
            types(right, plan, found);
            types(wrong, plan, found);
        }
        Is::Function(args, answer) => {
            args.iter().for_each(|of| types(of, plan, found));
            types(answer, plan, found);
        }
        Is::Type(path) if found.insert(path.clone()) => {
            for field in plan.of(path).fields() {
                types(&field.is, plan, found);
            }
        }
        _ => {}
    }
}

/// A word, a number, a text or a mark.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Number(String),
    Text(String),
    Bytes(Vec<u8>),
    Char(char),
    File(String),
    Mark(&'static str),
    End,
}

const MARKS: &[&str] = &[
    "::", "..", "{", "}", "(", ")", "[", "]", ",", ":", ".", "=", "!", "-",
];

/// The tokens of a script with the line of each.
fn tokens(text: &str) -> Result<Vec<(Token, usize)>, (usize, String)> {
    let mut out = Vec::new();
    // How deep brackets are open, inside which a line's end ends nothing.
    let mut open = 0usize;
    for (line, whole) in text.lines().enumerate() {
        let line = line + 1;
        let mut rest = whole.trim_start();
        while !rest.is_empty() && !rest.starts_with('#') {
            let wrong = |why: &str| (line, format!("{why}: `{rest}`"));
            let first = rest.chars().next().unwrap_or(' ');
            let (token, left) = if first.is_ascii_digit() {
                let end = number(rest);
                (Token::Number(rest[..end].to_string()), &rest[end..])
            } else if first == '"' {
                let (text, left) =
                    quoted(&rest[1..], '"').ok_or_else(|| wrong("no end of text"))?;
                let text = String::from_utf8(text).map_err(|_| wrong("text that is no UTF-8"))?;
                (Token::Text(text), left)
            } else if first == '\'' {
                let (text, left) = quoted(&rest[1..], '\'').ok_or_else(|| wrong("no end"))?;
                let text = String::from_utf8(text).unwrap_or_default();
                let mut letters = text.chars();
                match (letters.next(), letters.next()) {
                    (Some(one), None) => (Token::Char(one), left),
                    _ => return Err(wrong("one character belongs between two `'`")),
                }
            } else if let Some(text) = rest.strip_prefix("b\"") {
                let (bytes, left) = quoted(text, '"').ok_or_else(|| wrong("no end of bytes"))?;
                (Token::Bytes(bytes), left)
            } else if first.is_alphabetic() || first == '_' {
                let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'));
                let end = end.unwrap_or(rest.len());
                (Token::Word(rest[..end].to_string()), &rest[end..])
            } else if let Some(path) = rest.strip_prefix('@') {
                let end = path.find(|c: char| !(c.is_alphanumeric() || "/._-".contains(c)));
                let end = end.unwrap_or(path.len());
                (Token::File(path[..end].to_string()), &path[end..])
            } else if let Some(mark) = MARKS.iter().find(|mark| rest.starts_with(**mark)) {
                match *mark {
                    "(" | "[" => open += 1,
                    ")" | "]" => open = open.saturating_sub(1),
                    _ => {}
                }
                (Token::Mark(mark), &rest[mark.len()..])
            } else {
                return Err(wrong("nothing a script has"));
            };
            out.push((token, line));
            rest = left.trim_start();
        }
        if open == 0 && !matches!(out.last(), None | Some((Token::End, _))) {
            out.push((Token::End, line));
        }
    }
    Ok(out)
}

/// Where the number at the front of `text` ends: a point before a letter is
/// none of it.
fn number(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = 0;
    while let Some(byte) = bytes.get(end) {
        let next = bytes.get(end + 1).copied().unwrap_or(b' ');
        let goes_on = byte.is_ascii_digit()
            || *byte == b'_'
            || (*byte == b'.' && next.is_ascii_digit())
            || (*byte == b'e' && (next.is_ascii_digit() || next == b'-'))
            || (*byte == b'-' && end > 0 && bytes[end - 1] == b'e');
        if !goes_on {
            break;
        }
        end += 1;
    }
    end
}

/// What stands before `end`, its escapes read: `\n`, `\t`, `\\`, `\x41`, and
/// the quote itself.
fn quoted(text: &str, end: char) -> Option<(Vec<u8>, &str)> {
    let mut out = Vec::new();
    let mut letters = text.char_indices();
    while let Some((at, letter)) = letters.next() {
        if letter == end {
            return Some((out, &text[at + letter.len_utf8()..]));
        }
        if letter != '\\' {
            out.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
            continue;
        }
        match letters.next()?.1 {
            'n' => out.push(b'\n'),
            'r' => out.push(b'\r'),
            't' => out.push(b'\t'),
            '0' => out.push(0),
            'x' => {
                let digits: String = [letters.next()?.1, letters.next()?.1].iter().collect();
                out.push(u8::from_str_radix(&digits, 16).ok()?);
            }
            other => out.extend_from_slice(other.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    None
}

struct Reader<'a> {
    plan: &'a Plan,
    area: &'a str,
    tokens: Vec<(Token, usize)>,
    at: usize,
    known: BTreeMap<String, Is>,
}

impl<'a> Reader<'a> {
    fn line(&self) -> usize {
        let at = self.at.min(self.tokens.len().saturating_sub(1));
        self.tokens.get(at).map_or(1, |(_, line)| *line)
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.at)
            .map_or(&Token::End, |(token, _)| token)
    }

    fn next(&mut self) -> Token {
        let token = self.peek().clone();
        self.at += 1;
        token
    }

    fn eat(&mut self, mark: &'static str) -> bool {
        let is = *self.peek() == Token::Mark(mark);
        self.at += usize::from(is);
        is
    }

    fn want(&mut self, mark: &'static str) -> Result<(), String> {
        if self.eat(mark) {
            return Ok(());
        }
        Err(format!("`{mark}` belongs where {:?} stands", self.peek()))
    }

    fn word(&mut self) -> Result<String, String> {
        match self.next() {
            Token::Word(word) => Ok(word),
            other => Err(format!("a name belongs where {other:?} stands")),
        }
    }

    /// The statements up to the end, of a block where it `is_inside` one.
    fn statements(&mut self, is_inside: bool) -> Result<Vec<Statement<'a>>, String> {
        let mut all = Vec::new();
        loop {
            while *self.peek() == Token::End && self.at < self.tokens.len() {
                self.at += 1;
            }
            if self.at >= self.tokens.len() {
                return if is_inside {
                    Err("a block has no end".to_string())
                } else {
                    Ok(all)
                };
            }
            if is_inside && self.eat("}") {
                return Ok(all);
            }
            let word = self.word()?;
            if word == "every" {
                while let Token::Word(first) = self.peek().clone() {
                    self.at += 1;
                    let path = self.rest_of(first)?;
                    all.extend(self.shows(&path)?);
                }
                self.ends()?;
                continue;
            }
            if word == "tour" {
                let on = self.word()?;
                let but = self.but()?;
                all.extend(self.tour(&on, &|call| !is_named(&but, call))?);
                self.ends()?;
                continue;
            }
            if word == "rest" && !is_inside {
                let but = self.but()?;
                let rest = self.rest(&all, &but)?;
                all.extend(rest);
                self.ends()?;
                continue;
            }
            all.push(match word.as_str() {
                "let" => {
                    let name = self.new_name()?;
                    self.want("=")?;
                    let expr = self.expr(None)?;
                    self.known.insert(name.clone(), expr.is.clone());
                    Statement::Let(name, expr)
                }
                "show" => Statement::Show(self.expr(None)?),
                "do" => Statement::Do(self.expr(None)?),
                "try" => Statement::Tries(self.expr(None)?),
                "fails" => {
                    let expr = self.expr(None)?;
                    match &expr.what {
                        What::Call(call, ..) if call.error.is_some() => Statement::Fails(expr),
                        _ => return Err("only a call with an error of its own fails".to_string()),
                    }
                }
                "each" | "with" => {
                    let name = self.new_name()?;
                    if word == "each" {
                        if self.word()? != "in" {
                            return Err("`in` belongs after what each entry is called".to_string());
                        }
                    } else {
                        self.want("=")?;
                    }
                    let expr = self.expr(None)?;
                    let inner = match (&expr.is, word.as_str()) {
                        (Is::List(of), "each") | (Is::Option(of), "with") => (**of).clone(),
                        (is, _) => return Err(format!("`{word}` takes no {is:?}")),
                    };
                    self.want("{")?;
                    let before = self.known.clone();
                    self.known.insert(name.clone(), inner);
                    let inside = self.statements(true)?;
                    self.known = before;
                    if word == "each" {
                        Statement::Each(name, expr, inside)
                    } else {
                        Statement::With(name, expr, inside)
                    }
                }
                other => return Err(format!("`{other}` begins no statement")),
            });
            self.ends()?;
        }
    }

    /// A name for something new. C# and Java have no two of one name where
    /// both are seen.
    fn new_name(&mut self) -> Result<String, String> {
        let name = self.word()?;
        if self.known.contains_key(&name) {
            return Err(format!("`{name}` is the name of something already"));
        }
        Ok(name)
    }

    /// `name` where nothing has it, and the first number after it with which
    /// nothing has.
    fn free_name(&self, name: &str) -> String {
        let numbered = (2..).map(|number: usize| format!("{name}{number}"));
        let mut names = std::iter::once(name.to_string()).chain(numbered);
        let free = names.find(|name| !self.known.contains_key(name));
        free.unwrap_or_else(|| name.to_string())
    }

    /// What stands after `but`: calls, by their names or their paths.
    fn but(&mut self) -> Result<BTreeSet<String>, String> {
        let mut but = BTreeSet::new();
        if *self.peek() != Token::Word("but".to_string()) {
            return Ok(but);
        }
        self.at += 1;
        while let Token::Word(first) = self.peek().clone() {
            self.at += 1;
            but.insert(self.rest_of(first)?);
        }
        Ok(but)
    }

    fn ends(&self) -> Result<(), String> {
        match self.peek() {
            Token::End => Ok(()),
            other => Err(format!("{other:?} after the end of a statement")),
        }
    }

    /// The expression that is next, which is to be `wanted` where that is
    /// said.
    fn expr(&mut self, wanted: Option<&Is>) -> Result<Expr<'a>, String> {
        if let Some(is @ Is::Function(args, answer)) = wanted {
            if self.word()? != "shown" {
                return Err("a function is written `shown`".to_string());
            }
            let answer = if **answer == Is::Nothing {
                None
            } else {
                self.want("(")?;
                let one = self.expr(Some(answer))?;
                self.want(")")?;
                Some(Box::new(one))
            };
            return Ok(Expr {
                is: is.clone(),
                what: What::Function(args.clone(), answer),
            });
        }
        // Where nothing may be, something may be written as itself.
        if let Some(Is::Option(inner)) = wanted {
            if *self.peek() == Token::Word("none".to_string()) {
                self.at += 1;
                let is = Is::Option(inner.clone());
                return Ok(Expr {
                    is,
                    what: What::None,
                });
            }
            let before = self.at;
            if let Ok(whole) = self.chain(wanted) {
                if whole.is == Is::Option(inner.clone()) {
                    return Ok(whole);
                }
            }
            self.at = before;
            let one = self.expr(Some(inner))?;
            return Ok(Expr {
                is: Is::Option(inner.clone()),
                what: What::Some(Box::new(one)),
            });
        }
        let found = self.chain(wanted)?;
        match wanted {
            Some(wanted) if found.is != *wanted => {
                Err(format!("{:?} belongs where {:?} stands", wanted, found.is))
            }
            _ => Ok(found),
        }
    }

    /// A primary and the calls, fields and parts after it.
    fn chain(&mut self, wanted: Option<&Is>) -> Result<Expr<'a>, String> {
        let mut own = self.primary(wanted)?;
        loop {
            if self.eat("!") {
                let Is::Option(of) = &own.is else {
                    return Err(format!("{:?} is not optional", own.is));
                };
                let is = (**of).clone();
                let what = What::Held(Box::new(own));
                own = Expr { is, what };
            } else if self.eat("[") {
                let Token::Number(at) = self.next() else {
                    return Err("a place belongs between `[` and `]`".to_string());
                };
                let at: usize = at.parse().map_err(|_| format!("`{at}` is no place"))?;
                self.want("]")?;
                let is = match &own.is {
                    Is::List(of) => (**of).clone(),
                    Is::Tuple(all) => all.get(at).cloned().ok_or("no such part")?,
                    is => return Err(format!("{is:?} has no parts")),
                };
                let what = What::Part(Box::new(own), at);
                own = Expr { is, what };
            } else if self.eat(".") {
                own = self.member(own)?;
            } else {
                return Ok(own);
            }
        }
    }

    /// The field or the call after the `.` behind `on`.
    fn member(&mut self, on: Expr<'a>) -> Result<Expr<'a>, String> {
        let name = self.word()?;
        let Is::Type(path) = &on.is else {
            return Err(format!("{:?} has no `{name}`", on.is));
        };
        let ty = self.plan.of(path);
        if *self.peek() == Token::Mark("(") {
            let full = format!("{path}::{name}");
            let call = self
                .call(&full)
                .ok_or_else(|| format!("no area has `{full}`"))?;
            if call.receiver == Receiver::None {
                return Err(format!("`{full}` is no call on a value"));
            }
            let args = self.args(call)?;
            return Ok(Expr {
                is: call.answer.clone(),
                what: What::Call(call, Some(Box::new(on)), args),
            });
        }
        let fields = match &ty.shape {
            Shape::Struct(_, fields) => &fields[..],
            _ => &[],
        };
        let field = fields
            .iter()
            .find(|field| field.rust == name || field.name == name);
        let field = field.ok_or_else(|| format!("`{path}` has no field `{name}`"))?;
        Ok(Expr {
            is: field.is.clone(),
            what: What::Field(Box::new(on), field),
        })
    }

    fn call(&self, path: &str) -> Option<&'a Call> {
        let mut all = self.plan.areas.iter().flat_map(|area| &area.calls);
        all.find(|call| call.path == path)
    }

    fn args(&mut self, call: &'a Call) -> Result<Vec<Expr<'a>>, String> {
        self.want("(")?;
        let mut all = Vec::new();
        for (at, arg) in call.args.iter().enumerate() {
            if at > 0 {
                self.want(",")?;
            }
            let one = self.expr(Some(&arg.is));
            all.push(one.map_err(|why| format!("`{}`: {}: {why}", call.path, arg.name))?);
        }
        self.eat(",");
        self.want(")")?;
        Ok(all)
    }

    /// A call of [`GIVEN`], after its name.
    fn given(
        &mut self,
        name: &'static str,
        args: &[&str],
        answer: &str,
    ) -> Result<Expr<'a>, String> {
        let of = |kind: &str| match kind {
            "nothing" => Ok(Is::Nothing),
            "bool" => Ok(Is::Bool),
            "bytes" => Ok(Is::Bytes),
            "text" => Ok(Is::Text),
            "real" => Ok(Is::Real),
            path if self.plan.types.contains_key(path) => Ok(Is::Type(path.to_string())),
            path => Err(format!("the spec carries no `{path}`")),
        };
        let kinds: Result<Vec<Is>, String> = args.iter().map(|kind| of(kind)).collect();
        let (kinds, is) = (kinds?, of(answer)?);
        self.want("(")?;
        let mut all = Vec::new();
        for (at, kind) in kinds.iter().enumerate() {
            if at > 0 {
                self.want(",")?;
            }
            all.push(self.expr(Some(kind))?);
        }
        self.want(")")?;
        let what = What::Given(name, all);
        Ok(Expr { is, what })
    }

    fn primary(&mut self, wanted: Option<&Is>) -> Result<Expr<'a>, String> {
        let literal = |what: What<'a>, is: Is| Ok(Expr { is, what });
        match self.next() {
            Token::Text(text) => literal(What::Text(text), Is::Text),
            Token::Bytes(bytes) => literal(What::Bytes(bytes), Is::Bytes),
            Token::Char(one) => literal(What::Char(one), Is::Char),
            Token::File(path) => literal(What::File(path), Is::Bytes),
            Token::Mark("-") => {
                let number = match self.next() {
                    Token::Number(number) => number,
                    Token::Word(word) if word == "inf" => word,
                    _ => return Err("a number belongs after `-`".to_string()),
                };
                self.number(&format!("-{number}"), wanted)
            }
            Token::Number(number) => self.number(&number, wanted),
            Token::Mark("[") => {
                let of = match wanted {
                    Some(Is::List(of)) => Some(&**of),
                    _ => None,
                };
                let mut all: Vec<Expr<'a>> = Vec::new();
                while !self.eat("]") {
                    let first = all.first().map(|one| one.is.clone());
                    all.push(self.expr(of.or(first.as_ref()))?);
                    if !self.eat(",") {
                        self.want("]")?;
                        break;
                    }
                }
                let of = match (of, all.first()) {
                    (Some(of), _) => of.clone(),
                    (None, Some(first)) => first.is.clone(),
                    (None, None) => return Err("an empty list of nothing known".to_string()),
                };
                literal(What::List(all), Is::List(Box::new(of)))
            }
            Token::Mark("(") => {
                let kinds = match wanted {
                    Some(Is::Tuple(all)) => Some(all),
                    _ => None,
                };
                let mut all = Vec::new();
                while !self.eat(")") {
                    let kind = kinds.and_then(|kinds| kinds.get(all.len()));
                    all.push(self.expr(kind)?);
                    if !self.eat(",") {
                        self.want(")")?;
                        break;
                    }
                }
                let is = Is::Tuple(all.iter().map(|one: &Expr<'a>| one.is.clone()).collect());
                literal(What::Tuple(all), is)
            }
            Token::Word(word) => match word.as_str() {
                "true" | "false" => literal(What::Bool(word == "true"), Is::Bool),
                "nan" | "inf" => self.number(&word, wanted),
                _ => self.path(word),
            },
            other => Err(format!("{other:?} begins no expression")),
        }
    }

    fn number(&self, text: &str, wanted: Option<&Is>) -> Result<Expr<'a>, String> {
        let text = text.replace('_', "");
        match wanted {
            Some(Is::Real) => {
                let one = text.parse().map_err(|_| format!("`{text}` is no number"))?;
                Ok(Expr {
                    is: Is::Real,
                    what: What::Real(one),
                })
            }
            Some(is @ (Is::Int(_) | Is::Uint(_) | Is::Size)) => {
                let one = text
                    .parse()
                    .map_err(|_| format!("`{text}` is no integer"))?;
                Ok(Expr {
                    is: is.clone(),
                    what: What::Int(one),
                })
            }
            Some(is) => Err(format!("{is:?} belongs where `{text}` stands")),
            None => Err(format!("nothing says what number `{text}` is")),
        }
    }

    /// What begins with a word: a variable, a type, an arm, a call or a
    /// constant.
    fn path(&mut self, first: String) -> Result<Expr<'a>, String> {
        if let Some(is) = self.known.get(&first) {
            let is = is.clone();
            return Ok(Expr {
                is,
                what: What::Var(first),
            });
        }
        let path = self.rest_of(first)?;
        if path == "every" && self.eat("(") {
            let of = self.word()?;
            let of = self.rest_of(of)?;
            self.want(")")?;
            return self.every(&of, &mut Samples::new(self));
        }
        if *self.peek() == Token::Mark("(") {
            if let Some((name, args, answer)) = GIVEN.iter().find(|(name, ..)| *name == path) {
                return self.given(name, args, answer);
            }
            if let Some(call) = self.call(&path) {
                let mut args = Vec::new();
                let on = match (&call.owner, call.receiver) {
                    (_, Receiver::None) | (None, _) => None,
                    (Some(owner), _) => return Err(format!("`{path}` is called on a `{owner}`")),
                };
                args.extend(self.args(call)?);
                return Ok(Expr {
                    is: call.answer.clone(),
                    what: What::Call(call, on, args),
                });
            }
        }
        // A constant of a type is a call that is written without its `()`.
        let of_type = self.call(&path).filter(|call| call.is_constant());
        if let Some(call) = of_type {
            return Ok(Expr {
                is: call.answer.clone(),
                what: What::Call(call, None, Vec::new()),
            });
        }
        let mut constants = self.plan.areas.iter().flat_map(|area| &area.constants);
        if let Some(constant) = constants.find(|constant| constant.path == path) {
            return Ok(Expr {
                is: constant.is.clone(),
                what: What::Constant(constant),
            });
        }
        if let Some(ty) = self.plan.types.get(&path) {
            let is = Is::Type(path);
            let what = match &ty.shape {
                Shape::Struct(_, fields) => {
                    let (set, rest) = self.fields(fields, &is)?;
                    if matches!(rest, Rest::Default) && !ty.default {
                        return Err(format!(
                            "the facade has no default of `{}`: `..` and one of it belong there",
                            ty.path
                        ));
                    }
                    What::Struct(ty, set, rest)
                }
                _ => return Err(format!("`{}` is no struct", ty.path)),
            };
            return Ok(Expr { is, what });
        }
        let (owner, arm) = path
            .rsplit_once("::")
            .ok_or_else(|| format!("no `{path}` is known"))?;
        let ty = self.plan.types.get(owner);
        let ty = ty.ok_or_else(|| format!("no area has `{path}`"))?;
        if (arm == "default" || arm == "DEFAULT") && ty.default {
            if arm == "default" {
                self.want("(")?;
                self.want(")")?;
            }
            return Ok(Expr {
                is: Is::Type(ty.path.clone()),
                what: What::Struct(ty, Vec::new(), Rest::Default),
            });
        }
        let (Shape::Plain(arms) | Shape::Arms(arms)) = &ty.shape else {
            return Err(format!("no area has `{path}`"));
        };
        let at = arms.iter().position(|own| own.name == arm);
        let at = at.ok_or_else(|| format!("`{owner}` has no arm `{arm}`"))?;
        let own = &arms[at];
        let set = match self.peek() {
            _ if own.fields.is_empty() => Vec::new(),
            Token::Mark("{") => match self.fields(&own.fields, &Is::Nothing)? {
                (set, Rest::None) => set,
                _ => return Err(format!("`{arm}` has each of its fields set")),
            },
            _ => {
                self.want("(")?;
                let mut set = Vec::new();
                // In the order the facade has them, which is their names'.
                let mut fields: Vec<&Field> = own.fields.iter().collect();
                fields.sort_by_key(|field| field.rust.parse::<usize>().unwrap_or(usize::MAX));
                for (at, field) in fields.into_iter().enumerate() {
                    if at > 0 {
                        self.want(",")?;
                    }
                    set.push((field, self.expr(Some(&field.is))?));
                }
                self.want(")")?;
                set
            }
        };
        if set.len() != own.fields.len() {
            return Err(format!("`{path}` has {} fields", own.fields.len()));
        }
        Ok(Expr {
            is: Is::Type(ty.path.clone()),
            what: What::Arm(ty, at, sorted(set)),
        })
    }

    /// The path that begins with `first`.
    fn rest_of(&mut self, first: String) -> Result<String, String> {
        let mut path = first;
        while self.eat("::") {
            path = format!("{path}::{}", self.word()?);
        }
        Ok(path)
    }

    /// What `every T` shows: the values, and what each call on them and each
    /// that makes one answers.
    fn shows(&self, path: &str) -> Result<Vec<Statement<'a>>, String> {
        self.shows_but(path, &|_| true)
    }

    /// The same of the calls `wanted` alone.
    fn shows_but(
        &self,
        path: &str,
        wanted: &dyn Fn(&Call) -> bool,
    ) -> Result<Vec<Statement<'a>>, String> {
        let mut samples = Samples::new(self);
        let all = self.every(path, &mut samples)?;
        let name = self.free_name("one");
        let one = || Expr {
            is: Is::Type(path.to_string()),
            what: What::Var(name.clone()),
        };
        let mut inside = vec![Statement::Show(one())];
        let mut after = Vec::new();
        for call in self.calls_on(path).into_iter().filter(|call| wanted(call)) {
            let Some(args) = self.arguments(call, &name, &mut samples) else {
                continue;
            };
            let on = (call.receiver != Receiver::None).then(|| Box::new(one()));
            let to = if on.is_some() {
                &mut inside
            } else {
                &mut after
            };
            to.push(Statement::Tries(Expr {
                is: call.answer.clone(),
                what: What::Call(call, on, args),
            }));
        }
        let each = Statement::Each(name, all, inside);
        Ok([vec![each], after].concat())
    }

    /// The calls on the type at `path` in the script's area.
    fn calls_on(&self, path: &str) -> Vec<&'a Call> {
        let area = self.plan.areas.iter().find(|area| area.name == self.area);
        let calls = area.into_iter().flat_map(|area| &area.calls);
        let own = calls.filter(|call| call.owner.as_deref() == Some(path));
        own.collect()
    }

    /// Arguments for a call on what is called `on`, or nothing where one of
    /// them cannot be made.
    fn arguments(
        &self,
        call: &'a Call,
        on: &str,
        samples: &mut Samples<'_, 'a>,
    ) -> Option<Vec<Expr<'a>>> {
        let each = call.args.iter().map(|arg| {
            if let Is::Function(args, answer) = &arg.is {
                let answer = match &**answer {
                    Is::Nothing => None,
                    answer => Some(Box::new(samples.one(answer, &[], 1, 1).ok()?)),
                };
                return Some(Expr {
                    is: arg.is.clone(),
                    what: What::Function(args.clone(), answer),
                });
            }
            if matches!(arg.taken, Taken::Made | Taken::Changed) {
                return samples.one(&arg.is, &arg.counts, 1, 1).ok();
            }
            // A live object is one the script has, and none where it may be.
            let (is, optional) = match &arg.is {
                Is::Option(of) => (&**of, true),
                is => (is, false),
            };
            let mut known = self.known.iter();
            let known = known.find(|(name, own)| *name != on && *own == is);
            // One that the call takes for good is a copy of the host's, where it can be.
            let is_copied = matches!(is, Is::Type(path) if self.plan.of(path).clone);
            let is_kept = match arg.taken {
                Taken::Lent | Taken::Held => true,
                Taken::Spent => is_copied,
                _ => false,
            };
            match known.filter(|_| is_kept) {
                Some((name, _)) => {
                    let own = Expr {
                        is: is.clone(),
                        what: What::Var(name.clone()),
                    };
                    Some(if optional {
                        Expr {
                            is: arg.is.clone(),
                            what: What::Some(Box::new(own)),
                        }
                    } else {
                        own
                    })
                }
                None => optional.then(|| Expr {
                    is: arg.is.clone(),
                    what: What::None,
                }),
            }
        });
        each.collect()
    }

    /// What `rest` does after the statements `before` it, but for what is
    /// named.
    fn rest(
        &self,
        before: &[Statement<'a>],
        but: &BTreeSet<String>,
    ) -> Result<Vec<Statement<'a>>, String> {
        let script = Script {
            name: String::new(),
            statements: before.to_vec(),
        };
        let mut done = script.used(self.plan);
        let mut all = Vec::new();
        let objects: Vec<(&String, &String)> = self
            .known
            .iter()
            .filter_map(|(name, is)| match is {
                Is::Type(path) if self.plan.of(path).is_object() => Some((name, path)),
                _ => None,
            })
            .collect();
        for (name, _) in objects {
            let left = |call: &Call| !done.contains(&call.path) && !is_named(but, call);
            let tour = self.tour(name, &left)?;
            for statement in &tour {
                if let Statement::Tries(expr) = statement {
                    used(expr, self.plan, &mut done);
                }
            }
            all.extend(tour);
        }
        let area = self.plan.areas.iter().find(|area| area.name == self.area);
        let area = area.ok_or_else(|| format!("no area `{}`", self.area))?;
        for path in &area.types {
            let ty = self.plan.of(path);
            let left = |call: &Call| !done.contains(&call.path) && !is_named(but, call);
            let is_left = !done.contains(path) || self.calls_on(path).into_iter().any(left);
            if ty.is_object() || !ty.made || !is_left || but.contains(path) {
                continue;
            }
            all.extend(self.shows_but(path, &left)?);
        }
        let mut samples = Samples::new(self);
        for call in &area.calls {
            let is_left = !done.contains(&call.path) && !is_named(but, call);
            let of_value = call.owner.as_ref().is_some_and(|owner| {
                let ty = self.plan.of(owner);
                !ty.is_object() && ty.made
            });
            if !is_left || of_value || call.receiver != Receiver::None {
                continue;
            }
            let Some(args) = self.arguments(call, "", &mut samples) else {
                continue;
            };
            all.push(Statement::Tries(Expr {
                is: call.answer.clone(),
                what: What::Call(call, None, args),
            }));
        }
        for constant in &area.constants {
            if !done.contains(&constant.path) && !but.contains(&constant.path) {
                all.push(Statement::Show(Expr {
                    is: constant.is.clone(),
                    what: What::Constant(constant),
                }));
            }
        }
        Ok(all)
    }

    /// What `tour x` makes: each call on it that leaves it there, of those
    /// `wanted`.
    fn tour(
        &self,
        name: &str,
        wanted: &dyn Fn(&Call) -> bool,
    ) -> Result<Vec<Statement<'a>>, String> {
        let is = self.known.get(name).cloned();
        let is = is.ok_or_else(|| format!("no `{name}` is known"))?;
        let Is::Type(path) = &is else {
            return Err(format!("{is:?} has no calls"));
        };
        let keeps = |call: &&Call| match call.receiver {
            Receiver::None => false,
            Receiver::Consume => self.plan.of(path).clone,
            Receiver::Read | Receiver::Change => true,
        };
        let mut samples = Samples::new(self);
        let mut all = Vec::new();
        for call in self.calls_on(path).into_iter().filter(keeps) {
            if !wanted(call) {
                continue;
            }
            let Some(args) = self.arguments(call, name, &mut samples) else {
                continue;
            };
            let on = Expr {
                is: is.clone(),
                what: What::Var(name.to_string()),
            };
            all.push(Statement::Tries(Expr {
                is: call.answer.clone(),
                what: What::Call(call, Some(Box::new(on)), args),
            }));
        }
        Ok(all)
    }

    /// `every(T)`.
    fn every(&self, path: &str, samples: &mut Samples<'_, 'a>) -> Result<Expr<'a>, String> {
        let ty = self.plan.types.get(path);
        let ty = ty.ok_or_else(|| format!("no area has `{path}`"))?;
        let count = match &ty.shape {
            Shape::Plain(arms) | Shape::Arms(arms) => arms.len(),
            Shape::Struct(..) | Shape::Wraps(_) => 2,
            Shape::Object => return Err(format!("`{path}` is no value")),
        };
        // An arm that holds a live object the script has none of is left out.
        let is_missing = |ty: &Type, at: usize| match &ty.shape {
            Shape::Arms(arms) => arms.get(at).is_some_and(|arm| {
                let mut fields = arm.fields.iter();
                fields.any(|field| self.lacks(&field.is, &mut BTreeSet::new()))
            }),
            _ => false,
        };
        let all = (0..count).filter(|at| !is_missing(ty, *at));
        let all: Result<Vec<_>, String> = all.map(|at| samples.of(ty, at, 0)).collect();
        Ok(Expr {
            is: Is::List(Box::new(Is::Type(path.to_string()))),
            what: What::List(all?),
        })
    }

    /// A live object of the type that the script has and a value may hold a
    /// clone of, by its name.
    fn object(&self, ty: &Type) -> Option<&String> {
        let mut known = self.known.iter();
        let found = known.find(|(_, is)| matches!(is, Is::Type(path) if *path == ty.path));
        found.map(|(name, _)| name).filter(|_| ty.clone)
    }

    /// Whether a value of the kind holds a live object the script has none of,
    /// however it is made; `seen` are the types looked into.
    fn lacks(&self, is: &Is, seen: &mut BTreeSet<String>) -> bool {
        match is {
            Is::Tuple(all) => all.iter().any(|one| self.lacks(one, seen)),
            Is::Result(right, wrong) => self.lacks(right, seen) || self.lacks(wrong, seen),
            Is::Type(path) => {
                let ty = self.plan.of(path);
                match &ty.shape {
                    Shape::Object => self.object(ty).is_none(),
                    _ if !seen.insert(path.clone()) => false,
                    Shape::Struct(_, fields) => {
                        let mut fields = fields.iter();
                        fields.any(|field| self.lacks(&field.is, seen))
                    }
                    // One arm that can be made is enough.
                    Shape::Arms(arms) => arms.iter().all(|arm| {
                        let mut fields = arm.fields.iter();
                        fields.any(|field| self.lacks(&field.is, seen))
                    }),
                    Shape::Plain(_) | Shape::Wraps(_) => false,
                }
            }
            // What may be left out is.
            _ => false,
        }
    }

    /// `{ a: 1, b: 2, .. }`: the fields set, and whether the rest is the
    /// default's.
    fn fields(&mut self, known: &'a [Field], is: &Is) -> Result<(Set<'a>, Rest<'a>), String> {
        self.want("{")?;
        let mut set: Set<'a> = Vec::new();
        let mut rest = Rest::None;
        while !self.eat("}") {
            if self.eat("..") {
                rest = Rest::Default;
                if !self.eat("}") {
                    rest = Rest::Of(Box::new(self.expr(Some(is))?));
                    self.want("}")?;
                }
                break;
            }
            let name = match self.next() {
                Token::Word(name) | Token::Number(name) => name,
                other => return Err(format!("a field belongs where {other:?} stands")),
            };
            self.want(":")?;
            let field = known
                .iter()
                .find(|field| field.rust == name || field.name == name);
            let field = field.ok_or_else(|| format!("there is no field `{name}`"))?;
            set.push((field, self.expr(Some(&field.is))?));
            if !self.eat(",") {
                self.want("}")?;
                break;
            }
        }
        if matches!(rest, Rest::None) && set.len() != known.len() {
            return Err(format!("{} fields of {} are set", set.len(), known.len()));
        }
        Ok((sorted(set), rest))
    }
}

/// Whether a call is among those named, by its name or its path.
fn is_named(but: &BTreeSet<String>, call: &Call) -> bool {
    but.contains(&call.name) || but.contains(&call.path)
}

/// How deep a value of `every` goes before what may be left out is.
const DEEPEST: usize = 4;

/// The values `every` makes, each number and text in them another one.
struct Samples<'r, 'a> {
    reader: &'r Reader<'a>,
    told: i128,
}

impl<'r, 'a> Samples<'r, 'a> {
    fn new(reader: &'r Reader<'a>) -> Samples<'r, 'a> {
        Samples { reader, told: 0 }
    }

    /// The value `at` of a type: its arm of that place, or its struct.
    fn of(&mut self, ty: &'a Type, at: usize, depth: usize) -> Result<Expr<'a>, String> {
        if !ty.made {
            return Err(format!("a host cannot make a `{}`", ty.path));
        }
        let what = match &ty.shape {
            Shape::Plain(arms) | Shape::Arms(arms) => {
                let at = at % arms.len().max(1);
                // Far enough down, an arm that holds no other of its type.
                let ends = |arm: &Arm| {
                    let mut found = BTreeSet::new();
                    let fields = arm.fields.iter();
                    fields.for_each(|field| types(&field.is, self.reader.plan, &mut found));
                    !found.contains(&ty.path)
                };
                let is_whole = |arm: &Arm| {
                    let mut fields = arm.fields.iter();
                    !fields.any(|field| self.reader.lacks(&field.is, &mut BTreeSet::new()))
                };
                let at = match arms.iter().position(ends) {
                    Some(last) if depth > DEEPEST => last,
                    _ if arms.get(at).is_some_and(is_whole) => at,
                    _ => arms.iter().position(is_whole).unwrap_or(at),
                };
                let arm = arms.get(at);
                let arm = arm.ok_or_else(|| format!("`{}` has no arm", ty.path))?;
                What::Arm(ty, at, self.set(&arm.fields, at, depth)?)
            }
            Shape::Struct(_, fields) => What::Struct(ty, self.set(fields, at, depth)?, Rest::None),
            Shape::Wraps(whole) => {
                let call = self.reader.call(&whole.make);
                let call = call.ok_or_else(|| format!("no area has `{}`", whole.make))?;
                let of = call.args.first().map_or(&whole.is, |arg| &arg.is);
                // One that is not made of everything is made of something.
                let is_whole = !matches!(call.answer, Is::Option(_));
                let counts: &[_] = if is_whole { &[] } else { &[Some(2)] };
                let made = What::Call(call, None, vec![self.one(of, counts, at, depth)?]);
                match &call.answer {
                    is @ Is::Option(_) => What::Held(Box::new(Expr {
                        is: is.clone(),
                        what: made,
                    })),
                    _ => made,
                }
            }
            Shape::Object => match self.reader.object(ty) {
                Some(name) => What::Var(name.clone()),
                None => return Err(format!("the script has no `{}`", ty.path)),
            },
        };
        Ok(Expr {
            is: Is::Type(ty.path.clone()),
            what,
        })
    }

    fn set(&mut self, fields: &'a [Field], at: usize, depth: usize) -> Result<Set<'a>, String> {
        let one =
            |field: &'a Field| Ok((field, self.one(&field.is, &field.counts, at, depth + 1)?));
        fields.iter().map(one).collect::<Result<_, _>>().map(sorted)
    }

    /// One of the kind, whose lists have so many entries where `counts` says
    /// so of each, the outermost first.
    fn one(
        &mut self,
        is: &Is,
        counts: &[Option<usize>],
        at: usize,
        depth: usize,
    ) -> Result<Expr<'a>, String> {
        self.told += 1;
        let told = self.told;
        let (count, inside) = counts.split_first().unwrap_or((&None, &[]));
        let what = match is {
            Is::Bool => What::Bool(told % 2 == 1),
            Is::Int(8) => What::Int(-(told % 100)),
            Is::Int(_) => What::Int(-told),
            Is::Uint(8) => What::Int(told % 200),
            Is::Uint(_) | Is::Size => What::Int(told),
            // A quarter every real of the facade has, a small one too.
            Is::Real => What::Real(told as f64 - 0.25),
            Is::Char => What::Char(char::from(b'a' + (told % 26) as u8)),
            Is::Text => What::Text(format!("t{told}\u{e9}")),
            Is::Bytes => {
                let mut bytes = vec![(told % 200) as u8, 0, 255];
                bytes.resize(count.unwrap_or(bytes.len()), 7);
                What::Bytes(bytes)
            }
            Is::Option(_) if (at + depth) % 2 == 0 || depth > DEEPEST => What::None,
            Is::Option(of) if self.reader.lacks(of, &mut BTreeSet::new()) => What::None,
            Is::List(of) if self.reader.lacks(of, &mut BTreeSet::new()) && count.is_none() => {
                What::List(Vec::new())
            }
            Is::Option(of) => What::Some(Box::new(self.one(of, counts, at, depth + 1)?)),
            Is::List(_) if depth > DEEPEST && count.is_none() => What::List(Vec::new()),
            Is::List(of) => {
                let all = 0..count.unwrap_or(2);
                let each = all.map(|one| self.one(of, inside, at + one, depth + 1));
                What::List(each.collect::<Result<_, String>>()?)
            }
            Is::Tuple(all) => {
                let mut from = 0;
                let mut parts = Vec::new();
                for of in all {
                    let own = counts.get(from..).unwrap_or_default();
                    parts.push(self.one(of, own, at, depth + 1)?);
                    from += lists(of);
                }
                What::Tuple(parts)
            }
            Is::Type(path) => {
                let ty = self.reader.plan.of(path);
                return self.of(ty, at, depth + 1);
            }
            Is::Nothing | Is::Result(..) | Is::Function(..) => {
                return Err(format!("no script writes a {is:?}"));
            }
        };
        Ok(Expr {
            is: is.clone(),
            what,
        })
    }
}

/// How many lists a kind has in it, bytes among them.
fn lists(is: &Is) -> usize {
    match is {
        Is::Bytes => 1,
        Is::List(of) => 1 + lists(of),
        Is::Option(of) => lists(of),
        Is::Tuple(all) => all.iter().map(lists).sum(),
        Is::Result(right, wrong) => lists(right) + lists(wrong),
        _ => 0,
    }
}

/// Fields in the ledger's order.
fn sorted<'a>(mut set: Set<'a>) -> Set<'a> {
    set.sort_by_key(|(field, _)| field.place);
    set
}

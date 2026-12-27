//! What an example uses by name: its code, read with the facade's signatures
//! beside it.
//!
//! The reading follows the example's `use`s to the items they bring in, gives
//! each variable the type of what it is bound to and each call the answer its
//! signature has, and so tells whose call `page.text().lines()` is: the `len`
//! of a list is not the `len` of a type of the facade's. What an example does
//! with the standard library's types is in [`super::standard`].
//!
//! It is no compiler. A value whose type it cannot tell has its calls and
//! fields handed over by their names alone ([`Uses::calls`], [`Uses::fields`]),
//! and code it does not follow is passed over a token at a time.

use std::collections::{BTreeMap, BTreeSet};

use super::standard::{self, bare, known, unknown};
use crate::coverage::{items, use_leaves, RawItem, Source, Tok};
use crate::projection::read::{Arm, Call, Field, Form, Kind, Receiver, Surface, Written};
use crate::projection::types::{Name, Reader, Ty};

/// An example's code: its lines as rustdoc compiles them, and whether each is
/// shown to a reader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Code {
    pub lines: Vec<(bool, String)>,
}

impl Code {
    /// The lines of a fenced block: one that begins with `# ` is compiled and
    /// not shown, and `##` is a `#` of the code's own.
    #[must_use]
    pub fn of(lines: &[String]) -> Code {
        let each = lines.iter().map(|line| {
            let text = line.trim();
            if text.starts_with("##") {
                (true, line.replacen("##", "#", 1))
            } else if let Some(hidden) = text.strip_prefix("# ") {
                (false, hidden.to_string())
            } else if text == "#" {
                (false, String::new())
            } else {
                (true, line.clone())
            }
        });
        Code {
            lines: each.collect(),
        }
    }
}

/// What an example's code uses by name, each with whether a line that is shown
/// does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// Items of the facade, by their paths from its root, a field as
    /// `Type.field`: a type may have a method of that name too.
    pub items: BTreeMap<String, bool>,
    /// The calls of values whose type the reading cannot tell, by their names,
    /// and the fields read of such values.
    pub calls: BTreeMap<String, bool>,
    pub fields: BTreeMap<String, bool>,
    /// Whether it asserts anything.
    pub asserts: bool,
}

/// What each path into an engine crate names, by the path as an example writes
/// it, its crate's name first.
pub type Names = BTreeMap<String, Name>;

/// The macros that hold an example to what comes out of it.
const ASSERTIONS: [&str; 3] = ["assert", "assert_eq", "assert_ne"];

/// The marks between two operands, a longer one before those it begins with;
/// and `=>`, which ends an expression.
const OPERATORS: [&str; 31] = [
    "<<=", ">>=", "=>", "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "+=", "-=", "*=", "/=",
    "%=", "^=", "&=", "|=", "..", "=", "+", "-", "*", "/", "%", "^", "&", "|", "<", ">",
];

/// Those that answer whether something is so.
const COMPARISONS: [&str; 8] = ["==", "!=", "<=", ">=", "&&", "||", "<", ">"];

/// Reads an example.
#[must_use]
pub fn read(code: &Code, names: &Names, surface: &Surface) -> Uses {
    let mut text = String::new();
    let mut lines = Vec::new();
    for (is_shown, line) in &code.lines {
        lines.push((text.len(), *is_shown));
        text.push_str(line);
        text.push('\n');
    }
    let src = Source::new(&text);
    let is_shown = |offset: usize| {
        let after = lines.partition_point(|(from, _)| *from <= offset);
        after > 0 && lines[after - 1].1
    };
    let mut reading = Reading {
        src: &src,
        shown: src.toks.iter().map(|(at, _)| is_shown(*at)).collect(),
        names,
        surface,
        at: 0,
        to: src.toks.len(),
        scopes: Vec::new(),
        brought: BTreeMap::new(),
        globs: Vec::new(),
        functions: BTreeMap::new(),
        own: BTreeSet::new(),
        out: Uses::default(),
    };
    reading.scoped(Reading::statements);
    reading.out
}

/// What a path in an example names.
enum Named {
    /// An item of an engine crate, and the segments after it.
    Item(Name, Vec<String>),
    /// A function of the example's own, by its answer.
    Function(Option<Ty>),
    /// A type of the example's own.
    Own,
    /// Something of the standard library's, or nothing the reading knows.
    Other,
}

/// Where an expression ends besides at a `,`, a `;` or a closing bracket.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    /// Nowhere else.
    End,
    /// At a `{`, which after an `if`, a `match` or a loop begins its block and
    /// no literal of a struct.
    Block,
    /// There, and at a `&&` or a `||`, as the value of an `if let` does.
    Chain,
}

/// A path as it is written: its segments, the token of each, and the types its
/// last one is given.
struct Path {
    segments: Vec<String>,
    places: Vec<usize>,
    given: Vec<Ty>,
}

/// What a closure that stands as an argument takes, by the argument's place and
/// the types of those before it.
type Takes<'t> = &'t dyn Fn(usize, &[Option<Ty>]) -> Vec<Option<Ty>>;

struct Reading<'a> {
    src: &'a Source,
    /// Whether each token stands on a line that is shown.
    shown: Vec<bool>,
    names: &'a Names,
    surface: &'a Surface,
    at: usize,
    to: usize,
    /// The variables of each block round this place, by name.
    scopes: Vec<BTreeMap<String, Option<Ty>>>,
    /// What the `use`s bring in, by the name each has here.
    brought: BTreeMap<String, Vec<String>>,
    globs: Vec<Vec<String>>,
    /// The functions of the example's own, by name, with their answers.
    functions: BTreeMap<String, Option<Ty>>,
    /// The types of the example's own.
    own: BTreeSet<String>,
    out: Uses,
}

/// The arm `name` of the enum at `path`.
fn arm<'s>(surface: &'s Surface, path: &str, name: &str) -> Option<&'s Arm> {
    match &surface.types.get(path)?.kind {
        Kind::Enum(arms) => arms.iter().find(|arm| arm.name == name),
        _ => None,
    }
}

/// The fields of the struct at `path`.
fn fields<'s>(surface: &'s Surface, path: &str) -> &'s [Field] {
    match surface.types.get(path).map(|ty| &ty.kind) {
        Some(Kind::Struct { fields, .. }) => fields,
        _ => &[],
    }
}

/// The path and the arguments of a type, or of the trait a value is known by.
fn facade(ty: &Ty) -> Option<(&str, &[Ty])> {
    match ty {
        Ty::Path {
            name: Name::Facade(path),
            args,
        } => Some((path, args)),
        Ty::Bounds { all, .. } => all.iter().find_map(facade),
        _ => None,
    }
}

/// What a closure is given that stands for `ty`, one of the arguments of a call
/// with these `parameters`.
fn takes(ty: &Ty, parameters: &[(String, Vec<Ty>)]) -> Vec<Option<Ty>> {
    match bare(ty) {
        Ty::Call { args, .. } => args.iter().map(|arg| known(Some(bare(arg)))).collect(),
        Ty::Bounds { all, .. } => {
            let mut each = all.iter().map(|one| takes(one, parameters));
            each.find(|taken| !taken.is_empty()).unwrap_or_default()
        }
        Ty::Path {
            name: Name::Parameter(name),
            ..
        } => {
            let own = parameters.iter().filter(|(own, _)| *own == name);
            let mut each = own.flat_map(|(_, all)| all).map(|one| takes(one, &[]));
            each.find(|taken| !taken.is_empty()).unwrap_or_default()
        }
        other => other
            .std()
            .filter(|(name, _)| *name == "Option")
            .and_then(|(_, args)| args.first())
            .map(|of| takes(of, parameters))
            .unwrap_or_default(),
    }
}

impl<'a> Reading<'a> {
    // ---- tokens ------------------------------------------------------------

    fn is(&self, punct: char) -> bool {
        self.at < self.to && self.src.is(self.at, punct)
    }

    fn word(&self) -> Option<&'a str> {
        let src = self.src;
        (self.at < self.to).then(|| src.ident(self.at)).flatten()
    }

    fn eat(&mut self, punct: char) -> bool {
        let is = self.is(punct);
        self.at += usize::from(is);
        is
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let is = self.word() == Some(word);
        self.at += usize::from(is);
        is
    }

    /// Whether the marks of `mark` stand at `at`, with nothing between them.
    fn marks_at(&self, at: usize, mark: &str) -> bool {
        let offset = |at: usize| self.src.toks.get(at).map(|(offset, _)| *offset);
        let Some(begins) = offset(at) else {
            return false;
        };
        let mut each = mark.chars().enumerate();
        at + mark.len() <= self.to
            && each.all(|(place, punct)| {
                self.src.is(at + place, punct) && offset(at + place) == Some(begins + place)
            })
    }

    fn marks(&self, mark: &str) -> bool {
        self.marks_at(self.at, mark)
    }

    fn eat_marks(&mut self, mark: &str) -> bool {
        let is = self.marks(mark);
        self.at += if is { mark.len() } else { 0 };
        is
    }

    /// The first token from here on, outside every bracket, that `stops`.
    fn until(&self, stops: impl Fn(&Self, usize) -> bool) -> usize {
        let mut at = self.at;
        while at < self.to && !stops(self, at) {
            let opens = ['(', '[', '{'].iter().any(|open| self.src.is(at, *open));
            at = if opens {
                self.src.close(at, self.to)
            } else {
                at + 1
            };
        }
        at.min(self.to)
    }

    /// Whether the token at `at` is a `:` that is no part of a `::`.
    fn is_colon(&self, at: usize) -> bool {
        self.src.is(at, ':') && !self.src.is(at + 1, ':') && !(at > 0 && self.src.is(at - 1, ':'))
    }

    /// Whether the token at `at` is the `=` of a binding.
    fn is_binding(&self, at: usize) -> bool {
        self.src.is(at, '=')
            && !self.marks_at(at, "=>")
            && !(at > 0 && (self.src.is(at - 1, '.') || self.src.is(at - 1, '=')))
    }

    /// Reads the tokens `from..to` and comes back to where it was.
    fn within<T>(&mut self, (from, to): (usize, usize), read: impl FnOnce(&mut Self) -> T) -> T {
        let back = (self.at, self.to);
        (self.at, self.to) = (from, to.max(from));
        let out = read(self);
        (self.at, self.to) = back;
        out
    }

    /// Reads what is in the bracket that is next, and passes it.
    fn inside<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        let close = self.src.close(self.at, self.to);
        let out = self.within((self.at + 1, close.saturating_sub(1)), read);
        self.at = close;
        out
    }

    /// Reads up to the end with `read`, a part at a time.
    fn each(&mut self, mut read: impl FnMut(&mut Self)) {
        while self.at < self.to {
            let from = self.at;
            read(self);
            self.at += usize::from(self.at == from);
        }
    }

    /// Reads with variables of its own.
    fn scoped<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(BTreeMap::new());
        let out = read(self);
        self.scopes.pop();
        out
    }

    // ---- what is found -----------------------------------------------------

    fn is_shown(&self, place: usize) -> bool {
        self.shown.get(place).copied().unwrap_or(false)
    }

    /// Notes that the token at `place` uses the item at `path`.
    fn note(&mut self, path: &str, place: usize) {
        let is_shown = self.is_shown(place);
        *self.out.items.entry(path.to_string()).or_default() |= is_shown;
    }

    /// Notes the type of the value that stands at `place` by a name.
    fn note_value(&mut self, ty: Option<&Ty>, place: usize) {
        if let Some((path, _)) = ty.and_then(facade) {
            self.note(path, place);
        }
    }

    /// Notes a call of `name` on a value whose type is not told.
    fn note_call(&mut self, name: &str, place: usize) {
        let is_shown = self.is_shown(place);
        *self.out.calls.entry(name.to_string()).or_default() |= is_shown;
    }

    /// Notes that the field `name` of such a value is read.
    fn note_field(&mut self, name: &str, place: usize) {
        let is_shown = self.is_shown(place);
        *self.out.fields.entry(name.to_string()).or_default() |= is_shown;
    }

    /// The type of the variable `name`, where there is one.
    fn variable(&self, name: &str) -> Option<Option<Ty>> {
        let mut scopes = self.scopes.iter().rev();
        scopes.find_map(|scope| scope.get(name).cloned())
    }

    fn bind(&mut self, name: &str, ty: Option<Ty>) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), known(ty));
        }
    }

    // ---- names -------------------------------------------------------------

    /// What the path `segments` names.
    fn named(&self, segments: &[String]) -> Named {
        let Some(first) = segments.first() else {
            return Named::Other;
        };
        if let ([_], Some(answer)) = (segments, self.functions.get(first)) {
            return Named::Function(answer.clone());
        }
        if self.own.contains(first) {
            return Named::Own;
        }
        if let Some((name, rest)) = self.item(&self.whole(segments)) {
            return Named::Item(name, rest);
        }
        for glob in &self.globs {
            let mut whole = glob.clone();
            whole.extend_from_slice(segments);
            let Some((name, rest)) = self.item(&whole) else {
                continue;
            };
            // A glob of an enum brings its arms in, and nothing else is there
            // for being asked of it.
            let is_arm = matches!((&name, rest.first()), (Name::Facade(path), Some(name))
                if arm(self.surface, path, name).is_some());
            if rest.len() < segments.len() || is_arm {
                return Named::Item(name, rest);
            }
        }
        Named::Other
    }

    /// The path `segments` with what a `use` brings its first name in by.
    fn whole(&self, segments: &[String]) -> Vec<String> {
        let mut whole = segments.to_vec();
        if let Some(full) = segments.first().and_then(|first| self.brought.get(first)) {
            whole.splice(..1, full.iter().cloned());
        }
        whole
    }

    /// The item that the longest part of `whole` names, and what is after it.
    fn item(&self, whole: &[String]) -> Option<(Name, Vec<String>)> {
        (2..=whole.len()).rev().find_map(|len| {
            let name = self.names.get(&whole[..len].join("::"))?;
            Some((name.clone(), whole[len..].to_vec()))
        })
    }

    /// The type that is next, passed.
    fn ty(&mut self) -> Option<Ty> {
        let place = self.at;
        let mut reader = Reader::new(self.src, self.at, self.to);
        let written = reader.ty();
        self.at = reader.at.max(self.at);
        let written = written?;
        self.mentions((place, self.at));
        known(Some(bare(&self.resolved(&written))))
    }

    /// The type `written` with each name in it resolved.
    fn resolved(&self, written: &Ty) -> Ty {
        written.with(&|ty| {
            let Ty::Path {
                name: Name::Written(segments),
                args,
            } = ty
            else {
                return None;
            };
            let args = args.clone();
            Some(match self.named(segments) {
                Named::Item(Name::Facade(path), rest) if rest.is_empty() => {
                    match self.surface.types.get(&path).map(|own| &own.kind) {
                        Some(Kind::Alias(of)) => of.clone(),
                        _ => Ty::Path {
                            name: Name::Facade(path),
                            args,
                        },
                    }
                }
                Named::Item(name, rest) if rest.is_empty() => Ty::Path { name, args },
                Named::Other if *segments != ["_"] => Ty::Path {
                    name: Name::Std(segments.last().cloned().unwrap_or_default()),
                    args,
                },
                // Its own, which has nothing of the facade's.
                Named::Own => Ty::Path {
                    name: Name::Inner(String::new(), segments.join("::")),
                    args,
                },
                _ => unknown(),
            })
        })
    }

    /// Notes every type and constant of the facade's that `from..to` names.
    fn mentions(&mut self, (from, to): (usize, usize)) {
        self.within((from, to), |own| {
            own.each(|own| {
                let is_member = own.at > from && own.src.is(own.at - 1, '.');
                if own.word().is_none() || is_member {
                    own.at += 1;
                    return;
                }
                let place = own.at;
                let mut segments = Vec::new();
                while let Some(word) = own.word() {
                    segments.push(word.to_string());
                    own.at += 1;
                    if !(own.marks("::") && own.src.ident(own.at + 2).is_some()) {
                        break;
                    }
                    own.at += 2;
                }
                if let Named::Item(Name::Facade(path), _) = own.named(&segments) {
                    own.note(&path, place);
                }
            });
        });
    }

    // ---- statements --------------------------------------------------------

    /// The statements up to the end, and the type of the value they leave.
    fn statements(&mut self) -> Option<Ty> {
        // What a block has of its own is there from its beginning on.
        let own = items(self.src, self.at, self.to);
        for item in &own {
            self.brings_uses(item);
        }
        for item in &own {
            self.brings(item);
        }
        let mut left = None;
        self.each(|own| left = own.statement());
        left
    }

    /// The names that `item`, a `use`, brings in.
    fn brings_uses(&mut self, item: &RawItem) {
        if item.keyword != "use" {
            return;
        }
        for leaf in use_leaves(self.src, item.head.0, item.head.1) {
            let mut name = leaf.name().unwrap_or_default().to_string();
            let mut path = leaf.path;
            if leaf.glob {
                self.globs.push(path);
                continue;
            }
            // `a::{self, B}` is `a` too.
            if path.last().is_some_and(|last| last == "self") {
                path.pop();
                if name == "self" {
                    name = path.last().cloned().unwrap_or_default();
                }
            }
            self.brought.insert(name, path);
        }
    }

    /// The function or the type that `item` adds to its block.
    fn brings(&mut self, item: &RawItem) {
        let Some(name) = &item.name else { return };
        match item.keyword.as_str() {
            "fn" => {
                let mut reader = Reader::new(self.src, item.head.0 + 1, item.head.1);
                reader.skip_generics();
                reader.at = self.src.close(reader.at, item.head.1);
                let written = if reader.eat_arrow() {
                    reader.ty()
                } else {
                    Some(Ty::unit())
                };
                let answer = written.map(|ty| bare(&self.resolved(&ty)));
                self.functions.insert(name.clone(), known(answer));
            }
            "struct" | "enum" | "union" | "trait" | "type" => {
                self.own.insert(name.clone());
            }
            _ => {}
        }
    }

    fn attributes(&mut self) {
        while self.is('#') {
            let open = self.at + 1 + usize::from(self.src.is(self.at + 1, '!'));
            if !self.src.is(open, '[') {
                return;
            }
            self.at = self.src.close(open, self.to);
        }
    }

    /// The next statement, and the type of its value where no `;` ends it.
    fn statement(&mut self) -> Option<Ty> {
        self.attributes();
        if self.eat(';') {
            return None;
        }
        let word = self.word().unwrap_or_default();
        let next = self.src.ident(self.at + 1).unwrap_or_default();
        let is_item = match word {
            "use" | "pub" | "fn" | "struct" | "enum" | "union" | "trait" | "impl" | "mod"
            | "static" | "type" | "extern" | "macro_rules" => true,
            "const" => !self.src.is(self.at + 1, '{'),
            "async" | "unsafe" => matches!(next, "fn" | "impl" | "extern"),
            _ => false,
        };
        if is_item {
            self.own_item();
            return None;
        }
        if word == "let" {
            self.binding();
            return None;
        }
        let is_block =
            self.is('{') || matches!(word, "if" | "match" | "for" | "while" | "loop" | "unsafe");
        let ty = if is_block {
            // What follows its brace begins a statement, but for a call of it.
            let ty = self.primary(Until::End);
            if self.is('?') || (self.is('.') && !self.marks("..")) {
                let ty = self.after(ty);
                self.goes_on(ty, Until::End)
            } else {
                ty
            }
        } else {
            self.expression(Until::End)
        };
        if self.eat(';') {
            None
        } else {
            ty
        }
    }

    /// `let pattern: T = value else { … };`.
    fn binding(&mut self) {
        self.at += 1;
        let end =
            self.until(|own, at| own.is_colon(at) || own.is_binding(at) || own.src.is(at, ';'));
        let pattern = (self.at, end);
        self.at = end;
        let asked = if self.eat(':') { self.ty() } else { None };
        let value = if self.eat('=') {
            self.expression(Until::End)
        } else {
            None
        };
        if self.eat_word("else") {
            self.block();
        }
        self.eat(';');
        let ty = standard::filled(asked, value);
        self.pattern(pattern, ty.as_ref());
    }

    /// An item of the example's own: what it names, and what its functions do.
    fn own_item(&mut self) {
        let Some(item) = items(self.src, self.at, self.to).into_iter().next() else {
            return;
        };
        let end = item.body.map_or(item.head.1, |(_, to)| to);
        match item.keyword.as_str() {
            "use" => {}
            "fn" => self.function(&item),
            "impl" => {
                self.mentions(item.head);
                let body = item.body.unwrap_or((end, end));
                for inner in items(self.src, body.0, body.1) {
                    if inner.keyword == "fn" {
                        self.function(&inner);
                    } else {
                        self.mentions(inner.head);
                    }
                }
            }
            "mod" => {
                let body = item.body.unwrap_or((end, end));
                self.within(body, |own| own.scoped(Reading::statements));
            }
            "const" | "static" => {
                let bound = self.within(item.head, |own| {
                    own.eat_word("mut");
                    let name = own.word()?.to_string();
                    own.at += 1;
                    let ty = if own.eat(':') { own.ty() } else { None };
                    if own.eat('=') {
                        own.expression(Until::End);
                    }
                    Some((name, ty))
                });
                if let Some((name, ty)) = bound {
                    self.bind(&name, ty);
                }
            }
            _ => {
                self.mentions(item.head);
                self.mentions(item.body.unwrap_or((end, end)));
            }
        }
        self.at = (end + 1).min(self.to);
    }

    /// A function of the example's own: its parameters, and its body.
    fn function(&mut self, item: &RawItem) {
        let mut reader = Reader::new(self.src, item.head.0 + 1, item.head.1);
        reader.skip_generics();
        let open = reader.at;
        let close = self.src.close(open, item.head.1);
        self.scoped(|own| {
            own.within((open + 1, close.saturating_sub(1)), |own| {
                own.each(|own| {
                    own.attributes();
                    let end = own.until(|own, at| own.is_colon(at) || own.src.is(at, ','));
                    let pattern = (own.at, end);
                    own.at = end;
                    if own.eat(':') {
                        let ty = own.ty();
                        own.pattern(pattern, ty.as_ref());
                    }
                    own.eat(',');
                });
            });
            own.mentions((close, item.head.1));
            if let Some(body) = item.body {
                own.within(body, Reading::statements);
            }
        });
    }

    fn block(&mut self) -> Option<Ty> {
        if !self.is('{') {
            return None;
        }
        self.inside(|own| own.scoped(Reading::statements))
    }

    // ---- patterns ----------------------------------------------------------

    /// Binds what the pattern `range` names in a value of `ty`.
    fn pattern(&mut self, range: (usize, usize), ty: Option<&Ty>) {
        self.within(range, |own| {
            own.each(|own| {
                own.eat('|');
                own.one_pattern(ty);
            });
        });
    }

    /// The patterns between the brackets that are next, the value at each
    /// place of the type `types` has there.
    fn patterns(&mut self, types: &[Option<Ty>]) {
        self.inside(|own| {
            let mut place = 0;
            own.each(|own| {
                let end = own.until(|own, at| own.src.is(at, ','));
                let ty = types.get(place).cloned().flatten();
                own.pattern((own.at, end), ty.as_ref());
                own.at = end;
                own.eat(',');
                place += 1;
            });
        });
    }

    fn one_pattern(&mut self, ty: Option<&Ty>) {
        while self.eat('&') || self.eat_word("ref") || self.eat_word("mut") {}
        if self.is('(') {
            let parts = match ty {
                Some(Ty::Tuple(parts)) => parts.iter().map(|ty| known(Some(bare(ty)))).collect(),
                _ => Vec::new(),
            };
            return self.patterns(&parts);
        }
        if self.is('[') {
            let of = ty.and_then(standard::element);
            let count = self.src.close(self.at, self.to) - self.at;
            return self.patterns(&vec![of; count]);
        }
        let is_name = self.word().is_some_and(|word| {
            word != "_" && !word.starts_with(|first: char| first.is_ascii_digit())
        });
        if !is_name || self.literal().is_some() {
            // A number, a text, a range of them or what is left out.
            self.at = self.until(|own, at| own.src.is(at, '|') || own.src.is(at, ','));
            return;
        }
        let path = self.path_words();
        let has_parts = self.is('(') || self.is('{');
        let named = self.named(&path.segments);
        if let ([name], false, Named::Other) = (&path.segments[..], has_parts, &named) {
            if !matches!(name.as_str(), "None" | "true" | "false") {
                self.bind(name, ty.cloned());
                self.eat('@');
            }
            return;
        }
        let place = |after: usize| {
            let at = path.places.len().saturating_sub(after + 1);
            path.places.get(at).copied().unwrap_or_default()
        };
        match named {
            Named::Item(Name::Facade(item), rest) => {
                self.note(&item, place(rest.len()));
                match rest.first() {
                    Some(name) => {
                        self.note(&format!("{item}::{name}"), place(rest.len() - 1));
                        let own = arm(self.surface, &item, name).map(|arm| &arm.fields[..]);
                        self.parts(None, own.unwrap_or_default());
                    }
                    None => self.parts(Some(&item), fields(self.surface, &item)),
                }
            }
            _ => {
                let of = match path.segments.last().map(String::as_str) {
                    Some("Some" | "Ok") => ty.and_then(standard::held),
                    Some("Err") => ty.and_then(standard::fault),
                    _ => None,
                };
                if self.is('(') {
                    self.patterns(&[of]);
                } else {
                    self.parts(None, &[]);
                }
            }
        }
    }

    /// What a pattern takes of a struct's or an arm's `fields`, `(a, b)` or
    /// `{ a, b: c }`; `of` is the struct's path, whose fields are items.
    fn parts(&mut self, of: Option<&str>, fields: &[Field]) {
        if self.is('(') {
            let types: Vec<Option<Ty>> = fields.iter().map(told).collect();
            return self.patterns(&types);
        }
        if !self.is('{') {
            return;
        }
        self.inside(|own| {
            own.each(|own| {
                own.attributes();
                while own.eat_word("ref") || own.eat_word("mut") {}
                let place = own.at;
                let Some(name) = own.word() else { return };
                own.at += 1;
                if let Some(of) = of {
                    own.note(&format!("{of}.{name}"), place);
                }
                let ty = fields.iter().find(|field| field.name == name);
                let ty = ty.and_then(told);
                if own.eat(':') {
                    let end = own.until(|own, at| own.src.is(at, ','));
                    own.pattern((own.at, end), ty.as_ref());
                    own.at = end;
                } else {
                    own.bind(name, ty);
                }
                own.eat(',');
            });
        });
    }

    // ---- expressions -------------------------------------------------------

    fn expression(&mut self, until: Until) -> Option<Ty> {
        let ty = self.operand(until);
        self.goes_on(ty, until)
    }

    /// The operators and operands after a value of `ty`, and the type of all.
    fn goes_on(&mut self, mut ty: Option<Ty>, until: Until) -> Option<Ty> {
        loop {
            if self.eat_word("as") {
                ty = self.ty();
                continue;
            }
            let found = OPERATORS.iter().find(|mark| self.marks(mark));
            let Some(mark) = found.filter(|mark| **mark != "=>") else {
                return ty;
            };
            if until == Until::Chain && matches!(*mark, "&&" | "||") {
                return ty;
            }
            self.at += mark.len();
            if *mark == ".." {
                self.eat('=');
                if self.begins_operand(until) {
                    self.expression(until);
                }
                return Some(standard::each(standard::number()));
            }
            let next = self.operand(until);
            ty = if COMPARISONS.contains(mark) {
                Some(standard::boolean())
            } else if mark.ends_with('=') {
                None
            } else {
                ty.or(next)
            };
        }
    }

    fn begins_operand(&self, until: Until) -> bool {
        match self.src.toks.get(self.at).filter(|_| self.at < self.to) {
            Some((_, Tok::Ident(word))) => !matches!(word.as_str(), "as" | "else"),
            Some((_, Tok::Punct('{'))) => until == Until::End,
            Some((_, Tok::Punct(mark))) => "([&*!-|\"'<".contains(*mark),
            None => false,
        }
    }

    fn operand(&mut self, until: Until) -> Option<Ty> {
        self.attributes();
        while self.eat('&') || self.eat('*') || self.eat('!') || self.eat('-') {
            self.eat_word("mut");
        }
        if self.eat_marks("..") {
            self.eat('=');
            if self.begins_operand(until) {
                self.expression(until);
            }
            return Some(standard::each(standard::number()));
        }
        let ty = self.primary(until);
        self.after(ty)
    }

    /// A text, a byte string, a character or a number.
    fn literal(&mut self) -> Option<Ty> {
        if self.is('"') {
            self.at += 2;
            return Some(standard::text());
        }
        if self.is('\'') && self.src.is(self.at + 1, '\'') {
            self.at += 2;
            return Some(standard::letter());
        }
        let word = self.word()?;
        if word.starts_with(|first: char| first.is_ascii_digit()) {
            self.at += 1;
            // `1.5`, and the `1.` that no name follows.
            if self.is('.') && !self.marks("..") {
                let next = self.src.ident(self.at + 1).unwrap_or_default();
                if next.starts_with(|first: char| first.is_ascii_digit()) {
                    self.at += 2;
                } else if next.is_empty() {
                    self.at += 1;
                }
            }
            return Some(standard::number());
        }
        // `b"…"`, `r#"…"#`: the quotes stand, and what is in them does not.
        if !matches!(word, "b" | "c" | "r" | "br" | "cr") {
            return None;
        }
        let mut quote = self.at + 1;
        while self.src.is(quote, '#') {
            quote += 1;
        }
        let hashes = quote - self.at - 1;
        let is_text = self.src.is(quote, '"') && self.src.is(quote + 1, '"');
        let is_letter = word == "b" && self.src.is(quote, '\'') && self.src.is(quote + 1, '\'');
        if !is_text && !is_letter {
            return None;
        }
        self.at = quote + 2 + hashes;
        Some(match word {
            "b" | "br" if is_text => standard::bytes(),
            "b" => standard::number(),
            _ => standard::text(),
        })
    }

    fn primary(&mut self, until: Until) -> Option<Ty> {
        if let Some(ty) = self.literal() {
            return Some(ty);
        }
        if self.eat('\'') {
            // The label of a loop.
            self.at += 1;
            self.eat(':');
            return self.primary(until);
        }
        if self.is('(') {
            let mut all = Vec::new();
            let mut commas = 0;
            self.inside(|own| {
                own.each(|own| {
                    all.push(own.expression(Until::End));
                    commas += usize::from(own.eat(','));
                });
            });
            return if all.len() == 1 && commas == 0 {
                all.remove(0)
            } else {
                let each = all.into_iter().map(|ty| ty.unwrap_or_else(unknown));
                Some(Ty::Tuple(each.collect()))
            };
        }
        if self.is('[') {
            return Some(standard::list(self.elements().unwrap_or_else(unknown)));
        }
        if self.is('{') {
            return self.block();
        }
        if self.is('|') {
            return self.closure(&[]);
        }
        if self.is('<') {
            // `<T as Trait>::name`.
            let from = self.at;
            let mut reader = Reader::new(self.src, self.at, self.to);
            reader.skip_generics();
            self.at = reader.at;
            self.mentions((from, self.at));
            while self.eat_marks("::") {
                self.at += 1;
            }
            return None;
        }
        match self.word()? {
            "if" => self.conditional(),
            "match" => self.matched(),
            "for" => {
                self.at += 1;
                let end = self.until(|own, at| own.src.ident(at) == Some("in"));
                let pattern = (self.at, end);
                self.at = end + 1;
                let ty = self.expression(Until::Block);
                let of = ty.and_then(|ty| self.element(&ty));
                self.scoped(|own| {
                    own.pattern(pattern, of.as_ref());
                    own.block();
                });
                None
            }
            "while" => {
                self.at += 1;
                self.scoped(|own| {
                    own.expression(Until::Block);
                    own.block();
                });
                None
            }
            "loop" | "unsafe" | "async" | "const" => {
                self.at += 1;
                if self.word() == Some("move") && self.src.is(self.at + 1, '{') {
                    self.at += 1;
                }
                self.block()
            }
            "move" => self.closure(&[]),
            "let" => {
                self.at += 1;
                let end = self.until(Reading::is_binding);
                let pattern = (self.at, end);
                self.at = end + 1;
                let ty = self.expression(Until::Chain);
                self.pattern(pattern, ty.as_ref());
                Some(standard::boolean())
            }
            "return" | "break" | "continue" => {
                self.at += 1;
                if self.eat('\'') {
                    self.at += 1;
                }
                if self.begins_operand(until) {
                    self.expression(until);
                }
                None
            }
            "true" | "false" => {
                self.at += 1;
                Some(standard::boolean())
            }
            _ => self.path(until),
        }
    }

    /// What the bracket that is next lists, `[a, b]` or `[a; 2]`: the type of
    /// the first whose type is told.
    fn elements(&mut self) -> Option<Ty> {
        let mut of = None;
        self.inside(|own| {
            let mut is_count = false;
            own.each(|own| {
                let ty = own.expression(Until::End);
                if of.is_none() && !is_count {
                    of = ty;
                }
                own.eat(',');
                is_count = own.eat(';');
            });
        });
        of
    }

    /// What a loop over a value of `ty` is given each time round.
    fn element(&self, ty: &Ty) -> Option<Ty> {
        match facade(ty) {
            Some((path, _)) => self.steps(path),
            None => standard::element(ty),
        }
    }

    /// What the type at `path` gives as an iterator.
    fn steps(&self, path: &str) -> Option<Ty> {
        let next = self.surface.calls.get(&format!("{path}::next"))?;
        let next = Some(next).filter(|next| next.written == Written::Step)?;
        standard::held(&next.answer)
    }

    fn conditional(&mut self) -> Option<Ty> {
        self.at += 1;
        let first = self.scoped(|own| {
            own.expression(Until::Block);
            own.block()
        });
        let mut second = None;
        if self.eat_word("else") {
            second = if self.word() == Some("if") {
                self.conditional()
            } else {
                self.block()
            };
        }
        first.or(second)
    }

    fn matched(&mut self) -> Option<Ty> {
        self.at += 1;
        let ty = self.expression(Until::Block);
        if !self.is('{') {
            return None;
        }
        let mut answer = None;
        self.inside(|own| {
            own.each(|own| {
                own.attributes();
                let end =
                    own.until(|own, at| own.marks_at(at, "=>") || own.src.ident(at) == Some("if"));
                let one = own.scoped(|own| {
                    own.pattern((own.at, end), ty.as_ref());
                    own.at = end;
                    if own.eat_word("if") {
                        own.expression(Until::End);
                    }
                    own.eat_marks("=>");
                    let ty = own.expression(Until::End);
                    own.eat(',');
                    ty
                });
                answer = answer.take().or(one);
            });
        });
        answer
    }

    /// `move |a, b: T| value`, whose parameters are `given` where it does not
    /// say what they are.
    fn closure(&mut self, given: &[Option<Ty>]) -> Option<Ty> {
        self.eat_word("move");
        let answer = self.scoped(|own| {
            if !own.eat_marks("||") {
                own.eat('|');
                let end = own.until(|own, at| own.src.is(at, '|'));
                let mut place = 0;
                own.within((own.at, end), |own| {
                    own.each(|own| {
                        let end = own.until(|own, at| own.is_colon(at) || own.src.is(at, ','));
                        let pattern = (own.at, end);
                        own.at = end;
                        let ty = if own.eat(':') {
                            own.ty()
                        } else {
                            given.get(place).cloned().flatten()
                        };
                        own.pattern(pattern, ty.as_ref());
                        own.eat(',');
                        place += 1;
                    });
                });
                own.at = (end + 1).min(own.to);
            }
            if own.eat_marks("->") {
                own.ty();
            }
            own.expression(Until::End)
        });
        Some(Ty::Call {
            args: Vec::new(),
            answer: Box::new(answer.unwrap_or_else(unknown)),
        })
    }

    // ---- paths -------------------------------------------------------------

    /// The path that is next, passed: `a::b::<T>`.
    fn path_words(&mut self) -> Path {
        let mut path = Path {
            segments: Vec::new(),
            places: Vec::new(),
            given: Vec::new(),
        };
        while let Some(word) = self.word() {
            path.segments.push(word.to_string());
            path.places.push(self.at);
            self.at += 1;
            if !self.marks("::") {
                break;
            }
            if self.src.is(self.at + 2, '<') {
                self.at += 2;
                path.given = self.given_types();
                if !self.marks("::") {
                    break;
                }
            }
            self.at += 2;
        }
        path
    }

    /// The types in the `<…>` that is next.
    fn given_types(&mut self) -> Vec<Ty> {
        let from = self.at + 1;
        let mut reader = Reader::new(self.src, self.at, self.to);
        reader.skip_generics();
        let close = reader.at;
        let mut all = Vec::new();
        self.within((from, close.saturating_sub(1)), |own| {
            own.each(|own| {
                all.push(own.ty().unwrap_or_else(unknown));
                own.eat(',');
            });
        });
        self.at = close;
        all
    }

    fn path(&mut self, until: Until) -> Option<Ty> {
        let path = self.path_words();
        let opens = ['(', '[', '{'];
        if self.is('!') && opens.iter().any(|open| self.src.is(self.at + 1, *open)) {
            self.at += 1;
            return self.invoked(path.segments.last().map_or("", String::as_str));
        }
        if let ([name], [place]) = (&path.segments[..], &path.places[..]) {
            if let Some(ty) = self.variable(name) {
                self.note_value(ty.as_ref(), *place);
                return ty;
            }
        }
        match self.named(&path.segments) {
            Named::Function(answer) => {
                if self.is('(') {
                    self.arguments(&|_, _| Vec::new());
                    return answer;
                }
                Some(Ty::Call {
                    args: Vec::new(),
                    answer: Box::new(answer.unwrap_or_else(unknown)),
                })
            }
            Named::Own => {
                self.made(None, &[], until);
                Some(Ty::Path {
                    name: Name::Inner(String::new(), path.segments.join("::")),
                    args: Vec::new(),
                })
            }
            Named::Item(Name::Facade(item), rest) => self.used(&item, &rest, &path, until),
            Named::Item(name, rest) => {
                self.made(None, &[], until);
                // A type below the facade: what it makes of itself is of it.
                let is_own = matches!(
                    rest.first().map(String::as_str),
                    None | Some("new" | "default")
                );
                is_own.then_some(Ty::Path {
                    name,
                    args: Vec::new(),
                })
            }
            Named::Other => {
                let args = if self.is('(') {
                    self.arguments(&|_, _| Vec::new())
                } else {
                    self.made(None, &[], until);
                    Vec::new()
                };
                standard::function(&self.whole(&path.segments), &args)
            }
        }
    }

    /// The facade's item at `item`, and what `rest` names of it.
    fn used(&mut self, item: &str, rest: &[String], path: &Path, until: Until) -> Option<Ty> {
        let place = |after: usize| {
            let at = path.places.len().saturating_sub(after + 1);
            path.places.get(at).copied().unwrap_or_default()
        };
        let surface = self.surface;
        self.note(item, place(rest.len()));
        if let Some(call) = surface.calls.get(item) {
            return self.called(call, false, None);
        }
        if let Some(constant) = surface.constants.get(item) {
            return known(Some(bare(&constant.ty)));
        }
        let own = Ty::Path {
            name: Name::Facade(item.to_string()),
            args: path.given.clone(),
        };
        let Some(name) = rest.first() else {
            if let Some(Kind::Alias(of)) = surface.types.get(item).map(|ty| &ty.kind) {
                self.made(None, &[], until);
                return known(Some(bare(of)));
            }
            self.made(Some(item), fields(surface, item), until);
            return Some(own);
        };
        let full = format!("{item}::{name}");
        let at = place(rest.len() - 1);
        if let Some(arm) = arm(surface, item, name) {
            self.note(&full, at);
            self.made(None, &arm.fields, until);
            return Some(own);
        }
        if let Some(call) = surface.calls.get(&full) {
            self.note(&full, at);
            return self.called(call, true, Some((item, &path.given)));
        }
        if let Some((by, call)) = self.by_trait(item, name) {
            self.note(&by, at);
            let answer = self.called(call, true, None);
            return answer.map(|ty| of_type(&ty, &by, &own));
        }
        if self.is('(') {
            self.arguments(&|_, _| Vec::new());
        }
        // What the standard library's traits have a type make.
        match name.as_str() {
            "default" | "from" | "clone" | "from_iter" => Some(own),
            "try_from" | "from_str" => Some(standard::outcome(own, unknown())),
            _ => None,
        }
    }

    /// The trait of the facade's, and its call `name`, that the type at `path`
    /// has: one of those it implements, or one the example brings in.
    fn by_trait(&self, path: &str, name: &str) -> Option<(String, &'a Call)> {
        let surface = self.surface;
        let own = surface.types.get(path);
        surface.asked.iter().find_map(|(by, calls)| {
            let call = calls.iter().find(|call| call.name == name)?;
            let last = by.rsplit("::").next().unwrap_or(by);
            let is_its = path == by || own.is_some_and(|own| own.traits.contains(last));
            // By its name, or by a glob of the module it is in.
            let globs = self.globs.iter().map(|glob| {
                let mut whole = glob.clone();
                whole.push(last.to_string());
                whole
            });
            let mut brought = self.brought.values().cloned().chain(globs);
            let is_here = brought.any(|full| {
                let item = self.item(&full);
                matches!(item, Some((Name::Facade(item), rest)) if rest.is_empty() && item == *by)
            });
            (is_its || is_here).then(|| (by.clone(), call))
        })
    }

    /// What is made of a type or an arm with these `fields`, where a value of it
    /// is written out: `(a, b)`, or `{ a, b: c }`, the fields of the struct at
    /// `of` being items.
    fn made(&mut self, of: Option<&str>, fields: &[Field], until: Until) {
        if self.is('(') {
            let parameters = |at: usize| fields.get(at).map(|field| takes(&field.ty, &[]));
            self.arguments(&|at, _| parameters(at).unwrap_or_default());
            return;
        }
        if !self.is('{') || until != Until::End {
            return;
        }
        self.inside(|own| {
            own.each(|own| {
                own.attributes();
                if own.eat_marks("..") {
                    own.expression(Until::End);
                    return;
                }
                let place = own.at;
                let Some(name) = own.word() else { return };
                own.at += 1;
                if let Some(of) = of {
                    own.note(&format!("{of}.{name}"), place);
                }
                if own.eat(':') {
                    let field = fields.iter().find(|field| field.name == name);
                    let given = field.map(|field| takes(&field.ty, &[]));
                    own.argument(&given.unwrap_or_default());
                } else if let Some(ty) = own.variable(name) {
                    own.note_value(ty.as_ref(), place);
                }
                own.eat(',');
            });
        });
    }

    // ---- calls -------------------------------------------------------------

    /// An argument, a closure among them given `given`.
    fn argument(&mut self, given: &[Option<Ty>]) -> Option<Ty> {
        if self.is('|') || self.word() == Some("move") {
            self.closure(given)
        } else {
            self.expression(Until::End)
        }
    }

    /// The types of the arguments in the bracket that is next.
    fn arguments(&mut self, takes: Takes<'_>) -> Vec<Option<Ty>> {
        let mut all = Vec::new();
        self.inside(|own| {
            own.each(|own| {
                let given = takes(all.len(), &all);
                all.push(own.argument(&given));
                own.eat(',');
                own.eat(';');
            });
        });
        all
    }

    /// The answer of `call`, whose arguments are next; one written by its path
    /// is given its receiver first, and `of` is the type it is of with what that
    /// one is given.
    fn called(&mut self, call: &Call, by_path: bool, of: Option<(&str, &[Ty])>) -> Option<Ty> {
        let answer = known(Some(bare(&self.answer(call, of))));
        if call.written == Written::Constant {
            return answer;
        }
        if !self.is('(') {
            // The function itself, as an argument is.
            return Some(Ty::Call {
                args: Vec::new(),
                answer: Box::new(answer.unwrap_or_else(unknown)),
            });
        }
        let before = usize::from(by_path && call.receiver != Receiver::None);
        self.arguments(&|at, _| {
            let arg = at.checked_sub(before).and_then(|at| call.args.get(at));
            arg.map(|(_, ty)| takes(ty, &call.parameters))
                .unwrap_or_default()
        });
        answer
    }

    /// The answer of `call`, a type's own parameters replaced by what it is
    /// given.
    fn answer(&self, call: &Call, of: Option<(&str, &[Ty])>) -> Ty {
        let own = of.and_then(|(path, _)| self.surface.types.get(path));
        let given = of.map_or(&[][..], |(_, given)| given);
        call.answer.with(&|ty| match ty {
            Ty::Path {
                name: Name::Parameter(name),
                ..
            } => {
                let mut names = own.iter().flat_map(|own| &own.parameters);
                let place = names.position(|own| own == name);
                Some(
                    place
                        .and_then(|at| given.get(at).cloned())
                        .unwrap_or_else(unknown),
                )
            }
            _ => None,
        })
    }

    /// What follows a value of `ty`: its calls, its fields, a `?` and an index.
    fn after(&mut self, mut ty: Option<Ty>) -> Option<Ty> {
        loop {
            if self.eat('?') {
                ty = ty.as_ref().and_then(standard::held);
            } else if self.is('.') && !self.marks("..") {
                self.at += 1;
                let place = self.at;
                let name = self.word()?;
                self.at += 1;
                let mut asked = Vec::new();
                if self.marks("::") {
                    self.at += 2;
                    asked = self.given_types();
                }
                ty = if name == "await" {
                    ty
                } else if self.is('(') {
                    self.method(ty, name, place, &asked)
                } else {
                    self.field(ty, name, place)
                };
            } else if self.is('(') {
                self.arguments(&|_, _| Vec::new());
                ty = match ty {
                    Some(Ty::Call { answer, .. }) => known(Some(bare(&answer))),
                    _ => None,
                };
            } else if self.is('[') {
                let is_range = self.inside(|own| {
                    let end = own.until(|own, at| own.marks_at(at, ".."));
                    own.expression(Until::End);
                    end < own.to
                });
                ty = ty.and_then(|ty| {
                    if is_range {
                        Some(ty)
                    } else {
                        standard::element(&ty)
                    }
                });
            } else {
                return ty;
            }
        }
    }

    /// The call `name` of a value of `ty`, whose arguments are next.
    fn method(&mut self, ty: Option<Ty>, name: &str, place: usize, asked: &[Ty]) -> Option<Ty> {
        let Some(ty) = known(ty) else {
            self.note_call(name, place);
            self.arguments(&|_, _| Vec::new());
            return None;
        };
        let surface = self.surface;
        let mut of = ty.clone();
        if let Some((path, given)) = facade(&ty) {
            // A value of it is what the call is of.
            self.note(path, place);
            let full = format!("{path}::{name}");
            if let Some(call) = surface.calls.get(&full) {
                self.note(&full, place);
                return self.called(call, false, Some((path, given)));
            }
            if let Some((by, call)) = self.by_trait(path, name) {
                self.note(&by, place);
                let answer = self.called(call, false, None);
                return answer.map(|answer| of_type(&answer, &by, &ty));
            }
            if surface
                .types
                .get(path)
                .is_some_and(|own| own.traits.contains("Deref"))
            {
                // A call of the type it stands for.
                self.note_call(name, place);
            }
            if let Some(step) = self.steps(path) {
                of = standard::each(step);
            }
        }
        let args = self.arguments(&|_, before| standard::given(&of, name, before));
        standard::answer(&of, name, &args, asked)
    }

    /// The field `name` of a value of `ty`.
    fn field(&mut self, ty: Option<Ty>, name: &str, place: usize) -> Option<Ty> {
        let Some(ty) = known(ty) else {
            self.note_field(name, place);
            return None;
        };
        if let (Ty::Tuple(parts), Ok(at)) = (&ty, name.parse::<usize>()) {
            return known(parts.get(at).map(bare));
        }
        let (path, given) = facade(&ty)?;
        self.note(path, place);
        let surface = self.surface;
        let own = surface.types.get(path)?;
        let Some(field) = fields(surface, path)
            .iter()
            .find(|field| field.name == name)
        else {
            if own.traits.contains("Deref") {
                self.note_field(name, place);
            }
            return None;
        };
        if !matches!(
            own.kind,
            Kind::Struct {
                form: Form::Tuple,
                ..
            }
        ) {
            self.note(&format!("{path}.{name}"), place);
        }
        let ty = field.ty.with(&|ty| match ty {
            Ty::Path {
                name: Name::Parameter(name),
                ..
            } => {
                let at = own.parameters.iter().position(|own| own == name);
                Some(
                    at.and_then(|at| given.get(at).cloned())
                        .unwrap_or_else(unknown),
                )
            }
            _ => None,
        });
        known(Some(bare(&ty)))
    }

    /// The macro `name`, whose arguments are next.
    fn invoked(&mut self, name: &str) -> Option<Ty> {
        match name {
            "matches" => {
                self.inside(|own| {
                    let ty = own.expression(Until::End);
                    own.eat(',');
                    let end = own.until(|own, at| own.src.ident(at) == Some("if"));
                    own.scoped(|own| {
                        own.pattern((own.at, end), ty.as_ref());
                        own.at = end;
                        if own.eat_word("if") {
                            own.expression(Until::End);
                        }
                    });
                });
                Some(standard::boolean())
            }
            "vec" => Some(standard::list(self.elements().unwrap_or_else(unknown))),
            _ => {
                self.out.asserts |= ASSERTIONS.contains(&name);
                self.arguments(&|_, _| Vec::new());
                match name {
                    "format" | "concat" | "env" | "include_str" | "stringify" => {
                        Some(standard::text())
                    }
                    "include_bytes" => Some(standard::bytes()),
                    _ => None,
                }
            }
        }
    }
}

/// What a field holds.
fn told(field: &Field) -> Option<Ty> {
    known(Some(bare(&field.ty)))
}

/// `ty`, the answer of a call of the trait at `by`, as the type `own` has it:
/// what the trait calls `Self` is `own`.
fn of_type(ty: &Ty, by: &str, own: &Ty) -> Ty {
    ty.with(&|ty| match ty {
        Ty::Path {
            name: Name::Facade(path),
            ..
        } if path == by => Some(own.clone()),
        _ => None,
    })
}

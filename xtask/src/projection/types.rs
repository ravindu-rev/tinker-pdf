//! Types as the facade's sources write them, read out of its tokens.

use std::fmt;

use crate::coverage::{Source, Tok};

/// A type as written, each name in it resolved by [`super::read`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ty {
    /// A primitive, `str` and `String` among them, by its name.
    Prim(String),
    /// `&T` and `&mut T`.
    Ref { mutable: bool, to: Box<Ty> },
    /// `[T]`.
    Slice(Box<Ty>),
    /// `[T; N]`, `N` as written.
    Array(Box<Ty>, String),
    /// `(A, B)`; `()` where it is empty.
    Tuple(Vec<Ty>),
    /// A name with its generic arguments, lifetimes left out.
    Path { name: Name, args: Vec<Ty> },
    /// `impl A + B` and `dyn A + B`: each bound, lifetimes left out.
    Bounds { dynamic: bool, all: Vec<Ty> },
    /// `Fn(A, B) -> C` and its two kin, as a bound.
    Call { args: Vec<Ty>, answer: Box<Ty> },
    /// `Item = T` among the arguments of a bound.
    Bound(String, Box<Ty>),
}

/// What a path names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Name {
    /// As written: its segments, before anything resolved them.
    Written(Vec<String>),
    /// An item of the facade, by its path from the facade's root.
    Facade(String),
    /// A type an engine crate defines and the facade does not export: its
    /// crate and its name.
    Inner(String, String),
    /// A type of the standard library, by its last name.
    Std(String),
    /// A generic parameter of the item it stands in.
    Parameter(String),
}

impl Ty {
    /// The empty tuple.
    pub fn unit() -> Ty {
        Ty::Tuple(Vec::new())
    }

    /// `Option<of>`.
    pub fn option(of: Ty) -> Ty {
        Ty::Path {
            name: Name::Std("Option".to_string()),
            args: vec![of],
        }
    }

    /// A type of the standard library and its arguments, if this is one.
    pub fn std(&self) -> Option<(&str, &[Ty])> {
        match self {
            Ty::Path {
                name: Name::Std(name),
                args,
            } => Some((name, args)),
            _ => None,
        }
    }

    /// Whether a reference stands anywhere in the type.
    pub fn has_reference(&self) -> bool {
        match self {
            Ty::Ref { .. } => true,
            Ty::Slice(of) | Ty::Array(of, _) | Ty::Bound(_, of) => of.has_reference(),
            Ty::Tuple(all) | Ty::Path { args: all, .. } | Ty::Bounds { all, .. } => {
                all.iter().any(Ty::has_reference)
            }
            Ty::Prim(_) | Ty::Call { .. } => false,
        }
    }

    /// The type with each one in it that `own` has another for replaced, what
    /// is replaced not looked into again.
    pub fn with(&self, own: &impl Fn(&Ty) -> Option<Ty>) -> Ty {
        // What it is made of first, so that a type of a type is seen whole.
        let all = |all: &[Ty]| -> Vec<Ty> { all.iter().map(|ty| ty.with(own)).collect() };
        let one = |ty: &Ty| Box::new(ty.with(own));
        let whole = match self {
            Ty::Prim(_) => self.clone(),
            Ty::Ref { mutable, to } => Ty::Ref {
                mutable: *mutable,
                to: one(to),
            },
            Ty::Slice(of) => Ty::Slice(one(of)),
            Ty::Array(of, count) => Ty::Array(one(of), count.clone()),
            Ty::Tuple(parts) => Ty::Tuple(all(parts)),
            Ty::Path { name, args } => Ty::Path {
                name: name.clone(),
                args: all(args),
            },
            Ty::Bounds {
                dynamic,
                all: bounds,
            } => Ty::Bounds {
                dynamic: *dynamic,
                all: all(bounds),
            },
            Ty::Call { args, answer } => Ty::Call {
                args: all(args),
                answer: one(answer),
            },
            Ty::Bound(name, of) => Ty::Bound(name.clone(), one(of)),
        };
        own(&whole).unwrap_or(whole)
    }

    /// Every path in the type, itself among them.
    pub fn names(&self) -> Vec<&Name> {
        let mut found = Vec::new();
        let mut waiting = vec![self];
        while let Some(ty) = waiting.pop() {
            match ty {
                Ty::Prim(_) => {}
                Ty::Ref { to, .. } | Ty::Slice(to) | Ty::Array(to, _) | Ty::Bound(_, to) => {
                    waiting.push(to);
                }
                Ty::Tuple(all) | Ty::Bounds { all, .. } => waiting.extend(all),
                Ty::Path { name, args } => {
                    found.push(name);
                    waiting.extend(args);
                }
                Ty::Call { args, answer } => {
                    waiting.extend(args);
                    waiting.push(answer);
                }
            }
        }
        found
    }
}

impl fmt::Display for Ty {
    /// The type as a message about it writes it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |f: &mut fmt::Formatter<'_>, all: &[Ty], by: &str| {
            for (at, ty) in all.iter().enumerate() {
                if at > 0 {
                    write!(f, "{by}")?;
                }
                write!(f, "{ty}")?;
            }
            Ok(())
        };
        match self {
            Ty::Prim(name) => write!(f, "{name}"),
            Ty::Ref { mutable, to } => write!(f, "&{}{to}", if *mutable { "mut " } else { "" }),
            Ty::Slice(of) => write!(f, "[{of}]"),
            Ty::Array(of, count) => write!(f, "[{of}; {count}]"),
            Ty::Tuple(all) => {
                write!(f, "(")?;
                list(f, all, ", ")?;
                write!(f, ")")
            }
            Ty::Path { name, args } => {
                match name {
                    Name::Written(segments) => write!(f, "{}", segments.join("::"))?,
                    Name::Facade(name) | Name::Std(name) | Name::Parameter(name) => {
                        write!(f, "{name}")?;
                    }
                    Name::Inner(krate, name) => write!(f, "{krate}::{name}")?,
                }
                if !args.is_empty() {
                    write!(f, "<")?;
                    list(f, args, ", ")?;
                    write!(f, ">")?;
                }
                Ok(())
            }
            Ty::Bounds { dynamic, all } => {
                write!(f, "{}", if *dynamic { "dyn " } else { "impl " })?;
                list(f, all, " + ")
            }
            Ty::Call { args, answer } => {
                write!(f, "Fn(")?;
                list(f, args, ", ")?;
                write!(f, ") -> {answer}")
            }
            Ty::Bound(name, ty) => write!(f, "{name} = {ty}"),
        }
    }
}

const PRIMITIVES: [&str; 18] = [
    "bool", "char", "str", "String", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16",
    "i32", "i64", "i128", "isize", "f32", "f64",
];

/// Reads types from the tokens of a source between two of them.
pub(crate) struct Reader<'a> {
    pub src: &'a Source,
    pub at: usize,
    pub to: usize,
}

impl<'a> Reader<'a> {
    pub fn new(src: &'a Source, from: usize, to: usize) -> Reader<'a> {
        Reader { src, at: from, to }
    }

    pub fn done(&self) -> bool {
        self.at >= self.to
    }

    pub fn is(&self, punct: char) -> bool {
        self.at < self.to && self.src.is(self.at, punct)
    }

    pub fn ident(&self) -> Option<&'a str> {
        (self.at < self.to)
            .then(|| self.src.ident(self.at))
            .flatten()
    }

    /// Passes `punct`, if it is next.
    pub fn eat(&mut self, punct: char) -> bool {
        let is = self.is(punct);
        self.at += usize::from(is);
        is
    }

    /// Passes the word `word`, if it is next.
    pub fn eat_word(&mut self, word: &str) -> bool {
        let is = self.ident() == Some(word);
        self.at += usize::from(is);
        is
    }

    /// Passes `'a`, if a lifetime is next.
    fn eat_lifetime(&mut self) -> bool {
        let is = self.is('\'');
        self.at += if is { 2 } else { 0 };
        is
    }

    /// Passes `->`, if it is next.
    pub fn eat_arrow(&mut self) -> bool {
        let is = self.is('-') && self.at + 1 < self.to && self.src.is(self.at + 1, '>');
        self.at += if is { 2 } else { 0 };
        is
    }

    /// Passes `for<'a>`.
    fn eat_for(&mut self) {
        if self.eat_word("for") {
            self.skip_generics();
        }
    }

    /// Passes `<…>`, arrows inside it no closing bracket.
    pub fn skip_generics(&mut self) {
        if !self.is('<') {
            return;
        }
        let mut depth = 0usize;
        while self.at < self.to {
            if self.eat_arrow() {
                continue;
            }
            if self.is('<') {
                depth += 1;
            } else if self.is('>') {
                depth -= 1;
            }
            self.at += 1;
            if depth == 0 {
                return;
            }
        }
    }

    /// The type that is next.
    pub fn ty(&mut self) -> Option<Ty> {
        if self.eat('&') {
            self.eat_lifetime();
            let mutable = self.eat_word("mut");
            let to = Box::new(self.ty()?);
            return Some(Ty::Ref { mutable, to });
        }
        if self.is('[') {
            let close = self.src.close(self.at, self.to);
            let mut inner = Reader::new(self.src, self.at + 1, close - 1);
            self.at = close;
            let of = Box::new(inner.ty()?);
            if !inner.eat(';') {
                return Some(Ty::Slice(of));
            }
            return Some(Ty::Array(of, inner.words()));
        }
        if self.is('(') {
            let close = self.src.close(self.at, self.to);
            let mut inner = Reader::new(self.src, self.at + 1, close - 1);
            self.at = close;
            let mut all = Vec::new();
            let mut comma = false;
            while !inner.done() {
                all.push(inner.ty()?);
                comma = inner.eat(',');
            }
            // `(T)` is `T`, and `(T,)` a tuple of one.
            return Some(if all.len() == 1 && !comma {
                all.remove(0)
            } else {
                Ty::Tuple(all)
            });
        }
        for (word, dynamic) in [("impl", false), ("dyn", true)] {
            if self.eat_word(word) {
                let all = self.bounds()?;
                return Some(Ty::Bounds { dynamic, all });
            }
        }
        self.path()
    }

    /// `A + 'a + ?Sized + B`, up to what is no bound.
    pub fn bounds(&mut self) -> Option<Vec<Ty>> {
        let mut all = Vec::new();
        loop {
            self.eat_for();
            if self.eat('?') {
                self.path()?;
            } else if !self.eat_lifetime() {
                all.push(self.path()?);
            }
            if !self.eat('+') {
                return Some(all);
            }
        }
    }

    fn path(&mut self) -> Option<Ty> {
        let mut segments = vec![self.ident()?.to_string()];
        self.at += 1;
        let mut args = Vec::new();
        loop {
            if self.is(':') && self.src.is(self.at + 1, ':') {
                self.at += 2;
                if !self.is('<') {
                    segments.push(self.ident()?.to_string());
                    self.at += 1;
                    continue;
                }
            }
            if self.is('<') {
                let from = self.at;
                self.skip_generics();
                let mut inner = Reader::new(self.src, from + 1, self.at - 1);
                while !inner.done() {
                    if inner.eat_lifetime() {
                        inner.eat(',');
                        continue;
                    }
                    // `Item = T`.
                    let bound = inner.src.is(inner.at + 1, '=');
                    if let (true, Some(name)) = (bound, inner.ident()) {
                        inner.at += 2;
                        args.push(Ty::Bound(name.to_string(), Box::new(inner.ty()?)));
                    } else {
                        args.push(inner.ty()?);
                    }
                    inner.eat(',');
                }
                continue;
            }
            break;
        }
        let last = segments.last().map(String::as_str);
        if matches!(last, Some("Fn" | "FnMut" | "FnOnce")) && self.is('(') {
            let close = self.src.close(self.at, self.to);
            let mut inner = Reader::new(self.src, self.at + 1, close - 1);
            self.at = close;
            let mut taken = Vec::new();
            while !inner.done() {
                taken.push(inner.ty()?);
                inner.eat(',');
            }
            let answer = if self.eat_arrow() {
                self.ty()?
            } else {
                Ty::unit()
            };
            return Some(Ty::Call {
                args: taken,
                answer: Box::new(answer),
            });
        }
        if let ([only], true) = (&segments[..], args.is_empty()) {
            if PRIMITIVES.contains(&only.as_str()) {
                return Some(Ty::Prim(only.clone()));
            }
        }
        Some(Ty::Path {
            name: Name::Written(segments),
            args,
        })
    }

    /// What is left, as words without spaces between them.
    fn words(&mut self) -> String {
        let mut out = String::new();
        while self.at < self.to {
            match &self.src.toks[self.at].1 {
                Tok::Ident(word) => out.push_str(word),
                Tok::Punct(punct) => out.push(*punct),
            }
            self.at += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        let src = Source::new(text);
        let mut reader = Reader::new(&src, 0, src.toks.len());
        let ty = reader.ty().expect("a type");
        assert!(reader.done(), "{text}: more after {ty}");
        ty.to_string()
    }

    #[test]
    fn a_type_reads_as_it_is_written_but_for_its_lifetimes() {
        for (text, as_read) in [
            ("&'a mut [u8]", "&mut [u8]"),
            ("Option<&str>", "Option<&str>"),
            (
                "Result<Vec<(u32, crate::Name)>, Self::Error>",
                "Result<Vec<(u32, crate::Name)>, Self::Error>",
            ),
            ("[f64; 2 * N]", "[f64; 2*N]"),
            ("()", "()"),
            ("(f64)", "f64"),
            ("(f64,)", "(f64)"),
            (
                "impl IntoIterator<Item = u32> + 'a",
                "impl IntoIterator<Item = u32>",
            ),
            (
                "&dyn Fn(&str, u8) -> Option<Vec<u8>>",
                "&dyn Fn(&str, u8) -> Option<Vec<u8>>",
            ),
            (
                "impl FnMut(u32, Option<Bitmap>)",
                "impl Fn(u32, Option<Bitmap>) -> ()",
            ),
            ("Cow<'static, [u8]>", "Cow<[u8]>"),
            ("&'a dyn for<'b> Resolve<'b>", "&dyn Resolve"),
        ] {
            assert_eq!(read(text), as_read, "{text}");
        }
    }
}

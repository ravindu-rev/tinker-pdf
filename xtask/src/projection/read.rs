//! The facade's public items with what they are made of: each type's fields,
//! arms, derives and doc comment, and each call's receiver, arguments and
//! answer, every type name in them resolved to the item it is.

use std::collections::{BTreeMap, BTreeSet};

use super::types::{Name, Reader, Ty};
use crate::coverage::macros::expanded;
use crate::coverage::{
    impl_path, items, iterator_of, module_items, module_of, spoken, use_leaves, walk, Def, Facade,
    RawItem, Source, Tree,
};

/// A field of a struct or of an arm.
#[derive(Clone, Debug)]
pub struct Field {
    /// Its name; its place where it has none.
    pub name: String,
    pub public: bool,
    pub ty: Ty,
    pub doc: Vec<String>,
}

/// How fields are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `{ a: A }`.
    Named,
    /// `(A, B)`.
    Tuple,
    /// Nothing.
    Unit,
}

/// An arm of an enum.
#[derive(Clone, Debug)]
pub struct Arm {
    pub name: String,
    /// `#[non_exhaustive]` itself, beside its enum, which keeps another crate
    /// from writing one out.
    pub open: bool,
    pub form: Form,
    pub fields: Vec<Field>,
    pub doc: Vec<String>,
}

/// What a type is.
#[derive(Clone, Debug)]
pub enum Kind {
    Struct {
        form: Form,
        fields: Vec<Field>,
    },
    Enum(Vec<Arm>),
    /// `type A = B`.
    Alias(Ty),
    Trait,
}

/// A public type of the facade.
#[derive(Clone, Debug)]
pub struct Type {
    /// Its path from the facade's root.
    pub path: String,
    /// The path Rust has it at, which differs from it for one of several a
    /// generic type is, and the types that one is of.
    pub base: String,
    pub args: Vec<Ty>,
    pub kind: Kind,
    /// Whether it is generic over a lifetime, and over which types.
    pub borrows: bool,
    pub parameters: Vec<String>,
    /// `#[non_exhaustive]`, which keeps another crate from writing one out.
    pub open: bool,
    /// The traits it derives or implements, by their last names.
    pub traits: BTreeSet<String>,
    pub doc: Vec<String>,
}

/// How a call takes the value it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receiver {
    None,
    /// `&self`.
    Read,
    /// `&mut self`.
    Change,
    /// `self`.
    Consume,
}

/// How Rust writes a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// As a function, by its path and what it is called with.
    Function,
    /// As a constant of a type, by its path alone.
    Constant,
    /// As the `next` of an iterator.
    Step,
}

/// A public function, a public method or constant of a public type, or the
/// `next` of one that is an iterator.
#[derive(Clone, Debug)]
pub struct Call {
    pub path: String,
    /// The path Rust has it at, as a type's, and the types it is of.
    pub base: String,
    pub generics: Vec<Ty>,
    pub name: String,
    /// The path of the type it is a method of.
    pub owner: Option<String>,
    /// The trait it is a method of, where that type has it by one.
    pub by: Option<String>,
    pub receiver: Receiver,
    pub args: Vec<(String, Ty)>,
    pub answer: Ty,
    /// Its generic parameters and their bounds.
    pub parameters: Vec<(String, Vec<Ty>)>,
    pub written: Written,
    pub doc: Vec<String>,
}

impl Call {
    /// One of the type at `path` that takes nothing and answers nothing.
    fn of(path: &str, name: &str) -> Call {
        let full = format!("{path}::{name}");
        Call {
            path: full.clone(),
            base: full,
            generics: Vec::new(),
            name: name.to_string(),
            owner: Some(path.to_string()),
            by: None,
            receiver: Receiver::None,
            args: Vec::new(),
            answer: Ty::unit(),
            parameters: Vec::new(),
            written: Written::Function,
            doc: Vec::new(),
        }
    }
}

/// A public constant.
#[derive(Clone, Debug)]
pub struct Constant {
    pub path: String,
    pub ty: Ty,
    pub doc: Vec<String>,
}

/// The facade as the generator reads it.
#[derive(Clone, Debug, Default)]
pub struct Surface {
    pub types: BTreeMap<String, Type>,
    pub calls: BTreeMap<String, Call>,
    /// What each trait asks of a type, which is no item: what has the trait has
    /// the calls.
    pub asked: BTreeMap<String, Vec<Call>>,
    /// Those of them that the trait answers itself where a type does not, by
    /// their paths.
    pub provided: BTreeSet<String>,
    pub constants: BTreeMap<String, Constant>,
}

/// Where a name is looked up from: a crate, and the module it stands in.
#[derive(Clone)]
struct Place {
    krate: String,
    module: Vec<String>,
}

/// A trait a type has: the file that says so, the type as it is written there,
/// and the trait by its last name.
type Has = (String, Vec<String>, String);

struct Walker<'a> {
    tree: &'a Tree,
    facade: Facade<'a>,
    /// Each public definition's path.
    paths: BTreeMap<Def, String>,
    /// The traits each crate implements for its types: by the type's name,
    /// the file of the `impl` and the trait's last name.
    traits: BTreeMap<String, BTreeMap<String, Vec<Has>>>,
}

/// Reads the facade.
pub fn read(tree: &Tree) -> Surface {
    let tree = &expanded(tree);
    let mut facade = Facade::new(tree);
    let (paths, _) = walk(&mut facade);
    let mut walker = Walker {
        tree,
        facade,
        paths: paths.clone(),
        traits: BTreeMap::new(),
    };
    let mut out = Surface::default();
    for (def, path) in paths {
        match def.keyword.as_str() {
            "fn" => {
                if let Some(call) = walker.function(&def, &path) {
                    out.calls.insert(path, call);
                }
            }
            "const" | "static" => {
                if let Some(constant) = walker.constant(&def, &path) {
                    out.constants.insert(path, constant);
                }
            }
            _ => {
                if let Some(ty) = walker.definition(&def, &path) {
                    out.types.insert(path.clone(), ty);
                }
                for call in walker.methods(&def, &path) {
                    out.calls.insert(call.path.clone(), call);
                }
                if def.keyword == "trait" {
                    let asked = walker.asked(&def, &path);
                    let provided = asked.iter().filter(|(_, provided)| *provided);
                    out.provided
                        .extend(provided.map(|(call, _)| call.path.clone()));
                    let asked = asked.into_iter().map(|(call, _)| call).collect();
                    out.asked.insert(path, asked);
                }
            }
        }
    }
    out
}

/// The doc comment that ends on the line before the one byte `offset` is on,
/// its lines without their slashes.
fn doc_before(text: &str, offset: usize) -> Vec<String> {
    let head = &text[..offset.min(text.len())];
    let head = &head[..head.rfind('\n').map_or(0, |at| at)];
    let mut lines: Vec<String> = head
        .lines()
        .rev()
        .map(str::trim_start)
        .take_while(|line| line.starts_with("///"))
        .map(|line| {
            let line = &line[3..];
            line.strip_prefix(' ').unwrap_or(line).to_string()
        })
        .collect();
    lines.reverse();
    lines
}

impl<'a> Walker<'a> {
    fn doc(&mut self, file: &str, token: usize) -> Vec<String> {
        let Some(text) = self.tree.get(file) else {
            return Vec::new();
        };
        let offset = self
            .facade
            .source(file)
            .and_then(|src| src.toks.get(token))
            .map(|(offset, _)| *offset);
        offset.map_or_else(Vec::new, |offset| doc_before(text, offset))
    }

    /// The item `def` is, and the module inside its file it stands in.
    fn raw(&mut self, def: &Def) -> Option<(RawItem, Place)> {
        let src = self.facade.source(&def.file)?;
        let found = module_items(src).into_iter().find(|(item, _)| {
            item.public
                && item.keyword == def.keyword
                && item.name.as_deref() == Some(def.name.as_str())
                && item.body == def.body
                && !item.hidden(src)
        });
        let (item, inner) = found?;
        let mut module = module_of(&def.file);
        module.extend(inner);
        let krate = def.krate.clone();
        Some((item, Place { krate, module }))
    }

    fn definition(&mut self, def: &Def, path: &str) -> Option<Type> {
        let (item, place) = self.raw(def)?;
        let src = self.facade.source(&def.file)?;
        let mut reader = Reader::new(src, item.head.0 + 1, item.head.1);
        let (borrows, bounds) = generics(&mut reader);
        let mut kept = Vec::new();
        let mut traits = BTreeSet::new();
        let mut open = false;
        for &(from, to) in &item.attrs {
            let words: Vec<&str> = (from..to).filter_map(|at| src.ident(at)).collect();
            match words.first() {
                Some(&"derive") => traits.extend(words[1..].iter().map(|w| w.to_string())),
                Some(&"non_exhaustive") => open = true,
                _ => {}
            }
        }
        // What is written, before any name in it is resolved: a source is
        // borrowed from the walk, which resolving changes.
        let kind = match (def.keyword.as_str(), item.body) {
            ("struct", Some(body)) => Kind::Struct {
                form: Form::Named,
                fields: named(src, body, &mut kept),
            },
            ("struct", None) if reader.is('(') => {
                let close = src.close(reader.at, item.head.1);
                Kind::Struct {
                    form: Form::Tuple,
                    fields: placed(src, (reader.at + 1, close - 1), &mut kept),
                }
            }
            ("struct", None) => Kind::Struct {
                form: Form::Unit,
                fields: Vec::new(),
            },
            ("enum", Some(body)) => Kind::Enum(arms(src, body, &mut kept)),
            ("type", _) => {
                reader.eat('=');
                Kind::Alias(reader.ty()?)
            }
            ("trait", _) => Kind::Trait,
            _ => return None,
        };
        let parameters: Vec<String> = bounds.into_iter().map(|(name, _)| name).collect();
        let kind = self.finish(kind, &kept, def, &place, path, &parameters);
        traits.extend(self.implemented(def));
        Some(Type {
            path: path.to_string(),
            base: path.to_string(),
            args: Vec::new(),
            kind,
            borrows,
            parameters,
            open,
            traits,
            doc: self.doc(&def.file, item.from),
        })
    }

    /// `kind` with its names resolved and its doc comments read: `kept` has
    /// the token each field and arm begins at, in the order they are read.
    fn finish(
        &mut self,
        kind: Kind,
        kept: &[usize],
        def: &Def,
        place: &Place,
        own: &str,
        parameters: &[String],
    ) -> Kind {
        let mut tokens = kept.iter().copied();
        let mut doc = |walker: &mut Walker<'a>| {
            let token = tokens.next();
            token.map_or_else(Vec::new, |token| walker.doc(&def.file, token))
        };
        let fields = |walker: &mut Walker<'a>,
                      all: Vec<Field>,
                      doc: &mut dyn FnMut(&mut Walker<'a>) -> Vec<String>| {
            let mut out = Vec::new();
            for mut field in all {
                field.doc = doc(walker);
                field.ty = walker.named(&field.ty, place, own, parameters);
                out.push(field);
            }
            out
        };
        match kind {
            Kind::Struct { form, fields: all } => Kind::Struct {
                form,
                fields: fields(self, all, &mut doc),
            },
            Kind::Enum(all) => {
                let mut out = Vec::new();
                for mut arm in all {
                    arm.doc = doc(self);
                    arm.fields = fields(self, arm.fields, &mut doc);
                    out.push(arm);
                }
                Kind::Enum(out)
            }
            Kind::Alias(ty) => Kind::Alias(self.named(&ty, place, own, parameters)),
            Kind::Trait => Kind::Trait,
        }
    }

    /// The traits `def`'s crate implements for it, by their last names.
    fn implemented(&mut self, def: &Def) -> Vec<String> {
        if !self.traits.contains_key(&def.krate) {
            let mut found: BTreeMap<String, Vec<Has>> = BTreeMap::new();
            let dir = format!("{}/", Facade::src_dir(&def.krate));
            let files: Vec<String> = self
                .tree
                .keys()
                .filter(|path| path.starts_with(&dir) && path.ends_with(".rs"))
                .cloned()
                .collect();
            for file in files {
                let Some(src) = self.facade.source(&file) else {
                    continue;
                };
                for (item, _) in module_items(src) {
                    if item.keyword != "impl" || item.hidden(src) {
                        continue;
                    }
                    if let Some((of, name)) = trait_of(src, item.head) {
                        let last = of.last().cloned().unwrap_or_default();
                        found
                            .entry(last)
                            .or_default()
                            .push((file.clone(), of, name));
                    }
                }
            }
            self.traits.insert(def.krate.clone(), found);
        }
        let all = self.traits.get(&def.krate);
        let all = all.and_then(|all| all.get(&def.name)).cloned();
        let mut all = all.unwrap_or_default();
        all.retain(|(file, of, _)| self.facade.is_of(def, file, of));
        all.into_iter().map(|(.., name)| name).collect()
    }

    fn function(&mut self, def: &Def, path: &str) -> Option<Call> {
        let (item, place) = self.raw(def)?;
        self.call(&def.file, &item, &place, path, None, (false, &[]))
    }

    /// The methods of the trait `def`, each with whether the trait has an answer
    /// of its own to it.
    fn asked(&mut self, def: &Def, path: &str) -> Vec<(Call, bool)> {
        let Some((item, place)) = self.raw(def) else {
            return Vec::new();
        };
        let (Some((from, to)), Some(src)) = (item.body, self.facade.source(&def.file)) else {
            return Vec::new();
        };
        let mut methods = items(src, from, to);
        methods.retain(|method| method.keyword == "fn" && !method.hidden(src));
        let read = |method: RawItem| {
            let name = method.name.clone().unwrap_or_default();
            let full = format!("{path}::{name}");
            let provided = method.body.is_some();
            self.call(&def.file, &method, &place, &full, Some(path), (true, &[]))
                .map(|call| (call, provided))
        };
        methods.into_iter().filter_map(read).collect()
    }

    /// The public methods of `def`, by the rule `bindings-coverage` finds
    /// them by.
    fn methods(&mut self, def: &Def, path: &str) -> Vec<Call> {
        if !matches!(def.keyword.as_str(), "struct" | "enum" | "union") {
            return Vec::new();
        }
        let files = self.facade.blocks(def);
        let mut out = Vec::new();
        for file in files {
            let Some(src) = self.facade.source(&file) else {
                continue;
            };
            let own = def.name.as_str();
            let mut blocks = Vec::new();
            for (block, inner) in module_items(src) {
                if block.keyword != "impl" || block.hidden(src) {
                    continue;
                }
                let steps = iterator_of(src, block.head) == Some(own);
                let of = impl_path(src, block.head).filter(|of| of.last() == Some(&own));
                let of = of.or(steps.then(|| vec![own]));
                if let (Some(body), Some(of)) = (block.body, of) {
                    let of: Vec<String> = of.iter().map(ToString::to_string).collect();
                    blocks.push((block, inner, body, steps, of));
                }
            }
            blocks.retain(|(.., of)| self.facade.is_of(def, &file, of));
            let Some(src) = self.facade.source(&file) else {
                continue;
            };
            let mut found = Vec::new();
            for (block, inner, body, steps, _) in blocks {
                let mut reader = Reader::new(src, block.head.0, block.head.1);
                let generic = generics(&mut reader);
                let inside = items(src, body.0, body.1);
                if steps {
                    // `Option<Self::Item>` is of the type beside it.
                    let item = inside.iter().find(|item| item.keyword == "type");
                    let item = item.and_then(|item| {
                        let mut reader = Reader::new(src, item.head.0 + 1, item.head.1);
                        reader.eat('=').then(|| reader.ty())?
                    });
                    let next = inside.into_iter().find(|item| item.keyword == "fn");
                    if let (Some(item), Some(next)) = (item, next) {
                        found.push((next, inner.clone(), generic, Some(item)));
                    }
                    continue;
                }
                for method in inside {
                    let is_call = matches!(method.keyword.as_str(), "fn" | "const");
                    if is_call && method.public && !method.hidden(src) {
                        found.push((method, inner.clone(), generic.clone(), None));
                    }
                }
            }
            for (method, inner, (_, bounds), item) in found {
                let mut module = module_of(&file);
                module.extend(inner);
                let place = Place {
                    krate: def.krate.clone(),
                    module,
                };
                let name = method.name.clone().unwrap_or_default();
                let full = format!("{path}::{name}");
                if let Some(item) = item {
                    let item = self.named(&item, &place, path, &[]);
                    out.push(Call {
                        receiver: Receiver::Change,
                        answer: Ty::option(item),
                        written: Written::Step,
                        doc: self.doc(&file, method.from),
                        ..Call::of(path, &name)
                    });
                } else if method.keyword == "const" {
                    let ty = self.typed(&file, &method);
                    let Some(ty) = ty else { continue };
                    let answer = self.named(&ty, &place, path, &[]);
                    out.push(Call {
                        path: full.clone(),
                        base: full,
                        answer,
                        written: Written::Constant,
                        doc: self.doc(&file, method.from),
                        ..Call::of(path, &spoken(&name))
                    });
                } else {
                    let call =
                        self.call(&file, &method, &place, &full, Some(path), (true, &bounds));
                    out.extend(call);
                }
            }
        }
        out
    }

    /// The call `item` is, `owner` the path of the type it is a method of and
    /// `around` the generic parameters of its block.
    fn call(
        &mut self,
        file: &str,
        item: &RawItem,
        place: &Place,
        path: &str,
        owner: Option<&str>,
        around: (bool, &[(String, Vec<Ty>)]),
    ) -> Option<Call> {
        let src = self.facade.source(file)?;
        let mut reader = Reader::new(src, item.head.0 + 1, item.head.1);
        let (_, mut bounds) = generics(&mut reader);
        if !reader.is('(') {
            return None;
        }
        let close = src.close(reader.at, item.head.1);
        let mut inner = Reader::new(src, reader.at + 1, close - 1);
        reader.at = close;
        let mut receiver = Receiver::None;
        let mut args = Vec::new();
        while !inner.done() {
            let end = src.find_outside(inner.at, inner.to, &[',']);
            // A generic argument's comma ends no argument.
            if let Some(found) = self_of(src, inner.at, end) {
                receiver = found;
                inner.at = end + 1;
                continue;
            }
            // `mut name: T` and a pattern, `(x, y): (f64, f64)`.
            inner.eat_word("mut");
            let name = if inner.is('(') {
                let end = src.close(inner.at, inner.to);
                let words: Vec<&str> = (inner.at..end).filter_map(|at| src.ident(at)).collect();
                inner.at = end;
                words.join("_")
            } else {
                let name = inner.ident()?.to_string();
                inner.at += 1;
                name
            };
            if !inner.eat(':') {
                return None;
            }
            args.push((name.trim_start_matches('_').to_string(), inner.ty()?));
            inner.eat(',');
        }
        let answer = if reader.eat_arrow() {
            reader.ty()?
        } else {
            Ty::unit()
        };
        if reader.eat_word("where") {
            while !reader.done() {
                let Some(Ty::Path {
                    name: Name::Written(of),
                    ..
                }) = reader.ty()
                else {
                    break;
                };
                reader.eat(':');
                let more = reader.bounds()?;
                match bounds.iter_mut().find(|(name, _)| of == [name.clone()]) {
                    Some((_, all)) => all.extend(more),
                    None => bounds.push((of.join("::"), more)),
                }
                reader.eat(',');
            }
        }
        if around.0 {
            bounds.extend(around.1.iter().cloned());
        }
        let parameters: Vec<String> = bounds.iter().map(|(name, _)| name.clone()).collect();
        let own = owner.unwrap_or_default().to_string();
        let mut resolved = Vec::new();
        for (name, ty) in &args {
            resolved.push((name.clone(), self.named(ty, place, &own, &parameters)));
        }
        let answer = self.named(&answer, place, &own, &parameters);
        let mut held = Vec::new();
        for (name, all) in &bounds {
            let all = all
                .iter()
                .map(|ty| self.named(ty, place, &own, &parameters))
                .collect();
            held.push((name.clone(), all));
        }
        Some(Call {
            path: path.to_string(),
            base: path.to_string(),
            generics: Vec::new(),
            name: item.name.clone()?,
            owner: owner.map(str::to_string),
            receiver,
            args: resolved,
            answer,
            parameters: held,
            written: Written::Function,
            doc: self.doc(file, item.from),
            by: None,
        })
    }

    /// The type a constant is written with.
    fn typed(&mut self, file: &str, item: &RawItem) -> Option<Ty> {
        let src = self.facade.source(file)?;
        let mut reader = Reader::new(src, item.head.0, item.head.1);
        reader.eat_word("mut");
        reader.at += 1;
        reader.eat(':').then(|| reader.ty())?
    }

    fn constant(&mut self, def: &Def, path: &str) -> Option<Constant> {
        let (item, place) = self.raw(def)?;
        let ty = self.typed(&def.file, &item)?;
        Some(Constant {
            path: path.to_string(),
            ty: self.named(&ty, &place, "", &[]),
            doc: self.doc(&def.file, item.from),
        })
    }

    /// `ty` with every name in it resolved from `place`; `own` is what `Self`
    /// is, and `parameters` the generic names in force. An alias is what it
    /// stands for.
    fn named(&mut self, ty: &Ty, place: &Place, own: &str, parameters: &[String]) -> Ty {
        let each = |walker: &mut Walker<'a>, all: &[Ty]| -> Vec<Ty> {
            all.iter()
                .map(|ty| walker.named(ty, place, own, parameters))
                .collect()
        };
        match ty {
            Ty::Prim(_) => ty.clone(),
            Ty::Ref { mutable, to } => Ty::Ref {
                mutable: *mutable,
                to: Box::new(self.named(to, place, own, parameters)),
            },
            Ty::Slice(of) => Ty::Slice(Box::new(self.named(of, place, own, parameters))),
            Ty::Array(of, count) => Ty::Array(
                Box::new(self.named(of, place, own, parameters)),
                count.clone(),
            ),
            Ty::Tuple(all) => Ty::Tuple(each(self, all)),
            Ty::Bounds { dynamic, all } => Ty::Bounds {
                dynamic: *dynamic,
                all: each(self, all),
            },
            Ty::Call { args, answer } => Ty::Call {
                args: each(self, args),
                answer: Box::new(self.named(answer, place, own, parameters)),
            },
            Ty::Bound(name, ty) => Ty::Bound(
                name.clone(),
                Box::new(self.named(ty, place, own, parameters)),
            ),
            Ty::Path { name, args } => {
                let args = each(self, args);
                let Name::Written(segments) = name else {
                    return Ty::Path {
                        name: name.clone(),
                        args,
                    };
                };
                if segments == &["Self"] {
                    let name = Name::Facade(own.to_string());
                    return Ty::Path { name, args };
                }
                if let [only] = &segments[..] {
                    if parameters.contains(only) {
                        let name = Name::Parameter(only.clone());
                        return Ty::Path { name, args };
                    }
                }
                self.resolved(segments, place, args, 0)
            }
        }
    }

    /// The path `segments`, written in `place`.
    fn resolved(&mut self, segments: &[String], place: &Place, args: Vec<Ty>, hops: usize) -> Ty {
        let last = segments.last().cloned().unwrap_or_default();
        let std = |args: Vec<Ty>| Ty::Path {
            name: Name::Std(last.clone()),
            args,
        };
        if hops > 8 {
            return std(args);
        }
        let first = segments.first().map(String::as_str).unwrap_or_default();
        if matches!(first, "std" | "core" | "alloc") {
            return std(args);
        }
        // A name of this module: one it defines, or one its `use`s bring in.
        if !matches!(first, "crate" | "self" | "super") {
            if let Some(leaf) = self.brought(place, first) {
                let mut whole = leaf;
                whole.extend(segments[1..].iter().cloned());
                return self.resolved(&whole, place, args, hops + 1);
            }
        }
        let mut whole = segments.to_vec();
        if whole.len() == 1 {
            whole.insert(0, "self".to_string());
        }
        let mut found = self.private(place, &whole);
        if found.is_empty() {
            found = self.facade.resolve(&place.krate, &place.module, &whole, 0);
        }
        if found.is_empty() {
            // `use super::*`, and what a glob of another module brings.
            for glob in self.globs(place) {
                let mut whole = glob;
                whole.push(first.to_string());
                whole.extend(segments[1..].iter().cloned());
                found = self.private(place, &whole);
                if found.is_empty() {
                    found = self.facade.resolve(&place.krate, &place.module, &whole, 0);
                }
                if !found.is_empty() {
                    break;
                }
            }
        }
        let Some(def) = found.into_iter().next() else {
            return std(args);
        };
        if def.keyword == "type" {
            if let Some(ty) = self.alias(&def) {
                return ty;
            }
        }
        let name = match self.paths.get(&def) {
            Some(path) => Name::Facade(path.clone()),
            None => Name::Inner(def.krate, def.name),
        };
        Ty::Path { name, args }
    }

    /// What the alias `def` stands for.
    fn alias(&mut self, def: &Def) -> Option<Ty> {
        let src = self.facade.source(&def.file)?;
        let (item, inner) = module_items(src).into_iter().find(|(item, _)| {
            item.keyword == "type" && item.name.as_deref() == Some(def.name.as_str())
        })?;
        let mut reader = Reader::new(src, item.head.0 + 1, item.head.1);
        let (_, bounds) = generics(&mut reader);
        if !bounds.is_empty() || !reader.eat('=') {
            return None;
        }
        let ty = reader.ty()?;
        let mut module = module_of(&def.file);
        module.extend(inner);
        let place = Place {
            krate: def.krate.clone(),
            module,
        };
        Some(self.named(&ty, &place, "", &[]))
    }

    /// The path a `use` of `place`, public or not, brings `name` in by.
    fn brought(&mut self, place: &Place, name: &str) -> Option<Vec<String>> {
        let loc = self.facade.locate(&place.krate, &place.module)?;
        let src = self.facade.source(&loc.file)?;
        for item in items(src, loc.range.0, loc.range.1) {
            if item.keyword != "use" || item.hidden(src) {
                continue;
            }
            for leaf in use_leaves(src, item.head.0, item.head.1) {
                if !leaf.glob && leaf.name() == Some(name) && leaf.path != [name] {
                    return Some(leaf.path);
                }
            }
        }
        None
    }

    /// The modules `place` brings all of in.
    fn globs(&mut self, place: &Place) -> Vec<Vec<String>> {
        let Some(loc) = self.facade.locate(&place.krate, &place.module) else {
            return Vec::new();
        };
        let Some(src) = self.facade.source(&loc.file) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items(src, loc.range.0, loc.range.1) {
            if item.keyword == "use" && !item.hidden(src) {
                let leaves = use_leaves(src, item.head.0, item.head.1);
                out.extend(leaves.into_iter().filter(|leaf| leaf.glob).map(|l| l.path));
            }
        }
        out
    }

    /// The type `whole` names in a module of `place`'s own crate, public or
    /// not.
    fn private(&mut self, place: &Place, whole: &[String]) -> Vec<Def> {
        let Some((krate, mut module, used)) = self.facade.start(&place.krate, &place.module, whole)
        else {
            return Vec::new();
        };
        let Some((name, modules)) = whole[used..].split_last() else {
            return Vec::new();
        };
        module.extend(modules.iter().cloned());
        let Some(loc) = self.facade.locate(&krate, &module) else {
            return Vec::new();
        };
        let Some(src) = self.facade.source(&loc.file) else {
            return Vec::new();
        };
        items(src, loc.range.0, loc.range.1)
            .into_iter()
            .filter(|item| {
                matches!(
                    item.keyword.as_str(),
                    "struct" | "enum" | "union" | "trait" | "type"
                ) && item.name.as_deref() == Some(name.as_str())
                    && !item.hidden(src)
            })
            .map(|item| Def {
                krate: krate.clone(),
                file: loc.file.clone(),
                name: name.clone(),
                keyword: item.keyword.clone(),
                body: item.body,
            })
            .collect()
    }
}

/// Reads `<'a, T: Bound, const N: usize>`, if it is next: whether a lifetime
/// is among them, and the types with their bounds.
fn generics(reader: &mut Reader<'_>) -> (bool, Vec<(String, Vec<Ty>)>) {
    if !reader.is('<') {
        return (false, Vec::new());
    }
    let from = reader.at;
    reader.skip_generics();
    let mut inner = Reader::new(reader.src, from + 1, reader.at - 1);
    let mut borrows = false;
    let mut out = Vec::new();
    while !inner.done() {
        if inner.eat('\'') {
            borrows = true;
            inner.at += 1;
            if inner.eat(':') {
                while !inner.done() && !inner.is(',') {
                    inner.at += 1;
                }
            }
        } else {
            inner.eat_word("const");
            let Some(name) = inner.ident() else { break };
            inner.at += 1;
            let bounds = if inner.eat(':') {
                inner.bounds().unwrap_or_default()
            } else {
                Vec::new()
            };
            if inner.eat('=') {
                let _ = inner.ty();
            }
            out.push((name.to_string(), bounds));
        }
        inner.eat(',');
    }
    (borrows, out)
}

/// The receiver the argument between two tokens is, if it is one.
fn self_of(src: &Source, from: usize, to: usize) -> Option<Receiver> {
    let words: Vec<&str> = (from..to).filter_map(|at| src.ident(at)).collect();
    if !words.contains(&"self") || words.iter().any(|word| word == &"Self") {
        return None;
    }
    Some(if src.is(from, '&') {
        if words.contains(&"mut") {
            Receiver::Change
        } else {
            Receiver::Read
        }
    } else {
        Receiver::Consume
    })
}

/// The type of `impl Trait for Type` by its path, and the trait by its last
/// name.
fn trait_of(src: &Source, head: (usize, usize)) -> Option<(Vec<String>, String)> {
    let mut reader = Reader::new(src, head.0, head.1);
    reader.skip_generics();
    let of = reader.ty()?;
    if !reader.eat_word("for") {
        return None;
    }
    let path = |ty: &Ty| match ty {
        Ty::Path {
            name: Name::Written(segments),
            ..
        } => Some(segments.clone()),
        _ => None,
    };
    Some((path(&reader.ty()?)?, path(&of)?.pop()?))
}

/// The fields of `{ a: A, pub b: B }`, the token each begins at put in
/// `kept`.
fn named(src: &Source, (from, to): (usize, usize), kept: &mut Vec<usize>) -> Vec<Field> {
    let mut reader = Reader::new(src, from, to);
    let mut out = Vec::new();
    while !reader.done() {
        let begins = reader.at;
        attributes(&mut reader);
        let public = visible(&mut reader);
        let Some(name) = reader.ident().map(str::to_string) else {
            break;
        };
        reader.at += 1;
        if !reader.eat(':') {
            break;
        }
        let Some(ty) = reader.ty() else { break };
        kept.push(begins);
        out.push(Field {
            name,
            public,
            ty,
            doc: Vec::new(),
        });
        reader.eat(',');
    }
    out
}

/// The fields of `(A, pub B)`.
fn placed(src: &Source, (from, to): (usize, usize), kept: &mut Vec<usize>) -> Vec<Field> {
    let mut reader = Reader::new(src, from, to);
    let mut out: Vec<Field> = Vec::new();
    while !reader.done() {
        let begins = reader.at;
        attributes(&mut reader);
        let public = visible(&mut reader);
        let Some(ty) = reader.ty() else { break };
        kept.push(begins);
        out.push(Field {
            name: out.len().to_string(),
            public,
            ty,
            doc: Vec::new(),
        });
        reader.eat(',');
    }
    out
}

/// The arms of an enum's body.
fn arms(src: &Source, (from, to): (usize, usize), kept: &mut Vec<usize>) -> Vec<Arm> {
    let mut reader = Reader::new(src, from, to);
    let mut out = Vec::new();
    while !reader.done() {
        let begins = reader.at;
        attributes(&mut reader);
        let mut before = begins..reader.at;
        let open = before.any(|at| src.ident(at) == Some("non_exhaustive"));
        let Some(name) = reader.ident().map(str::to_string) else {
            break;
        };
        reader.at += 1;
        kept.push(begins);
        let (form, fields) = if reader.is('{') || reader.is('(') {
            let close = src.close(reader.at, to);
            let inside = (reader.at + 1, close - 1);
            let braces = reader.is('{');
            reader.at = close;
            if braces {
                (Form::Named, named(src, inside, kept))
            } else {
                (Form::Tuple, placed(src, inside, kept))
            }
        } else {
            (Form::Unit, Vec::new())
        };
        // Its number, where it is written.
        while !reader.done() && !reader.is(',') {
            reader.at += 1;
        }
        reader.eat(',');
        // An enum's fields are as visible as it is.
        let fields = fields
            .into_iter()
            .map(|field| Field {
                public: true,
                ..field
            })
            .collect();
        out.push(Arm {
            name,
            open,
            form,
            fields,
            doc: Vec::new(),
        });
    }
    out
}

fn attributes(reader: &mut Reader<'_>) {
    while reader.is('#') && reader.src.is(reader.at + 1, '[') {
        reader.at = reader.src.close(reader.at + 1, reader.to);
    }
}

/// Passes `pub` and `pub(crate)`: whether it is exactly `pub`.
fn visible(reader: &mut Reader<'_>) -> bool {
    if !reader.eat_word("pub") {
        return false;
    }
    if reader.is('(') {
        // `pub (A)` is a tuple field in parentheses of its own, which rustfmt
        // writes as `pub (A)`; a restriction holds one of four words.
        let word = reader.src.ident(reader.at + 1);
        if matches!(word, Some("crate" | "super" | "self" | "in")) {
            reader.at = reader.src.close(reader.at, reader.to);
            return false;
        }
    }
    true
}

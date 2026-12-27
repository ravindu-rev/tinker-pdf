//! What crosses and as what: every item of the spec's areas given the shape
//! its type or its signature has by the rules of
//! `docs/design/bindings-write.md`, and every number the ledger has for it.
//!
//! An item no rule carries is a problem that names it and the part of it no
//! rule has; nothing is written while there is one.

use std::collections::{BTreeMap, BTreeSet};

use super::emit::c::{declared, function as c_function, inlines};
use super::hand::Hand;
use super::instances::instantiated;
use super::ledger::Ledger;
use super::reach;
use super::read::{self, Form, Kind, Receiver, Surface, Written};
use super::spec::{Spec, FUNCTION, TEXT};
use super::types::{Name, Ty};

use crate::coverage::matches;
pub use crate::coverage::snake;

/// What a value is, on every surface.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Is {
    Nothing,
    Bool,
    /// A signed integer of so many bits.
    Int(u8),
    /// An unsigned one.
    Uint(u8),
    /// A `usize`.
    Size,
    Real,
    /// A character, by its code point.
    Char,
    Text,
    Bytes,
    Option(Box<Is>),
    List(Box<Is>),
    Tuple(Vec<Is>),
    Result(Box<Is>, Box<Is>),
    /// A type of the facade, by its path.
    Type(String),
    /// A function of the host's: what it is called with, and what it answers.
    Function(Vec<Is>, Box<Is>),
}

/// A type that crosses.
#[derive(Clone, Debug)]
pub struct Type {
    /// Its path from the facade's root.
    pub path: String,
    /// The path Rust has it at, and in `<…>` what it is of.
    pub base: String,
    pub generics: String,
    /// The name every surface has it under.
    pub name: String,
    pub number: u16,
    pub shape: Shape,
    pub borrows: bool,
    /// Whether it holds a live object that has what it was made of, as every
    /// handle does, so that it borrows nothing itself.
    pub keeps: bool,
    /// Whether it lends what is lent itself, a list of glyphs whose texts are
    /// their maker's: a host's value is made as a twin of it that owns the list,
    /// and the type is lent out of that ([`Field::twin`]).
    pub twin: bool,
    /// Whether the facade has a default of it, and marks it as one that may
    /// gain fields or arms.
    pub default: bool,
    pub open: bool,
    pub clone: bool,
    /// Whether a host can put one together.
    pub made: bool,
    /// What a handle of a live object has of it.
    pub hold: Hold,
    /// The call that makes a struct no host can write out.
    pub maker: Option<Maker>,
    /// The surfaces that have it by hand, with what each calls it.
    pub carried: BTreeMap<Side, String>,
    /// The surfaces where another type has its name, by hand.
    pub taken: BTreeSet<Side>,
    /// What the C header calls the enumeration of its arms after its own name:
    /// `Kind`, where it has none of that name by hand.
    pub arms: &'static str,
    pub doc: Vec<String>,
}

/// What a handle has of a live object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The object.
    Own,
    /// A share of it, which another part of the facade may have as well.
    Shared,
    /// A share of an object of any type that has the trait it is.
    Dyn,
}

/// A call that makes a struct of some of its fields, the others set after.
#[derive(Clone, Debug)]
pub struct Maker {
    /// The call as Rust writes it, `{}` where its arguments stand.
    pub call: String,
    /// For each argument the place of the field it is, the type a host's value
    /// is made as and what is written for it.
    pub args: Vec<(u16, String, String)>,
    pub answers: Answers,
}

/// What a call that makes a value answers with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answers {
    Value,
    /// Nothing where it refuses.
    Option,
    /// An error with a sentence.
    Result,
}

/// A type behind calls: one value that a call reads, and another makes one
/// of.
#[derive(Clone, Debug)]
pub struct Wraps {
    pub is: Is,
    /// What reads it, `{}` where one stands.
    pub read: String,
    /// The path of the call that makes one.
    pub make: String,
    /// What makes one of a value made as the type `of`, `{}` where it stands.
    pub made: String,
    pub of: String,
    pub answers: Answers,
}

impl Wraps {
    /// The one field of its record.
    pub fn field(&self) -> Field {
        let is_number = matches!(self.is, Is::Int(_) | Is::Uint(_) | Is::Size);
        let what = if is_number {
            "The number it is."
        } else {
            "What it is of."
        };
        Field {
            rust: String::new(),
            name: "value".to_string(),
            place: 0,
            is: self.is.clone(),
            lasts: false,
            twin: None,
            counts: Vec::new(),
            doc: vec![what.to_string()],
        }
    }
}

/// A surface the generator writes for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    C,
    DotNet,
    Go,
    Java,
    Ruby,
    Python,
    JavaScript,
}

impl Side {
    /// Every one, with the word the spec has for it.
    pub const ALL: [(Side, &'static str); 7] = [
        (Side::C, "c"),
        (Side::DotNet, "dotnet"),
        (Side::Go, "go"),
        (Side::Java, "java"),
        (Side::Ruby, "ruby"),
        (Side::Python, "python"),
        (Side::JavaScript, "js"),
    ];

    /// A type's name as the surface has every one.
    fn spelled(self, name: &str) -> String {
        match self {
            Side::C => format!("Tpdf{name}"),
            Side::JavaScript => format!("Pdf{name}"),
            _ => name.to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    /// An enum none of whose arms carry anything.
    Plain(Vec<Arm>),
    Struct(Form, Vec<Field>),
    /// An enum some of whose arms carry something.
    Arms(Vec<Arm>),
    /// One value behind calls, a number for the most.
    Wraps(Box<Wraps>),
    /// A live object.
    Object,
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub name: String,
    pub number: u16,
    /// Whether it may gain fields.
    pub open: bool,
    /// The call that makes one no other crate can write out, its fields still
    /// to be set.
    pub blank: Option<String>,
    pub form: Form,
    pub fields: Vec<Field>,
    pub doc: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// What the facade calls it: a name, or a tuple's place.
    pub rust: String,
    /// What every surface does.
    pub name: String,
    /// Its place in the record.
    pub place: u16,
    pub is: Is,
    /// Whether it is text the facade has for ever.
    pub lasts: bool,
    /// How many entries each list in it has, bytes among them and the
    /// outermost first, where the facade says so.
    pub counts: Vec<Option<usize>>,
    pub doc: Vec<String>,
    /// In a type that has a twin, what the twin owns for it, and what is written
    /// for it, `{}` a reference to that.
    pub twin: Option<(String, String)>,
}

/// A call that crosses.
#[derive(Clone, Debug)]
pub struct Call {
    pub path: String,
    pub name: String,
    pub owner: Option<String>,
    /// The module of a call that is no method.
    pub module: Vec<String>,
    pub receiver: Receiver,
    pub args: Vec<Arg>,
    /// What the facade answers, and after it what each value it changed
    /// became: a value the call is on, and each it takes to change.
    pub answer: Is,
    /// Whether the facade answers anything itself.
    pub answers: bool,
    /// Whether the value the call is on is one it changes.
    pub changes: bool,
    /// The error's type, for a call that can fail.
    pub error: Option<Is>,
    /// Whether the answer is lent, and so is cloned.
    pub lent: bool,
    /// Whether the answer is an iterator, which is collected.
    pub collected: bool,
    /// The call as Rust writes it.
    pub rust: String,
    /// What is written in its place, `{}` where the object stands: a public
    /// field of a live object, or the object as one of a trait it has.
    pub body: Option<String>,
    /// Whether it is the `next` of an iterator, which a language's own loop
    /// asks for each.
    pub steps: bool,
    /// Whether it answers with an object of its own that a handle has a share
    /// of.
    pub wraps: bool,
    /// The number of the shared type it answers with, where it is one.
    pub share: Option<u16>,
    /// Whether it answers with a name (7.3.5), which crosses as its bytes.
    pub spells: bool,
    /// The live object the names in its values are written with, where it has
    /// one and they hold any: by its place, the value the call is on before
    /// its arguments.
    pub names: Option<usize>,
    /// The arguments written with another's, and that object, by their
    /// places.
    pub tables: Vec<(usize, usize)>,
    /// Whether it calls a function of the host's on its workers, and not only
    /// on the thread it is called on.
    pub on_workers: bool,
    /// The surfaces that have another call by its name, by hand.
    pub taken: BTreeSet<Side>,
    pub doc: Vec<String>,
}

impl Call {
    /// Whether it is a constant of the type it is on.
    pub fn is_constant(&self) -> bool {
        self.receiver == Receiver::None && self.body.is_some()
    }

    /// What it hands out one after another, where it is the `next` of an
    /// iterator.
    pub fn each(&self) -> Option<&Is> {
        match &self.answer {
            Is::Option(one) if self.steps => Some(one),
            _ => None,
        }
    }

    /// Whether it takes a function of the host's.
    pub fn calls_back(&self) -> bool {
        self.args.iter().any(|arg| arg.taken == Taken::Called)
    }

    /// What a surface calls it, in snake case.
    pub fn on(&self, surface: Side) -> String {
        // What C# calls one that a type or a property has the name of; it has a
        // `GetType` and a `GetHashCode` of every object's.
        let is_own = ["type", "hash_code", "enumerator"].contains(&self.name.as_str());
        let is_asked = self.receiver != Receiver::None && self.args.is_empty() && !is_own;
        match surface {
            surface if !self.taken.contains(&surface) => self.name.clone(),
            Side::DotNet if is_asked => format!("get_{}", self.name),
            _ => format!("{}_value", self.name),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: String,
    pub is: Is,
    pub taken: Taken,
    /// The Rust type a host's value is made as, and what is written for the
    /// argument itself, `{}` where the made value stands.
    pub make: String,
    pub lend: String,
    /// How many entries each list in it has, as a field's.
    pub counts: Vec<Option<usize>>,
}

/// How a call takes an argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// A value, copied.
    Made,
    /// A value the call changes, which is handed back.
    Changed,
    /// A live object the call reads.
    Lent,
    /// A live object the call changes.
    Held,
    /// One it uses up, or a clone of it where there is one.
    Spent,
    /// A function of the host's, which it calls before it answers. The type
    /// made is its answer's.
    Called,
    /// The same, which the engine keeps, and may call from any thread until it
    /// lets go of it.
    Kept,
}

#[derive(Clone, Debug)]
pub struct Constant {
    pub path: String,
    /// Its name in lower case with its module's before it.
    pub name: String,
    pub is: Is,
    pub doc: Vec<String>,
}

impl Constant {
    /// The module it stands in.
    pub fn module(&self) -> Vec<String> {
        let mut segments: Vec<String> = self.path.split("::").map(str::to_string).collect();
        segments.pop();
        segments
    }

    /// Its own name.
    pub fn last(&self) -> &str {
        self.path.rsplit("::").next().unwrap_or(&self.path)
    }
}

/// The area of the types that are written by hand somewhere and that no area
/// of the spec has.
pub const CARRIED: &str = "carried";

/// One area of the spec, planned.
#[derive(Clone, Debug)]
pub struct Area {
    pub name: String,
    pub step: String,
    /// Its types by their paths, in the order of their numbers.
    pub types: Vec<String>,
    pub calls: Vec<Call>,
    pub constants: Vec<Constant>,
}

impl Area {
    /// Every item of the area, by its path.
    pub fn items(&self) -> impl Iterator<Item = &String> {
        let calls = self.calls.iter().map(|call| &call.path);
        let constants = self.constants.iter().map(|constant| &constant.path);
        self.types.iter().chain(calls).chain(constants)
    }

    /// Whether a surface has nothing of the area but what it has by hand. What
    /// a value holds has the C functions that put it there and take it out,
    /// whoever has the rest of it.
    pub fn is_bare(&self, plan: &Plan, surface: Side) -> bool {
        let mut types = self.types.iter().map(|path| plan.of(path));
        let is_by_hand = types.all(|ty| ty.is_carried(surface));
        let is_over_c = matches!(surface, Side::C | Side::DotNet | Side::Java);
        let is_put = is_over_c && self.types.iter().any(|path| plan.held.contains(path));
        is_by_hand && !is_put && self.calls.is_empty() && self.constants.is_empty()
    }
}

/// Everything that crosses.
#[derive(Clone, Debug)]
pub struct Plan {
    pub areas: Vec<Area>,
    pub types: BTreeMap<String, Type>,
    /// The live objects a value may hold, by their paths.
    pub held: BTreeSet<String>,
    /// Each arm of each error, in the order of their statuses.
    pub statuses: Vec<Status>,
    /// The functions the C ABI exports, those by hand among them.
    pub exports: BTreeSet<String>,
    /// The functions of the values' C header that have not the name their type
    /// and field give, and the one each has.
    pub inlines: BTreeMap<String, String>,
}

/// The status of an error's arm.
#[derive(Clone, Debug)]
pub struct Status {
    /// The arm's path, and its name among the statuses.
    pub path: String,
    pub name: String,
    pub number: u16,
    /// Its type's number and its own.
    pub of: u16,
    pub arm: u16,
    pub doc: Vec<String>,
}

impl Plan {
    /// The type at `path`; a plan holds every type its items name.
    pub fn of(&self, path: &str) -> &Type {
        &self.types[path]
    }

    /// The types a call answers with where it does not go right, in the order
    /// of their numbers.
    pub fn errors(&self) -> Vec<&Type> {
        let numbers: BTreeSet<u16> = self.statuses.iter().map(|status| status.of).collect();
        let types = self.types.values();
        let mut all: Vec<&Type> = types.filter(|ty| numbers.contains(&ty.number)).collect();
        all.sort_by_key(|ty| ty.number);
        all
    }
}

/// Plans what `spec` has cross of `surface`, taking numbers from `ledger` and
/// adding to it.
///
/// The second part is each problem, and there is a plan to write only without
/// one: an item of the spec the facade does not have, one that no rule
/// carries, and one whose types do not all cross.
pub fn plan(
    surface: &Surface,
    spec: &Spec,
    hand: &Hand,
    ledger: &mut Ledger,
) -> (Plan, Vec<String>) {
    let (surface, mut problems) = instantiated(surface, spec);
    let surface = &surface;
    // Every item by its path, with the one the facade has it at.
    // An alias is what it stands for, and none of them.
    let own = |ty: &read::Type| !matches!(ty.kind, Kind::Alias(_));
    let types = surface.types.iter().filter(|(_, ty)| own(ty));
    let types = types.map(|(path, ty)| (path, &ty.base));
    let calls = surface.calls.iter().map(|(path, call)| (path, &call.base));
    let constants = surface.constants.keys().map(|path| (path, path));
    let items: Vec<(&String, &String)> = types.chain(calls).chain(constants).collect();
    let mut crossing: BTreeMap<&str, &str> = BTreeMap::new();
    for area in &spec.areas {
        for (path, base) in &items {
            if !area.crosses(base) {
                continue;
            }
            if let Some(other) = crossing.insert(path, &area.name) {
                problems.push(format!(
                    "`{path}` is in two areas, {other} and {}",
                    area.name
                ));
            }
        }
        for pattern in area.cross.iter().chain(&area.leave) {
            if !items.iter().any(|(_, base)| matches(pattern, base)) {
                problems.push(format!("{}: the facade has no `{pattern}`", area.name));
            }
        }
    }
    for path in &spec.asks {
        let of = path.rsplit_once("::").map_or("", |(of, _)| of);
        let own = spec.traits.get(of).into_iter().flatten();
        if !own.into_iter().any(|own| own == FUNCTION) || !surface.provided.contains(path) {
            problems.push(format!(
                "`asks {path}`: no trait that functions make answers that itself"
            ));
        }
    }
    let carried = spec.carried.keys().map(String::as_str);
    let known: BTreeSet<&str> = crossing.keys().copied().chain(carried).collect();
    let mut planner = Planner {
        surface,
        spec,
        hand,
        crossing: known.clone(),
        naming: naming(surface, spec),
        twins: BTreeSet::new(),
    };
    let mut types = BTreeMap::new();
    for path in &known {
        if let Some(ty) = surface.types.get(*path) {
            match planner.ty(ty, ledger) {
                Ok(planned) => {
                    types.insert((*path).to_string(), planned);
                }
                Err(why) => problems.push(format!("`{path}`: {why}")),
            }
        }
    }
    makeable(&mut types);
    problems.extend(planner.twin(&mut types));
    let planner = planner;
    let mut areas = Vec::new();
    let mut errors = BTreeSet::new();
    for area in &spec.areas {
        let mut planned = Area {
            name: area.name.clone(),
            step: area.step.clone(),
            types: Vec::new(),
            calls: Vec::new(),
            constants: Vec::new(),
        };
        for path in crossing.iter().filter(|(_, own)| **own == area.name) {
            let path = *path.0;
            if let Some(ty) = types.get(path) {
                planned.types.push(path.to_string());
                let read = surface.types.get(path).map(|read| &read.kind);
                let fields = match read {
                    Some(Kind::Struct { fields, .. }) if ty.is_object() => &fields[..],
                    _ => &[],
                };
                for field in fields.iter().filter(|field| field.public) {
                    match planner.field_call(ty, field) {
                        Ok(call) => planned.calls.push(call),
                        Err(why) => problems.push(format!("`{path}.{}`: {why}", field.name)),
                    }
                }
                planned.calls.extend(planner.default_call(ty));
                for of in spec.traits.iter().filter(|(_, own)| own.contains(&ty.base)) {
                    match types.get(of.0) {
                        Some(of) if ty.hold != Hold::Own || ty.clone => {
                            planned.calls.push(as_trait(ty, of));
                        }
                        Some(of) => problems.push(format!(
                            "`{path}` is an object of `{}` and can be neither shared nor cloned",
                            of.path
                        )),
                        None => problems.push(format!("no area has `{}` cross", of.0)),
                    }
                }
                for (of, own) in &spec.froms {
                    match types.get(of) {
                        Some(of) if own.contains(&ty.base) => {
                            planned.calls.push(as_made(ty, of));
                        }
                        None => problems.push(format!("no area has `{of}` cross")),
                        Some(_) => {}
                    }
                }
                let own = spec.froms.get(&ty.base);
                if own.is_some_and(|own| own.iter().any(|of| of == TEXT)) {
                    planned.calls.push(of_text(ty));
                }
                let own = spec.traits.get(path);
                if own.is_some_and(|own| own.iter().any(|of| of == FUNCTION)) {
                    match planner.of_function(ty) {
                        Ok(call) => planned.calls.push(call),
                        Err(why) => problems.push(format!("`{path}`: {why}")),
                    }
                }
            } else if let Some(call) = surface.calls.get(path) {
                match planner.call(call, &types) {
                    // A type's `DEFAULT` is the default it is handed over by.
                    Ok(call) if is_default(&call, &types) => {}
                    Ok(call) => {
                        errors.extend(call.error.clone());
                        planned.calls.push(call);
                    }
                    Err(why) => problems.push(format!("`{path}`: {why}")),
                }
            } else if let Some(constant) = surface.constants.get(path) {
                match planner.is(&constant.ty) {
                    Ok(is) => planned.constants.push(Constant {
                        path: path.to_string(),
                        name: path.replace("::", "_").to_lowercase(),
                        is,
                        doc: constant.doc.clone(),
                    }),
                    Err(why) => problems.push(format!("`{path}`: {why}")),
                }
            }
        }
        planned.types.sort_by_key(|path| types[path].number);
        areas.push(planned);
    }
    // What a surface has by hand and no area projects is written for where
    // another does not have it, and where a value holds it.
    let placed: BTreeSet<&String> = areas.iter().flat_map(|area| &area.types).collect();
    let others = types.keys().filter(|path| !placed.contains(path));
    let mut others: Vec<String> = others.cloned().collect();
    others.sort_by_key(|path| types[path].number);
    if !others.is_empty() {
        areas.push(Area {
            name: CARRIED.to_string(),
            step: String::new(),
            types: others,
            calls: Vec::new(),
            constants: Vec::new(),
        });
    }
    let mut statuses = Vec::new();
    for error in errors {
        let ty = match &error {
            Is::Type(path) => types.get(path),
            _ => None,
        };
        let Some(ty) = ty else {
            problems.push(format!("no rule gives the error {error:?} a status"));
            continue;
        };
        let shows = surface.types.get(&ty.path);
        if !shows.is_some_and(|read| read.traits.contains("Display")) {
            problems.push(format!(
                "`{}` is an error without a sentence of its own",
                ty.path
            ));
        }
        let mut status = |path: String, name: String, arm: u16, doc: &[String]| {
            let number = ledger.status(&path);
            statuses.push(Status {
                path,
                name: hand.status(name),
                number,
                of: ty.number,
                arm,
                doc: doc.to_vec(),
            });
        };
        match &ty.shape {
            Shape::Plain(arms) | Shape::Arms(arms) => {
                for arm in arms {
                    let path = format!("{}::{}", ty.path, arm.name);
                    status(
                        path,
                        format!("{}{}", ty.name, arm.name),
                        arm.number,
                        &arm.doc,
                    );
                }
            }
            _ => status(ty.path.clone(), ty.name.clone(), 0, &ty.doc),
        }
    }
    statuses.sort_by_key(|status| status.number);
    let keeps = |ty: &&Type| {
        let mut fields = ty.fields().into_iter();
        let is_kept = |path: &str| types.get(path).is_some_and(|ty| ty.borrows);
        let holds = fields.any(|field| objects_in(&field.is, &types).any(is_kept));
        ty.borrows && !ty.is_object() && holds
    };
    let kept: Vec<String> = types
        .values()
        .filter(keeps)
        .map(|ty| ty.path.clone())
        .collect();
    for path in kept {
        if let Some(ty) = types.get_mut(&path) {
            ty.keeps = true;
        }
    }
    let mut held = BTreeSet::new();
    for ty in types.values() {
        for field in ty.fields() {
            held.extend(objects_in(&field.is, &types).map(str::to_string));
        }
    }
    for call in areas.iter().flat_map(|area| &area.calls) {
        for is in call.args.iter().map(|arg| &arg.is).chain([&call.answer]) {
            // One that stands by itself crosses as itself.
            let is = match is {
                Is::Option(of) => of,
                is => is,
            };
            if !matches!(is, Is::Type(_)) {
                held.extend(objects_in(is, &types).map(str::to_string));
            }
        }
    }
    problems.sort();
    let mut plan = Plan {
        areas,
        types,
        held,
        statuses,
        exports: BTreeSet::new(),
        inlines: BTreeMap::new(),
    };
    if !problems.is_empty() {
        // A type that has no plan is in the way of all that names it.
        return (plan, problems);
    }
    let calls = plan.areas.iter().flat_map(|area| &area.calls);
    let taken: Vec<BTreeSet<Side>> = calls.map(|call| hand.taken(call, &plan)).collect();
    let calls = plan.areas.iter_mut().flat_map(|area| &mut area.calls);
    for (call, taken) in calls.zip(taken) {
        call.taken = taken;
    }
    // Two calls of the facade may be one name to C, `Picture::shown` and
    // `picture_shown`: what stands in no type is `_value` after its own.
    let calls = || plan.areas.iter().flat_map(|area| &area.calls);
    let methods = calls().filter(|call| call.owner.is_some());
    let methods: BTreeSet<String> = methods.map(|call| c_function(call, &plan)).collect();
    let twice =
        calls().filter(|call| call.owner.is_none() && methods.contains(&c_function(call, &plan)));
    let twice: BTreeSet<String> = twice.map(|call| call.path.clone()).collect();
    let calls = plan.areas.iter_mut().flat_map(|area| &mut area.calls);
    for call in calls.filter(|call| twice.contains(&call.path)) {
        call.taken.insert(Side::C);
    }
    let own = plan.areas.iter().flat_map(|area| declared(area, &plan));
    let own: BTreeSet<String> = own.map(|function| function.name).collect();
    plan.exports = hand.exports().chain(own).collect();
    plan.inlines = inlines(&plan.types, &plan.exports);
    (plan, problems)
}

/// Whether a call is the constant `DEFAULT` of a type that has a default
/// already, which every surface hands over.
fn is_default(call: &Call, types: &BTreeMap<String, Type>) -> bool {
    let owner = call.owner.as_ref().and_then(|owner| types.get(owner));
    let has_one = owner.is_some_and(|ty| ty.default && ty.made);
    call.is_constant() && call.name == "default" && has_one
}

/// The live objects a value of the kind holds itself, by their paths: those
/// of the types in it are found by their own fields.
fn objects_in<'a>(
    is: &'a Is,
    types: &'a BTreeMap<String, Type>,
) -> Box<dyn Iterator<Item = &'a str> + 'a> {
    match is {
        Is::Option(of) | Is::List(of) => objects_in(of, types),
        Is::Tuple(all) => Box::new(all.iter().flat_map(|of| objects_in(of, types))),
        Is::Function(all, answer) => {
            let each = all.iter().flat_map(|of| objects_in(of, types));
            Box::new(each.chain(objects_in(answer, types)))
        }
        Is::Result(right, wrong) => {
            Box::new(objects_in(right, types).chain(objects_in(wrong, types)))
        }
        Is::Type(path) if types.get(path).is_some_and(Type::is_object) => {
            Box::new(std::iter::once(path.as_str()))
        }
        _ => Box::new(std::iter::empty()),
    }
}

/// Leaves `made` to the types whose parts can all be made.
fn makeable(types: &mut BTreeMap<String, Type>) {
    fn parts<'a>(is: &'a Is, found: &mut Vec<&'a str>) {
        match is {
            Is::Type(path) => found.push(path),
            Is::Option(of) | Is::List(of) => parts(of, found),
            Is::Tuple(all) => all.iter().for_each(|of| parts(of, found)),
            Is::Result(right, wrong) => {
                parts(right, found);
                parts(wrong, found);
            }
            _ => {}
        }
    }
    loop {
        let mut unmakeable = Vec::new();
        for ty in types.values().filter(|ty| ty.made) {
            let mut found = Vec::new();
            for field in ty.fields() {
                parts(&field.is, &mut found);
            }
            // One that has no plan is a problem of its own.
            let unmade = |path: &&str| types.get(*path).is_some_and(|ty| !ty.made);
            if found.iter().any(unmade) {
                unmakeable.push(ty.path.clone());
            }
        }
        if unmakeable.is_empty() {
            return;
        }
        for path in unmakeable {
            if let Some(ty) = types.get_mut(&path) {
                ty.made = false;
            }
        }
    }
}

impl Type {
    /// Every field, a struct's or those of all arms.
    pub fn fields(&self) -> Vec<&Field> {
        match &self.shape {
            Shape::Struct(_, fields) => fields.iter().collect(),
            Shape::Plain(arms) | Shape::Arms(arms) => {
                arms.iter().flat_map(|arm| &arm.fields).collect()
            }
            Shape::Wraps(_) | Shape::Object => Vec::new(),
        }
    }

    /// The type as Rust code outside the facade names it.
    pub fn rust(&self) -> String {
        // A handle outlives whatever it was made of.
        let borrows = match (self.borrows, self.is_object() || self.keeps) {
            (true, true) => "<'static>",
            (true, false) => "<'_>",
            (false, _) => "",
        };
        let is = if self.hold == Hold::Dyn { "dyn " } else { "" };
        format!("{is}tinker_pdf::{}{}{borrows}", self.base, self.generics)
    }

    /// What a handle of a live object holds.
    pub fn held(&self) -> String {
        match self.hold {
            Hold::Own => self.rust(),
            Hold::Shared | Hold::Dyn => format!("std::sync::Arc<{}>", self.rust()),
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self.shape, Shape::Object)
    }

    /// Whether it crosses as a tree of nodes: neither a number by itself nor
    /// a live object.
    pub fn is_record(&self) -> bool {
        !matches!(self.shape, Shape::Object | Shape::Plain(_))
    }

    /// What a surface calls it, without what every type there has before its
    /// name.
    pub fn on(&self, surface: Side) -> String {
        match self.carried.get(&surface) {
            Some(name) => name.clone(),
            None if self.taken.contains(&surface) => format!("{}Value", self.name),
            None => self.name.clone(),
        }
    }

    /// Whether a surface has it by hand.
    pub fn is_carried(&self, surface: Side) -> bool {
        self.carried.contains_key(&surface)
    }
}

/// The call that hands out an object as one of the trait `of`, which it has.
fn as_trait(ty: &Type, of: &Type) -> Call {
    let own = match ty.hold {
        Hold::Own => "std::sync::Arc::new(Clone::clone({}))",
        _ => "std::sync::Arc::clone({})",
    };
    let name = format!("as_{}", snake(&of.name));
    Call {
        body: Some(format!("{own} as {}", of.held())),
        doc: vec![format!(
            "The same as a `{}`, wherever one is taken.",
            of.name
        )],
        ..made_call(ty, &name, Receiver::Read, Is::Type(of.path.clone()))
    }
}

/// The call that hands out a value or an object as one of the type `of`, which
/// it is made into where the facade takes either.
fn as_made(ty: &Type, of: &Type) -> Call {
    let name = format!("as_{}", snake(last(&of.path)));
    Call {
        body: Some(format!("{}::from(Clone::clone({{}}))", of.rust())),
        doc: vec![format!(
            "The same as a `{}`, wherever one is taken.",
            of.name
        )],
        ..made_call(ty, &name, Receiver::Read, Is::Type(of.path.clone()))
    }
}

/// The call that makes one of the type `ty` of a text.
fn of_text(ty: &Type) -> Call {
    Call {
        args: vec![Arg {
            name: "text".to_string(),
            is: Is::Text,
            taken: Taken::Made,
            make: "&str".to_string(),
            lend: format!("{}::from({{}})", ty.rust()),
            counts: Vec::new(),
        }],
        body: Some("{}".to_string()),
        doc: vec!["A text, as itself.".to_string()],
        ..made_call(ty, "of", Receiver::None, Is::Type(ty.path.clone()))
    }
}

/// The last segment of a path.
fn last(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// A call on a live object that is none of the facade's own, without its
/// body.
fn made_call(ty: &Type, name: &str, receiver: Receiver, answer: Is) -> Call {
    Call {
        path: format!("{}::{name}", ty.path),
        name: name.to_string(),
        owner: Some(ty.path.clone()),
        module: Vec::new(),
        receiver,
        args: Vec::new(),
        answer,
        answers: true,
        changes: false,
        error: None,
        lent: false,
        collected: false,
        rust: format!("<{}>::{name}", ty.rust()),
        body: None,
        steps: false,
        wraps: false,
        share: None,
        spells: false,
        names: None,
        tables: Vec::new(),
        on_workers: false,
        taken: BTreeSet::new(),
        doc: Vec::new(),
    }
}

/// The fields of a struct, or of every arm of an enum.
fn fields_of(kind: &Kind) -> Vec<&read::Field> {
    match kind {
        Kind::Struct { fields, .. } => fields.iter().collect(),
        Kind::Enum(arms) => arms.iter().flat_map(|arm| &arm.fields).collect(),
        Kind::Alias(_) | Kind::Trait => Vec::new(),
    }
}

/// The function a type is that a call takes: what it is called with, what it
/// answers, and what is written for one, `{}` where it stands.
fn function(ty: &Ty) -> Option<(&[Ty], &Ty, &'static str)> {
    let (bounds, lend) = match ty {
        Ty::Ref { mutable: true, to } => (&**to, "&mut {}"),
        Ty::Ref { mutable: false, to } => (&**to, "&{}"),
        own => (own, "{}"),
    };
    let Ty::Bounds { all, .. } = bounds else {
        return None;
    };
    all.iter().find_map(|bound| match bound {
        Ty::Call { args, answer } => Some((&args[..], &**answer, lend)),
        _ => None,
    })
}

/// Whether a type is a function several threads may call at once.
fn is_shared(ty: &Ty) -> bool {
    let bounds = match ty {
        Ty::Ref { to, .. } => &**to,
        own => own,
    };
    let Ty::Bounds { all, .. } = bounds else {
        return false;
    };
    function(ty).is_some()
        && all
            .iter()
            .any(|bound| matches!(bound.std(), Some(("Sync", _))))
}

/// Whether a type is text the facade has for ever, or a value of its own that
/// it lends so, or one of these that may be left out, or a list of them: a
/// host's own is kept to be one.
fn lasts(ty: &Ty) -> bool {
    match ty {
        Ty::Ref { mutable: false, to } => match &**to {
            Ty::Prim(name) => name == "str",
            Ty::Path { name, args } => matches!(name, Name::Facade(_)) && args.is_empty(),
            _ => false,
        },
        other => match other.std() {
            Some(("Option" | "Vec", [of])) => lasts(of),
            _ => false,
        },
    }
}

/// How many entries each list a value of the type is has, in the order
/// [`Planner::is`] finds them: an array says so, and nothing else.
fn counts(ty: &Ty) -> Vec<Option<usize>> {
    let list = |count: Option<usize>, of: &Ty| match of {
        Ty::Prim(name) if name == "u8" => vec![count],
        of => [vec![count], counts(of)].concat(),
    };
    match ty {
        Ty::Ref { to, .. } => counts(to),
        Ty::Slice(of) => list(None, of),
        Ty::Array(of, count) => list(count.parse().ok(), of),
        Ty::Tuple(all) => all.iter().flat_map(counts).collect(),
        Ty::Path {
            name: Name::Facade(path),
            ..
        } if path == "Name" => vec![None],
        other => match other.std() {
            Some(("Option" | "Box" | "Arc" | "Cow" | "Result", all)) => {
                all.iter().flat_map(counts).collect()
            }
            Some(("Range" | "RangeInclusive", [of])) => counts(of).repeat(2),
            Some(("Vec" | "Iter", [of])) => list(None, of),
            Some(("BTreeSet" | "BTreeMap", all)) => {
                let inside = all.iter().flat_map(counts);
                [None].into_iter().chain(inside).collect()
            }
            _ => Vec::new(),
        },
    }
}

/// Whether a field of the type, or of one of its arms, is a reference no
/// host's value can be made.
fn holds_reference(kind: &Kind) -> bool {
    let fields = fields_of(kind);
    let mut types = fields.iter().map(|field| &field.ty);
    types.any(|ty| ty.has_reference() && !lasts(ty))
}

/// What a twin lends of itself ([`Type::twin`]).
const LENT: &str = "{}.lent()";

struct Planner<'a> {
    surface: &'a Surface,
    spec: &'a Spec,
    hand: &'a Hand,
    crossing: BTreeSet<&'a str>,
    /// The types a value of which holds a name.
    naming: BTreeSet<&'a str>,
    /// The types that are made as their twins ([`Type::twin`]).
    twins: BTreeSet<String>,
}

/// Whether a type holds a name (7.3.5), by those of `known` or itself.
fn names(ty: &Ty, known: &BTreeSet<&str>) -> bool {
    let of = |name: &&Name| match name {
        Name::Facade(path) => path == "Name" || known.contains(path.as_str()),
        _ => false,
    };
    ty.names().iter().any(of)
}

/// The types of the facade a value of which holds a name, by their paths.
fn naming<'a>(surface: &'a Surface, spec: &Spec) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    loop {
        let before = found.len();
        for (path, ty) in &surface.types {
            let fields: Vec<&read::Field> = match &ty.kind {
                Kind::Struct { fields, .. } => fields.iter().filter(|one| one.public).collect(),
                Kind::Enum(arms) => arms.iter().flat_map(|arm| &arm.fields).collect(),
                Kind::Alias(_) | Kind::Trait => Vec::new(),
            };
            // One behind calls has what the call that reads it does.
            let read = spec.numbers.get(path);
            let read = read.and_then(|(read, _)| surface.calls.get(&format!("{path}::{read}")));
            let reads = read.is_some_and(|call| names(&call.answer, &found));
            if reads || fields.iter().any(|field| names(&field.ty, &found)) {
                found.insert(path.as_str());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

impl Planner<'_> {
    /// Finds the types that lend what is lent itself, and says what a twin of each
    /// owns. What no twin can be made for is a problem.
    fn twin(&mut self, types: &mut BTreeMap<String, Type>) -> Vec<String> {
        loop {
            let is_new = |ty: &&Type| {
                let is_value = ty.borrows && ty.made && !ty.is_object();
                let fields = || fields_of(&self.surface.types[&ty.path].kind);
                let lends = || fields().iter().any(|field| self.lends(&field.ty, types));
                is_value && !self.twins.contains(&ty.path) && lends()
            };
            let new: Vec<String> = types
                .values()
                .filter(is_new)
                .map(|ty| ty.path.clone())
                .collect();
            if new.is_empty() {
                break;
            }
            self.twins.extend(new);
        }
        let mut problems = Vec::new();
        for path in &self.twins {
            let Some(mut ty) = types.get(path).cloned() else {
                continue;
            };
            if ty.default || ty.maker.is_some() {
                problems.push(format!("`{path}`: no rule makes a twin of a default"));
            }
            let read = fields_of(&self.surface.types[path].kind);
            let mut read = read.into_iter();
            // Each arm of an enum has its fields in the order of their places here.
            let mut each = |fields: &mut Vec<Field>| {
                let own: Vec<&read::Field> = read.by_ref().take(fields.len()).collect();
                for field in fields {
                    let of = own.iter().find(|own| own.name == field.rust);
                    match of.map(|of| self.owned(&of.ty, types)) {
                        Some(Ok(twin)) => field.twin = Some(twin),
                        Some(Err(why)) => problems.push(format!("`{path}`: {}: {why}", field.rust)),
                        None => problems.push(format!("`{path}`: {} is no field", field.rust)),
                    }
                }
            };
            match &mut ty.shape {
                Shape::Struct(_, fields) => each(fields),
                Shape::Plain(arms) | Shape::Arms(arms) => {
                    // The arms stand in the order of their numbers, and are read in the
                    // facade's.
                    let Kind::Enum(order) = &self.surface.types[path].kind else {
                        continue;
                    };
                    for own in order {
                        let arm = arms.iter_mut().find(|arm| arm.name == own.name);
                        if let Some(arm) = arm {
                            each(&mut arm.fields);
                        }
                    }
                }
                Shape::Wraps(_) | Shape::Object => {}
            }
            ty.twin = true;
            types.insert(path.clone(), ty);
        }
        problems
    }

    /// Whether a field of type `ty` lends a value that borrows, or has one that
    /// does.
    fn lends(&self, ty: &Ty, types: &BTreeMap<String, Type>) -> bool {
        match ty {
            Ty::Ref { to, .. } => {
                let of = match &**to {
                    Ty::Slice(of) => of,
                    to => to,
                };
                match of {
                    Ty::Path {
                        name: Name::Facade(path),
                        ..
                    } => types
                        .get(path)
                        .is_some_and(|ty| ty.borrows && !ty.is_object()),
                    _ => false,
                }
            }
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => self.twins.contains(path),
            Ty::Path {
                name: Name::Std(_),
                args,
            } => args.iter().any(|one| self.lends(one, types)),
            _ => false,
        }
    }

    /// What a twin owns for a field of type `ty`, and what is lent of that, `{}` a
    /// reference to it.
    fn owned(&self, ty: &Ty, types: &BTreeMap<String, Type>) -> Result<(String, String), String> {
        // A type names the lifetime that code outside of one leaves out.
        let lasting = |text: String| text.replace("'_", "'a").replace('&', "&'a ");
        let is_twin = |ty: &Ty| match ty {
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => self.twins.contains(path),
            _ => false,
        };
        let twin = |ty: &Ty| match ty {
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => format!("super::lend::{}<'a>", self.name(path)),
            _ => String::new(),
        };
        if !self.lends(ty, types) {
            return Ok((lasting(self.rust(ty)?), "Clone::clone({})".to_string()));
        }
        match ty {
            Ty::Ref { to, .. } => {
                let (of, is_list) = match &**to {
                    Ty::Slice(of) => (&**of, true),
                    to => (to, false),
                };
                if is_twin(of) {
                    return Err(format!("no rule lends `{ty}` twice over"));
                }
                let of = lasting(self.rust(of)?);
                let own = if is_list { format!("Vec<{of}>") } else { of };
                Ok((own, "{}".to_string()))
            }
            of if is_twin(of) => Ok((twin(of), "{}.lent()".to_string())),
            other => match other.std() {
                Some(("Option", [of])) if is_twin(of) => {
                    let lend = "{}.as_ref().map(|own| own.lent())";
                    Ok((format!("Option<{}>", twin(of)), lend.to_string()))
                }
                Some(("Vec", [of])) if is_twin(of) => {
                    let lend = "{}.iter().map(|own| own.lent()).collect()";
                    Ok((format!("Vec<{}>", twin(of)), lend.to_string()))
                }
                _ => Err(format!("no rule owns what `{ty}` lends")),
            },
        }
    }

    /// The name every surface has the type at `path` under: its last where it
    /// is the only public type of that name or stands at the facade's root,
    /// and its whole path's otherwise; or the spec's.
    fn name(&self, path: &str) -> String {
        if let Some(name) = self.spec.names.get(path) {
            return name.clone();
        }
        let last = path.rsplit("::").next().unwrap_or(path);
        let end = format!("::{last}");
        let paths = self.surface.types.keys();
        let shared = paths.filter(|p| *p == last || p.ends_with(&end)).count() > 1;
        if last == path || !shared {
            return last.to_string();
        }
        path.split("::").map(pascal).collect()
    }

    fn ty(&self, ty: &read::Type, ledger: &mut Ledger) -> Result<Type, String> {
        let has = |name: &str| ty.traits.contains(name);
        if !ty.parameters.is_empty() {
            return Err(format!("it is generic over {}", ty.parameters.join(", ")));
        }
        let name = self.name(&ty.path);
        if let Some(language) = reach::of(&name) {
            return Err(format!(
                "every file of {language} has a `{name}` of its own: the spec's `name` gives it another"
            ));
        }
        let numbers = ledger.of(&ty.path);
        let number = numbers.number;
        let field =
            |numbers: &mut super::ledger::Type, arm: &str, of: usize, field: &read::Field| {
                let name = match field.name.parse::<usize>() {
                    Err(_) => field.name.clone(),
                    Ok(_) if of == 1 => "value".to_string(),
                    Ok(place) => format!("value_{place}"),
                };
                let order = numbers.fields.entry(arm.to_string()).or_default();
                let place = order.number(&name);
                let is = self
                    .is(&field.ty)
                    .map_err(|why| format!("{}: {why}", field.name))?;
                Ok::<Field, String>(Field {
                    rust: field.name.clone(),
                    name,
                    place,
                    is,
                    lasts: !ty.borrows && lasts(&field.ty),
                    twin: None,
                    counts: counts(&field.ty),
                    doc: field.doc.clone(),
                })
            };
        // A reference in a type without a lifetime of its own lasts for ever,
        // as nothing a host hands in does. A live object is handed in as it
        // is, whatever it holds.
        let mut made = ty.borrows || !holds_reference(&ty.kind);
        let mut maker = None;
        let hold = match &ty.kind {
            Kind::Trait => Hold::Dyn,
            _ if self.spec.shared.contains(&ty.base) => Hold::Shared,
            _ => Hold::Own,
        };
        let shape = match &ty.kind {
            Kind::Struct { form, fields } => {
                if self.spec.objects.contains(&ty.path) {
                    Shape::Object
                } else if let Some((read, make)) = self.spec.numbers.get(&ty.path) {
                    Shape::Wraps(Box::new(self.wraps(ty, read, make)?))
                } else if fields.iter().all(|field| field.public) {
                    let mut all = Vec::new();
                    for each in fields {
                        all.push(field(numbers, "", fields.len(), each)?);
                    }
                    all.sort_by_key(|field| field.place);
                    if ty.open && !has("Default") {
                        maker = self.maker(ty, &all)?;
                        made &= maker.is_some();
                    }
                    Shape::Struct(*form, all)
                } else {
                    Shape::Object
                }
            }
            Kind::Enum(arms) => {
                // One the header has by hand keeps the numbers it has there.
                let names: Vec<&str> = arms.iter().map(|arm| arm.name.as_str()).collect();
                let is_plain = arms.iter().all(|arm| arm.fields.is_empty());
                let own = self.name(&ty.path);
                if let Some(given) = self.hand.numbers(&own, &names).filter(|_| is_plain) {
                    let mut order: Vec<_> = given.iter().zip(&names).collect();
                    order.sort();
                    for (number, name) in order {
                        if numbers.arms.number(name) != *number {
                            return Err(format!(
                                "its arm `{name}` is {number} in the header and another in the ledger"
                            ));
                        }
                    }
                }
                let mut all = Vec::new();
                for arm in arms {
                    let mut fields = Vec::new();
                    for each in &arm.fields {
                        let planned = field(numbers, &arm.name, arm.fields.len(), each)
                            .map_err(|why| format!("{}.{why}", arm.name))?;
                        fields.push(planned);
                    }
                    fields.sort_by_key(|field| field.place);
                    let blank = self.blank(ty, arm)?;
                    made &= !arm.open || blank.is_some();
                    all.push(Arm {
                        name: arm.name.clone(),
                        number: numbers.arms.number(&arm.name),
                        open: arm.open,
                        blank,
                        form: arm.form,
                        fields,
                        doc: arm.doc.clone(),
                    });
                }
                all.sort_by_key(|arm| arm.number);
                if all.iter().all(|arm| arm.fields.is_empty()) {
                    Shape::Plain(all)
                } else {
                    Shape::Arms(all)
                }
            }
            Kind::Trait if self.spec.traits.contains_key(&ty.path) => Shape::Object,
            Kind::Trait => return Err("it is a trait".to_string()),
            Kind::Alias(_) => return Err("it is another name of a type".to_string()),
        };
        let now: Vec<(&str, Vec<&str>)> = match &shape {
            Shape::Struct(_, fields) => {
                vec![("", fields.iter().map(|field| field.name.as_str()).collect())]
            }
            Shape::Plain(arms) | Shape::Arms(arms) => {
                let each = arms.iter().map(|arm| {
                    let fields = arm.fields.iter().map(|field| field.name.as_str());
                    (arm.name.as_str(), fields.collect())
                });
                each.collect()
            }
            Shape::Wraps(_) | Shape::Object => Vec::new(),
        };
        numbers.keep(&now);
        // A handle has a share of what is shared, and a value none to give up.
        let is_shared = |name: &&Name| match name {
            Name::Facade(path) => self.spec.shared.contains(path),
            _ => false,
        };
        let mut held = fields_of(&ty.kind).into_iter();
        made &= !held.any(|field| field.ty.names().iter().any(is_shared));
        made |= matches!(shape, Shape::Object);
        let name = self.name(&ty.path);
        let mut carried = BTreeMap::new();
        for (surface, word) in Side::ALL {
            let said = self.spec.carried.get(&ty.path);
            let own = said.and_then(|said| said.get(word));
            let all = said.and_then(|said| said.get("all"));
            let named = |own: &String| match own.as_str() {
                "" => surface.spelled(&name),
                own => surface.spelled(own),
            };
            let own = own.or(all).map(named);
            carried.extend(own.map(|name| (surface, name)));
        }
        if let Shape::Plain(arms) = &shape {
            let arms: Vec<&str> = arms.iter().map(|arm| arm.name.as_str()).collect();
            if self.hand.numbers(&name, &arms).is_some() {
                for (surface, _) in Side::ALL {
                    let own = self.hand.plain(surface, &name);
                    carried.extend(own.map(|own| (surface, own)));
                }
            }
        }
        // A value of JavaScript's is an interface, whose name has nothing
        // before it as every class written by hand has.
        let is_taken = |side: &Side| {
            let is_apart = *side == Side::JavaScript && !matches!(shape, Shape::Object);
            !carried.contains_key(side) && !is_apart && self.hand.has(*side, &name)
        };
        let sides = Side::ALL.iter().map(|(side, _)| *side);
        let taken = sides.filter(is_taken).collect();
        let is_there = self.hand.has(Side::C, &format!("{name}Kind"));
        let arms = if is_there { "Arm" } else { "Kind" };
        let generics: Result<Vec<String>, String> =
            ty.args.iter().map(|one| self.rust(one)).collect();
        let generics = match &generics?[..] {
            [] => String::new(),
            all => format!("<{}>", all.join(", ")),
        };
        Ok(Type {
            path: ty.path.clone(),
            base: ty.base.clone(),
            generics,
            hold,
            maker,
            carried,
            taken,
            arms,
            name,
            number,
            shape,
            borrows: ty.borrows,
            keeps: false,
            twin: false,
            default: has("Default"),
            open: ty.open,
            clone: has("Clone") || hold != Hold::Own,
            made,
            doc: ty.doc.clone(),
        })
    }

    /// What a call that makes a `ty` answers with, where it makes one.
    fn answers(&self, call: &read::Call, ty: &read::Type) -> Option<Answers> {
        let is_own = |of: &Ty| match of {
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => *path == ty.path,
            _ => false,
        };
        match call.answer.std() {
            _ if is_own(&call.answer) => Some(Answers::Value),
            Some(("Option", [of])) if is_own(of) => Some(Answers::Option),
            Some(("Result", [of, _])) if is_own(of) => Some(Answers::Result),
            _ => None,
        }
    }

    /// The type behind the calls `read` and `make`.
    fn wraps(&self, ty: &read::Type, read: &str, make: &str) -> Result<Wraps, String> {
        let call = |name: &str| {
            let call = self.surface.calls.get(&format!("{}::{name}", ty.path));
            call.ok_or_else(|| format!("it has no `{name}`"))
        };
        let (reads, makes) = (call(read)?, call(make)?);
        let answers = self.answers(makes, ty);
        let answers = answers.ok_or_else(|| format!("`{make}` makes none"))?;
        let [(_, taken)] = &makes.args[..] else {
            return Err(format!("`{make}` takes more than one"));
        };
        let own = match reads.receiver {
            Receiver::Consume => "{}",
            _ => "&{}",
        };
        // What is lent is made the value's own.
        let after = match &reads.answer {
            Ty::Ref { .. } => ".to_owned()",
            Ty::Bounds { .. } => ".collect::<Vec<_>>()",
            other if matches!(other.std(), Some(("Iter", _))) => ".cloned().collect::<Vec<_>>()",
            _ => "",
        };
        let (of, lend) = self.own(taken)?;
        Ok(Wraps {
            is: self.is(&reads.answer)?,
            read: format!("{}({own}){after}", self.path(reads)?),
            make: makes.path.clone(),
            made: format!("{}({lend})", self.path(makes)?),
            of,
            answers,
        })
    }

    /// The call that makes an arm no other crate can write out, of the arm of
    /// another enum the spec says.
    fn blank(&self, ty: &read::Type, arm: &read::Arm) -> Result<Option<String>, String> {
        let Some((call, of, names)) = self.spec.arms.get(&ty.path).filter(|_| arm.open) else {
            return Ok(None);
        };
        let name = names.get(&arm.name).unwrap_or(&arm.name);
        let own = self.surface.types.get(of).map(|of| &of.kind);
        let is_there = |all: &[read::Arm]| all.iter().any(|one| one.name == *name);
        if !matches!(own, Some(Kind::Enum(all)) if is_there(all)) {
            return Err(format!("`{of}` has no arm `{name}`"));
        }
        let path = format!("{}::{call}", ty.path);
        let call = self.surface.calls.get(&path);
        let call = call.ok_or_else(|| format!("the facade has no `{path}`"))?;
        Ok(Some(format!(
            "{}(&tinker_pdf::{of}::{name})",
            self.path(call)?
        )))
    }

    /// The call that makes a struct no other crate can write out: the one the
    /// spec says, or its `new` where each argument has a field's name.
    fn maker(&self, ty: &read::Type, fields: &[Field]) -> Result<Option<Maker>, String> {
        let said = self.spec.made.get(&ty.path);
        let name = said.map_or("new", |(name, _)| name.as_str());
        let Some(call) = self.surface.calls.get(&format!("{}::{name}", ty.path)) else {
            return Ok(None);
        };
        let Some(answers) = self.answers(call, ty) else {
            return Ok(None);
        };
        let mut args = Vec::new();
        for (at, (name, of)) in call.args.iter().enumerate() {
            let name = match said {
                Some((_, names)) => names.get(at).unwrap_or(name),
                None => name,
            };
            let Some(field) = fields.iter().find(|field| field.name == *name) else {
                return match said {
                    Some(_) => Err(format!("it has no field `{name}`")),
                    None => Ok(None),
                };
            };
            let (make, lend) = self.own(of)?;
            args.push((field.place, make, lend));
        }
        Ok(Some(Maker {
            call: self.path(call)?,
            args,
            answers,
        }))
    }

    /// A call as Rust outside the facade names it.
    fn path(&self, call: &read::Call) -> Result<String, String> {
        let of = |all: &[Ty]| -> Result<String, String> {
            let all: Result<Vec<String>, String> = all.iter().map(|ty| self.rust(ty)).collect();
            Ok(match &all?[..] {
                [] => String::new(),
                all => format!("::<{}>", all.join(", ")),
            })
        };
        let own = of(&call.generics)?;
        let owner = call
            .owner
            .as_ref()
            .and_then(|owner| self.surface.types.get(owner));
        Ok(match owner {
            // One of several of a generic call has a name of its own.
            Some(ty) => {
                let name = call.base.rsplit("::").next().unwrap_or(&call.name);
                let whole = format!("tinker_pdf::{}{}", ty.base, of(&ty.args)?);
                match &call.by {
                    Some(by) => format!("<{whole} as tinker_pdf::{by}>::{name}{own}"),
                    None => format!("{whole}::{name}{own}"),
                }
            }
            None => format!("tinker_pdf::{}{own}", call.base),
        })
    }

    /// The trait an object of any type is of, where it is one the spec has
    /// cross.
    fn dynamic<'t>(&self, ty: &'t Ty) -> Option<&'t String> {
        let Ty::Bounds { dynamic: true, all } = ty else {
            return None;
        };
        all.iter().find_map(|bound| match bound {
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => self.spec.traits.contains_key(path).then_some(path),
            _ => None,
        })
    }

    /// What a value of type `ty` is.
    fn is(&self, ty: &Ty) -> Result<Is, String> {
        let list = |of: &Ty| -> Result<Is, String> {
            if *of == Ty::Prim("u8".to_string()) {
                Ok(Is::Bytes)
            } else {
                Ok(Is::List(Box::new(self.is(of)?)))
            }
        };
        let no_rule = || Err(format!("no rule carries `{ty}`"));
        if let Some(path) = self.dynamic(ty) {
            if !self.crossing.contains(path.as_str()) {
                return Err(format!("no area has `{path}` cross"));
            }
            return Ok(Is::Type(path.clone()));
        }
        match ty {
            Ty::Prim(name) => Ok(match name.as_str() {
                "bool" => Is::Bool,
                "char" => Is::Char,
                "str" | "String" => Is::Text,
                "f32" | "f64" => Is::Real,
                "usize" => Is::Size,
                "isize" => Is::Int(64),
                other => {
                    let bits = other[1..].parse().ok().filter(|bits| *bits <= 64);
                    match (bits, other.starts_with('u')) {
                        (Some(bits), true) => Is::Uint(bits),
                        (Some(bits), false) => Is::Int(bits),
                        (None, _) => return no_rule(),
                    }
                }
            }),
            Ty::Ref { mutable: false, to } => self.is(to),
            Ty::Slice(of) | Ty::Array(of, _) => list(of),
            Ty::Tuple(all) if all.is_empty() => Ok(Is::Nothing),
            Ty::Tuple(all) => {
                let parts: Result<Vec<Is>, String> = all.iter().map(|ty| self.is(ty)).collect();
                Ok(Is::Tuple(parts?))
            }
            Ty::Path {
                name: Name::Facade(path),
                args,
            } => {
                if path == "Name" {
                    return Ok(Is::Bytes);
                }
                if !args.is_empty() {
                    return no_rule();
                }
                if !self.crossing.contains(path.as_str()) {
                    return Err(format!("no area has `{path}` cross"));
                }
                Ok(Is::Type(path.clone()))
            }
            Ty::Path {
                name: Name::Std(name),
                args,
            } => match (name.as_str(), &args[..]) {
                ("Option", [of]) => match self.is(of)? {
                    Is::Option(_) | Is::Nothing => no_rule(),
                    is => Ok(Is::Option(Box::new(is))),
                },
                ("Vec" | "Iter", [of]) => list(of),
                ("BTreeSet", [of]) => Ok(Is::List(Box::new(self.is(of)?))),
                ("Box" | "Arc" | "Cow", [of]) => self.is(of),
                ("Range" | "RangeInclusive", [of]) => {
                    let of = self.is(of)?;
                    Ok(Is::Tuple(vec![of.clone(), of]))
                }
                ("BTreeMap", [key, value]) => {
                    let pair = Is::Tuple(vec![self.is(key)?, self.is(value)?]);
                    Ok(Is::List(Box::new(pair)))
                }
                ("Duration", []) => Ok(Is::Uint(64)),
                // What the system says of a failure, in its own words.
                ("ErrorKind", []) => Ok(Is::Text),
                ("Result", [right, wrong]) => Ok(Is::Result(
                    Box::new(self.is(right)?),
                    Box::new(self.is(wrong)?),
                )),
                _ => no_rule(),
            },
            Ty::Bounds {
                dynamic: false,
                all,
            } => {
                for bound in all {
                    let Some((name, args)) = bound.std() else {
                        continue;
                    };
                    match (name, args) {
                        ("Into" | "AsRef", [of]) => return self.is(of),
                        (
                            "Iterator" | "IntoIterator" | "DoubleEndedIterator",
                            [Ty::Bound(_, of)],
                        ) => {
                            return list(of);
                        }
                        _ => {}
                    }
                }
                no_rule()
            }
            _ => no_rule(),
        }
    }

    /// The live object a type is, if it is one, and whether it is a share of
    /// it.
    fn object<'t>(&self, ty: &Ty, types: &'t BTreeMap<String, Type>) -> Option<(&'t Type, bool)> {
        let of = |ty: &Ty| {
            let path = match ty {
                Ty::Path {
                    name: Name::Facade(path),
                    ..
                } => path,
                other => self.dynamic(other)?,
            };
            types.get(path).filter(|ty| ty.is_object())
        };
        match ty.std() {
            Some(("Arc", [inner])) => {
                let own = of(inner).filter(|ty| ty.hold != Hold::Own);
                own.map(|ty| (ty, true))
            }
            _ => of(ty).map(|ty| (ty, false)),
        }
    }

    /// How a call takes an argument of the type, and what it is.
    fn arg(&self, ty: &Ty, types: &BTreeMap<String, Type>) -> Result<Arg, String> {
        // What takes all that a type is made of takes one of the type.
        let ty = match ty {
            Ty::Bounds {
                dynamic: false,
                all,
            } => {
                let mut into = all.iter().filter_map(|bound| match bound.std() {
                    Some(("Into", [of])) => Some(of),
                    _ => None,
                });
                into.next().unwrap_or(ty)
            }
            ty => ty,
        };
        let arg = |is: Is, taken: Taken, make: String, lend: &str| Arg {
            name: String::new(),
            is,
            taken,
            make,
            lend: lend.to_string(),
            counts: counts(ty),
        };
        if let Some((args, answer, lend)) = function(ty) {
            let each: Result<Vec<Is>, String> = args.iter().map(|ty| self.is(ty)).collect();
            let answers = self.is(answer)?;
            let make = match answers {
                Is::Nothing => "()".to_string(),
                _ => self.own(answer)?.0,
            };
            if args.iter().any(|ty| names(ty, &self.naming)) {
                return Err(format!("no table says the names `{ty}` is called with"));
            }
            let is = Is::Function(each?, Box::new(answers));
            return Ok(arg(is, Taken::Called, make, lend));
        }
        if let Some(path) = self.asked(ty) {
            let (_, is, make, typed) = self.method(path)?;
            let lend = format!("&|{typed}| {{call}}");
            return Ok(arg(is, Taken::Called, make, &lend));
        }
        let object = |ty: &Type| (Is::Type(ty.path.clone()), ty.held());
        // What may be left out, and what is there of it.
        let (inner, optional) = match ty.std() {
            Some(("Option", [inner])) => (inner, true),
            _ => (ty, false),
        };
        let whole = |is: Is| {
            if optional {
                Is::Option(Box::new(is))
            } else {
                is
            }
        };
        match inner {
            Ty::Ref { mutable, to } => {
                if let Some((own, is_share)) = self.object(to, types) {
                    if *mutable && own.hold != Hold::Own {
                        return Err(format!("`{}` is shared, and `{ty}` changes it", own.path));
                    }
                    let (is, make) = object(own);
                    let taken = if *mutable { Taken::Held } else { Taken::Lent };
                    // What is shared is lent out of the share, which Rust does
                    // by itself but inside an option.
                    let is_inside = own.hold != Hold::Own && !is_share && optional;
                    let lend = if is_inside {
                        "{}.map(|own| &**own)"
                    } else {
                        "{}"
                    };
                    return Ok(arg(whole(is), taken, make, lend));
                }
                if *mutable {
                    if optional {
                        return Err(format!("no rule changes `{ty}`"));
                    }
                    // A list is changed in a copy the call lends out of.
                    let make = match &**to {
                        Ty::Slice(of) => format!("Vec<{}>", self.rust(of)?),
                        to => self.rust(to)?,
                    };
                    return Ok(arg(self.is(to)?, Taken::Changed, make, "&mut {}"));
                }
            }
            other => {
                if let Some((own, is_share)) = self.object(other, types) {
                    if own.hold != Hold::Own && !is_share {
                        return Err(format!("`{}` is shared, and `{ty}` uses it up", own.path));
                    }
                    let (is, make) = object(own);
                    return Ok(arg(whole(is), Taken::Spent, make, "{}"));
                }
            }
        }
        let is = self.is(ty)?;
        let (make, lend) = self.own(ty)?;
        Ok(arg(is, Taken::Made, make, &lend))
    }

    fn call(&self, call: &read::Call, types: &BTreeMap<String, Type>) -> Result<Call, String> {
        let owner = match &call.owner {
            Some(owner) => {
                let ty = types.get(owner);
                Some(ty.ok_or_else(|| format!("no area has `{owner}` cross"))?)
            }
            None => None,
        };
        if let Some((name, _)) = call.parameters.first() {
            return Err(format!("it is generic over `{name}`"));
        }
        // A value is handed over again for each call on it.
        let is_on = call.receiver != Receiver::None;
        if let Some(ty) = owner.filter(|ty| is_on && !ty.is_object() && !ty.made) {
            return Err(format!("a host cannot make the `{}` it is on", ty.path));
        }
        let mut args = Vec::new();
        for (name, ty) in &call.args {
            let wrong = |why| format!("its argument `{name}`: {why}");
            let arg = self.arg(ty, types).map_err(wrong)?;
            if let Some(path) = unmade(&arg.is, types).filter(|_| arg.taken == Taken::Made) {
                return Err(wrong(format!("a host cannot make a `{path}`")));
            }
            args.push(Arg {
                name: name.clone(),
                ..arg
            });
        }
        let (answer, error) = match call.answer.std() {
            Some(("Result", [right, wrong])) => (right, Some(self.is(wrong)?)),
            _ => (&call.answer, None),
        };
        let collected = match answer {
            Ty::Bounds { .. } => true,
            other => matches!(other.std(), Some(("Iter", _))),
        };
        let lent = match answer {
            Ty::Ref { to, .. } => self.object(to, types),
            other => match other.std() {
                Some(("Option", [Ty::Ref { to, .. }])) => self.object(to, types),
                _ => None,
            },
        };
        // A share is one's own to hand on, and what it is of is not.
        let is_kept =
            |(ty, is_share): &(&Type, bool)| !ty.clone || (ty.hold != Hold::Own && !is_share);
        if let Some((ty, _)) = lent.filter(is_kept) {
            return Err(format!(
                "its answer is lent, and `{}` has no clone",
                ty.path
            ));
        }
        let inner = match answer.std() {
            Some(("Option", [of])) => of,
            _ => answer,
        };
        let handed = self.object(inner, types);
        let wraps = handed.is_some_and(|(ty, is_share)| ty.hold == Hold::Shared && !is_share);
        let shared = handed.or(lent).filter(|(ty, _)| ty.hold == Hold::Shared);
        let own = self
            .is(answer)
            .map_err(|why| format!("its answer: {why}"))?;
        let is_value = owner.is_some_and(|ty| !ty.is_object());
        let changes = is_value && call.receiver == Receiver::Change;
        let mut became = Vec::new();
        if let (Some(owner), true) = (owner, changes) {
            became.push(Is::Type(owner.path.clone()));
        }
        let changed = args.iter().filter(|arg| arg.taken == Taken::Changed);
        became.extend(changed.map(|arg| arg.is.clone()));
        let answers = own != Is::Nothing;
        let whole = match (answers, &became[..]) {
            (_, []) => own,
            (false, [only]) => only.clone(),
            (false, _) => Is::Tuple(became),
            (true, _) => Is::Tuple([vec![own], became].concat()),
        };
        // What names there are are those of the first live object that has a
        // table of them.
        let types_of = call.args.iter().map(|(_, ty)| ty);
        let owns = owner.is_some_and(|ty| self.naming.contains(ty.path.as_str()));
        let has_names = owns
            || types_of
                .chain([&call.answer])
                .any(|ty| names(ty, &self.naming));
        let interns = |is: &Is| matches!(is, Is::Type(path) if self.spec.interns.contains(path));
        let on = owner.filter(|_| call.receiver != Receiver::None);
        let on = on.map(|ty| Is::Type(ty.path.clone()));
        let places = usize::from(on.is_some());
        let of_args = args.iter().position(|arg| interns(&arg.is));
        let holder = match on.filter(interns) {
            Some(_) => Some(0),
            None => of_args.map(|at| at + places),
        };
        let place = |name: &String| {
            let at = args.iter().position(|arg| arg.name == *name);
            at.map(|at| at + places)
                .ok_or_else(|| format!("it has no argument `{name}`"))
        };
        let mut tables = Vec::new();
        for (arg, of) in self.spec.tables.get(&call.path).into_iter().flatten() {
            tables.push((place(arg)?, place(of)?));
        }
        let rust = match call.written {
            Written::Step => {
                let own = owner.map(Type::rust).unwrap_or_default();
                format!("<{own} as Iterator>::next")
            }
            Written::Function | Written::Constant => self.path(call)?,
        };
        let module: Vec<String> = match &call.owner {
            Some(_) => Vec::new(),
            None => {
                let mut segments: Vec<String> = call.path.split("::").map(str::to_string).collect();
                segments.pop();
                segments
            }
        };
        Ok(Call {
            path: call.path.clone(),
            name: call.name.clone(),
            owner: call.owner.clone(),
            module,
            receiver: call.receiver,
            args,
            answer: whole,
            answers,
            changes,
            error,
            lent: lent.is_some(),
            collected,
            body: (call.written == Written::Constant).then(|| rust.clone()),
            rust,
            steps: call.written == Written::Step,
            wraps,
            share: shared.map(|(ty, _)| ty.number),
            spells: matches!(inner, Ty::Path { name: Name::Facade(path), .. } if path == "Name"),
            names: holder.filter(|_| has_names),
            tables,
            on_workers: call.args.iter().any(|(_, ty)| is_shared(ty)),
            taken: BTreeSet::new(),
            doc: call.doc.clone(),
        })
    }

    /// A public field of a live object, as a call that hands back a copy.
    fn field_call(&self, ty: &Type, field: &read::Field) -> Result<Call, String> {
        let names = self.spec.interns.contains(&ty.path) && names(&field.ty, &self.naming);
        let answer = self.is(&field.ty)?;
        // What stands in a box of its own is handed out of it.
        let is_boxed = |ty: &Ty| matches!(ty.std(), Some(("Box", [_])));
        let own = match field.ty.std() {
            Some(("Option", [of])) if is_boxed(of) => "as_deref().cloned()",
            _ if is_boxed(&field.ty) => "as_ref().clone()",
            _ => "clone()",
        };
        Ok(Call {
            body: Some(format!("{{}}.{}.{own}", field.name)),
            names: names.then_some(0),
            doc: field.doc.clone(),
            ..made_call(ty, &field.name, Receiver::Read, answer)
        })
    }

    /// The one method a trait asks of a type as a function of the host's. What the
    /// trait answers itself is asked of no host ([`Planner::asked_too`]).
    fn method(&self, path: &str) -> Result<(String, Is, String, String), String> {
        let asked = self.surface.asked.get(path).into_iter().flatten();
        let mut own = asked.filter(|call| !self.surface.provided.contains(&call.path));
        let (Some(own), None) = (own.next(), own.next()) else {
            return Err(
                "a trait that asks for one method is a function, and it asks for another number"
                    .to_string(),
            );
        };
        self.function(own)
    }

    /// The methods that a trait has an answer of its own to and the spec asks a host
    /// for all the same.
    fn asked_too(&self, path: &str) -> impl Iterator<Item = &read::Call> {
        let asked = self.surface.asked.get(path).into_iter().flatten();
        asked.filter(|call| self.spec.asks.contains(&call.path))
    }

    /// A method of a trait as a function of the host's: its name, what it is, the
    /// type its answer is made as, and the parameters of the closure that asks it.
    fn function(&self, own: &read::Call) -> Result<(String, Is, String, String), String> {
        if own.args.iter().any(|(_, ty)| names(ty, &self.naming)) {
            return Err(format!(
                "no table says the names `{}` is called with",
                own.path
            ));
        }
        let mut each = Vec::new();
        let mut typed = Vec::new();
        for (at, (_, ty)) in own.args.iter().enumerate() {
            each.push(self.is(ty)?);
            typed.push(format!("p{at}: {}", self.rust(ty)?));
        }
        let answers = self.is(&own.answer)?;
        let make = match answers {
            Is::Nothing => "()".to_string(),
            _ => self.own(&own.answer)?.0,
        };
        let is = Is::Function(each, Box::new(answers));
        Ok((own.name.clone(), is, make, typed.join(", ")))
    }

    /// The call that makes an object of the trait `ty` of a function of the
    /// host's, or of one for each of the calls that it is asked for, which the
    /// facade has a tuple of them for.
    fn of_function(&self, ty: &Type) -> Result<Call, String> {
        let mut own = vec![self.method(&ty.path)?];
        for call in self.asked_too(&ty.path) {
            own.push(self.function(call)?);
        }
        let (lend, body, doc) = match own.len() {
            1 => (
                format!(
                    "std::sync::Arc::new(move |{{typed}}| {{call}}) as {}",
                    ty.held()
                ),
                "{}".to_string(),
                [
                    "One that answers as the function does, which is kept until nothing that was",
                    "handed this is left and may be called from any thread until then. What it",
                    "throws reaches no caller: it has answered nothing.",
                ],
            ),
            count => (
                "move |{typed}| {call}".to_string(),
                format!(
                    "std::sync::Arc::new(({})) as {}",
                    vec!["{}"; count].join(", "),
                    ty.held()
                ),
                [
                    "One that answers as the functions do, which are kept until nothing that was",
                    "handed this is left and may be called from any thread until then. What they",
                    "throw reaches no caller: they have answered nothing.",
                ],
            ),
        };
        let args = own.into_iter().map(|(name, is, make, typed)| Arg {
            name,
            is,
            taken: Taken::Kept,
            make,
            lend: lend.replace("{typed}", &typed),
            counts: Vec::new(),
        });
        Ok(Call {
            args: args.collect(),
            body: Some(body),
            doc: doc.map(str::to_string).to_vec(),
            ..made_call(ty, "of", Receiver::None, Is::Type(ty.path.clone()))
        })
    }

    /// The trait of one method that an argument is lent an object of, where
    /// the spec says a function of the host's is one for the call.
    fn asked<'t>(&self, ty: &'t Ty) -> Option<&'t String> {
        let Ty::Ref { mutable: false, to } = ty else {
            return None;
        };
        let Ty::Bounds { dynamic: true, all } = &**to else {
            return None;
        };
        all.iter().find_map(|bound| match bound {
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => self.spec.functions.contains(path).then_some(path),
            _ => None,
        })
    }

    /// The call that makes a live object as the facade's default has it, where
    /// no call without arguments does.
    fn default_call(&self, ty: &Type) -> Option<Call> {
        let is_by_hand = !ty.carried.is_empty();
        let new = self.surface.calls.get(&format!("{}::new", ty.path));
        let is_new = new.is_some_and(|new| new.args.is_empty());
        if !ty.is_object() || !ty.default || is_by_hand || is_new {
            return None;
        }
        Some(Call {
            doc: vec!["One as the facade's default has it.".to_string()],
            ..made_call(ty, "default", Receiver::None, Is::Type(ty.path.clone()))
        })
    }

    /// The type a host's value is made as for an argument of type `ty`, and
    /// what is written for the argument, `{}` the made value.
    fn own(&self, ty: &Ty) -> Result<(String, String), String> {
        let same = |make: String| Ok((make, "{}".to_string()));
        let no_rule = || Err(format!("no rule hands over `{ty}`"));
        match ty {
            Ty::Ref { mutable: false, to } => match &**to {
                Ty::Prim(name) if name == "str" => same("&str".to_string()),
                Ty::Slice(of) => {
                    let (make, lend) = self.own(of)?;
                    if lend == "{}" {
                        return Ok((format!("Vec<{make}>"), "&{}".to_string()));
                    }
                    // Each is lent already, a list as the slice it is.
                    let is_list =
                        matches!(&**of, Ty::Ref { to, .. } if matches!(&**to, Ty::Slice(_)));
                    let each = match lend.as_str() {
                        "&{}" if is_list => "one.as_slice()".to_string(),
                        "&{}" => "one".to_string(),
                        lend => lend.replace("{}", "one"),
                    };
                    let all = format!("&{{}}.iter().map(|one| {each}).collect::<Vec<_>>()");
                    Ok((format!("Vec<{make}>"), all))
                }
                other => {
                    let (make, lend) = self.own(other)?;
                    match lend.as_str() {
                        "{}" | LENT => Ok((make, format!("&{lend}"))),
                        _ => no_rule(),
                    }
                }
            },
            Ty::Path {
                name: Name::Std(name),
                args,
            } if name == "Option" && args.len() == 1 => {
                let (make, lend) = self.own(&args[0])?;
                let make = format!("Option<{make}>");
                match lend.as_str() {
                    "{}" => same(make),
                    "&{}" if make.starts_with("Option<Vec<") => {
                        Ok((make, "{}.as_deref()".to_string()))
                    }
                    "&{}" => Ok((make, "{}.as_ref()".to_string())),
                    LENT => Ok((make, "{}.as_ref().map(|own| own.lent())".to_string())),
                    _ => no_rule(),
                }
            }
            Ty::Bounds {
                dynamic: false,
                all,
            } => {
                for bound in all {
                    match bound.std() {
                        Some(("Into", [of])) => return self.own(of),
                        Some(("AsRef", [Ty::Slice(of)])) => {
                            return same(format!("Vec<{}>", self.rust(of)?));
                        }
                        Some(("AsRef", _)) => return same("String".to_string()),
                        Some(("IntoIterator", [Ty::Bound(_, of)])) => {
                            let (make, lend) = self.own(of)?;
                            let make = format!("Vec<{make}>");
                            if lend == LENT {
                                return Ok((make, "{}.iter().map(|own| own.lent())".to_string()));
                            }
                            return same(make);
                        }
                        Some(("Iterator" | "DoubleEndedIterator", [Ty::Bound(_, of)])) => {
                            let make = format!("Vec<{}>", self.own(of)?.0);
                            return Ok((make, "{}.into_iter()".to_string()));
                        }
                        _ => {}
                    }
                }
                no_rule()
            }
            Ty::Path {
                name: Name::Facade(path),
                ..
            } if self.twins.contains(path) => {
                let make = format!("tinker_pdf_values::lend::{}<'_>", self.name(path));
                Ok((make, LENT.to_string()))
            }
            other => same(self.rust(other)?),
        }
    }

    /// `ty` as Rust code outside the facade writes it.
    fn rust(&self, ty: &Ty) -> Result<String, String> {
        let list = |all: &[Ty]| -> Result<String, String> {
            let all: Result<Vec<String>, String> = all.iter().map(|ty| self.rust(ty)).collect();
            Ok(all?.join(", "))
        };
        Ok(match ty {
            Ty::Prim(name) => name.clone(),
            Ty::Ref { mutable: false, to } => format!("&{}", self.rust(to)?),
            Ty::Slice(of) => format!("[{}]", self.rust(of)?),
            Ty::Array(of, count) => format!("[{}; {count}]", self.rust(of)?),
            Ty::Tuple(all) => format!("({})", list(all)?),
            Ty::Path {
                name: Name::Facade(path),
                ..
            } => {
                let ty = self.surface.types.get(path);
                let borrows = if ty.is_some_and(|ty| ty.borrows) {
                    "<'_>"
                } else {
                    ""
                };
                let base = ty.map_or(path, |ty| &ty.base);
                let args = match ty.map_or(&[][..], |ty| &ty.args) {
                    [] => String::new(),
                    args => format!("<{}>", list(args)?),
                };
                format!("tinker_pdf::{base}{args}{borrows}")
            }
            Ty::Bounds { dynamic: true, .. } => match self.dynamic(ty) {
                Some(path) => format!("dyn tinker_pdf::{path}"),
                None => return Err(format!("no rule hands over `{ty}`")),
            },
            Ty::Path {
                name: Name::Std(name),
                args,
            } => {
                let path = match name.as_str() {
                    "Option" | "Vec" | "Box" | "Result" => name.clone(),
                    "Arc" => "std::sync::Arc".to_string(),
                    "Cow" => return Ok(format!("std::borrow::Cow<'_, {}>", list(args)?)),
                    "Range" | "RangeInclusive" => format!("std::ops::{name}"),
                    "BTreeMap" | "BTreeSet" => format!("std::collections::{name}"),
                    "Duration" => return Ok("std::time::Duration".to_string()),
                    "ErrorKind" => return Ok("std::io::ErrorKind".to_string()),
                    _ => return Err(format!("no rule hands over `{ty}`")),
                };
                format!("{path}<{}>", list(args)?)
            }
            _ => return Err(format!("no rule hands over `{ty}`")),
        })
    }
}

/// A type inside `is` that no host can make, if there is one.
fn unmade(is: &Is, types: &BTreeMap<String, Type>) -> Option<String> {
    match is {
        Is::Type(path) => {
            let ty = types.get(path)?;
            (!ty.made).then(|| path.clone())
        }
        Is::Option(of) | Is::List(of) => unmade(of, types),
        Is::Tuple(all) => all.iter().find_map(|of| unmade(of, types)),
        Is::Result(right, wrong) => unmade(right, types).or_else(|| unmade(wrong, types)),
        _ => None,
    }
}

/// `snake_case` and `lowercase` as `PascalCase`; a name that is so already
/// stays.
pub fn pascal(name: &str) -> String {
    let mut out = String::new();
    for word in name.split('_') {
        let mut letters = word.chars();
        out.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        out.push_str(letters.as_str());
    }
    out
}

/// `snake_case` as `camelCase`.
pub fn camel(name: &str) -> String {
    let whole = pascal(name);
    let mut letters = whole.chars();
    let first = letters.next().map(|first| first.to_ascii_lowercase());
    first.into_iter().chain(letters).collect()
}

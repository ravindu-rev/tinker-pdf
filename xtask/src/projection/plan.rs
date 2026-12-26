//! What crosses and as what: every item of the spec's areas given the shape
//! its type or its signature has by the rules of
//! `docs/design/bindings-write.md`, and every number the ledger has for it.
//!
//! An item no rule carries is a problem that names it and the part of it no
//! rule has; nothing is written while there is one.

use std::collections::{BTreeMap, BTreeSet};

use super::hand::Hand;
use super::ledger::Ledger;
use super::read::{self, Form, Kind, Receiver, Surface};
use super::spec::Spec;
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
}

/// A type that crosses.
#[derive(Clone, Debug)]
pub struct Type {
    /// Its path from the facade's root.
    pub path: String,
    /// The name every surface has it under.
    pub name: String,
    pub number: u16,
    pub shape: Shape,
    pub borrows: bool,
    /// Whether the facade has a default of it, and marks it as one that may
    /// gain fields or arms.
    pub default: bool,
    pub open: bool,
    pub clone: bool,
    /// Whether a host can put one together.
    pub made: bool,
    /// The surfaces that have it by hand, with what each calls it.
    pub carried: BTreeMap<Side, String>,
    /// The surfaces where another type has its name, by hand.
    pub taken: BTreeSet<Side>,
    pub doc: Vec<String>,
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
    /// One number behind calls: the call that reads it, the one that makes
    /// one, and what the number is.
    Number(String, String, Is),
    /// A live object.
    Object,
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub name: String,
    pub number: u16,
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
    /// Whether it is a public field of a live object, and no call in Rust.
    pub is_field: bool,
    /// The live object the names in its values are written with, where it has
    /// one and they hold any: by its place, the value the call is on before
    /// its arguments.
    pub names: Option<usize>,
    /// The surfaces that have another call by its name, by hand.
    pub taken: BTreeSet<Side>,
    pub doc: Vec<String>,
}

impl Call {
    /// What a surface calls it, in snake case.
    pub fn on(&self, surface: Side) -> String {
        if self.taken.contains(&surface) {
            format!("{}_value", self.name)
        } else {
            self.name.clone()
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

    /// Whether a surface has nothing of the area but what it has by hand.
    pub fn is_bare(&self, plan: &Plan, surface: Side) -> bool {
        let mut types = self.types.iter().map(|path| plan.of(path));
        let is_by_hand = types.all(|ty| ty.is_carried(surface));
        is_by_hand && self.calls.is_empty() && self.constants.is_empty()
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
    let mut problems = Vec::new();
    let mut crossing: BTreeMap<&str, &str> = BTreeMap::new();
    for area in &spec.areas {
        let paths = surface.types.keys().chain(surface.calls.keys());
        for path in paths.chain(surface.constants.keys()) {
            if !area.crosses(path) {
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
            let paths = surface.types.keys().chain(surface.calls.keys());
            let mut paths = paths.chain(surface.constants.keys());
            if !paths.any(|path| matches(pattern, path)) {
                problems.push(format!("{}: the facade has no `{pattern}`", area.name));
            }
        }
    }
    let carried = spec.carried.keys().map(String::as_str);
    let known: BTreeSet<&str> = crossing.keys().copied().chain(carried).collect();
    let planner = Planner {
        surface,
        spec,
        hand,
        crossing: known.clone(),
        naming: naming(surface),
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
            } else if let Some(call) = surface.calls.get(path) {
                match planner.call(call, &types) {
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
                name,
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
    };
    let calls = plan.areas.iter().flat_map(|area| &area.calls);
    let taken: Vec<BTreeSet<Side>> = calls.map(|call| hand.taken(call, &plan)).collect();
    let calls = plan.areas.iter_mut().flat_map(|area| &mut area.calls);
    for (call, taken) in calls.zip(taken) {
        call.taken = taken;
    }
    (plan, problems)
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
            Shape::Number(..) | Shape::Object => Vec::new(),
        }
    }

    /// The type as Rust code outside the facade names it.
    pub fn rust(&self) -> String {
        let borrows = if self.borrows { "<'_>" } else { "" };
        format!("tinker_pdf::{}{borrows}", self.path)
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

/// Whether a type is text the facade has for ever, or text that may be left
/// out, or a list of it: a host's own is kept to be one.
fn lasts(ty: &Ty) -> bool {
    match ty {
        Ty::Ref { mutable: false, to } => **to == Ty::Prim("str".to_string()),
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
    let fields: Vec<&read::Field> = match kind {
        Kind::Struct { fields, .. } => fields.iter().collect(),
        Kind::Enum(arms) => arms.iter().flat_map(|arm| &arm.fields).collect(),
        Kind::Alias(_) | Kind::Trait => Vec::new(),
    };
    let mut types = fields.iter().map(|field| &field.ty);
    types.any(|ty| ty.has_reference() && !lasts(ty))
}

struct Planner<'a> {
    surface: &'a Surface,
    spec: &'a Spec,
    hand: &'a Hand,
    crossing: BTreeSet<&'a str>,
    /// The types a value of which holds a name.
    naming: BTreeSet<&'a str>,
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
fn naming(surface: &Surface) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    loop {
        let before = found.len();
        for (path, ty) in &surface.types {
            let fields: Vec<&read::Field> = match &ty.kind {
                Kind::Struct { fields, .. } => fields.iter().filter(|one| one.public).collect(),
                Kind::Enum(arms) => arms.iter().flat_map(|arm| &arm.fields).collect(),
                Kind::Alias(_) | Kind::Trait => Vec::new(),
            };
            if fields.iter().any(|field| names(&field.ty, &found)) {
                found.insert(path.as_str());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

impl Planner<'_> {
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
                    counts: counts(&field.ty),
                    doc: field.doc.clone(),
                })
            };
        // A reference in a type without a lifetime of its own lasts for ever,
        // as nothing a host hands in does. A live object is handed in as it
        // is, whatever it holds.
        let mut made = ty.borrows || !holds_reference(&ty.kind);
        let shape = match &ty.kind {
            Kind::Struct { form, fields } => {
                if self.spec.objects.contains(&ty.path) {
                    Shape::Object
                } else if let Some((read, make)) = self.spec.numbers.get(&ty.path) {
                    let call = self.surface.calls.get(&format!("{}::{read}", ty.path));
                    let call = call.ok_or_else(|| format!("it has no `{read}`"))?;
                    Shape::Number(read.clone(), make.clone(), self.is(&call.answer)?)
                } else if fields.iter().all(|field| field.public) {
                    let mut all = Vec::new();
                    for each in fields {
                        all.push(field(numbers, "", fields.len(), each)?);
                    }
                    all.sort_by_key(|field| field.place);
                    made &= !ty.open || has("Default");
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
                    all.push(Arm {
                        name: arm.name.clone(),
                        number: numbers.arms.number(&arm.name),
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
            Shape::Number(..) | Shape::Object => Vec::new(),
        };
        numbers.keep(&now);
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
        Ok(Type {
            path: ty.path.clone(),
            carried,
            taken,
            name,
            number,
            shape,
            borrows: ty.borrows,
            default: has("Default"),
            open: ty.open,
            clone: has("Clone"),
            made,
            doc: ty.doc.clone(),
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

    /// The live object a type is, if it is one, by its path.
    fn object<'t>(&self, ty: &Ty, types: &'t BTreeMap<String, Type>) -> Option<&'t Type> {
        let Ty::Path {
            name: Name::Facade(path),
            ..
        } = ty
        else {
            return None;
        };
        types.get(path).filter(|ty| ty.is_object())
    }

    /// How a call takes an argument of the type, and what it is.
    fn arg(&self, ty: &Ty, types: &BTreeMap<String, Type>) -> Result<Arg, String> {
        let arg = |is: Is, taken: Taken, make: String, lend: &str| Arg {
            name: String::new(),
            is,
            taken,
            make,
            lend: lend.to_string(),
        };
        let object = |ty: &Type| (Is::Type(ty.path.clone()), ty.rust());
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
                if let Some(ty) = self.object(to, types) {
                    let (is, make) = object(ty);
                    let taken = if *mutable { Taken::Held } else { Taken::Lent };
                    return Ok(arg(whole(is), taken, make, "{}"));
                }
                if *mutable {
                    if optional {
                        return Err(format!("no rule changes `{ty}`"));
                    }
                    let make = self.rust(to)?;
                    return Ok(arg(self.is(to)?, Taken::Changed, make, "&mut {}"));
                }
            }
            other => {
                if let Some(ty) = self.object(other, types) {
                    let (is, make) = object(ty);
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
        if let Some(ty) = lent.filter(|ty| !ty.clone) {
            return Err(format!(
                "its answer is lent, and `{}` has no clone",
                ty.path
            ));
        }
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
            is_field: false,
            names: holder.filter(|_| has_names),
            taken: BTreeSet::new(),
            doc: call.doc.clone(),
        })
    }

    /// A public field of a live object, as a call that hands back a copy.
    fn field_call(&self, ty: &Type, field: &read::Field) -> Result<Call, String> {
        Ok(Call {
            path: format!("{}::{}", ty.path, field.name),
            name: field.name.clone(),
            owner: Some(ty.path.clone()),
            module: Vec::new(),
            receiver: Receiver::Read,
            args: Vec::new(),
            answer: self.is(&field.ty)?,
            answers: true,
            changes: false,
            error: None,
            lent: false,
            collected: false,
            is_field: true,
            names: (self.spec.interns.contains(&ty.path) && names(&field.ty, &self.naming))
                .then_some(0),
            taken: BTreeSet::new(),
            doc: field.doc.clone(),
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
            path: format!("{}::default", ty.path),
            name: "default".to_string(),
            owner: Some(ty.path.clone()),
            module: Vec::new(),
            receiver: Receiver::None,
            args: Vec::new(),
            answer: Is::Type(ty.path.clone()),
            answers: true,
            changes: false,
            error: None,
            lent: false,
            collected: false,
            is_field: false,
            names: None,
            taken: BTreeSet::new(),
            doc: vec!["One as the facade's default has it.".to_string()],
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
                    let each = lend.replace("{}", "one");
                    let all = format!("&{{}}.iter().map(|one| {each}).collect::<Vec<_>>()");
                    Ok((format!("Vec<{make}>"), all))
                }
                other => {
                    let (make, lend) = self.own(other)?;
                    if lend == "{}" {
                        Ok((make, "&{}".to_string()))
                    } else {
                        no_rule()
                    }
                }
            },
            Ty::Path {
                name: Name::Facade(path),
                ..
            } if path == "Name" => Err("a name is its own document's".to_string()),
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
                        Some(("AsRef", _)) => return same("String".to_string()),
                        Some(("IntoIterator", [Ty::Bound(_, of)])) => {
                            return same(format!("Vec<{}>", self.own(of)?.0));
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
                let borrows = self.surface.types.get(path).is_some_and(|ty| ty.borrows);
                format!("tinker_pdf::{path}{}", if borrows { "<'_>" } else { "" })
            }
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

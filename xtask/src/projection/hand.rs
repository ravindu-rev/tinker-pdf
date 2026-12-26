//! What each surface has by hand, which the generator keeps out of the way
//! of: an enum that carries nothing and stands in the header with the facade's
//! arms is that enum wherever a surface has it, any other type whose name is
//! taken has `Value` after its own, and a call whose name is taken `_value`.

use std::collections::{BTreeMap, BTreeSet};

use super::emit::{c, dotnet, go, java, js, python, ruby, statuses, GENERATED};
use super::plan::{snake, Call, Plan, Shape, Side, Type};
use super::read::Receiver;
use crate::coverage::{javascript_exports, python_exports, Binding, Tree};

/// What the surfaces have by hand.
#[derive(Clone, Debug, Default)]
pub struct Hand {
    /// The names of the types, without the `Tpdf` or the `Pdf` before them.
    names: BTreeMap<Side, BTreeSet<String>>,
    /// The enums `TinkerPdf.java` has inside its class.
    nested: BTreeSet<String>,
    /// Every constant of the header's enums, by its name.
    constants: BTreeMap<String, u16>,
    /// The statuses that are written by hand, before those of the facade's
    /// errors.
    statuses: BTreeSet<String>,
    /// The calls: each class's under its name, and a module's own under none,
    /// in snake case.
    calls: BTreeMap<Side, BTreeSet<(String, String)>>,
}

/// What the types of a language have by themselves, and those the generator
/// writes for a type of any kind: a call of the same name is another.
const OWN: &[(Side, &[&str])] = &[
    (Side::C, &["free", "take", "value"]),
    (
        Side::DotNet,
        &[
            "clone",
            "deconstruct",
            "dispose",
            "equals",
            "finalize",
            "get_hash_code",
            "get_type",
            "handle",
            "own",
            "to_string",
        ],
    ),
    (Side::Go, &["close"]),
    (
        Side::Java,
        &[
            "clone",
            "close",
            "compare_to",
            "equals",
            "finalize",
            "get_class",
            "get_declaring_class",
            "hash_code",
            "name",
            "notify",
            "ordinal",
            "own",
            "pointer",
            "to_string",
            "value_of",
            "values",
            "wait",
        ],
    ),
    (
        Side::Ruby,
        &[
            "class",
            "clone",
            "dup",
            "each",
            "freeze",
            "hash",
            "inspect",
            "instance_of",
            "members",
            "method",
            "name",
            "object_id",
            "own",
            "pointer",
            "send",
            "tap",
            "then",
            "to_a",
            "to_h",
            "to_s",
            "values",
        ],
    ),
    (Side::Python, &["kind"]),
    (
        Side::JavaScript,
        &["constructor", "free", "to_json", "to_string"],
    ),
];

/// The public members of the classes a C# or a Java file declares, by the
/// depth each line stands at.
fn members(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut within: Vec<(usize, &str)> = Vec::new();
    for line in code(text) {
        let depth = line.len() - line.trim_start().len();
        let head = line.split(['(', '=', '{', ';']).next().unwrap_or(line);
        let kinds = ["class", "struct", "record", "enum", "interface"];
        if let Some(name) = declared(head, &kinds) {
            within.retain(|(own, _)| *own < depth);
            within.push((depth, name));
            continue;
        }
        if !line.trim_start().starts_with("public ") {
            continue;
        }
        let owner = within.iter().rev().find(|(own, _)| *own < depth);
        let mut words = head.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'));
        let name = words.rfind(|word| !word.is_empty());
        if let (Some((_, owner)), Some(name)) = (owner, name) {
            out.push(((*owner).to_string(), snake(name)));
        }
    }
    out
}

/// The functions of a Go file, a method's under the type it is on.
fn functions(text: &str) -> Vec<(String, String)> {
    let each = code(text).filter_map(|line| {
        let rest = line.strip_prefix("func ")?;
        let (owner, rest) = match rest.strip_prefix('(') {
            Some(on) => {
                let (on, rest) = on.split_once(')')?;
                (on.rsplit([' ', '*']).next()?, rest.trim_start())
            }
            None => ("", rest),
        };
        let name = rest.split(['(', '[']).next()?;
        Some((owner.to_string(), snake(name)))
    });
    each.collect()
}

/// The methods of a Ruby file, a module's own functions under its name.
fn methods(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut within: Vec<(usize, &str)> = Vec::new();
    for line in code(text) {
        let depth = line.len() - line.trim_start().len();
        if let Some(name) = declared(line, &["class", "module"]) {
            within.retain(|(own, _)| *own < depth);
            within.push((depth, name));
            continue;
        }
        let owner = within.iter().rev().find(|(own, _)| *own < depth);
        let Some((_, owner)) = owner else { continue };
        let line = line.trim_start();
        let is_name = |letter: char| letter.is_alphanumeric() || letter == '_';
        if let Some(rest) = line.strip_prefix("def ") {
            let rest = rest.strip_prefix("self.").unwrap_or(rest);
            let end = rest.find(|letter: char| !is_name(letter));
            let name = &rest[..end.unwrap_or(rest.len())];
            out.push(((*owner).to_string(), name.to_string()));
        } else if let Some(rest) = line.strip_prefix("attr_") {
            let names = rest.split(':').skip(1);
            let names = names.map(|name| name.trim_end_matches([' ', ',']).to_string());
            out.extend(names.map(|name| ((*owner).to_string(), name)));
        }
    }
    out
}

/// A binding's classes and functions as the calls they are.
fn exports(binding: &Binding) -> impl Iterator<Item = (String, String)> + '_ {
    let each = binding.classes.iter().flat_map(|(class, own)| {
        let own = own.iter().map(move |name| (class.clone(), snake(name)));
        own
    });
    each.chain(
        binding
            .functions
            .iter()
            .map(|name| (String::new(), snake(name))),
    )
}

/// The word of `line` after one of `words`, where it begins with a capital: a
/// type it declares.
fn declared<'a>(line: &'a str, words: &[&str]) -> Option<&'a str> {
    let mut all = line.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'));
    all.find(|word| words.contains(word))?;
    // C# has a `record struct`.
    let name = all.find(|word| !(word.is_empty() || words.contains(word)))?;
    name.starts_with(|first: char| first.is_ascii_uppercase())
        .then_some(name)
}

/// The lines of a text that are no comment.
fn code(text: &str) -> impl Iterator<Item = &str> {
    let is_code = |line: &&str| {
        let line = line.trim_start();
        !(line.starts_with("//") || line.starts_with('#') || line.starts_with('*'))
    };
    text.lines().filter(is_code)
}

/// Reads what `tree` has by hand.
pub fn read(tree: &Tree) -> Hand {
    let mut out = Hand::default();
    let within = |of: &str| -> Vec<&str> {
        let is_own = |(path, text): &(&String, &String)| {
            path.starts_with(of) && path.ends_with(".rs") && !text.contains(GENERATED)
        };
        let own = tree.iter().filter(is_own);
        own.map(|(_, text)| text.as_str()).collect()
    };
    let mut binding = Binding::default();
    python_exports(&within("bindings/python/src/"), &mut binding);
    out.calls.insert(Side::Python, exports(&binding).collect());
    let mut binding = Binding::default();
    for text in within("bindings/js/src/") {
        javascript_exports(text, &mut binding);
    }
    out.calls
        .insert(Side::JavaScript, exports(&binding).collect());
    for (path, text) in tree {
        if text.contains(GENERATED) {
            continue;
        }
        if path == "crates/tinker-pdf-ffi/src/lib.rs" {
            let own = text.split(statuses::OPENS).next().unwrap_or_default();
            let own = own
                .split("pub enum TpdfStatus {")
                .nth(1)
                .unwrap_or_default();
            let named = own.lines().filter_map(|line| line.trim().split_once(" = "));
            out.statuses.extend(named.map(|(name, _)| name.to_string()));
        }
        let (side, found) = match path.as_str() {
            path if path.starts_with("crates/tinker-pdf-ffi/src/") => {
                let each = code(text).filter_map(|line| {
                    let (_, rest) = line.split_once(" extern \"C\" fn ")?;
                    Some((String::new(), rest.split('(').next()?.to_string()))
                });
                (Side::C, each.collect())
            }
            path if path.starts_with("bindings/dotnet/") && !path.contains("/tests/") => {
                (Side::DotNet, members(text))
            }
            path if path.starts_with("bindings/java/src/") => (Side::Java, members(text)),
            path if path.starts_with("bindings/ruby/lib/") => (Side::Ruby, methods(text)),
            path if path.starts_with("bindings/go/") && !path.contains("/cmd/") => {
                (Side::Go, functions(text))
            }
            _ => continue,
        };
        out.calls.entry(side).or_default().extend::<Vec<_>>(found);
    }
    for (path, text) in tree {
        if text.contains(GENERATED) {
            continue;
        }
        let (side, words, before): (Side, &[&str], &str) = match path.as_str() {
            path if path.starts_with("crates/tinker-pdf-ffi/src/") => {
                (Side::C, &["struct", "enum", "type"], "Tpdf")
            }
            path if path.starts_with("bindings/dotnet/") => (
                Side::DotNet,
                &["class", "struct", "record", "enum", "interface"],
                "",
            ),
            path if path.starts_with("bindings/go/") && !path.contains("/cmd/") => {
                (Side::Go, &["type"], "")
            }
            path if path.starts_with("bindings/java/src/") => {
                let name = path.rsplit('/').next().unwrap_or_default();
                let name = name.trim_end_matches(".java");
                out.names
                    .entry(Side::Java)
                    .or_default()
                    .insert(name.to_string());
                if name == "TinkerPdf" {
                    let nested = code(text).filter_map(|line| declared(line, &["enum"]));
                    out.nested.extend(nested.map(str::to_string));
                }
                continue;
            }
            path if path.starts_with("bindings/ruby/lib/") => {
                let own = out.names.entry(Side::Ruby).or_default();
                for line in code(text) {
                    own.extend(declared(line, &["class", "module"]).map(str::to_string));
                    if let Some((name, _)) = line.split_once(" = Struct.new(") {
                        own.insert(name.trim().to_string());
                    }
                }
                continue;
            }
            path if path.starts_with("bindings/python/src/") => (Side::Python, &["struct"], "Py"),
            path if path.starts_with("bindings/js/src/") => (Side::JavaScript, &["struct"], "Pdf"),
            path if path.ends_with("/include/tinker_pdf.h") => {
                for line in text.lines() {
                    let Some((name, number)) = line.trim().split_once(" = ") else {
                        continue;
                    };
                    let number = number.trim_end_matches(',').parse();
                    if let (true, Ok(number)) = (name.starts_with("TPDF_"), number) {
                        out.constants.insert(name.to_string(), number);
                    }
                }
                continue;
            }
            _ => continue,
        };
        let own = out.names.entry(side).or_default();
        let names = code(text).filter_map(|line| declared(line, words));
        own.extend(names.filter_map(|name| Some(name.strip_prefix(before)?.to_string())));
    }
    out
}

impl Hand {
    /// Whether a surface has a type of the name by hand.
    pub fn has(&self, side: Side, name: &str) -> bool {
        let names = self.names.get(&side);
        names.is_some_and(|names| names.contains(name))
    }

    /// The numbers the header gives the arms of an enum of the name, where it
    /// has every one and no other: they count from zero.
    pub fn numbers(&self, name: &str, arms: &[&str]) -> Option<Vec<u16>> {
        if !self.has(Side::C, name) {
            return None;
        }
        let number = |arm: &&str| {
            let constant = format!("TPDF_{}_{}", snake(name), snake(arm)).to_uppercase();
            self.constants.get(&constant).copied()
        };
        let numbers: Vec<u16> = arms.iter().map(number).collect::<Option<_>>()?;
        let order: BTreeSet<u16> = numbers.iter().copied().collect();
        let is_counted = (0..).zip(&order).all(|(at, number)| *number == at);
        (is_counted && order.len() == arms.len()).then_some(numbers)
    }

    /// The name a facade's error has among the statuses: its own, unless one of
    /// those written by hand has it.
    pub fn status(&self, name: String) -> String {
        if self.statuses.contains(&name) {
            format!("{name}Error")
        } else {
            name
        }
    }

    /// The functions the C ABI exports by hand.
    pub fn exports(&self) -> impl Iterator<Item = String> + '_ {
        let own = self.calls.get(&Side::C).into_iter().flatten();
        own.map(|(_, name)| name.clone())
    }

    /// The surfaces that have another call by the name one has, or something
    /// of the type's own.
    pub fn taken(&self, call: &Call, plan: &Plan) -> BTreeSet<Side> {
        let owner = call.owner.as_deref().map(|owner| plan.of(owner));
        let sides = Side::ALL.iter().map(|(side, _)| *side);
        let (fields, arms): (Vec<String>, Vec<String>) = match owner.map(|ty| &ty.shape) {
            Some(Shape::Struct(_, fields)) => (
                fields.iter().map(|field| field.name.clone()).collect(),
                Vec::new(),
            ),
            Some(Shape::Arms(arms) | Shape::Plain(arms)) => (
                Vec::new(),
                arms.iter().map(|arm| snake(&arm.name)).collect(),
            ),
            Some(Shape::Wraps(_)) => (vec!["value".to_string()], Vec::new()),
            Some(Shape::Object) | None => (Vec::new(), Vec::new()),
        };
        // An arm's fields are members of the value it is.
        let each = match owner.map(|ty| &ty.shape) {
            Some(Shape::Arms(arms)) => arms.as_slice(),
            _ => &[],
        };
        let each = each.iter().flat_map(|arm| &arm.fields);
        let within: Vec<String> = each.map(|field| field.name.clone()).collect();
        let is_taken = |side: &Side| {
            let (class, name) = match (side, owner) {
                (Side::C, _) => (String::new(), c::function(call, plan)),
                (Side::Go, None) => (String::new(), go::function(call, plan).0),
                (Side::JavaScript, owner) if !owner.is_some_and(|ty| ty.is_object()) => {
                    (String::new(), js::names(call, plan).1)
                }
                (Side::JavaScript, Some(ty)) => (js::class(ty), js::names(call, plan).1),
                (Side::Python, owner) => (
                    owner.map(python::class).unwrap_or_default(),
                    call.name.clone(),
                ),
                (Side::Ruby, None) => ("TinkerPdf".to_string(), call.name.clone()),
                (Side::DotNet, Some(ty)) => (dotnet::name(ty), call.name.clone()),
                (Side::Go, Some(ty)) => (go::type_name(ty), call.name.clone()),
                (Side::Java, Some(ty)) => (java::name(ty), call.name.clone()),
                (Side::Ruby, Some(ty)) => (ruby::name(ty), call.name.clone()),
                // A class of the generator's own.
                (Side::DotNet | Side::Java | Side::JavaScript, None) => return false,
            };
            // A field or an arm of the type, where a language has them and its
            // calls under one name.
            let has = |names: &[String]| names.contains(&call.name);
            let is_on = call.receiver != Receiver::None;
            let is_beside = match side {
                Side::DotNet => has(&fields) || has(&arms) || has(&within),
                Side::Go => (is_on && has(&fields)) || has(&arms),
                Side::Java => call.args.is_empty() && (has(&fields) || has(&within)),
                Side::Ruby => is_on && (has(&fields) || has(&within)),
                Side::Python => has(&fields) || has(&within),
                Side::C | Side::JavaScript => false,
            };
            // `new` makes one of every Ruby class but those the generator has
            // of the live objects.
            let is_new = *side == Side::Ruby && call.name == "new";
            let has_new = |ty: &Type| !ty.is_object() || ty.is_carried(Side::Ruby);
            if is_beside || (is_new && owner.is_some_and(has_new)) {
                return true;
            }
            let own = OWN.iter().find(|(own, _)| own == side);
            let is_own = own.is_some_and(|(_, names)| names.contains(&call.name.as_str()));
            let known = self.calls.get(side);
            let is_known = known.is_some_and(|known| known.contains(&(class, snake(&name))));
            is_known || (owner.is_some() && is_own)
        };
        sides.filter(is_taken).collect()
    }

    /// What a surface calls an enum the header has by hand, if it has it so.
    pub fn plain(&self, side: Side, name: &str) -> Option<String> {
        match side {
            Side::C => Some(format!("Tpdf{name}")),
            Side::Java if self.nested.contains(name) => Some(format!("TinkerPdf.{name}")),
            Side::Java | Side::Python | Side::JavaScript => None,
            side => self.has(side, name).then(|| name.to_string()),
        }
    }
}

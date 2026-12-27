//! The standard library's part in an example: what a list, an option, a
//! result, a map, a text and an iterator hold, what each of their calls answers
//! and what a closure given to one takes.
//!
//! A type is taken as what it stands for: what a reference, a `Box`, an `Arc`
//! or a `Cow` holds is that thing ([`bare`]).

use crate::projection::types::{Name, Ty};

/// What holds one thing and is used as that thing.
const POINTERS: &str = "Arc Box Cow LazyLock ManuallyDrop MutexGuard Pin Rc Ref RefMut \
     RwLockReadGuard RwLockWriteGuard";
const LISTS: &str = "BTreeSet BinaryHeap HashSet Vec VecDeque";
const MAPS: &str = "BTreeMap HashMap";
/// The traits of an iteration, and the types whose argument is what they give.
const ITERATIONS: &str = "DoubleEndedIterator ExactSizeIterator IntoIterator Iterator";
const ITERATORS: &str = "Drain IntoIter Iter IterMut Once Repeat";

/// What a value of the standard library's is to an example.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    /// `Option<T>`.
    Maybe(Ty),
    /// `Result<T, E>`.
    Outcome(Ty, Ty),
    /// A slice, an array, a `Vec` or a set.
    List(Ty),
    /// An iterator.
    Each(Ty),
    Map(Ty, Ty),
    /// `str` and `String`.
    Text,
    /// `Mutex<T>` and its kin.
    Shared(Ty),
    Other,
}

/// What a call answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// The type of the value it is of.
    Same,
    /// What that value holds.
    Held,
    /// The error of a result.
    Fault,
    /// An option of what it holds, and of a result's error.
    MaybeHeld,
    MaybeFault,
    /// A result of what it holds.
    OutcomeHeld,
    /// An iterator over what it holds, and over parts of the value itself.
    EachHeld,
    EachSame,
    /// What the closure it is given answers; an option of that, a result with
    /// it, a result with it for its error, an iterator over it, and an iterator
    /// over what that holds.
    Told,
    MaybeTold,
    OutcomeTold,
    FaultTold,
    EachTold,
    EachOfTold,
    /// A list of what the closure answers.
    ListTold,
    Bool,
    Number,
    MaybeNumber,
    Text,
    MaybeText,
    EachText,
    Bytes,
    Letters,
    /// The keys and the values of a map, an iterator over each.
    Keys,
    Values,
    MaybeValue,
    /// Something of its own, by its name ([`own`]).
    Own,
    /// Nothing an example goes on with.
    Nothing,
}

type Row = (&'static str, Answer);

const MAYBE: &[Row] = &[
    (
        "unwrap expect unwrap_or unwrap_or_default unwrap_or_else insert get_or_insert \
         get_or_insert_with flatten",
        Answer::Held,
    ),
    (
        "as_ref as_mut as_deref as_deref_mut cloned copied take replace or or_else filter xor \
         inspect",
        Answer::Same,
    ),
    ("ok_or ok_or_else", Answer::OutcomeHeld),
    ("map", Answer::MaybeTold),
    ("and_then map_or map_or_else", Answer::Told),
    ("iter iter_mut into_iter", Answer::EachHeld),
    ("is_some is_none is_some_and is_none_or", Answer::Bool),
    ("zip", Answer::Own),
];

const OUTCOME: &[Row] = &[
    (
        "unwrap expect unwrap_or unwrap_or_default unwrap_or_else",
        Answer::Held,
    ),
    ("unwrap_err expect_err", Answer::Fault),
    ("ok", Answer::MaybeHeld),
    ("err", Answer::MaybeFault),
    (
        "as_ref as_mut as_deref cloned copied inspect inspect_err or or_else",
        Answer::Same,
    ),
    ("map", Answer::OutcomeTold),
    ("map_err", Answer::FaultTold),
    ("and_then map_or map_or_else", Answer::Told),
    ("iter iter_mut into_iter", Answer::EachHeld),
    ("is_ok is_err is_ok_and is_err_and", Answer::Bool),
];

const LIST: &[Row] = &[
    ("iter iter_mut into_iter drain", Answer::EachHeld),
    (
        "first last first_mut last_mut get get_mut pop pop_back pop_first pop_front pop_last \
         front back peek",
        Answer::MaybeHeld,
    ),
    ("remove swap_remove concat join", Answer::Held),
    (
        "as_slice as_mut_slice to_vec into_vec into_boxed_slice split_off as_ref as_mut",
        Answer::Same,
    ),
    (
        "chunks chunks_exact rchunks split splitn windows",
        Answer::EachSame,
    ),
    // An array's.
    ("map", Answer::ListTold),
    ("split_at split_first split_last", Answer::Own),
    ("len capacity", Answer::Number),
    ("is_empty contains starts_with ends_with", Answer::Bool),
    (
        "append binary_search clear copy_from_slice dedup extend extend_from_slice fill insert \
         push push_back push_front resize retain reverse sort sort_by sort_by_key sort_unstable \
         swap truncate",
        Answer::Nothing,
    ),
];

const EACH: &[Row] = &[
    (
        "next next_back last nth find min max min_by max_by min_by_key max_by_key reduce peek",
        Answer::MaybeHeld,
    ),
    (
        "by_ref chain cloned copied cycle filter fuse inspect into_iter iter peekable rev skip \
         skip_while step_by take take_while",
        Answer::Same,
    ),
    ("map", Answer::EachTold),
    ("flat_map filter_map map_while", Answer::EachOfTold),
    ("find_map", Answer::Told),
    (
        "collect enumerate flatten fold partition product sum zip",
        Answer::Own,
    ),
    ("any all eq", Answer::Bool),
    ("position rposition", Answer::MaybeNumber),
    ("count len", Answer::Number),
    ("for_each", Answer::Nothing),
];

const MAP: &[Row] = &[
    ("get get_mut remove insert", Answer::MaybeValue),
    (
        "iter iter_mut into_iter range first_key_value last_key_value pop_first pop_last",
        Answer::Own,
    ),
    ("keys into_keys", Answer::Keys),
    ("values values_mut into_values", Answer::Values),
    ("len", Answer::Number),
    ("is_empty contains_key", Answer::Bool),
    ("clear entry extend retain", Answer::Nothing),
];

const TEXT: &[Row] = &[
    (
        "as_str as_mut_str into_owned repeat replace replacen to_ascii_lowercase \
         to_ascii_uppercase to_lowercase to_uppercase trim trim_end trim_end_matches \
         trim_matches trim_start trim_start_matches",
        Answer::Text,
    ),
    (
        "lines matches rsplit rsplitn split split_ascii_whitespace split_inclusive split_terminator \
         split_whitespace splitn",
        Answer::EachText,
    ),
    ("get strip_prefix strip_suffix", Answer::MaybeText),
    ("as_bytes into_bytes to_vec", Answer::Bytes),
    ("chars", Answer::Letters),
    (
        "bytes char_indices match_indices parse rsplit_once split_at split_once",
        Answer::Own,
    ),
    ("find rfind", Answer::MaybeNumber),
    ("len", Answer::Number),
    (
        "contains ends_with eq_ignore_ascii_case is_ascii is_char_boundary is_empty starts_with",
        Answer::Bool,
    ),
    ("clear insert insert_str pop push push_str", Answer::Nothing),
];

const SHARED: &[Row] = &[
    ("lock read write into_inner", Answer::OutcomeHeld),
    ("borrow borrow_mut get_mut", Answer::Held),
];

/// What the standard library's traits give a type of any kind.
const EVERY: &[Row] = &[
    ("clone to_owned borrow", Answer::Same),
    ("to_string", Answer::Text),
    ("eq ne lt le gt ge", Answer::Bool),
    (
        "abs ceil clamp cmp default finish floor flush fmt from hash into max min partial_cmp \
         read round sqrt to_bits total_cmp try_into write write_all",
        Answer::Nothing,
    ),
];

fn has(names: &str, name: &str) -> bool {
    names.split_ascii_whitespace().any(|own| own == name)
}

/// Whether a type of the standard library has a call of this name, so that on a
/// value whose type is not told it may be that one's.
pub fn is_common(name: &str) -> bool {
    let tables = [MAYBE, OUTCOME, LIST, EACH, MAP, TEXT, SHARED, EVERY];
    let mut rows = tables.iter().flat_map(|table| table.iter());
    rows.any(|(names, _)| has(names, name))
}

/// The type of what nothing is known of, `_`.
pub fn unknown() -> Ty {
    Ty::Path {
        name: Name::Written(vec!["_".to_string()]),
        args: Vec::new(),
    }
}

/// `ty` where anything is known of it.
pub fn known(ty: Option<Ty>) -> Option<Ty> {
    ty.filter(|ty| *ty != unknown())
}

fn told(ty: Option<Ty>) -> Ty {
    ty.unwrap_or_else(unknown)
}

fn std(name: &str, args: Vec<Ty>) -> Ty {
    Ty::Path {
        name: Name::Std(name.to_string()),
        args,
    }
}

fn prim(name: &str) -> Ty {
    Ty::Prim(name.to_string())
}

pub fn text() -> Ty {
    prim("str")
}

pub fn letter() -> Ty {
    prim("char")
}

pub fn boolean() -> Ty {
    prim("bool")
}

pub fn number() -> Ty {
    prim("usize")
}

pub fn bytes() -> Ty {
    list(prim("u8"))
}

pub fn list(of: Ty) -> Ty {
    std("Vec", vec![of])
}

pub fn outcome(of: Ty, error: Ty) -> Ty {
    std("Result", vec![of, error])
}

/// An iterator over `of`.
pub fn each(of: Ty) -> Ty {
    std("Iter", vec![of])
}

/// What an iterator over `of` is gathered into, where nothing says it yet: what
/// it is bound to may ([`filled`]).
fn gathered(of: Ty) -> Ty {
    std("collect", vec![of])
}

/// `ty` without what refers to it, holds it alone or shares it.
pub fn bare(ty: &Ty) -> Ty {
    match ty {
        Ty::Ref { to, .. } => bare(to),
        Ty::Path {
            name: Name::Std(name),
            args,
        } if has(POINTERS, name) => args.first().map_or_else(unknown, bare),
        _ => ty.clone(),
    }
}

/// What the bound `ty`, `Iterator<Item = T>`, gives.
fn item_of(ty: &Ty) -> Option<Ty> {
    let (_, args) = ty.std().filter(|(name, _)| has(ITERATIONS, name))?;
    args.iter().find_map(|arg| match arg {
        Ty::Bound(name, of) if name == "Item" => Some(bare(of)),
        _ => None,
    })
}

fn shape(ty: &Ty) -> Shape {
    let Some((name, args)) = ty.std() else {
        return match ty {
            Ty::Slice(of) | Ty::Array(of, _) => Shape::List(bare(of)),
            Ty::Prim(name) if name == "str" || name == "String" => Shape::Text,
            Ty::Bounds { all, .. } => {
                let of = all.iter().find_map(item_of);
                of.map_or(Shape::Other, Shape::Each)
            }
            _ => Shape::Other,
        };
    };
    let held = |place: usize| args.get(place).map_or_else(unknown, bare);
    match name {
        "Option" => Shape::Maybe(held(0)),
        "Result" => Shape::Outcome(held(0), held(1)),
        "Mutex" | "RwLock" | "RefCell" | "Cell" | "OnceLock" => Shape::Shared(held(0)),
        _ if has(LISTS, name) => Shape::List(held(0)),
        _ if has(MAPS, name) => Shape::Map(held(0), held(1)),
        _ if has(ITERATORS, name) => Shape::Each(held(0)),
        _ => item_of(ty).map_or(Shape::Other, Shape::Each),
    }
}

/// What a loop over a value of `ty` is given each time round.
pub fn element(ty: &Ty) -> Option<Ty> {
    match shape(ty) {
        Shape::Maybe(of) | Shape::Outcome(of, _) | Shape::List(of) | Shape::Each(of) => {
            known(Some(of))
        }
        Shape::Map(key, value) => Some(Ty::Tuple(vec![key, value])),
        Shape::Text | Shape::Shared(_) | Shape::Other => None,
    }
}

/// What `?` leaves of a value of `ty`, and `Some(…)` or `Ok(…)` in a pattern.
pub fn held(ty: &Ty) -> Option<Ty> {
    match shape(ty) {
        Shape::Maybe(of) | Shape::Outcome(of, _) => known(Some(of)),
        _ => None,
    }
}

/// The error of a result.
pub fn fault(ty: &Ty) -> Option<Ty> {
    match shape(ty) {
        Shape::Outcome(_, error) => known(Some(error)),
        _ => None,
    }
}

/// What a closure takes that is given to the call `name` of a value of `ty`,
/// after the arguments `before`.
pub fn given(ty: &Ty, name: &str, before: &[Option<Ty>]) -> Vec<Option<Ty>> {
    let of_fault = "is_err_and inspect_err map_err or_else unwrap_or_else";
    let one = match shape(ty) {
        Shape::Outcome(_, error) if has(of_fault, name) => error,
        Shape::Maybe(of) | Shape::Outcome(of, _) | Shape::List(of) | Shape::Each(of) => of,
        Shape::Map(key, value) => return vec![known(Some(key)), known(Some(value))],
        Shape::Text => letter(),
        Shape::Shared(_) | Shape::Other => return Vec::new(),
    };
    let one = known(Some(one));
    if name == "fold" {
        vec![before.first().cloned().flatten(), one]
    } else {
        // `sort_by` and `reduce` take two.
        vec![one.clone(), one]
    }
}

/// Something of the standard library's own that holds nothing of the facade's.
fn something() -> Ty {
    std("_", Vec::new())
}

/// Whether nothing of the facade's is in `ty`, which is told whole.
fn is_standard(ty: &Ty) -> bool {
    let is_own = |name: &&Name| matches!(name, Name::Std(_));
    ty.std().is_some() && ty.names().iter().all(is_own)
}

/// The answer of the call `name` of a value of `ty`, given `args` and asked for
/// the types `asked`, `collect::<Vec<_>>()`.
pub fn answer(ty: &Ty, name: &str, args: &[Option<Ty>], asked: &[Ty]) -> Option<Ty> {
    let shape = shape(ty);
    let table = match shape {
        Shape::Maybe(_) => MAYBE,
        Shape::Outcome(..) => OUTCOME,
        Shape::List(_) => LIST,
        Shape::Each(_) => EACH,
        Shape::Map(..) => MAP,
        Shape::Text => TEXT,
        Shape::Shared(_) => SHARED,
        Shape::Other => &[],
    };
    let mut rows = table.iter().chain(EVERY);
    let Some((_, answer)) = rows.find(|(names, _)| has(names, name)) else {
        return is_standard(ty).then(something);
    };
    // What the value holds, its second kind of thing, and the closure's answer.
    let (one, two) = match shape.clone() {
        Shape::Maybe(of) | Shape::List(of) | Shape::Each(of) | Shape::Shared(of) => (of, unknown()),
        Shape::Outcome(one, two) | Shape::Map(one, two) => (one, two),
        Shape::Text | Shape::Other => (unknown(), unknown()),
    };
    let said = args.iter().rev().find_map(|arg| match arg {
        Some(Ty::Call { answer, .. }) => Some(bare(answer)),
        _ => None,
    });
    let said = told(said);
    let out = match answer {
        Answer::Same => ty.clone(),
        Answer::Held => one,
        Answer::Fault => two,
        Answer::MaybeHeld => Ty::option(one),
        Answer::MaybeFault | Answer::MaybeValue => Ty::option(two),
        Answer::OutcomeHeld => outcome(one, unknown()),
        Answer::EachHeld => each(one),
        Answer::EachSame => each(ty.clone()),
        Answer::Told => said,
        Answer::MaybeTold => Ty::option(said),
        Answer::OutcomeTold => outcome(said, two),
        Answer::FaultTold => outcome(one, said),
        Answer::EachTold => each(said),
        Answer::EachOfTold => each(told(element(&said))),
        Answer::ListTold => list(said),
        Answer::Bool => boolean(),
        Answer::Number => number(),
        Answer::MaybeNumber => Ty::option(number()),
        Answer::Text => text(),
        Answer::MaybeText => Ty::option(text()),
        Answer::EachText => each(text()),
        Answer::Bytes => bytes(),
        Answer::Letters => each(letter()),
        Answer::Keys => each(one),
        Answer::Values => each(two),
        Answer::Own => return own(ty, &shape, name, args, asked),
        Answer::Nothing => return None,
    };
    known(Some(out))
}

/// The answers no other call has.
fn own(ty: &Ty, of: &Shape, name: &str, args: &[Option<Ty>], asked: &[Ty]) -> Option<Ty> {
    let first = || args.first().cloned().flatten();
    let pair = |one: Ty, two: Ty| Ty::Tuple(vec![one, two]);
    let out = match (of, name) {
        (Shape::Maybe(of), _) => {
            let other = first().and_then(|other| held(&other));
            Ty::option(pair(of.clone(), told(other)))
        }
        (Shape::List(_), "split_at") => pair(ty.clone(), ty.clone()),
        (Shape::List(of), _) => Ty::option(pair(of.clone(), ty.clone())),
        (Shape::Each(of), "enumerate") => each(pair(number(), of.clone())),
        (Shape::Each(of), "zip") => {
            let other = first().and_then(|other| element(&other));
            each(pair(of.clone(), told(other)))
        }
        (Shape::Each(of), "flatten") => each(told(element(of))),
        (Shape::Each(_), "fold") => told(first()),
        (Shape::Each(of), "partition") => pair(list(of.clone()), list(of.clone())),
        (Shape::Each(of), "collect") => match asked {
            [asked, ..] => gather(asked, of),
            [] => gathered(of.clone()),
        },
        // `sum` and `product`.
        (Shape::Each(of), _) => asked.first().cloned().unwrap_or_else(|| of.clone()),
        (Shape::Map(key, value), "first_key_value" | "last_key_value" | "pop_first")
        | (Shape::Map(key, value), "pop_last") => Ty::option(pair(key.clone(), value.clone())),
        (Shape::Map(key, value), _) => each(pair(key.clone(), value.clone())),
        (Shape::Text, "parse") => outcome(told(asked.first().cloned()), unknown()),
        (Shape::Text, "bytes") => each(prim("u8")),
        (Shape::Text, "split_at") => pair(text(), text()),
        (Shape::Text, "char_indices") => each(pair(number(), letter())),
        (Shape::Text, "match_indices") => each(pair(number(), text())),
        (Shape::Text, _) => Ty::option(pair(text(), text())),
        _ => return None,
    };
    known(Some(out))
}

/// The type of a value bound to what is said to be `asked`: that, with what it
/// leaves out, `Vec<_>`, read off the value.
pub fn filled(asked: Option<Ty>, value: Option<Ty>) -> Option<Ty> {
    let of = match value.as_ref().and_then(Ty::std) {
        Some(("collect", [of])) => Some(of.clone()),
        _ => None,
    };
    match (known(asked), of) {
        (None, Some(_)) => None,
        (None, None) => known(value),
        (Some(asked), Some(of)) => Some(gather(&asked, &of)),
        (Some(asked), None) => {
            let is_whole = !asked
                .names()
                .contains(&&Name::Written(vec!["_".to_string()]));
            // Two of one shape differ in what the one leaves out.
            let is_same = value.as_ref().and_then(Ty::std).map(|(name, _)| name)
                == asked.std().map(|(name, _)| name);
            if is_whole || !is_same {
                Some(asked)
            } else {
                known(value)
            }
        }
    }
}

/// `asked` as an iterator over `of` is gathered into it.
fn gather(asked: &Ty, of: &Ty) -> Ty {
    if *asked == unknown() {
        return gathered(of.clone());
    }
    let Some((name, _)) = asked.std() else {
        return asked.clone();
    };
    match (shape(asked), shape(of), of) {
        (Shape::List(own), ..) if own == unknown() => std(name, vec![of.clone()]),
        (Shape::Map(..), _, Ty::Tuple(two)) if two.len() == 2 => std(name, two.clone()),
        (Shape::Outcome(all, _), Shape::Outcome(one, error), _) => {
            outcome(gather(&all, &one), error)
        }
        (Shape::Maybe(all), Shape::Maybe(one), _) => Ty::option(gather(&all, &one)),
        _ => asked.clone(),
    }
}

/// The answer of the function or the arm of the standard library at `path`,
/// `Arc::new`, given `args`.
pub fn function(path: &[String], args: &[Option<Ty>]) -> Option<Ty> {
    let last = path.last()?.as_str();
    let owner = path.len().checked_sub(2).map_or("", |at| path[at].as_str());
    let first = || told(args.first().cloned().flatten());
    let out = match (owner, last) {
        (_, "Some") => Ty::option(first()),
        (_, "None") => Ty::option(unknown()),
        (_, "Ok") => outcome(first(), unknown()),
        (_, "Err") => outcome(unknown(), first()),
        (owner, "new" | "clone" | "from" | "Borrowed" | "Owned") if has(POINTERS, owner) => {
            bare(&first())
        }
        ("Mutex" | "RwLock" | "RefCell" | "Cell", "new") => std(owner, vec![first()]),
        ("Vec", "from") => list(told(element(&first()))),
        (owner, "new" | "with_capacity" | "default") if has(LISTS, owner) => {
            std(owner, vec![unknown()])
        }
        (owner, "new" | "default") if has(MAPS, owner) => std(owner, vec![unknown(), unknown()]),
        ("String", "from_utf8") | ("str", "from_utf8") | ("fs", "read_to_string") => {
            outcome(text(), unknown())
        }
        ("String", _) | ("char", "to_string") => text(),
        ("fs", "read") => outcome(bytes(), unknown()),
        ("iter", "once" | "repeat" | "repeat_n") => each(first()),
        // What else is made of a type of its own, `Path::new`.
        _ if is_std(path) && owner.starts_with(|first: char| first.is_ascii_uppercase()) => {
            std(owner, Vec::new())
        }
        _ => return None,
    };
    known(Some(out))
}

fn is_std(path: &[String]) -> bool {
    let first = path.first().map(String::as_str);
    matches!(first, Some("std" | "core" | "alloc"))
}

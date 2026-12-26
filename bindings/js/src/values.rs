//! The facade's values as JavaScript's own objects, made of the trees of
//! nodes `tinker-pdf-values` takes them apart into, by the table of what each
//! type is made of (`docs/design/bindings-write.md`, *Values*).
//!
//! A struct is an object whose members are its fields, in camel case; an enum
//! that carries something is one whose `kind` is the arm, in snake case, and
//! whose other members are that arm's fields; and an enum that carries
//! nothing is the arm's name. What is absent is `undefined`, and `null` is
//! taken for it. An integer of 64 bits is a `BigInt` and any other number a
//! `number`. `projected/` has a TypeScript interface for each. What is no data
//! is a live object, of a class of its own that holds it.
//!
//! This is behind the feature `whole-surface`: what the module exports is
//! compiled in, so each item here brings the code behind it along.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use js_sys::{Array, BigInt, Function, JsString, Number, Object, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use tinker_pdf_values::table::{self, snake, Is, Shape, Type};
use tinker_pdf_values::{
    default_of, show, Cx, Holds, Make, Mistake, Node, Object as Live, Spent, Take, RESULT,
};

use crate::projected::objects;

/// The value as text, every byte of it specified and the same in every
/// language (`docs/design/bindings-write.md`, *Parity scripts*); `letters`
/// says what it is, as that document's table does.
#[wasm_bindgen(js_name = showValue)]
pub fn show_value(value: &JsValue, letters: &str) -> Result<String, JsValue> {
    if !table::read(letters).is_some_and(|(_, rest)| rest.is_empty()) {
        return Err(error(&format!("{letters:?} says no kind")));
    }
    Ok(show::show(&node(value, letters, "the value")?))
}

fn error(message: &str) -> JsValue {
    js_sys::Error::new(message).into()
}

fn wrong(mistake: &Mistake) -> JsValue {
    error(&mistake.to_string())
}

/// What a call throws where the facade answers with an error: its sentence,
/// and the error itself, which `letters` say what it is, as `error`.
pub fn refused(facades: impl Take + std::fmt::Display, letters: &str, cx: &Cx) -> JsValue {
    let thrown = error(&facades.to_string());
    if let Ok(own) = give(facades, letters, cx) {
        // An error takes any member.
        let _ = Reflect::set(&thrown, &JsValue::from_str("error"), &own);
    }
    thrown
}

/// A function a call holds, and what it threw.
type Held = (Function, Option<JsValue>);

thread_local! {
    /// The functions of the host's that calls hold while they run, each at a
    /// place of its own.
    static HOSTS: RefCell<Vec<Option<Held>>> = const { RefCell::new(Vec::new()) };
}

/// A function of the host's, held while the call it is handed to runs.
///
/// The module has one thread, so it is called on the host's own. What it throws
/// is kept, it is not called again, and the call throws it when it is over.
pub struct Host {
    at: usize,
    name: &'static str,
    /// What it is called with and what it answers, in letters.
    args: &'static str,
    answer: &'static str,
}

/// The function of the argument `name`.
#[allow(dead_code)] // For the calls that take one.
pub fn host(
    own: &JsValue,
    name: &'static str,
    args: &'static str,
    answer: &'static str,
) -> Result<Host, JsValue> {
    let Some(own) = own.dyn_ref::<Function>().cloned() else {
        let why = format!("{name}: a function belongs here, not {}", what(own));
        return Err(error(&why));
    };
    let at = HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        hosts.push(Some((own, None)));
        hosts.len() - 1
    });
    Ok(Host {
        at,
        name,
        args,
        answer,
    })
}

#[allow(dead_code)]
impl Host {
    /// What it answers when it is called with `args`, and a `T`'s default where
    /// it throws.
    pub fn ask<T>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T
    where
        T: Default + for<'a> Make<'a>,
    {
        let own = HOSTS.with(|hosts| match hosts.borrow().get(self.at) {
            Some(Some((own, None))) => Some(own.clone()),
            _ => None,
        });
        let Some(own) = own else {
            return T::default();
        };
        asked(&own, (self.name, self.args, self.answer), args).unwrap_or_else(|thrown| {
            HOSTS.with(|hosts| {
                if let Some(Some((_, slot))) = hosts.borrow_mut().get_mut(self.at) {
                    *slot = Some(thrown);
                }
            });
            T::default()
        })
    }

    /// Throws what it threw, once the call is over.
    pub fn done(self) -> Result<(), JsValue> {
        let own = HOSTS.with(|hosts| hosts.borrow_mut().get_mut(self.at)?.take());
        own.and_then(|(_, thrown)| thrown).map_or(Ok(()), Err)
    }
}

impl Drop for Host {
    /// Leaves its place, and with it every one at the end nobody has.
    fn drop(&mut self) {
        HOSTS.with(|hosts| {
            let mut hosts = hosts.borrow_mut();
            if let Some(own) = hosts.get_mut(self.at) {
                *own = None;
            }
            while matches!(hosts.last(), Some(None)) {
                hosts.pop();
            }
        });
    }
}

/// What the function `own` of the argument `name` answers when it is called
/// with `args`, which letters say what they are and what that is.
fn asked<T>(
    own: &Function,
    (name, args_are, answer_is): (&str, &str, &str),
    args: impl FnOnce(&Cx) -> Vec<Node>,
) -> Result<T, JsValue>
where
    T: for<'a> Make<'a>,
{
    let cx = Cx::new();
    let args = object(Node::List(args(&cx)), args_are)?;
    let answer = own.apply(&JsValue::UNDEFINED, &Array::from(&args))?;
    // What a function answers that nothing is asked of is left.
    let answer = if answer_is == "n" {
        Node::Nothing
    } else {
        node(&answer, answer_is, name)?
    };
    made(&answer, name, &cx)
}

thread_local! {
    /// The functions of the host's that the facade keeps, each under a number.
    static KEEPS: RefCell<BTreeMap<u32, Function>> = const { RefCell::new(BTreeMap::new()) };
    /// The next number.
    static NEXT: Cell<u32> = const { Cell::new(0) };
}

/// A function of the host's that the facade keeps until it lets go of it.
///
/// The module has one thread, whose table has the function itself. Nobody is
/// there to be thrown what it throws: that goes to the console, and it has
/// answered nothing.
pub struct Kept {
    number: u32,
    name: &'static str,
    args: &'static str,
    answer: &'static str,
}

/// The function of the argument `name`, which the call keeps.
#[allow(dead_code)] // For the calls that keep one.
pub fn kept(
    own: &JsValue,
    name: &'static str,
    args: &'static str,
    answer: &'static str,
) -> Result<Kept, JsValue> {
    let Some(own) = own.dyn_ref::<Function>().cloned() else {
        let why = format!("{name}: a function belongs here, not {}", what(own));
        return Err(error(&why));
    };
    let number = NEXT.with(|next| next.replace(next.get().wrapping_add(1)));
    KEEPS.with(|keeps| keeps.borrow_mut().insert(number, own));
    Ok(Kept {
        number,
        name,
        args,
        answer,
    })
}

#[allow(dead_code)]
impl Kept {
    /// What it answers when it is called with `args`, and a `T`'s default where
    /// it throws.
    pub fn ask<T>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T
    where
        T: Default + for<'a> Make<'a>,
    {
        let own = KEEPS.with(|keeps| keeps.borrow().get(&self.number).cloned());
        let Some(own) = own else {
            return T::default();
        };
        asked(&own, (self.name, self.args, self.answer), args).unwrap_or_else(|thrown| {
            show(&thrown);
            T::default()
        })
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // One that goes with the thread's own table has gone already.
        let _ = KEEPS.try_with(|keeps| keeps.borrow_mut().remove(&self.number));
    }
}

/// Writes what nobody is there to be thrown on the console, where there is one.
fn show(thrown: &JsValue) {
    let console = Reflect::get(&js_sys::global(), &JsValue::from_str("console"));
    let error = console.and_then(|console| {
        let error = Reflect::get(&console, &JsValue::from_str("error"))?;
        error.dyn_into::<Function>()?.call1(&console, thrown)
    });
    // Without one there is nobody at all.
    let _ = error;
}

/// The live object a class holds, for a call that reads it.
pub fn lent<'a, H: Holds>(held: &'a H, name: &str) -> Result<&'a H::Of, JsValue> {
    held.lend(name).map_err(spent_already)
}

/// The same, for a call that changes it.
#[allow(dead_code)] // Where there is one.
pub fn changed<'a, H: Holds>(held: &'a mut H, name: &str) -> Result<&'a mut H::Of, JsValue> {
    held.change(name).map_err(spent_already)
}

/// The same, for the call `by`, which uses it up.
#[allow(dead_code)] // Where there is one.
pub fn spent<H: Holds>(held: &mut H, name: &str, by: &'static str) -> Result<H::Of, JsValue> {
    held.spend(name, by).map_err(spent_already)
}

fn spent_already(spent: Spent) -> JsValue {
    error(&spent.to_string())
}

pub fn no_class() -> JsValue {
    error("a live object of no class of this module")
}

/// What holds the live object, taken out of its value.
pub fn holding<H: Holds>(object: &Live) -> Result<H, JsValue>
where
    H::Of: 'static,
{
    object.take::<H::Of>().map(H::holding).ok_or_else(no_class)
}

thread_local! {
    /// The live objects on their way from their classes into a value.
    static KEPT: RefCell<Vec<Live>> = const { RefCell::new(Vec::new()) };
}

/// Keeps a clone of what `held` holds, of the type `of`, for the value that is
/// being made of it: wasm-bindgen lends a class's own object to a method of it
/// alone, so a value asks each it holds.
pub fn keep<H: Holds>(held: &H, of: u16, name: &str) -> Result<u32, JsValue>
where
    H::Of: Clone + Send + 'static,
{
    Ok(put_by(Live::new(of, lent(held, name)?.clone())))
}

/// The same of an object without a clone, which goes into the value and is
/// `held`'s no more.
pub fn give_up<H: Holds>(held: &mut H, of: u16, name: &str) -> Result<u32, JsValue>
where
    H::Of: Send + 'static,
{
    let own = spent(held, name, "a value that has it")?;
    Ok(put_by(Live::new(of, own)))
}

/// Puts an object by for the value being made, and says at which place.
fn put_by(own: Live) -> u32 {
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        kept.push(own);
        kept.len() as u32
    })
}

/// The live object of the type `of` that `value` holds, if it holds one.
fn live(value: &JsValue, of: u16) -> Option<Live> {
    let ask = Reflect::get(value, &JsValue::from_str("__held")).ok()?;
    let ask = ask.dyn_into::<Function>().ok()?;
    ask.call0(value).ok()?;
    let own = KEPT.with(|kept| kept.borrow_mut().pop())?;
    (own.of == of).then_some(own)
}

/// What a host handed in as the argument `name`, which `letters` say it is.
pub fn node(value: &JsValue, letters: &str, name: &str) -> Result<Node, JsValue> {
    nodes(value, letters).map_err(|mistake| wrong(&mistake.inside(name)))
}

/// The nodes of the argument `name` as the type the facade takes.
pub fn made<'a, T: Make<'a>>(node: &'a Node, name: &str, cx: &'a Cx) -> Result<T, JsValue> {
    T::make(node, cx).map_err(|mistake| wrong(&mistake.inside(name)))
}

/// The share of a live object that the argument `name` is, where the facade
/// takes one that may be left out.
#[allow(dead_code)] // Where there is one.
pub fn share<T: Any + Clone>(node: &Node, name: &str) -> Result<Option<T>, JsValue> {
    match node {
        Node::Nothing => Ok(None),
        Node::Object(own) => own.cloned().map(Some).ok_or_else(no_class),
        other => Err(wrong(&Mistake::of(other, "an object").inside(name))),
    }
}

/// `value`, which `letters` say what it is, as JavaScript's own.
pub fn give(value: impl Take, letters: &str, cx: &Cx) -> Result<JsValue, JsValue> {
    object(value.take(cx), letters)
}

/// `snake_case` as `camelCase`, which every member's name is in.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut raised = false;
    for letter in name.chars() {
        if letter == '_' {
            raised = !out.is_empty();
        } else if std::mem::take(&mut raised) {
            out.push(letter.to_ascii_uppercase());
        } else {
            out.push(letter);
        }
    }
    out
}

fn is_absent(value: &JsValue) -> bool {
    value.is_undefined() || value.is_null()
}

/// What the host's value is, as a message says it.
fn what(value: &JsValue) -> &'static str {
    if value.is_undefined() {
        "undefined"
    } else if value.is_null() {
        "null"
    } else if value.is_string() {
        "a string"
    } else if value.is_bigint() {
        "a BigInt"
    } else if value.as_f64().is_some() {
        "a number"
    } else if value.as_bool().is_some() {
        "a boolean"
    } else if Array::is_array(value) {
        "an array"
    } else if value.is_function() {
        "a function"
    } else {
        "an object"
    }
}

/// An integer of either sign from a `BigInt` or a `number` that is one.
fn whole(value: &JsValue) -> Option<Node> {
    /// The integers a double has one by one.
    const SAFE: f64 = 9_007_199_254_740_991.0;
    if value.is_bigint() {
        if let Ok(one) = u64::try_from(value.clone()) {
            return Some(Node::Uint(one));
        }
        return i64::try_from(value.clone()).ok().map(Node::Int);
    }
    let one = value
        .as_f64()
        .filter(|one| one.fract() == 0.0 && one.abs() <= SAFE)?;
    Some(if one < 0.0 {
        Node::Int(one as i64)
    } else {
        Node::Uint(one as u64)
    })
}

fn text(value: &JsValue) -> Option<String> {
    // A lone surrogate is no character, and would be lost without a word.
    let text = value
        .dyn_ref::<JsString>()
        .filter(|text| text.is_valid_utf16())?;
    Some(String::from(text))
}

fn nodes(value: &JsValue, letters: &str) -> Result<Node, Mistake> {
    let mistake = |wanted: &str| Mistake {
        at: String::new(),
        wanted: wanted.to_string().into(),
        found: what(value).into(),
    };
    let Some((is, _)) = table::read(letters) else {
        return Err(mistake("nothing this build knows"));
    };
    let parts = |wanted: &str| -> Result<Array, Mistake> {
        value
            .dyn_ref::<Array>()
            .cloned()
            .ok_or_else(|| mistake(wanted))
    };
    let each = |all: &Array, letters: &dyn Fn(usize) -> String| {
        let all = all.iter().enumerate().map(|(at, one)| {
            nodes(&one, &letters(at)).map_err(|mistake| mistake.inside(&format!("[{at}]")))
        });
        all.collect::<Result<Vec<Node>, Mistake>>()
    };
    let member = |name: &str| Reflect::get(value, &JsValue::from_str(name)).unwrap_or_default();
    Ok(match is {
        Is::Option(_) | Is::Nothing if is_absent(value) => Node::Nothing,
        Is::Option(of) => nodes(value, of)?,
        Is::Nothing => return Err(mistake("undefined")),
        Is::Bool => Node::Bool(value.as_bool().ok_or_else(|| mistake("a boolean"))?),
        Is::Int(_) | Is::Uint(_) | Is::Size => whole(value).ok_or_else(|| mistake("an integer"))?,
        Is::Real => Node::Real(value.as_f64().ok_or_else(|| mistake("a number"))?),
        Is::Char => {
            let text = text(value).ok_or_else(|| mistake("a character"))?;
            let mut letters = text.chars();
            match (letters.next(), letters.next()) {
                (Some(one), None) => Node::Uint(u64::from(u32::from(one))),
                _ => return Err(mistake("one character")),
            }
        }
        Is::Text => Node::Text(text(value).ok_or_else(|| mistake("a string"))?),
        Is::Bytes => {
            let bytes = value.dyn_ref::<Uint8Array>();
            Node::Bytes(bytes.ok_or_else(|| mistake("a Uint8Array"))?.to_vec())
        }
        Is::List(of) => Node::List(each(&parts("an array")?, &|_| of.to_string())?),
        Is::Tuple(own) => {
            let wanted = format!("an array of {}", own.len());
            let all = parts(&wanted)?;
            if all.length() as usize != own.len() {
                return Err(Mistake {
                    found: format!("one of {}", all.length()).into(),
                    ..mistake(&wanted)
                });
            }
            let letters = |at: usize| own.get(at).map_or("", |own| own).to_string();
            Node::List(each(&all, &letters)?)
        }
        Is::Result(right, wrong) => {
            if !value.is_object() {
                return Err(mistake("an object with ok or error"));
            }
            let error = member("error");
            let (arm, field) = if is_absent(&error) {
                (0, nodes(&member("ok"), right).map_err(|m| m.inside("ok"))?)
            } else {
                (1, nodes(&error, wrong).map_err(|m| m.inside("error"))?)
            };
            Node::Record {
                of: RESULT,
                arm,
                fields: vec![field],
            }
        }
        Is::Type(number) => {
            let Some(ty) = Type::of(number) else {
                return Err(mistake("a type this build does not know"));
            };
            let arm = |kind: &JsValue| {
                let name = text(kind).ok_or_else(|| Mistake {
                    at: String::new(),
                    wanted: format!("the name of an arm of {}", ty.name).into(),
                    found: what(kind).into(),
                })?;
                ty.arm(&name).ok_or_else(|| Mistake {
                    at: String::new(),
                    wanted: format!("an arm of {}", ty.name).into(),
                    found: format!("{name:?}").into(),
                })
            };
            let arm = match ty.shape {
                Shape::Plain(_) => {
                    let arm = arm(value)?;
                    return Ok(Node::Arm { of: number, arm });
                }
                Shape::Object => {
                    let own = live(value, number).map(Node::Object);
                    return own.ok_or_else(|| mistake(&format!("a Pdf{}", ty.name)));
                }
                _ if !value.is_object() || Array::is_array(value) => {
                    return Err(mistake(&format!("a {}", ty.name)));
                }
                Shape::Arms(_) => {
                    let kind = member("kind");
                    // An object of nothing is the facade's default, where it has one.
                    let own = default_of_facade(number).filter(|_| {
                        kind.is_undefined()
                            && Object::keys(value.unchecked_ref::<Object>()).length() == 0
                    });
                    if let Some((arm, fields)) = own {
                        return Ok(Node::Record {
                            of: number,
                            arm,
                            fields,
                        });
                    }
                    arm(&kind).map_err(|m| m.inside("kind"))?
                }
                Shape::Struct(_) => 0,
            };
            // A field left out is the facade's default, where it has one.
            let mut defaults = None;
            let mut fields = Vec::new();
            for (at, field) in ty.fields(arm).unwrap_or_default().iter().enumerate() {
                let name = camel(field.name);
                let own = member(&name);
                if own.is_undefined() {
                    let defaults = defaults.get_or_insert_with(|| default_fields(number, arm));
                    if let Some(default) = defaults.get_mut(at) {
                        fields.push(std::mem::replace(default, Node::Nothing));
                        continue;
                    }
                }
                fields.push(nodes(&own, field.is).map_err(|mistake| mistake.inside(&name))?);
            }
            Node::Record {
                of: number,
                arm,
                fields,
            }
        }
    })
}

/// The facade's default of a type, where it has one: its arm and its fields.
fn default_of_facade(number: u16) -> Option<(u16, Vec<Node>)> {
    match default_of(number, &Cx::new())? {
        Node::Record { arm, fields, .. } => Some((arm, fields)),
        _ => None,
    }
}

/// The fields of that default, where it is of the arm; none where there is no
/// such default.
fn default_fields(number: u16, arm: u16) -> Vec<Node> {
    let own = default_of_facade(number).filter(|(own, _)| *own == arm);
    own.map(|(_, fields)| fields).unwrap_or_default()
}

fn object(node: Node, letters: &str) -> Result<JsValue, JsValue> {
    let is = table::read(letters).map(|(is, _)| is);
    let put = |object: &Object, name: &str, value: &JsValue| {
        // A plain object takes any member.
        let _ = Reflect::set(object, &JsValue::from_str(name), value);
    };
    Ok(match (is, node) {
        (Some(Is::Option(of)), node) if !matches!(node, Node::Nothing) => object(node, of)?,
        (_, Node::Nothing) => JsValue::UNDEFINED,
        (_, Node::Bool(one)) => JsValue::from_bool(one),
        (Some(Is::Int(64)), Node::Int(one)) => BigInt::from(one).into(),
        (_, Node::Int(one)) => Number::from(one as f64).into(),
        (Some(Is::Uint(64)), Node::Uint(one)) => BigInt::from(one).into(),
        (Some(Is::Char), Node::Uint(one)) => {
            let one = u32::try_from(one).ok().and_then(char::from_u32);
            JsValue::from_str(&one.unwrap_or(char::REPLACEMENT_CHARACTER).to_string())
        }
        (_, Node::Uint(one)) => Number::from(one as f64).into(),
        (_, Node::Real(one)) => JsValue::from_f64(one),
        (_, Node::Text(one)) => JsValue::from_str(&one),
        (_, Node::Bytes(one)) => Uint8Array::from(one.as_slice()).into(),
        (is, Node::List(all)) => {
            let list = Array::new();
            for (at, one) in all.into_iter().enumerate() {
                let of = match &is {
                    Some(Is::List(of)) => of,
                    Some(Is::Tuple(parts)) => parts.get(at).copied().unwrap_or_default(),
                    _ => "",
                };
                list.push(&object(one, of)?);
            }
            list.into()
        }
        (_, Node::Arm { of, arm }) => JsValue::from_str(&name_of(of, arm)),
        (Some(Is::Result(right, wrong)), Node::Record { arm, fields, .. }) => {
            let one = fields.into_iter().next().unwrap_or(Node::Nothing);
            let own = Object::new();
            if arm == 0 {
                put(&own, "ok", &object(one, right)?);
            } else {
                put(&own, "error", &object(one, wrong)?);
            }
            own.into()
        }
        (_, Node::Record { of, arm, fields }) => {
            let own = Object::new();
            let ty = Type::of(of);
            if ty.is_some_and(|ty| matches!(ty.shape, Shape::Arms(_))) {
                put(&own, "kind", &JsValue::from_str(&name_of(of, arm)));
            }
            let known = ty.and_then(|ty| ty.fields(arm)).unwrap_or_default();
            for (one, field) in fields.into_iter().zip(known) {
                put(&own, &camel(field.name), &object(one, field.is)?);
            }
            own.into()
        }
        (_, Node::Object(own)) => objects::holding(&own)?,
    })
}

/// The name of an arm, in snake case.
fn name_of(of: u16, arm: u16) -> String {
    let ty = Type::of(of);
    let found = ty.and_then(|ty| ty.arms().find(|own| own.number == arm));
    found.map(|arm| snake(arm.name)).unwrap_or_default()
}

//! The facade's values as JavaScript's own objects, made of the trees of
//! nodes `tinker-pdf-values` takes them apart into, by the table of what each
//! type is made of (`docs/design/bindings-write.md`, *Values*).
//!
//! A struct is an object whose members are its fields, in camel case; an enum
//! that carries something is one whose `kind` is the arm, in snake case, and
//! whose other members are that arm's fields; and an enum that carries
//! nothing is the arm's name. What is absent is `undefined`, and `null` is
//! taken for it. An integer of 64 bits is a `BigInt` and any other number a
//! `number`. `projected/` has a TypeScript interface for each.
//!
//! This is behind the feature `whole-surface`: what the module exports is
//! compiled in, so each item here brings the code behind it along.

use js_sys::{Array, BigInt, JsString, Number, Object, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use tinker_pdf_values::table::{self, snake, Is, Shape, Type};
use tinker_pdf_values::{default_of, show, Cx, Make, Mistake, Node, Take, RESULT};

/// The value as text, every byte of it specified and the same in every
/// language (`docs/design/bindings-write.md`, *Parity scripts*); `letters`
/// says what it is, as that document's table does.
#[wasm_bindgen(js_name = showValue)]
pub fn show_value(value: &JsValue, letters: &str) -> Result<String, JsError> {
    if !table::read(letters).is_some_and(|(_, rest)| rest.is_empty()) {
        return Err(JsError::new(&format!("{letters:?} says no kind")));
    }
    Ok(show::show(&node(value, letters, "the value")?))
}

fn wrong(mistake: &Mistake) -> JsError {
    JsError::new(&mistake.to_string())
}

/// What a host handed in as the argument `name`, which `letters` say it is.
pub fn node(value: &JsValue, letters: &str, name: &str) -> Result<Node, JsError> {
    nodes(value, letters).map_err(|mistake| wrong(&mistake.inside(name)))
}

/// The nodes of the argument `name` as the type the facade takes.
pub fn made<'a, T: Make<'a>>(node: &'a Node, name: &str, cx: &'a Cx<'a>) -> Result<T, JsError> {
    T::make(node, cx).map_err(|mistake| wrong(&mistake.inside(name)))
}

/// `value`, which `letters` say what it is, as JavaScript's own.
pub fn give(value: impl Take, letters: &str, cx: &Cx<'_>) -> Result<JsValue, JsError> {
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
                Shape::Object => return Err(mistake("an object of the module")),
                _ if !value.is_object() || Array::is_array(value) => {
                    return Err(mistake(&format!("a {}", ty.name)));
                }
                Shape::Arms(_) => arm(&member("kind")).map_err(|m| m.inside("kind"))?,
                Shape::Struct(_) => 0,
            };
            // A field left out is the facade's default, where it has one.
            let mut defaults = None;
            let mut fields = Vec::new();
            for (at, field) in ty.fields(arm).unwrap_or_default().iter().enumerate() {
                let name = camel(field.name);
                let own = member(&name);
                if own.is_undefined() {
                    let defaults = defaults.get_or_insert_with(|| default_fields(number));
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

/// The fields of the facade's default of a type; none where it has no
/// default.
fn default_fields(number: u16) -> Vec<Node> {
    match default_of(number, &Cx::new()) {
        Some(Node::Record { fields, .. }) => fields,
        _ => Vec::new(),
    }
}

fn object(node: Node, letters: &str) -> Result<JsValue, JsError> {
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
        (_, Node::Object(_)) => return Err(JsError::new("an object no call hands over")),
    })
}

/// The name of an arm, in snake case.
fn name_of(of: u16, arm: u16) -> String {
    let ty = Type::of(of);
    let found = ty.and_then(|ty| ty.arms().find(|own| own.number == arm));
    found.map(|arm| snake(arm.name)).unwrap_or_default()
}

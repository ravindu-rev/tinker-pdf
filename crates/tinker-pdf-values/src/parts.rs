//! What `projected/` puts a record together by. What a set of areas needs of
//! this is for its types to say, so some of it may be none's.

#![allow(dead_code)]

use std::any::Any;
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use crate::{Cx, Make, Mistake, Node};

/// A clone of the live object of the type numbered `of` that a value holds,
/// which `wanted` names.
///
/// # Errors
///
/// [`Mistake`], for anything else.
pub(crate) fn object<T: Any + Clone>(
    node: &Node,
    of: u16,
    wanted: &'static str,
) -> Result<T, Mistake> {
    held(node, of, wanted, crate::Object::cloned)
}

/// The same of one that has no clone, which is used up.
///
/// # Errors
///
/// [`Mistake`], for anything else.
pub(crate) fn object_out<T: Any>(node: &Node, of: u16, wanted: &'static str) -> Result<T, Mistake> {
    held(node, of, wanted, crate::Object::take)
}

fn held<T>(
    node: &Node,
    of: u16,
    wanted: &'static str,
    get: impl Fn(&crate::Object) -> Option<T>,
) -> Result<T, Mistake> {
    let found = match node {
        Node::Object(object) if object.of == of => get(object),
        _ => None,
    };
    found.ok_or_else(|| Mistake::of(node, wanted))
}

/// The arm and the fields of a record of the type numbered `of`, which
/// `wanted` names.
///
/// # Errors
///
/// [`Mistake`], for anything else.
pub(crate) fn record<'a>(
    node: &'a Node,
    of: u16,
    wanted: &'static str,
) -> Result<(u16, &'a [Node]), Mistake> {
    match node {
        Node::Record {
            of: own,
            arm,
            fields,
        } if *own == of => Ok((*arm, fields)),
        other => Err(Mistake::of(other, wanted)),
    }
}

/// The arm an enum without payloads is, as [`record`].
///
/// # Errors
///
/// [`Mistake`], for anything else.
pub(crate) fn plain(node: &Node, of: u16, wanted: &'static str) -> Result<u16, Mistake> {
    match node {
        Node::Arm { of: own, arm } if *own == of => Ok(*arm),
        other => Err(Mistake::of(other, wanted)),
    }
}

/// An arm no type numbered so has.
pub(crate) fn no_arm(arm: u16, wanted: &'static str) -> Mistake {
    Mistake {
        at: String::new(),
        wanted: wanted.into(),
        found: format!("arm {arm}, which it does not have").into(),
    }
}

/// What a type refuses to be made of, by its own calls.
pub(crate) fn unfit(wanted: &'static str, why: &str) -> Mistake {
    Mistake {
        at: String::new(),
        wanted: wanted.into(),
        found: format!("refused ({why})").into(),
    }
}

/// Refuses a record with more than the `known` fields its type has.
///
/// # Errors
///
/// [`Mistake`], for one that has.
pub(crate) fn over(fields: &[Node], known: usize) -> Result<(), Mistake> {
    if fields.len() <= known {
        return Ok(());
    }
    Err(Mistake {
        at: String::new(),
        wanted: format!("{known} fields at most").into(),
        found: fields.len().to_string().into(),
    })
}

/// Sets `own` to field `at` of a record, which stays as it is where the
/// record ends before it.
///
/// # Errors
///
/// [`Mistake`], where what stands there is not the field.
pub(crate) fn set<'a, T: Make<'a>>(
    fields: &'a [Node],
    at: usize,
    name: &str,
    cx: &'a Cx,
    own: &mut T,
) -> Result<(), Mistake> {
    if let Some(node) = fields.get(at) {
        *own = T::make(node, cx).map_err(|mistake| mistake.inside(name))?;
    }
    Ok(())
}

/// How much text a host's values may have kept for ever: far more than every
/// name the facade has, and no more than a host can waste.
const MOST_LASTING: usize = 1 << 16;

/// What was kept, each text once.
static LASTING: Mutex<(BTreeSet<&'static str>, usize)> = Mutex::new((BTreeSet::new(), 0));

/// A type of the facade that is text it has for ever, a field's name for one: a
/// host that hands a value back hands such a text back too, and what it hands
/// in is kept, once however often it comes.
pub(crate) trait Lasting: Sized {
    fn lasting(node: &Node) -> Result<Self, Mistake>;
}

impl Lasting for &'static str {
    fn lasting(node: &Node) -> Result<&'static str, Mistake> {
        let Node::Text(text) = node else {
            return Err(Mistake::of(node, "text"));
        };
        let mut kept = LASTING.lock().unwrap_or_else(PoisonError::into_inner);
        let (known, size) = &mut *kept;
        if let Some(own) = known.get(text.as_str()) {
            return Ok(own);
        }
        if *size + text.len() > MOST_LASTING {
            return Err(Mistake::of(node, "a name of the facade's own"));
        }
        let own: &'static str = Box::leak(text.clone().into_boxed_str());
        *size += own.len();
        known.insert(own);
        Ok(own)
    }
}

/// How many values a host's may have kept for ever: far more than the facade
/// has lists of its own to be entries of.
const MOST_LASTING_VALUES: usize = 1 << 12;

/// What was kept of any type, each value once.
static LASTING_VALUES: Mutex<Vec<&'static (dyn Any + Send + Sync)>> = Mutex::new(Vec::new());

/// An entry of a list the facade has for ever, a rule that a validator leaves
/// out for one, which is kept as such a text is.
impl<T> Lasting for &'static T
where
    T: for<'a> Make<'a> + PartialEq + Send + Sync + 'static,
{
    fn lasting(node: &Node) -> Result<&'static T, Mistake> {
        let own = T::make(node, &Cx::new())?;
        let mut kept = LASTING_VALUES
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut known = kept.iter().filter_map(|one| one.downcast_ref::<T>());
        if let Some(known) = known.find(|known| **known == own) {
            return Ok(known);
        }
        if kept.len() >= MOST_LASTING_VALUES {
            return Err(Mistake::of(node, "a value of the facade's own"));
        }
        let own: &'static T = Box::leak(Box::new(own));
        kept.push(own);
        Ok(own)
    }
}

impl<T: Lasting> Lasting for Option<T> {
    fn lasting(node: &Node) -> Result<Option<T>, Mistake> {
        match node {
            Node::Nothing => Ok(None),
            node => T::lasting(node).map(Some),
        }
    }
}

impl<T: Lasting> Lasting for Vec<T> {
    fn lasting(node: &Node) -> Result<Vec<T>, Mistake> {
        let Node::List(all) = node else {
            return Err(Mistake::of(node, "a list"));
        };
        let each = all.iter().enumerate();
        each.map(|(at, one)| T::lasting(one).map_err(|m| m.inside(&format!("[{at}]"))))
            .collect()
    }
}

/// Field `at` of a record that is text the facade has for ever.
///
/// # Errors
///
/// [`Mistake`], where what stands there is not the field.
pub(crate) fn lasting<T: Lasting>(fields: &[Node], at: usize, name: &str) -> Result<T, Mistake> {
    let node = fields.get(at).unwrap_or(&Node::Nothing);
    T::lasting(node).map_err(|mistake| mistake.inside(name))
}

/// [`set`] of such a field.
///
/// # Errors
///
/// As [`lasting`].
pub(crate) fn set_lasting<T: Lasting>(
    fields: &[Node],
    at: usize,
    name: &str,
    own: &mut T,
) -> Result<(), Mistake> {
    if at < fields.len() {
        *own = lasting(fields, at, name)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_lasts_is_kept_once() {
        let node = |text: &str| Node::Text(text.to_owned());
        let first = <&'static str>::lasting(&node("a name of a test")).expect("it is kept");
        let again = <&'static str>::lasting(&node("a name of a test")).expect("it is known");
        assert!(std::ptr::eq(first, again));
        assert_eq!(Option::<&'static str>::lasting(&Node::Nothing), Ok(None));
        let list = Node::List(vec![node("a"), Node::Bool(true)]);
        let wrong = Vec::<&'static str>::lasting(&list).expect_err("one is no text");
        assert_eq!(wrong.to_string(), "[1] is a boolean, where text belongs");
        // More than the facade could have is refused, and nothing is lost.
        let long = node(&"x".repeat(MOST_LASTING + 1));
        assert!(<&'static str>::lasting(&long).is_err());
        assert!(<&'static str>::lasting(&node("another")).is_ok());
    }

    #[test]
    fn a_value_that_lasts_is_kept_once() {
        let first = <&'static (u32, u32)>::lasting(&pair(1, 2)).expect("it is kept");
        let again = <&'static (u32, u32)>::lasting(&pair(1, 2)).expect("it is known");
        assert!(std::ptr::eq(first, again));
        // The same numbers of another type are another value.
        let other = <&'static (u64, u64)>::lasting(&pair(1, 2)).expect("it is kept");
        assert_eq!(*other, (1, 2));
        assert!(<&'static (u32, u32)>::lasting(&Node::Nothing).is_err());
        let is_kept = |one: u64| <&'static (u32, u32)>::lasting(&pair(one, 0)).is_ok();
        assert!(
            !(0..=MOST_LASTING_VALUES as u64).all(is_kept),
            "no more than a host can waste"
        );
        assert!(<&'static (u32, u32)>::lasting(&pair(1, 2)).is_ok());
    }

    fn pair(one: u64, other: u64) -> Node {
        Node::List(vec![Node::Uint(one), Node::Uint(other)])
    }
}

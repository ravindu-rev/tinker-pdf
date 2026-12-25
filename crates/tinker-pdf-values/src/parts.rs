//! What `projected/` puts a record together by. What a set of areas needs of
//! this is for its types to say, so some of it may be none's.

#![allow(dead_code)]

use crate::{Cx, Make, Mistake, Node};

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
    cx: &'a Cx<'a>,
    own: &mut T,
) -> Result<(), Mistake> {
    if let Some(node) = fields.get(at) {
        *own = T::make(node, cx).map_err(|mistake| mistake.inside(name))?;
    }
    Ok(())
}

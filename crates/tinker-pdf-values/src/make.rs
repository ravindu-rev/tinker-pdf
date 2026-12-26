//! Putting a value of the facade together from nodes a host built.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use crate::{Cx, Node, RESULT};

/// Why nodes are not the value they were handed in as.
///
/// The host's mistake, found before the facade is called, and said with its
/// place: the argument, and the field or the entry inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    /// Where it is, from the value's root: a field by its name, an entry by
    /// its place.
    pub at: String,
    /// What belongs there.
    pub wanted: Cow<'static, str>,
    /// What stands there.
    pub found: Cow<'static, str>,
}

impl Mistake {
    /// `node` stands where `wanted` belongs.
    pub fn of(node: &Node, wanted: impl Into<Cow<'static, str>>) -> Mistake {
        Mistake {
            at: String::new(),
            wanted: wanted.into(),
            found: node.what().into(),
        }
    }

    /// The same, found inside the field or entry `place`.
    #[must_use]
    pub fn inside(mut self, place: &str) -> Mistake {
        let joint = if self.at.is_empty() || self.at.starts_with('[') {
            ""
        } else {
            "."
        };
        self.at = format!("{place}{joint}{}", self.at);
        self
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = if self.at.is_empty() {
            "the value"
        } else {
            &self.at
        };
        write!(f, "{at} is {}, where {} belongs", self.found, self.wanted)
    }
}

impl std::error::Error for Mistake {}

/// A type a host can hand in as a tree of nodes.
///
/// `'a` is how long the nodes and the context last, which a struct of borrowed
/// parts borrows from.
pub trait Make<'a>: Sized {
    /// The value the nodes are.
    ///
    /// # Errors
    ///
    /// [`Mistake`], where they are not one.
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Self, Mistake>;

    /// A list of them: from bytes for a `u8`, from a list for anything else.
    ///
    /// # Errors
    ///
    /// [`Mistake`], where the node is no list of them.
    fn make_all(node: &'a Node, cx: &'a Cx) -> Result<Vec<Self>, Mistake> {
        let Node::List(all) = node else {
            return Err(Mistake::of(node, "a list"));
        };
        let each = all.iter().enumerate();
        each.map(|(at, one)| Self::make(one, cx).map_err(|m| m.inside(&format!("[{at}]"))))
            .collect()
    }
}

/// Field `at` of a record, called `name`; `otherwise` where the record ends
/// before it.
///
/// # Errors
///
/// [`Mistake`], where what stands there is not the field, or where it is not
/// there and nothing takes its place.
pub fn field<'a, T: Make<'a>>(
    fields: &'a [Node],
    at: usize,
    name: &str,
    cx: &'a Cx,
    otherwise: Option<T>,
) -> Result<T, Mistake> {
    match (fields.get(at), otherwise) {
        (Some(node), _) => T::make(node, cx).map_err(|mistake| mistake.inside(name)),
        (None, Some(otherwise)) => Ok(otherwise),
        (None, None) => Err(Mistake::of(&Node::Nothing, "a field").inside(name)),
    }
}

impl<'a> Make<'a> for u8 {
    fn make(node: &'a Node, _: &'a Cx) -> Result<u8, Mistake> {
        whole(node, "a number from 0 to 255")
    }

    fn make_all(node: &'a Node, _: &'a Cx) -> Result<Vec<u8>, Mistake> {
        match node {
            Node::Bytes(bytes) => Ok(bytes.clone()),
            other => Err(Mistake::of(other, "bytes")),
        }
    }
}

/// An integer of any width and sign.
fn whole<T: TryFrom<i128>>(node: &Node, wanted: &'static str) -> Result<T, Mistake> {
    let one = match node {
        Node::Int(one) => i128::from(*one),
        Node::Uint(one) => i128::from(*one),
        other => return Err(Mistake::of(other, wanted)),
    };
    T::try_from(one).map_err(|_| Mistake {
        at: String::new(),
        wanted: wanted.into(),
        found: one.to_string().into(),
    })
}

macro_rules! integers {
    ($($type:ty, $wanted:literal;)+) => {$(
        impl<'a> Make<'a> for $type {
            fn make(node: &'a Node, _: &'a Cx) -> Result<$type, Mistake> {
                whole(node, $wanted)
            }
        }
    )+};
}

integers! {
    u16, "an unsigned 16-bit integer";
    u32, "an unsigned 32-bit integer";
    u64, "an unsigned 64-bit integer";
    usize, "an unsigned integer that fits this machine";
    i8, "a signed 8-bit integer";
    i16, "a signed 16-bit integer";
    i32, "a signed 32-bit integer";
    i64, "a signed 64-bit integer";
    isize, "a signed integer that fits this machine";
}

macro_rules! make {
    ($($type:ty, $wanted:literal, $($pattern:pat => $one:expr),+;)+) => {$(
        impl<'a> Make<'a> for $type {
            fn make(node: &'a Node, _: &'a Cx) -> Result<$type, Mistake> {
                match node {
                    $($pattern => Ok($one),)+
                    other => Err(Mistake::of(other, $wanted)),
                }
            }
        }
    )+};
}

make! {
    (), "nothing", Node::Nothing => ();
    bool, "a boolean", Node::Bool(one) => *one;
    f64, "a number", Node::Real(one) => *one;
    f32, "a number", Node::Real(one) => *one as f32;
    String, "text", Node::Text(one) => one.clone();
    &'a str, "text", Node::Text(one) => one.as_str();
    Arc<str>, "text", Node::Text(one) => Arc::from(one.as_str());
    Box<str>, "text", Node::Text(one) => one.as_str().into();
}

impl<'a> Make<'a> for char {
    fn make(node: &'a Node, _: &'a Cx) -> Result<char, Mistake> {
        let code: u32 = whole(node, "a character's code point")?;
        char::from_u32(code).ok_or_else(|| Mistake {
            at: String::new(),
            wanted: "a character's code point".into(),
            found: code.to_string().into(),
        })
    }
}

/// The name (7.3.5) those bytes are.
impl<'a> Make<'a> for tinker_pdf::Name {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Self, Mistake> {
        match node {
            Node::Bytes(bytes) => Ok(cx.named(bytes)),
            other => Err(Mistake::of(other, "a name's bytes")),
        }
    }
}

impl<'a> Make<'a> for Duration {
    fn make(node: &'a Node, _: &'a Cx) -> Result<Duration, Mistake> {
        whole(node, "a time in nanoseconds").map(Duration::from_nanos)
    }
}

impl<'a, T: Make<'a>> Make<'a> for Option<T> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Option<T>, Mistake> {
        match node {
            Node::Nothing => Ok(None),
            node => T::make(node, cx).map(Some),
        }
    }
}

impl<'a, T: Make<'a>, E: Make<'a>> Make<'a> for Result<T, E> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Result<T, E>, Mistake> {
        match node {
            Node::Record {
                of: RESULT,
                arm: 0,
                fields,
            } => field(fields, 0, "ok", cx, None).map(Ok),
            Node::Record {
                of: RESULT,
                arm: 1,
                fields,
            } => field(fields, 0, "error", cx, None).map(Err),
            other => Err(Mistake::of(other, "a result")),
        }
    }
}

impl<'a, T: Make<'a>> Make<'a> for Vec<T> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Vec<T>, Mistake> {
        T::make_all(node, cx)
    }
}

impl<'a, T: Make<'a>> Make<'a> for Arc<[T]> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Arc<[T]>, Mistake> {
        T::make_all(node, cx).map(Arc::from)
    }
}

impl<'a, T: Make<'a>> Make<'a> for Box<[T]> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Box<[T]>, Mistake> {
        T::make_all(node, cx).map(Vec::into_boxed_slice)
    }
}

/// Owned, so that one a type holds for ever is made as any other.
impl<'a, 'b> Make<'a> for Cow<'b, str> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Cow<'b, str>, Mistake> {
        String::make(node, cx).map(Cow::Owned)
    }
}

impl<'a, 'b, T: Make<'a> + Clone> Make<'a> for Cow<'b, [T]> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Cow<'b, [T]>, Mistake> {
        T::make_all(node, cx).map(Cow::Owned)
    }
}

/// Lent from what the context keeps.
impl<'a, T: Make<'a> + 'static> Make<'a> for &'a T {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<&'a T, Mistake> {
        T::make(node, cx).map(|own| cx.keep(own))
    }
}

/// Lent from what the context keeps.
impl<'a, T: Make<'a> + 'static> Make<'a> for &'a [T] {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<&'a [T], Mistake> {
        T::make_all(node, cx).map(|own| cx.keep(own).as_slice())
    }
}

impl<'a, T: Make<'a>, const N: usize> Make<'a> for [T; N] {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<[T; N], Mistake> {
        let all = T::make_all(node, cx)?;
        let len = all.len();
        <[T; N]>::try_from(all).map_err(|_| Mistake {
            at: String::new(),
            wanted: format!("{N} of them").into(),
            found: len.to_string().into(),
        })
    }
}

impl<'a, T: Make<'a> + Ord> Make<'a> for BTreeSet<T> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<BTreeSet<T>, Mistake> {
        T::make_all(node, cx).map(|all| all.into_iter().collect())
    }
}

impl<'a, K: Make<'a> + Ord, V: Make<'a>> Make<'a> for BTreeMap<K, V> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<BTreeMap<K, V>, Mistake> {
        <(K, V)>::make_all(node, cx).map(|pairs| pairs.into_iter().collect())
    }
}

impl<'a, T: Make<'a>> Make<'a> for Range<T> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Range<T>, Mistake> {
        <(T, T)>::make(node, cx).map(|(start, end)| start..end)
    }
}

impl<'a, T: Make<'a>> Make<'a> for Box<T> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Box<T>, Mistake> {
        T::make(node, cx).map(Box::new)
    }
}

impl<'a, T: Make<'a>> Make<'a> for Arc<T> {
    fn make(node: &'a Node, cx: &'a Cx) -> Result<Arc<T>, Mistake> {
        T::make(node, cx).map(Arc::new)
    }
}

macro_rules! tuple {
    ($wanted:literal, $($one:ident $at:literal)+) => {
        impl<'a, $($one: Make<'a>),+> Make<'a> for ($($one,)+) {
            fn make(node: &'a Node, cx: &'a Cx) -> Result<Self, Mistake> {
                match node {
                    Node::List(all) if all.len() == $wanted => {
                        Ok(($(field::<$one>(all, $at, concat!("[", $at, "]"), cx, None)?,)+))
                    }
                    Node::List(all) => Err(Mistake {
                        at: String::new(),
                        wanted: concat!($wanted, " of them").into(),
                        found: all.len().to_string().into(),
                    }),
                    other => Err(Mistake::of(other, "a list")),
                }
            }
        }
    };
}

tuple!(2, A 0 B 1);
tuple!(3, A 0 B 1 C 2);
tuple!(4, A 0 B 1 C 2 D 3);
tuple!(5, A 0 B 1 C 2 D 3 E 4);
tuple!(6, A 0 B 1 C 2 D 3 E 4 F 5);

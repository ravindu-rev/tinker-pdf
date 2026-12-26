//! Taking a value of the facade apart.

use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;
use std::time::Duration;

use crate::{Cx, Node, Object, RESULT};

/// A type that crosses as a tree of nodes.
///
/// The rules are the table of *Values* in `docs/design/bindings-write.md`; the
/// facade's own types have theirs in `projected/`.
pub trait Take: Sized {
    /// The value as nodes.
    fn take(self, cx: &Cx) -> Node;

    /// A list of them: bytes for a `u8`, a list for anything else.
    fn take_all(all: Vec<Self>, cx: &Cx) -> Node {
        Node::List(all.into_iter().map(|one| one.take(cx)).collect())
    }
}

impl Take for u8 {
    fn take(self, _: &Cx) -> Node {
        Node::Uint(u64::from(self))
    }

    fn take_all(all: Vec<u8>, _: &Cx) -> Node {
        Node::Bytes(all)
    }
}

macro_rules! take {
    ($($type:ty: |$one:ident| $node:expr;)+) => {$(
        impl Take for $type {
            fn take(self, _: &Cx) -> Node {
                let $one = self;
                $node
            }
        }
    )+};
}

take! {
    (): |_none| Node::Nothing;
    bool: |one| Node::Bool(one);
    u16: |one| Node::Uint(u64::from(one));
    u32: |one| Node::Uint(u64::from(one));
    u64: |one| Node::Uint(one);
    usize: |one| Node::Uint(one as u64);
    i8: |one| Node::Int(i64::from(one));
    i16: |one| Node::Int(i64::from(one));
    i32: |one| Node::Int(i64::from(one));
    i64: |one| Node::Int(one);
    isize: |one| Node::Int(one as i64);
    f32: |one| Node::Real(f64::from(one));
    f64: |one| Node::Real(one);
    char: |one| Node::Uint(u64::from(u32::from(one)));
    String: |one| Node::Text(one);
    &str: |one| Node::Text(one.to_owned());
    Arc<str>: |one| Node::Text((*one).to_owned());
    Box<str>: |one| Node::Text(one.into_string());
    Cow<'_, str>: |one| Node::Text(one.into_owned());
    Duration: |one| Node::Uint(u64::try_from(one.as_nanos()).unwrap_or(u64::MAX));
    ErrorKind: |one| Node::Text(one.to_string());
}

/// A name crosses as its bytes: its number is its own document's.
impl Take for tinker_pdf::Name {
    fn take(self, cx: &Cx) -> Node {
        Node::Bytes(cx.spelled(self))
    }
}

impl<T: Take> Take for Option<T> {
    fn take(self, cx: &Cx) -> Node {
        self.map_or(Node::Nothing, |one| one.take(cx))
    }
}

impl<T: Take, E: Take> Take for Result<T, E> {
    fn take(self, cx: &Cx) -> Node {
        let (arm, one) = match self {
            Ok(right) => (0, right.take(cx)),
            Err(wrong) => (1, wrong.take(cx)),
        };
        Node::Record {
            of: RESULT,
            arm,
            fields: vec![one],
        }
    }
}

impl<T: Take + Clone> Take for &T {
    fn take(self, cx: &Cx) -> Node {
        self.clone().take(cx)
    }
}

impl<T: Take + Clone> Take for &mut T {
    fn take(self, cx: &Cx) -> Node {
        self.clone().take(cx)
    }
}

impl<T: Take> Take for Vec<T> {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self, cx)
    }
}

impl<T: Take + Clone> Take for &[T] {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self.to_vec(), cx)
    }
}

impl<T: Take + Clone> Take for Arc<[T]> {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self.to_vec(), cx)
    }
}

impl<T: Take> Take for Box<[T]> {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self.into_vec(), cx)
    }
}

impl<T: Take + Clone> Take for Cow<'_, [T]> {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self.into_owned(), cx)
    }
}

impl<T: Take, const N: usize> Take for [T; N] {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self.into_iter().collect(), cx)
    }
}

impl<T: Take> Take for BTreeSet<T> {
    fn take(self, cx: &Cx) -> Node {
        T::take_all(self.into_iter().collect(), cx)
    }
}

impl<K: Take, V: Take> Take for BTreeMap<K, V> {
    fn take(self, cx: &Cx) -> Node {
        Node::List(self.into_iter().map(|pair| pair.take(cx)).collect())
    }
}

impl<T: Take> Take for Range<T> {
    fn take(self, cx: &Cx) -> Node {
        Node::List(vec![self.start.take(cx), self.end.take(cx)])
    }
}

impl<T: Take + Clone> Take for RangeInclusive<T> {
    fn take(self, cx: &Cx) -> Node {
        let (first, last) = self.into_inner();
        Node::List(vec![first.take(cx), last.take(cx)])
    }
}

impl<T: Take> Take for Box<T> {
    fn take(self, cx: &Cx) -> Node {
        (*self).take(cx)
    }
}

impl<T: Take + Clone> Take for Arc<T> {
    fn take(self, cx: &Cx) -> Node {
        Arc::unwrap_or_clone(self).take(cx)
    }
}

/// A share of a live object of the type numbered `OF`, which another part of
/// the facade has as well.
pub struct Share<const OF: u16, T: ?Sized>(pub Arc<T>);

impl<const OF: u16, T: Any + Send + Sync + ?Sized> Take for Share<OF, T>
where
    Arc<T>: Any + Clone + Send,
{
    fn take(self, _: &Cx) -> Node {
        Node::Object(Object::cloneable(OF, self.0))
    }
}

macro_rules! tuple {
    ($($one:ident)+) => {
        impl<$($one: Take),+> Take for ($($one,)+) {
            #[allow(non_snake_case)]
            fn take(self, cx: &Cx) -> Node {
                let ($($one,)+) = self;
                Node::List(vec![$($one.take(cx)),+])
            }
        }
    };
}

tuple!(A B);
tuple!(A B C);
tuple!(A B C D);
tuple!(A B C D E);
tuple!(A B C D E F);

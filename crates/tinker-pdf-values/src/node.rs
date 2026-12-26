//! What a value is made of.

use std::any::Any;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// One node of a value's tree.
#[derive(Debug)]
pub enum Node {
    /// What is not there: `None`.
    Nothing,
    /// A boolean.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer; a `char` is one, its code point.
    Uint(u64),
    /// A double.
    Real(f64),
    /// Text.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A list, in the facade's order.
    List(Vec<Node>),
    /// An arm of an enum none of whose arms carry anything.
    Arm {
        /// The enum, by its number in the ledger.
        of: u16,
        /// The arm, by its number there.
        arm: u16,
    },
    /// A struct, or an arm of an enum whose arms carry something.
    Record {
        /// The type, by its number in the ledger.
        of: u16,
        /// The arm, by its number there; 0 for a struct.
        arm: u16,
        /// The fields, in the ledger's order.
        fields: Vec<Node>,
    },
    /// A live object.
    Object(Object),
}

impl Node {
    /// Another value of the same data, or `None` where a live object in it has
    /// no clone or is there no more.
    #[must_use]
    pub fn copy(&self) -> Option<Node> {
        let all = |all: &[Node]| all.iter().map(Node::copy).collect::<Option<Vec<Node>>>();
        Some(match self {
            Node::Nothing => Node::Nothing,
            Node::Bool(one) => Node::Bool(*one),
            Node::Int(one) => Node::Int(*one),
            Node::Uint(one) => Node::Uint(*one),
            Node::Real(one) => Node::Real(*one),
            Node::Text(one) => Node::Text(one.clone()),
            Node::Bytes(one) => Node::Bytes(one.clone()),
            Node::List(own) => Node::List(all(own)?),
            Node::Arm { of, arm } => Node::Arm { of: *of, arm: *arm },
            Node::Record { of, arm, fields } => Node::Record {
                of: *of,
                arm: *arm,
                fields: all(fields)?,
            },
            Node::Object(object) => Node::Object(object.copy()?),
        })
    }

    /// What the node is, as a message says it.
    #[must_use]
    pub fn what(&self) -> &'static str {
        match self {
            Node::Nothing => "nothing",
            Node::Bool(_) => "a boolean",
            Node::Int(_) => "a signed integer",
            Node::Uint(_) => "an unsigned integer",
            Node::Real(_) => "a number",
            Node::Text(_) => "text",
            Node::Bytes(_) => "bytes",
            Node::List(_) => "a list",
            Node::Arm { .. } => "an arm of an enum",
            Node::Record { .. } => "a record",
            Node::Object(_) => "an object",
        }
    }

    /// The live objects in the tree, in the order a block numbers them.
    #[must_use]
    pub fn objects(&self) -> Vec<&Object> {
        let mut found = Vec::new();
        let mut waiting = vec![self];
        while let Some(node) = waiting.pop() {
            match node {
                Node::List(all) | Node::Record { fields: all, .. } => {
                    waiting.extend(all.iter().rev());
                }
                Node::Object(object) => found.push(object),
                _ => {}
            }
        }
        found
    }
}

/// What makes another object of the type's number out of one.
type Again = fn(u16, &(dyn Any + Send)) -> Option<Object>;

/// A live object inside a value, which one host takes out and then owns.
pub struct Object {
    /// Its type, by its number in the ledger.
    pub of: u16,
    held: Mutex<Option<Box<dyn Any + Send>>>,
    /// What makes another of it, of a type that has a clone.
    again: Option<Again>,
}

impl Object {
    /// `held`, of the type the ledger numbers `of`.
    pub fn new<T: Any + Send>(of: u16, held: T) -> Object {
        Object {
            of,
            held: Mutex::new(Some(Box::new(held))),
            again: None,
        }
    }

    /// The same of a type that has a clone, so that a value that holds it can
    /// be copied.
    pub fn cloneable<T: Any + Clone + Send>(of: u16, held: T) -> Object {
        Object {
            again: Some(|of, held| {
                let own = held.downcast_ref::<T>()?;
                Some(Object::cloneable(of, own.clone()))
            }),
            ..Object::new(of, held)
        }
    }

    /// Another of it, where its type has a clone and it is still there.
    #[must_use]
    pub fn copy(&self) -> Option<Object> {
        self.again?(self.of, self.held().as_deref()?)
    }

    /// What holds the object. A panic while it was held left it as it was: a
    /// move or a clone is all that happens there.
    fn held(&self) -> MutexGuard<'_, Option<Box<dyn Any + Send>>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The object, the first time it is asked for as the type it is: a value
    /// is read as often as a host likes, and what lives in it is handed over
    /// once.
    #[must_use]
    pub fn take<T: Any>(&self) -> Option<T> {
        let mut held = self.held();
        match held.take()?.downcast::<T>() {
            Ok(own) => Some(*own),
            Err(other) => {
                *held = Some(other);
                None
            }
        }
    }

    /// Puts back what [`Object::take`] took, for a host that had it to change.
    pub fn put_back<T: Any + Send>(&self, own: T) {
        *self.held() = Some(Box::new(own));
    }

    /// A clone of the object, which stays where it is.
    #[must_use]
    pub fn cloned<T: Any + Clone>(&self) -> Option<T> {
        self.held().as_ref()?.downcast_ref::<T>().cloned()
    }

    /// Whether it has been taken out.
    #[must_use]
    pub fn is_taken(&self) -> bool {
        self.held().is_none()
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is = if self.is_taken() { "taken" } else { "held" };
        write!(f, "Object({}, {is})", self.of)
    }
}

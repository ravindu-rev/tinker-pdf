//! What a value is made of.

use std::any::Any;
use std::fmt;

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
    pub fn objects(&mut self) -> Vec<&mut Object> {
        let mut found = Vec::new();
        let mut waiting = vec![self];
        while let Some(node) = waiting.pop() {
            match node {
                Node::List(all) | Node::Record { fields: all, .. } => {
                    waiting.extend(all.iter_mut().rev());
                }
                Node::Object(object) => found.push(object),
                _ => {}
            }
        }
        found
    }
}

/// A live object inside a value, which one host takes out and then owns.
pub struct Object {
    /// Its type, by its number in the ledger.
    pub of: u16,
    held: Option<Box<dyn Any + Send>>,
}

impl Object {
    /// `held`, of the type the ledger numbers `of`.
    pub fn new<T: Any + Send>(of: u16, held: T) -> Object {
        Object {
            of,
            held: Some(Box::new(held)),
        }
    }

    /// The object, the first time it is asked for as the type it is.
    pub fn take<T: Any>(&mut self) -> Option<T> {
        let held = self.held.take()?;
        match held.downcast::<T>() {
            Ok(own) => Some(*own),
            Err(other) => {
                self.held = Some(other);
                None
            }
        }
    }

    /// The object, looked at where it stands.
    #[must_use]
    pub fn get<T: Any>(&self) -> Option<&T> {
        self.held.as_ref()?.downcast_ref()
    }

    /// Whether it has been taken out.
    #[must_use]
    pub fn is_taken(&self) -> bool {
        self.held.is_none()
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is = if self.is_taken() { "taken" } else { "held" };
        write!(f, "Object({}, {is})", self.of)
    }
}

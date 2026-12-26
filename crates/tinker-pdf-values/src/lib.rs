//! The facade's values as trees of nodes.
//!
//! A value of the facade — an enum, or a struct whose fields are all public —
//! crosses to every other language whole, as one [`Node`]
//! (`docs/design/bindings-write.md`, *Values*). This crate takes one apart
//! ([`Take`]), puts one together ([`Make`]), writes a tree as one block of
//! bytes and reads it back ([`block`]), and holds the table of what each type
//! is made of ([`table`]), by which Python and JavaScript make their own
//! objects of a tree without a line of code a type. What is not data crosses
//! as a live object, which a surface holds ([`Holds`]) and a value may hold
//! ([`Object`]).
//!
//! It holds no logic of the engine's and no default of its own (ruling 11):
//! what a type is, `projected/` says, which `cargo xtask bindings-project`
//! writes from the facade's sources.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod block;
mod context;
mod holds;
mod make;
mod node;
mod parts;
mod projected;
pub mod show;
pub mod table;
mod take;

pub use context::{Cx, Names};
pub use holds::{Held, Holds, Spent};
pub use make::{field, Make, Mistake};
pub use node::{Node, Object};
pub use projected::{default_of, lend, TYPES};
pub use take::{Share, Take};

/// How deeply the nodes of a value may stand in one another where a host
/// hands one in: past any value of the facade, and far below what a thread's
/// stack holds.
pub const MAX_VALUE_DEPTH: usize = 256;

/// The type a [`Result`] inside a value is a record of: arm 0 what went right,
/// arm 1 what did not. No type of the facade has the number.
pub const RESULT: u16 = 0;

//! What a value is taken apart and put together in the presence of.

use std::any::Any;
use std::cell::OnceCell;

/// A document's table of names (7.3.5), whose bytes a value has in place of
/// their numbers.
pub trait Names {
    /// The bytes of the name of that number, or `None` for one the table does
    /// not hold.
    fn bytes_of(&self, name: u32) -> Option<Vec<u8>>;
}

/// What a value needs beside itself: the names its objects are written with,
/// and room for what a struct of borrowed parts lends from.
#[derive(Default)]
pub struct Cx<'a> {
    names: Option<&'a dyn Names>,
    kept: OnceCell<Box<Kept>>,
}

/// One thing kept, and the next.
struct Kept {
    own: Box<dyn Any>,
    next: OnceCell<Box<Kept>>,
}

impl<'a> Cx<'a> {
    /// For values that hold no name.
    #[must_use]
    pub fn new() -> Cx<'a> {
        Cx::default()
    }

    /// For values whose names are in `names`.
    #[must_use]
    pub fn with_names(names: &'a dyn Names) -> Cx<'a> {
        Cx {
            names: Some(names),
            kept: OnceCell::new(),
        }
    }

    /// The bytes of a name, empty for one no table here holds.
    #[must_use]
    pub fn name(&self, name: u32) -> Vec<u8> {
        let known = self.names.and_then(|names| names.bytes_of(name));
        known.unwrap_or_default()
    }

    /// Keeps `own` as long as this lasts, and lends it.
    pub fn keep<T: Any>(&self, own: T) -> &T {
        let mut slot = &self.kept;
        let mut own: Option<Box<dyn Any>> = Some(Box::new(own));
        loop {
            let kept = slot.get_or_init(|| {
                Box::new(Kept {
                    // Taken by the first empty slot, which ends the walk.
                    own: own.take().unwrap_or_else(|| Box::new(())),
                    next: OnceCell::new(),
                })
            });
            if own.is_none() {
                match kept.own.downcast_ref() {
                    Some(own) => return own,
                    // What was just put there is a `T`.
                    None => unreachable!("a slot holds what was put into it"),
                }
            }
            slot = &kept.next;
        }
    }
}

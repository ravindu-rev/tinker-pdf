//! Objects written together in streams of objects (7.5.7).
//!
//! One container takes them all until it is full. The cross-reference stream
//! states an object's place in its container in two bytes ([`super::xref`]),
//! and what a reader decodes of one stream has a bound, as this engine's does
//! ([`limits::MAX_DECODED_STREAM`]), so a container holds no more than the one
//! numbers and well under what the other lets through.

use std::collections::BTreeMap;

use super::syntax::Speller;
use super::{StreamData, Written};
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, Object};

/// When a container is full.
#[derive(Clone, Copy)]
struct Full {
    /// The most objects one holds.
    members: usize,
    /// The most bytes its objects take.
    bytes: usize,
}

impl Full {
    /// As many objects as two bytes number, in half of what is decoded.
    const WRITTEN: Full = Full {
        members: 1 << 16,
        bytes: limits::MAX_DECODED_STREAM / 2,
    };
}

/// Where a packed object is: its container, counted from zero, and its place
/// among those in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) container: usize,
    pub(super) index: u16,
}

/// The objects of a write that go into containers, and the containers.
#[derive(Default)]
pub(super) struct Packed {
    pub(super) places: BTreeMap<u32, Place>,
    pub(super) containers: Vec<Written>,
}

/// A container being filled.
#[derive(Default)]
struct Filling {
    members: usize,
    /// Each object's number with where its value begins, measured from
    /// `/First`.
    prologue: Vec<u8>,
    body: Vec<u8>,
}

impl Filling {
    fn stream(self, names: &NameTable) -> Written {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(names.intern(b"ObjStm")));
        dict.insert(Name::N, Object::Int(self.members as i64));
        dict.insert(Name::FIRST, Object::Int(self.prologue.len() as i64));
        let mut data = self.prologue;
        data.extend_from_slice(&self.body);
        Written::Stream(StreamData { dict, data })
    }
}

impl Packed {
    /// `objects` packed in their order, each under its number and spelled by
    /// `speller`. One that would fill more than a container by itself is in
    /// none, and so is the caller's to write loose.
    pub(super) fn of<'a>(
        objects: impl Iterator<Item = (u32, &'a Object)>,
        speller: Speller<'_>,
    ) -> Packed {
        Packed::until(Full::WRITTEN, objects, speller)
    }

    fn until<'a>(
        full: Full,
        objects: impl Iterator<Item = (u32, &'a Object)>,
        speller: Speller<'_>,
    ) -> Packed {
        let mut packed = Packed::default();
        let mut open = Filling::default();
        for (num, object) in objects {
            let mut at = open.body.len();
            speller.object(&mut open.body, object);
            open.body.push(b' ');
            if open.body.len() - at > full.bytes {
                open.body.truncate(at);
                continue;
            }
            if open.body.len() > full.bytes || open.members == full.members {
                let body = open.body.split_off(at);
                let next = Filling {
                    body,
                    ..Filling::default()
                };
                let done = core::mem::replace(&mut open, next);
                packed.containers.push(done.stream(speller.names));
                at = 0;
            }
            let place = Place {
                container: packed.containers.len(),
                index: open.members as u16,
            };
            packed.places.insert(num, place);
            open.prologue
                .extend_from_slice(format!("{num} {at} ").as_bytes());
            open.members += 1;
        }
        if open.members > 0 {
            packed.containers.push(open.stream(speller.names));
        }
        packed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::PdfString;

    /// A container is closed where the next object would be one too many or
    /// pass its bytes, and every object's place and offset are those of the
    /// container that has it.
    #[test]
    fn a_container_takes_no_more_than_it_may() {
        let names = NameTable::new();
        let text = |len: usize| Object::String(PdfString::literal(vec![b'x'; len]));
        // Each is its length, two parentheses and the space after it.
        let objects = [text(1), text(2), text(3), text(4), text(17), text(18)];
        let full = Full {
            members: 3,
            bytes: 20,
        };
        let numbered = (10u32..).zip(&objects);
        let packed = Packed::until(full, numbered, Speller::plain(&names));

        let places: Vec<(u32, usize, u16)> = packed
            .places
            .iter()
            .map(|(num, place)| (*num, place.container, place.index))
            .collect();
        assert_eq!(
            places,
            [(10, 0, 0), (11, 0, 1), (12, 0, 2), (13, 1, 0), (14, 2, 0)],
            "three to a container, twenty bytes to a container, and what \
             passes a container's bytes alone in none"
        );
        let written: Vec<(Option<i64>, Option<i64>, &[u8])> = packed
            .containers
            .iter()
            .map(|container| match container {
                Written::Stream(StreamData { dict, data }) => (
                    dict.get_int(Name::N),
                    dict.get_int(Name::FIRST),
                    data.as_slice(),
                ),
                Written::Object(_) => (None, None, &[][..]),
            })
            .collect();
        assert_eq!(
            written,
            [
                (Some(3), Some(15), &b"10 0 11 4 12 9 (x) (xx) (xxx) "[..]),
                (Some(1), Some(5), b"13 0 (xxxx) "),
                (Some(1), Some(5), b"14 0 (xxxxxxxxxxxxxxxxx) "),
            ]
        );
    }

    #[test]
    fn nothing_packed_is_no_container() {
        let names = NameTable::new();
        let packed = Packed::of(core::iter::empty(), Speller::plain(&names));
        assert!(packed.places.is_empty() && packed.containers.is_empty());
    }
}

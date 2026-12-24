//! Objects written together in streams of objects (7.5.7).
//!
//! One container takes them all until it is full. The cross-reference stream
//! states an object's place in its container in two bytes ([`super::xref`]),
//! and what a reader decodes of one stream has a bound, as this engine's does
//! ([`limits::MAX_DECODED_STREAM`]), so a container holds no more than the one
//! numbers and well under what the other lets through.

use std::collections::BTreeMap;

use super::syntax::{ObjectSyntax, Speller};
use super::{ObjectSet, StreamData, Written};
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
    /// States the next object, `num`, whose value is in the body from `at` on.
    fn state(&mut self, num: u32, at: usize, speller: Speller<'_>) {
        let end = match speller.spelling.syntax {
            ObjectSyntax::Pretty => '\n',
            ObjectSyntax::Plain | ObjectSyntax::Compact => ' ',
        };
        let stated = format!("{num} {at}{end}");
        self.prologue.extend_from_slice(stated.as_bytes());
        self.members += 1;
    }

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
            let before = open.body.len();
            let mut at = speller.next(&mut open.body, num, object);
            if open.body.len() - at > full.bytes {
                open.body.truncate(before);
                continue;
            }
            if open.body.len() > full.bytes || open.members == full.members {
                let body = open.body.split_off(at);
                open.body.truncate(before);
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
            open.state(num, at, speller);
        }
        if open.members > 0 {
            packed.containers.push(open.stream(speller.names));
        }
        packed
    }

    /// The containers, each with the objects that it has among `objects`
    /// spelled as [`ObjectSyntax::Plain`] has them.
    pub(super) fn plainly(&self, objects: &ObjectSet, speller: Speller<'_>) -> Vec<Written> {
        let speller = speller.with_syntax(ObjectSyntax::Plain);
        let mut filled: Vec<Filling> = Vec::new();
        filled.resize_with(self.containers.len(), Filling::default);
        // In the order of their numbers, in which each container has its own.
        for (num, place) in &self.places {
            let open = filled.get_mut(place.container);
            if let (Some(open), Some(Written::Object(object))) = (open, objects.get(*num)) {
                let at = speller.next(&mut open.body, *num, object);
                open.state(*num, at, speller);
            }
        }
        let filled = filled.into_iter();
        filled.map(|one| one.stream(speller.names)).collect()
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

    /// The objects of a container are apart from each other in every syntax,
    /// and each is where its prologue says; and a container spelled plainly
    /// has the same ones, and what a write that asked for no more packs.
    #[test]
    fn a_container_is_spelled_as_it_is_asked_to_be() {
        let names = NameTable::new();
        let mut objects = ObjectSet::new();
        objects.insert(1, Object::Int(1));
        objects.insert(2, Object::Real(0.5));
        objects.insert(3, Object::Array(vec![Object::Real(0.5)]));
        objects.insert(4, Object::Int(4));
        let packed = |syntax| {
            let entries = objects.iter().filter_map(|(num, entry)| match entry {
                Written::Object(object) => Some((*num, object)),
                Written::Stream(_) => None,
            });
            Packed::of(entries, Speller::plain(&names).with_syntax(syntax))
        };
        let text = |container: &Written| match container {
            Written::Stream(StreamData { dict, data }) => {
                let first = dict.get_int(Name::FIRST).expect("its first");
                let (prologue, body) = data.split_at(first as usize);
                let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).expect("ASCII");
                (text(prologue), text(body))
            }
            Written::Object(_) => panic!("a container is a stream"),
        };
        for (syntax, prologue, body) in [
            (ObjectSyntax::Plain, "1 0 2 2 3 6 4 12 ", "1 0.5 [0.5] 4 "),
            (
                ObjectSyntax::Pretty,
                "1 0\n2 2\n3 6\n4 12\n",
                "1\n0.5\n[0.5]\n4\n",
            ),
            (ObjectSyntax::Compact, "1 0 2 2 3 4 4 8 ", "1 .5[.5]4"),
        ] {
            let packed = packed(syntax);
            let of_it: Vec<_> = packed.containers.iter().map(text).collect();
            assert_eq!(of_it, [(prologue.to_string(), body.to_string())]);
        }
        let plainly = packed(ObjectSyntax::Compact).plainly(&objects, Speller::plain(&names));
        let plain = packed(ObjectSyntax::Plain).containers;
        assert_eq!(text(&plainly[0]), text(&plain[0]));
    }

    #[test]
    fn nothing_packed_is_no_container() {
        let names = NameTable::new();
        let packed = Packed::of(core::iter::empty(), Speller::plain(&names));
        assert!(packed.places.is_empty() && packed.containers.is_empty());
    }
}

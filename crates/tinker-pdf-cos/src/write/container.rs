//! Objects written together in streams of objects (7.5.7).
//!
//! Those that go together are a [`Group`]: the ones that came in one stream, in a
//! write that keeps them so, and every other in a write that packs them. One
//! container takes a group until it is full. The cross-reference stream
//! states an object's place in its container in two bytes ([`super::xref`]),
//! and what a reader decodes of one stream has a bound, as this engine's does
//! ([`limits::MAX_DECODED_STREAM`]), so a container holds no more than the one
//! numbers and well under what the other lets through.

use std::collections::BTreeMap;

use super::syntax::{ObjectSyntax, Speller};
use super::{ObjectSet, StreamData, WriteOptions, Written};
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

/// Where an object lay in the file it was read from: the number of the object
/// stream that it came in, and its place among those in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CameIn {
    pub(crate) stream: u32,
    pub(crate) index: u32,
}

/// The objects that go into containers together, in the order they go in.
pub(super) struct Group<'a> {
    /// The number of the object stream they came in, where they are kept together
    /// for that ([`WriteOptions::keep_object_streams`]).
    stream: Option<u32>,
    objects: Vec<(u32, &'a Object)>,
}

impl<'a> Group<'a> {
    /// What of `objects` a write by `options` puts into containers, where `may` has
    /// it that an object can be in one: those that came in one object stream
    /// together, a stream after another by their numbers and each in the order it
    /// had them, and then the others.
    pub(super) fn of(
        objects: &'a ObjectSet,
        options: &WriteOptions,
        may: impl Fn(u32, &Written) -> bool,
    ) -> Vec<Group<'a>> {
        if !options.object_streams && !options.keep_object_streams {
            return Vec::new();
        }
        let mut kept = Vec::new();
        let mut others = Vec::new();
        for (num, entry) in objects.iter().filter(|(num, entry)| may(**num, entry)) {
            let Written::Object(object) = entry else {
                continue;
            };
            let place = objects.came_in.get(num);
            match place.filter(|_| options.keep_object_streams) {
                Some(place) => kept.push((*place, (*num, object))),
                None if options.object_streams => others.push((*num, object)),
                None => {}
            }
        }
        // Two that a file has at one place stay in the order of their numbers.
        crate::sort::by_key(&mut kept, |(place, _)| *place);
        let mut groups: Vec<Group<'a>> = Vec::new();
        for (place, object) in kept {
            let stream = Some(place.stream);
            match groups.last_mut().filter(|group| group.stream == stream) {
                Some(group) => group.objects.push(object),
                None => groups.push(Group {
                    stream,
                    objects: vec![object],
                }),
            }
        }
        if !others.is_empty() {
            groups.push(Group {
                stream: None,
                objects: others,
            });
        }
        groups
    }
}

/// Where a packed object is: its container, counted from zero, and its place
/// among those in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) container: usize,
    pub(super) index: u16,
}

/// A container that is full, or has all that there is for it.
pub(super) struct Container {
    /// The number of the object stream that its objects came in, for the first
    /// container they go into.
    pub(super) stream: Option<u32>,
    /// The numbers of its objects, in their order.
    members: Vec<u32>,
    pub(super) written: Written,
}

/// The objects of a write that go into containers, and the containers.
#[derive(Default)]
pub(super) struct Packed {
    pub(super) places: BTreeMap<u32, Place>,
    pub(super) containers: Vec<Container>,
}

/// A container being filled.
#[derive(Default)]
struct Filling {
    members: Vec<u32>,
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
            ObjectSyntax::Plain | ObjectSyntax::Compact | ObjectSyntax::Line => ' ',
        };
        let stated = format!("{num} {at}{end}");
        self.prologue.extend_from_slice(stated.as_bytes());
        self.members.push(num);
    }

    /// The container that this is, of objects that came in `stream`.
    fn closed(self, stream: Option<u32>, names: &NameTable) -> Container {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(names.intern(b"ObjStm")));
        dict.insert(Name::N, Object::Int(self.members.len() as i64));
        dict.insert(Name::FIRST, Object::Int(self.prologue.len() as i64));
        let mut data = self.prologue;
        data.extend_from_slice(&self.body);
        Container {
            stream,
            members: self.members,
            written: Written::Stream(StreamData { dict, data }),
        }
    }
}

impl Packed {
    /// The objects of each of `groups` packed in their order, each under its number
    /// and spelled by `speller`. One that would fill more than a container by itself
    /// is in none, and so is the caller's to write loose.
    pub(super) fn of(groups: Vec<Group<'_>>, speller: Speller<'_>) -> Packed {
        Packed::until(Full::WRITTEN, groups, speller)
    }

    fn until(full: Full, groups: Vec<Group<'_>>, speller: Speller<'_>) -> Packed {
        let mut packed = Packed::default();
        for group in groups {
            packed.pack(full, group, speller);
        }
        packed
    }

    /// Packs `group` in as many containers as it takes, of which the first is the
    /// stream that its objects came in.
    fn pack(&mut self, full: Full, group: Group<'_>, speller: Speller<'_>) {
        let Group {
            mut stream,
            objects,
        } = group;
        let mut open = Filling::default();
        for (num, object) in objects {
            let before = open.body.len();
            let mut at = speller.next(&mut open.body, num, object);
            if open.body.len() - at > full.bytes {
                open.body.truncate(before);
                continue;
            }
            if open.body.len() > full.bytes || open.members.len() == full.members {
                let body = open.body.split_off(at);
                open.body.truncate(before);
                let next = Filling {
                    body,
                    ..Filling::default()
                };
                let done = core::mem::replace(&mut open, next);
                let done = done.closed(stream.take(), speller.names);
                self.containers.push(done);
                at = 0;
            }
            let place = Place {
                container: self.containers.len(),
                index: open.members.len() as u16,
            };
            self.places.insert(num, place);
            open.state(num, at, speller);
        }
        if !open.members.is_empty() {
            self.containers.push(open.closed(stream, speller.names));
        }
    }

    /// The containers, each with the objects that it has among `objects`
    /// spelled as [`ObjectSyntax::Plain`] has them.
    pub(super) fn plainly(&self, objects: &ObjectSet, speller: Speller<'_>) -> Vec<Written> {
        let speller = speller.with_syntax(ObjectSyntax::Plain);
        let plainly = |container: &Container| {
            let mut filling = Filling::default();
            for num in &container.members {
                if let Some(Written::Object(object)) = objects.get(*num) {
                    let at = speller.next(&mut filling.body, *num, object);
                    filling.state(*num, at, speller);
                }
            }
            filling.closed(container.stream, speller.names).written
        };
        self.containers.iter().map(plainly).collect()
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
        let group = |stream, objects| Group { stream, objects };
        let numbered = group(None, (10..).zip(&objects).collect());
        let packed = Packed::until(full, vec![numbered], Speller::plain(&names));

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
            .map(|container| match &container.written {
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
        let options = WriteOptions {
            object_streams: true,
            ..WriteOptions::default()
        };
        let packed = |syntax| {
            let groups = Group::of(&objects, &options, |_, _| true);
            Packed::of(groups, Speller::plain(&names).with_syntax(syntax))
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
            let of_it = packed.containers.iter();
            let of_it: Vec<_> = of_it.map(|container| text(&container.written)).collect();
            assert_eq!(of_it, [(prologue.to_string(), body.to_string())]);
        }
        let plainly = packed(ObjectSyntax::Compact).plainly(&objects, Speller::plain(&names));
        let plain = packed(ObjectSyntax::Plain).containers;
        assert_eq!(text(&plainly[0]), text(&plain[0].written));
    }

    /// The objects that came in one stream go into containers together, a stream after
    /// another by its number, each with its objects in the order it had them; the others
    /// go after those, where they go into any.
    #[test]
    fn what_came_in_one_stream_goes_into_one() {
        let mut objects = ObjectSet::new();
        for num in 1..=7 {
            objects.insert(num, Object::Int(num.into()));
        }
        // Two at one place, as a damaged file may state, and one that can be in none.
        for (num, stream, index) in [(1, 30, 2), (2, 9, 0), (4, 30, 0), (5, 30, 0), (6, 9, 7)] {
            objects.state_came_in(num, CameIn { stream, index });
        }
        let groups = |keep_object_streams, object_streams| -> Vec<(Option<u32>, Vec<u32>)> {
            let options = WriteOptions {
                keep_object_streams,
                object_streams,
                ..WriteOptions::default()
            };
            let groups = Group::of(&objects, &options, |num, _| num != 6);
            let numbers = |group: &Group<'_>| group.objects.iter().map(|(num, _)| *num).collect();
            groups
                .iter()
                .map(|group| (group.stream, numbers(group)))
                .collect()
        };
        let kept = [(Some(9), vec![2]), (Some(30), vec![4, 5, 1])];
        assert_eq!(groups(true, false), kept);
        let others = [(None, vec![3, 7])];
        assert_eq!(groups(true, true), [&kept[..], &others].concat());
        assert_eq!(groups(false, true), [(None, vec![1, 2, 3, 4, 5, 7])]);
        assert_eq!(groups(false, false), []);
    }

    /// Of a stream that holds more than a container may, the first container is the
    /// stream it was, and what comes after it is in others.
    #[test]
    fn a_stream_of_too_much_goes_on_in_another() {
        let names = NameTable::new();
        let objects = [1, 2, 3, 4, 5].map(Object::Int);
        let group = Group {
            stream: Some(30),
            objects: (10..).zip(&objects).collect(),
        };
        let full = Full {
            members: 2,
            bytes: 20,
        };
        let packed = Packed::until(full, vec![group], Speller::plain(&names));
        let containers = packed.containers.iter();
        let containers: Vec<_> = containers.map(|c| (c.stream, &c.members[..])).collect();
        assert_eq!(
            containers,
            [(Some(30), &[10, 11][..]), (None, &[12, 13]), (None, &[14])]
        );
    }

    #[test]
    fn nothing_packed_is_no_container() {
        let names = NameTable::new();
        let objects = ObjectSet::new();
        for keep_object_streams in [false, true] {
            let options = WriteOptions {
                object_streams: true,
                keep_object_streams,
                ..WriteOptions::default()
            };
            let nothing = Group::of(&objects, &options, |_, _| true);
            let packed = Packed::of(nothing, Speller::plain(&names));
            assert!(packed.places.is_empty() && packed.containers.is_empty());
        }
    }
}

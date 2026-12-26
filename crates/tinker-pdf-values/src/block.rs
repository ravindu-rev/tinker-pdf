//! A value as one block of bytes, which the wrappers over the C ABI move.
//!
//! A block is one node, a tag byte and what follows it, every number
//! little-endian; the table is in `docs/design/bindings-write.md`, *Values*.
//! One a host hands in is read as untrusted bytes are (ruling 1): no length is
//! believed before it is held to what is there.

use std::fmt;

use crate::{Node, Object, MAX_VALUE_DEPTH};

/// The tags, by the byte each is.
mod tag {
    pub const NOTHING: u8 = 0;
    pub const FALSE: u8 = 1;
    pub const TRUE: u8 = 2;
    pub const INT: u8 = 3;
    pub const UINT: u8 = 4;
    pub const REAL: u8 = 5;
    pub const TEXT: u8 = 6;
    pub const BYTES: u8 = 7;
    pub const LIST: u8 = 8;
    pub const ARM: u8 = 9;
    pub const RECORD: u8 = 10;
    pub const OBJECT: u8 = 11;
}

/// `node` as a block. An object is written as its place among the value's
/// objects, by which its host takes it out ([`Node::objects`]).
#[must_use]
pub fn write(node: &Node) -> Vec<u8> {
    let mut out = Vec::new();
    let mut objects = 0u32;
    let mut waiting = vec![node];
    while let Some(node) = waiting.pop() {
        let mut said = |tag: u8, bytes: &[u8]| {
            out.push(tag);
            out.extend_from_slice(bytes);
        };
        match node {
            Node::Nothing => said(tag::NOTHING, &[]),
            Node::Bool(false) => said(tag::FALSE, &[]),
            Node::Bool(true) => said(tag::TRUE, &[]),
            Node::Int(one) => said(tag::INT, &one.to_le_bytes()),
            Node::Uint(one) => said(tag::UINT, &one.to_le_bytes()),
            Node::Real(one) => said(tag::REAL, &one.to_bits().to_le_bytes()),
            Node::Text(text) => {
                said(tag::TEXT, &(text.len() as u64).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            Node::Bytes(bytes) => {
                said(tag::BYTES, &(bytes.len() as u64).to_le_bytes());
                out.extend_from_slice(bytes);
            }
            Node::List(all) => {
                said(tag::LIST, &(all.len() as u64).to_le_bytes());
                waiting.extend(all.iter().rev());
            }
            Node::Arm { of, arm } => {
                said(tag::ARM, &of.to_le_bytes());
                out.extend_from_slice(&arm.to_le_bytes());
            }
            Node::Record { of, arm, fields } => {
                said(tag::RECORD, &of.to_le_bytes());
                out.extend_from_slice(&arm.to_le_bytes());
                // No type has as many fields as a `u16` counts.
                let count = u16::try_from(fields.len()).unwrap_or(u16::MAX);
                out.extend_from_slice(&count.to_le_bytes());
                waiting.extend(fields.iter().take(usize::from(count)).rev());
            }
            Node::Object(_) => {
                said(tag::OBJECT, &objects.to_le_bytes());
                objects = objects.saturating_add(1);
            }
        }
    }
    out
}

/// Why bytes are not a block, and at which of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misread {
    /// The byte the node that would not read begins at.
    pub at: usize,
    /// What is wrong with it.
    pub why: &'static str,
}

impl fmt::Display for Misread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the value's block at byte {}: {}", self.at, self.why)
    }
}

impl std::error::Error for Misread {}

/// The node a block is. `object` hands over the live object at a place among
/// those handed in beside the block, or `None` for a place with none.
///
/// # Errors
///
/// [`Misread`], for bytes that are no block.
pub fn read(bytes: &[u8], object: &mut dyn FnMut(u32) -> Option<Object>) -> Result<Node, Misread> {
    let mut from = Reader { bytes, at: 0 };
    let node = from.node(object, 0)?;
    if from.at == bytes.len() {
        Ok(node)
    } else {
        Err(from.wrong(from.at, "there is more after the value"))
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn wrong(&self, at: usize, why: &'static str) -> Misread {
        Misread { at, why }
    }

    fn take(&mut self, count: usize) -> Result<&[u8], Misread> {
        let from = self.at;
        let end = from.checked_add(count);
        let Some(found) = end.and_then(|end| self.bytes.get(from..end)) else {
            return Err(self.wrong(from, "it ends before the node does"));
        };
        self.at = from + count;
        Ok(found)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Misread> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u16(&mut self) -> Result<u16, Misread> {
        self.array().map(u16::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, Misread> {
        self.array().map(u64::from_le_bytes)
    }

    /// A length, and that many bytes.
    fn run(&mut self) -> Result<&[u8], Misread> {
        let from = self.at;
        let count = usize::try_from(self.u64()?);
        let count = count.map_err(|_| self.wrong(from, "a length past memory"))?;
        self.take(count)
    }

    fn node(
        &mut self,
        object: &mut dyn FnMut(u32) -> Option<Object>,
        depth: usize,
    ) -> Result<Node, Misread> {
        let from = self.at;
        if depth > MAX_VALUE_DEPTH {
            return Err(self.wrong(from, "nodes stand too deep in one another"));
        }
        let [tag] = self.array()?;
        Ok(match tag {
            tag::NOTHING => Node::Nothing,
            tag::FALSE => Node::Bool(false),
            tag::TRUE => Node::Bool(true),
            tag::INT => Node::Int(self.array().map(i64::from_le_bytes)?),
            tag::UINT => Node::Uint(self.u64()?),
            tag::REAL => Node::Real(f64::from_bits(self.u64()?)),
            tag::TEXT => {
                let text = std::str::from_utf8(self.run()?).map(str::to_owned);
                Node::Text(text.map_err(|_| self.wrong(from, "its text is not UTF-8"))?)
            }
            tag::BYTES => Node::Bytes(self.run()?.to_vec()),
            tag::LIST => {
                let count = self.u64()?;
                // A node is a byte at least, so no longer list is believed.
                let left = self.bytes.len() - self.at;
                let count = usize::try_from(count).ok().filter(|count| *count <= left);
                let Some(count) = count else {
                    return Err(self.wrong(from, "a list longer than the block"));
                };
                Node::List(self.nodes(count, object, depth)?)
            }
            tag::ARM => Node::Arm {
                of: self.u16()?,
                arm: self.u16()?,
            },
            tag::RECORD => {
                let (of, arm) = (self.u16()?, self.u16()?);
                let count = usize::from(self.u16()?);
                let fields = self.nodes(count, object, depth)?;
                Node::Record { of, arm, fields }
            }
            tag::OBJECT => {
                let place = self.array().map(u32::from_le_bytes)?;
                let Some(object) = object(place) else {
                    return Err(self.wrong(from, "no such object was handed in"));
                };
                Node::Object(object)
            }
            _ => return Err(self.wrong(from, "a tag no node has")),
        })
    }

    fn nodes(
        &mut self,
        count: usize,
        object: &mut dyn FnMut(u32) -> Option<Object>,
        depth: usize,
    ) -> Result<Vec<Node>, Misread> {
        let mut all = Vec::new();
        for _ in 0..count {
            all.push(self.node(object, depth + 1)?);
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: u32) -> Option<Object> {
        None
    }

    /// Every kind of node, nested, one of each edge a number has.
    fn every_node() -> Node {
        Node::Record {
            of: 7,
            arm: 2,
            fields: vec![
                Node::Nothing,
                Node::Bool(false),
                Node::Bool(true),
                Node::Int(i64::MIN),
                Node::Uint(u64::MAX),
                Node::Real(-0.0),
                Node::Text("naïve \u{0} \u{10FFFD}".to_owned()),
                Node::Bytes(vec![0, 255]),
                Node::List(vec![Node::List(Vec::new()), Node::Arm { of: 9, arm: 300 }]),
            ],
        }
    }

    #[test]
    fn every_node_reads_back_as_it_was_written() {
        let node = every_node();
        let block = write(&node);
        let read = read(&block, &mut none).expect("a block reads");
        assert_eq!(format!("{read:?}"), format!("{node:?}"));
        assert_eq!(write(&read), block);
    }

    #[test]
    fn a_block_cut_anywhere_is_refused_with_its_place() {
        let block = write(&every_node());
        for end in 0..block.len() {
            let wrong = read(&block[..end], &mut none).expect_err("a cut block");
            assert!(wrong.at <= end, "{end}: {wrong}");
        }
    }

    #[test]
    fn what_is_no_block_is_refused() {
        for (bytes, at, why) in [
            (&[12][..], 0, "a tag no node has"),
            (&[0, 0], 1, "there is more after the value"),
            (
                &[6, 1, 0, 0, 0, 0, 0, 0, 0, 0xFF],
                0,
                "its text is not UTF-8",
            ),
            (
                &[8, 2, 0, 0, 0, 0, 0, 0, 0, 0],
                0,
                "a list longer than the block",
            ),
            (
                &[8, 255, 255, 255, 255, 255, 255, 255, 255, 0],
                0,
                "a list longer than the block",
            ),
            (&[11, 0, 0, 0, 0], 0, "no such object was handed in"),
        ] {
            let wrong = read(bytes, &mut none).expect_err(why);
            assert_eq!(wrong, Misread { at, why });
        }
    }

    #[test]
    fn nodes_nested_past_the_cap_are_refused() {
        let nested = |depth: usize| {
            let mut block = Vec::new();
            for _ in 0..depth {
                block.push(tag::LIST);
                block.extend_from_slice(&1u64.to_le_bytes());
            }
            block.push(tag::NOTHING);
            block
        };
        assert!(read(&nested(MAX_VALUE_DEPTH), &mut none).is_ok());
        let wrong = read(&nested(MAX_VALUE_DEPTH + 1), &mut none).expect_err("too deep");
        assert_eq!(wrong.why, "nodes stand too deep in one another");
    }

    #[test]
    fn an_object_crosses_by_its_place() {
        let node = Node::List(vec![
            Node::Object(Object::new(3, "first")),
            Node::Record {
                of: 1,
                arm: 0,
                fields: vec![Node::Object(Object::new(4, 2u8))],
            },
        ]);
        let block = write(&node);
        let objects = node.objects();
        assert_eq!(objects.len(), 2);
        assert_eq!(objects[0].take::<u8>(), None);
        assert_eq!(objects[0].take::<&str>(), Some("first"));
        assert!(objects[0].is_taken());
        assert_eq!(objects[1].cloned::<u8>(), Some(2));
        assert!(!objects[1].is_taken());
        let mut handed = |place| (place < 2).then(|| Object::new(5, place));
        let read = read(&block, &mut handed).expect("it reads");
        assert_eq!(write(&read), block);
    }
}

//! A value as text, the same in every language, which the parity scripts
//! hash (`docs/design/bindings-write.md`, *Parity scripts*).

use std::fmt::Write;

use crate::Node;

/// `node` as text: every byte of it specified, so that two surfaces that read
/// one value write one text.
///
/// - nothing is `none`, a boolean `true` or `false`, an integer its decimal
///   digits, a double an `r` and the sixteen hexadecimal digits of its bits,
///   and one that is no number `nan`, whose bits no language keeps alike;
/// - text is in quotes, each byte outside `0x20` to `0x7E`, a quote and a
///   backslash as `\x` and two digits; bytes are `<length:hash>`, the hash
///   FNV-1a's 64 bits;
/// - a list is `[a, b]`, an arm of an enum its type's and its own number,
///   `7.2`, a record those and its fields, `7.2{a, b}`; an object `object 7`.
#[must_use]
pub fn show(node: &Node) -> String {
    let mut out = String::new();
    let mut waiting = vec![Part::Node(node)];
    while let Some(part) = waiting.pop() {
        match part {
            Part::Text(text) => out.push_str(text),
            Part::Node(node) => write_node(node, &mut out, &mut waiting),
        }
    }
    out
}

/// What is still to be written: a node, or what stands between two.
enum Part<'a> {
    Node(&'a Node),
    Text(&'static str),
}

fn write_node<'a>(node: &'a Node, out: &mut String, waiting: &mut Vec<Part<'a>>) {
    // Writing to a string does not fail.
    let _ = match node {
        Node::Nothing => write!(out, "none"),
        Node::Bool(one) => write!(out, "{one}"),
        Node::Int(one) => write!(out, "{one}"),
        Node::Uint(one) => write!(out, "{one}"),
        Node::Real(one) if one.is_nan() => write!(out, "nan"),
        Node::Real(one) => write!(out, "r{:016x}", one.to_bits()),
        Node::Text(text) => {
            quoted(text, out);
            Ok(())
        }
        Node::Bytes(bytes) => write!(out, "<{}:{:016x}>", bytes.len(), fnv1a(bytes)),
        Node::Arm { of, arm } => write!(out, "{of}.{arm}"),
        Node::Object(object) => write!(out, "object {}", object.of),
        Node::List(all) => {
            out.push('[');
            between(all, "]", waiting);
            Ok(())
        }
        Node::Record { of, arm, fields } => {
            let _ = write!(out, "{of}.{arm}{{");
            between(fields, "}", waiting);
            Ok(())
        }
    };
}

fn between<'a>(all: &'a [Node], end: &'static str, waiting: &mut Vec<Part<'a>>) {
    waiting.push(Part::Text(end));
    for (at, node) in all.iter().enumerate().rev() {
        waiting.push(Part::Node(node));
        if at > 0 {
            waiting.push(Part::Text(", "));
        }
    }
}

fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for byte in text.bytes() {
        if matches!(byte, 0x20..=0x7E) && !matches!(byte, b'"' | b'\\') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "\\x{byte:02x}");
        }
    }
    out.push('"');
}

/// FNV-1a over 64 bits, which every language writes in a line.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_the_text_the_design_gives_it() {
        let node = Node::Record {
            of: 7,
            arm: 2,
            fields: vec![
                Node::Nothing,
                Node::Bool(true),
                Node::Int(-3),
                Node::Real(1.0),
                Node::Real(-f64::NAN),
                Node::Text("a \"b\"\u{e9}".to_owned()),
                Node::Bytes(b"foobar".to_vec()),
                Node::List(vec![Node::Uint(1), Node::Arm { of: 9, arm: 4 }]),
                Node::List(Vec::new()),
            ],
        };
        assert_eq!(
            show(&node),
            "7.2{none, true, -3, r3ff0000000000000, nan, \"a \\x22b\\x22\\xc3\\xa9\", \
             <6:85944171f73967e8>, [1, 9.4], []}"
        );
    }
}

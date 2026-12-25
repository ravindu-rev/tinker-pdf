//! What the scripts are written with: every value is the nodes it crosses
//! as, made what the facade takes at each call.

#![allow(dead_code, clippy::expect_used)]

use std::path::PathBuf;

use tinker_pdf_values::{show, Cx};
pub use tinker_pdf_values::{Make, Node, Take};

/// A script by its name.
pub type Script = (&'static str, fn(&mut Shown));

/// What a script has written down, a line a value.
#[derive(Default)]
pub struct Shown {
    text: String,
}

impl Shown {
    pub fn show(&mut self, node: &Node) {
        self.text.push_str(&show::show(node));
        self.text.push('\n');
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The directory an environment variable names.
pub fn directory(variable: &str) -> PathBuf {
    let path = std::env::var_os(variable);
    PathBuf::from(path.unwrap_or_else(|| panic!("{variable} names no directory")))
}

/// A file of the checkout.
pub fn file(path: &str) -> Vec<u8> {
    let whole = directory("TINKER_PDF_ROOT").join(path);
    std::fs::read(&whole).unwrap_or_else(|error| panic!("{}: {error}", whole.display()))
}

/// What a call answers, taken apart.
pub fn answer(run: impl FnOnce(&Cx<'_>) -> Node) -> Node {
    run(&Cx::new())
}

/// A node as the type the facade takes. What it borrows from is kept to the
/// end, as a script's values are.
pub fn made<T: Make<'static>>(node: &Node, _: &Cx<'_>) -> T {
    let node: &'static Node = Box::leak(Box::new(copy(node)));
    let cx: &'static Cx<'static> = Box::leak(Box::new(Cx::new()));
    T::make(node, cx).expect("a script hands in what belongs there")
}

/// A struct, or an arm of an enum that carries something.
pub fn record(of: u16, arm: u16, fields: Vec<Node>) -> Node {
    Node::Record { of, arm, fields }
}

/// The facade's default of a type with the fields at these places set.
pub fn defaulted<T: Take + Default>(set: Vec<(usize, Node)>) -> Node {
    let mut node = answer(|cx| T::default().take(cx));
    let Node::Record { fields, .. } = &mut node else {
        panic!("a default is a record");
    };
    for (at, value) in set {
        fields[at] = value;
    }
    node
}

/// Another node of the same data. No live object is in one.
pub fn copy(node: &Node) -> Node {
    let all = |all: &[Node]| all.iter().map(copy).collect();
    match node {
        Node::Nothing => Node::Nothing,
        Node::Bool(one) => Node::Bool(*one),
        Node::Int(one) => Node::Int(*one),
        Node::Uint(one) => Node::Uint(*one),
        Node::Real(one) => Node::Real(*one),
        Node::Text(one) => Node::Text(one.clone()),
        Node::Bytes(one) => Node::Bytes(one.clone()),
        Node::List(own) => Node::List(all(own)),
        Node::Arm { of, arm } => Node::Arm { of: *of, arm: *arm },
        Node::Record { of, arm, fields } => record(*of, *arm, all(fields)),
        Node::Object(_) => panic!("a live object is no data"),
    }
}

/// The field at a place of a record, or a part of a list.
pub fn field(node: &Node, at: usize) -> &Node {
    &entries(node)[at]
}

pub fn entries(node: &Node) -> &[Node] {
    match node {
        Node::List(all) | Node::Record { fields: all, .. } => all,
        other => panic!("{} has no parts", other.what()),
    }
}

/// What an optional holds, where it holds something.
pub fn there(node: &Node) -> Option<&Node> {
    (!matches!(node, Node::Nothing)).then_some(node)
}

pub fn held(node: &Node) -> &Node {
    there(node).expect("a script asks for what is there")
}

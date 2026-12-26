//! What the scripts are written with: every value is the nodes it crosses
//! as, made what the facade takes at each call.

#![allow(dead_code, clippy::expect_used)]

use std::any::Any;
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::Arc;

use tinker_pdf::{
    Document, DocumentBuilder, DocumentEditor, NameTable, PageBuilder, Tag, TrustAnchors,
    WriteOptions,
};
use tinker_pdf_values::{show, Names, Object};
pub use tinker_pdf_values::{Cx, Make, Node, Share, Take};

/// A script by its name.
pub type Script = (&'static str, fn(&mut Shown));

/// What a script has written down, a line a value.
#[derive(Default)]
pub struct Shown {
    text: String,
}

impl Shown {
    pub fn show(&mut self, node: &Node) {
        self.told();
        self.text.push_str(&show::show(node));
        self.text.push('\n');
    }

    /// A call that is made for what it does.
    pub fn ran(&mut self, _: Node) {
        self.told();
    }

    /// What functions of the script's were called with by the call that is just
    /// over, before what it answers.
    fn told(&mut self) {
        TOLD.with(|told| self.text.push_str(&told.take()));
    }

    /// A call that is refused: its sentence and its error.
    pub fn fails(&mut self, run: impl FnOnce(&Cx) -> Result<Node, Refused>) {
        let Err(Refused { sentence, error }) = run(&Cx::new()) else {
            panic!("a call the script says fails does not");
        };
        self.show(&Node::List(vec![Node::Text(sentence), error]));
    }

    /// A call that may be refused: what it answers, or that.
    pub fn tries(&mut self, run: impl FnOnce(&Cx) -> Result<Node, Refused>) {
        match run(&Cx::new()) {
            Ok(node) => self.show(&node),
            Err(Refused { sentence, error }) => {
                self.show(&Node::List(vec![Node::Text(sentence), error]));
            }
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

thread_local! {
    /// What functions of the script's were called with, a line a value.
    static TOLD: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A function of a script's, which writes down what it is called with and
/// answers with one value.
pub struct Told(Node);

pub fn told(answer: Node) -> Told {
    Told(answer)
}

impl Told {
    pub fn ask<T: for<'a> Make<'a>>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T {
        let cx = Cx::new();
        for node in args(&cx) {
            TOLD.with(|told| {
                let mut told = told.borrow_mut();
                told.push_str(&show::show(&node));
                told.push('\n');
            });
        }
        T::make(&copy(&self.0), &cx).expect("a script answers with what belongs there")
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

/// The facade's error where a call is refused: its sentence, and itself.
pub struct Refused {
    sentence: String,
    error: Node,
}

pub fn refused(error: impl Take + std::fmt::Display, cx: &Cx) -> Refused {
    Refused {
        sentence: error.to_string(),
        error: error.take(cx),
    }
}

/// What a call answers, taken apart.
pub fn answer(run: impl FnOnce(&Cx) -> Result<Node, Refused>) -> Node {
    run(&Cx::new()).unwrap_or_else(|refused| panic!("a call is refused: {}", refused.sentence))
}

/// The live object a node is.
fn object(node: &Node) -> &Object {
    match node {
        Node::Object(object) => object,
        other => panic!("{} is no live object", other.what()),
    }
}

/// A clone of the live object a node is.
pub fn cloned<T: Any + Clone>(node: &Node) -> T {
    object(node).cloned().expect("the object is still there")
}

/// The live object a node is, used up.
pub fn taken<T: Any>(node: &Node) -> T {
    object(node).take().expect("the object is still there")
}

/// The live object a node is, held for one call.
pub fn hold<T: Any + Send>(node: &Node) -> Hold<'_, T> {
    Hold {
        own: Some(taken(node)),
        from: object(node),
    }
}

pub struct Hold<'a, T: Any + Send> {
    own: Option<T>,
    from: &'a Object,
}

impl<T: Any + Send + Names> Names for Hold<'_, T> {
    fn table(&self) -> Arc<NameTable> {
        (**self).table()
    }
}

impl<T: Any + Send> Deref for Hold<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.own.as_ref().expect("held to the end of the call")
    }
}

impl<T: Any + Send> DerefMut for Hold<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.own.as_mut().expect("held to the end of the call")
    }
}

impl<T: Any + Send> Drop for Hold<'_, T> {
    fn drop(&mut self) {
        if let Some(own) = self.own.take() {
            self.from.put_back(own);
        }
    }
}

// What a script asks of every harness.

fn bytes_of(node: &Node) -> &[u8] {
    match node {
        Node::Bytes(bytes) => bytes,
        other => panic!("{} is no bytes", other.what()),
    }
}

pub fn open(bytes: &Node) -> Document {
    Document::open(bytes_of(bytes)).expect("a document opens")
}

pub fn unlock(doc: &Node, password: &Node) -> bool {
    let Node::Text(password) = password else {
        panic!("a password is text");
    };
    let doc = hold::<Document>(doc);
    doc.authenticate(password).is_ok()
}

pub fn edit(doc: &Node) -> DocumentEditor {
    cloned::<Document>(doc).editor()
}

pub fn saved(editor: &Node) -> Vec<u8> {
    let editor = hold::<DocumentEditor>(editor);
    editor.save(&WriteOptions::default())
}

pub fn build() -> DocumentBuilder {
    DocumentBuilder::new()
}

pub fn build20() -> DocumentBuilder {
    DocumentBuilder::with_version(2, 0)
}

pub fn begin(builder: &Node, width: &Node, height: &Node) -> PageBuilder {
    let (Node::Real(width), Node::Real(height)) = (width, height) else {
        panic!("a page has two numbers");
    };
    hold::<DocumentBuilder>(builder).begin_page(*width, *height)
}

pub fn push(builder: &Node, page: &Node) {
    hold::<DocumentBuilder>(builder).push_page(taken::<PageBuilder>(page));
}

pub fn finish(builder: &Node) -> Vec<u8> {
    taken::<DocumentBuilder>(builder).finish()
}

pub fn tag(kind: &Node) -> Tag {
    let Node::Bytes(kind) = kind else {
        panic!("a structure type is bytes");
    };
    Tag::new(kind)
}

pub fn opened(page: &Node, tag: &Node) {
    let tag = hold::<Tag>(tag);
    assert!(hold::<PageBuilder>(page).open_tag(&tag), "it is opened");
}

pub fn closed(page: &Node) {
    assert!(hold::<PageBuilder>(page).close_tag(), "one is open");
}

pub fn trusting(certificate: &Node) -> TrustAnchors {
    let Node::Bytes(certificate) = certificate else {
        panic!("a certificate is bytes");
    };
    let mut anchors = TrustAnchors::new();
    let added = anchors.add(certificate.clone());
    added.expect("it is a certificate");
    anchors
}

/// A node as the type the facade takes. What it borrows from is kept to the
/// end, as a script's values are.
pub fn made<T: Make<'static>>(node: &Node, cx: &Cx) -> T {
    moved(copy(node), cx)
}

/// The same of a node that nothing else has, and so of a live object without a
/// clone.
pub fn moved<T: Make<'static>>(node: Node, cx: &Cx) -> T {
    let node: &'static Node = Box::leak(Box::new(node));
    let cx: &'static Cx = Box::leak(Box::new(cx.again()));
    T::make(node, cx).expect("a script hands in what belongs there")
}

/// A struct, or an arm of an enum that carries something.
pub fn record(of: u16, arm: u16, fields: Vec<Node>) -> Node {
    Node::Record { of, arm, fields }
}

/// The facade's default of a type with the fields at these places set.
pub fn defaulted<T: Take + Default>(set: Vec<(usize, Node)>) -> Node {
    changed(answer(|cx| Ok(T::default().take(cx))), set)
}

/// A struct with the fields at these places set.
pub fn changed(mut node: Node, set: Vec<(usize, Node)>) -> Node {
    let Node::Record { fields, .. } = &mut node else {
        panic!("a struct is a record");
    };
    for (at, value) in set {
        fields[at] = value;
    }
    node
}

/// Another node of the same data.
pub fn copy(node: &Node) -> Node {
    node.copy().expect("an object of a value has a clone")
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

/// The same of what nothing else has.
pub fn held_out(node: Node) -> Node {
    held(&node);
    node
}

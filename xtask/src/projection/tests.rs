//! The generator held to a small facade of every shape the design names, whose
//! projections are written out here.

use super::*;

/// The facade: a struct of numbers and one of everything else, a tuple struct,
/// an enum of each kind, a number behind calls, calls that read a value,
/// change it and use it up, and constants.
const FACADE: &str = r#"//! A facade.
pub mod colour;

/// A box, by its corners.
///
/// More of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Area {
    /// The left edge.
    pub x0: f64,
    pub x1: f64,
}

impl Area {
    /// How wide it is, as [`Area::x1`] has it.
    pub fn width(&self) -> f64 { self.x1 - self.x0 }
    /// What it shares with `other`.
    pub fn both(&self, other: Area) -> Option<Area> { None }
    /// Moves it, and says whether it did.
    pub fn move_by(&mut self, dx: f64) -> bool { true }
    pub fn halves(self) -> (Area, Area) { (self, self) }
}

/// What a door is.
#[derive(Clone, Copy, Debug)]
pub enum Door {
    /// It stands open.
    Open,
    Shut,
}

impl Door {
    pub fn describe(self) -> &'static str { "" }
}

/// What is drawn.
#[derive(Clone, Debug)]
pub enum Mark {
    /// Nothing much.
    Dot,
    Line { from: (f64, f64), to: Area },
    Group(Vec<Mark>),
    Named(String, Option<Door>),
}

/// How it is drawn.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Options {
    pub title: String,
    pub pages: Option<Vec<u32>>,
    pub seed: [u8; 4],
    pub counts: std::collections::BTreeMap<String, u64>,
    pub flags: Option<Flags>,
}

/// A number behind calls.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flags(u32);

impl Flags {
    pub fn raw(self) -> u32 { self.0 }
    pub fn from_raw(raw: u32) -> Flags { Flags(raw) }
}

/// Draws the marks.
pub fn draw(marks: &[Mark], options: &Options, seed: Option<&[u8]>) -> Vec<u8> { Vec::new() }

pub fn count(text: &str, of: char, limit: Option<usize>) -> usize { 0 }

pub fn rename(options: &mut Options, title: impl Into<String>) {}

/// The most there may be.
pub const LIMIT: usize = 3;
pub const TITLE: &str = "a title";
"#;

/// A facade of live objects: one with a clone, one without, one a surface has
/// by hand and one that is lent, a value that holds one and one that holds a
/// name, an error, an enum of the header's and a public field.
const LIVE: &str = r#"//! A facade.
/// A name.
pub struct Name(u32);

/// A file, open.
#[derive(Clone)]
pub struct Document(u32);

impl Document {
    /// Whether it can be read.
    pub fn readable(&self) -> Result<(), ReadError> { Ok(()) }
    pub fn leaf(&self, at: u32) -> Option<Leaf> { None }
    pub fn leaves(&self) -> Vec<Leaf> { Vec::new() }
    pub fn labelled(&self, label: &Label) -> Vec<Label> { Vec::new() }
    pub fn first(&self) -> &Leaf { &self.1 }
    /// Another surface's by hand.
    pub fn outline(&self) -> u32 { 0 }
    pub fn side(&self) -> Side { Side::Left }
    pub fn fetched(&self) -> Result<u32, Miss> { Ok(0) }
}

/// What has not come yet, of which the C ABI has a status by hand.
#[derive(Clone, Debug)]
pub struct Miss {
    pub at: u64,
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { Ok(()) }
}

/// One leaf of it.
#[derive(Clone)]
pub struct Leaf {
    /// Where it stands.
    pub at: u32,
    of: u32,
}

impl Leaf {
    /// The same on the other side.
    pub fn turned(self) -> Leaf { self }
}

/// What puts leaves together.
#[derive(Default)]
pub struct Binder(u32);

impl Binder {
    pub fn add(&mut self, leaf: &Leaf, after: Option<&Leaf>) -> usize { 0 }
    /// All of it, bound.
    pub fn finish(self) -> Bound { todo!() }
}

/// What is bound, and what was left of it.
pub struct Bound {
    pub book: Document,
    pub left: Vec<Leaf>,
}

/// What a leaf is known by.
#[derive(Clone)]
pub struct Label {
    pub name: Name,
    pub rule: &'static str,
    pub kind: Kind,
}

/// What kind of label it is.
#[derive(Clone)]
pub enum Kind {
    Plain,
    Kind(Box<Kind>),
}

impl Kind {
    /// What it is called, which a Java enum has by itself.
    pub fn name(&self) -> &str { "" }
}

/// What holds documents, which every surface has by hand and no area has.
#[derive(Clone)]
pub struct Shelf(u32);

/// Where a thing stands.
#[derive(Clone)]
pub struct Spot {
    pub shelf: Shelf,
    pub at: u32,
}

pub fn shelf() -> Shelf { Shelf(0) }
pub fn spot(shelf: &Shelf) -> Spot { todo!() }

/// A side, as the header has it.
#[derive(Clone, Copy)]
pub enum Side {
    Right,
    Left,
}

/// Why a file cannot be read.
#[derive(Clone, Debug)]
pub enum ReadError {
    /// It is locked.
    Locked,
    Torn { at: u64 },
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { Ok(()) }
}
"#;

const LIVE_SPEC: &str = "carried Document all\n\
     carried Shelf all\n\
     interns Document\n\
     area live\n\
     step SU-1\n\
     cross Document::* Leaf::* Binder::* Bound Label Kind::* Side ReadError Miss Spot spot shelf\n\
     script live\n";

const LIVE_SCRIPT: &str = r#"
let doc = open(@a.pdf)
let stand = shelf()
show doc.outline()
show doc.side()
do doc.readable()
fails doc.readable()
try doc.readable()
try doc.fetched()
tour doc but leaves
show doc.leaf(9)
let binder = Binder::default()
each leaf in doc.leaves() {
    show leaf.at()
    show binder.add(leaf, none)
}
show doc.first().turned()
let bound = binder.finish()
show bound.book.outline()
show bound.left
show spot(stand).at
show doc.labelled(Label { name: b"Ours", rule: "r", kind: Kind::Plain })
every Kind
show every(Label)
"#;

/// What the surfaces of that facade have by hand.
const BY_HAND: &[(&str, &str)] = &[
    (
        "crates/tinker-pdf-ffi/src/lib.rs",
        "pub struct TpdfDocument {}\npub enum TpdfSide {}\npub struct TpdfLabel {}\n\
         pub unsafe extern \"C\" fn tpdf_document_outline(doc: *const TpdfDocument) {}\n\
         pub enum TpdfStatus {\n    Ok = 0,\n    /// A range is wanted.\n    Miss = 14,\n\
         // <projected statuses>\n// </projected statuses>\n}\n",
    ),
    (
        "crates/tinker-pdf-ffi/include/tinker_pdf.h",
        "enum TpdfSide {\n  TPDF_SIDE_LEFT = 0,\n  TPDF_SIDE_RIGHT = 1,\n};\n",
    ),
    (
        "bindings/dotnet/TinkerPdf.cs",
        "public enum Side\n{\n    Left,\n}\npublic sealed partial class Document\n{\n    \
         public uint Outline(int depth) => 0;\n}\n\
         // <projected statuses>\n// </projected statuses>\n",
    ),
    (
        "bindings/go/tinkerpdf.go",
        "type Side int\nfunc (d *Document) Outline() {}\n",
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/TinkerPdf.java",
        "public final class TinkerPdf {\n    public enum Side { LEFT, RIGHT }\n    \
         // <projected statuses>\n    // </projected statuses>\n}\n",
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Document.java",
        "public final class Document {\n    public int outline() {\n    }\n}\n",
    ),
    (
        "bindings/ruby/lib/tinker_pdf.rb",
        "module TinkerPdf\n  class Document\n    def outline\n    end\n  end\n  \
         # <projected statuses>\n  # </projected statuses>\nend\n",
    ),
    (
        "bindings/python/src/lib.rs",
        "#[pyclass(name = \"Document\")]\nstruct PyDocument {}\n#[pymethods]\nimpl PyDocument {\n\
         fn outline(&self) {}\n}\n",
    ),
    (
        "bindings/js/src/lib.rs",
        "#[wasm_bindgen]\npub struct PdfDocument {}\n#[wasm_bindgen]\nimpl PdfDocument {\n\
         pub fn outline(&self) {}\n}\n",
    ),
];

/// What each surface has of that facade: a live object's handle or class, the
/// doors its calls take it by, the errors, and what it steps around.
const LIVE_WRITTEN: &[(&str, &[&str])] = &[
    (
        "crates/tinker-pdf-values/src/projected/live.rs",
        &[
            "Node::Object(Object::cloneable(",
            // One without a clone is taken out of the value.
            "object_out(node, ",
            "rule: lasting(fields, 1, \"rule\")?",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/src/projected/live.rs",
        &[
            "pub struct TpdfLeaf { held: Held<tinker_pdf::Leaf> }",
            "tinker_pdf_values::holds!(TpdfLeaf, tinker_pdf::Leaf);",
            "crossing::shared!(TpdfBinder);",
            "pub unsafe extern \"C\" fn tpdf_binder_free(binder: *mut TpdfBinder) {",
            // Read, changed, used up, and used up by a clone.
            "let document = crossing::held(document, \"document\")?;",
            "let binder = crossing::changed(binder, \"binder\")?;",
            "let after = crossing::held_or_none(after, \"after\")?;",
            "let binder = crossing::spent(binder, \"binder\", \"tpdf_binder_finish\")?;",
            "let leaf = crossing::held(leaf, \"leaf\")?.clone();",
            "crossing::hand_object(out, tinker_pdf::Document::leaf(document, at));",
            // What is lent is cloned, and a public field is a call.
            "crossing::hand_object(out, Some(tinker_pdf::Document::first(document).clone()));",
            "*out = crossing::plain(leaf.at.clone());",
            "tinker_pdf::Document::readable(document).map_err(|error| crossing::refused(error, cx))?;",
            // The names a value is written with are the document's.
            "let document = crossing::held(document, \"document\")?;\ncx.names_of(&document);\nlet label",
            // One by hand is stepped around.
            "pub unsafe extern \"C\" fn tpdf_document_outline_value(",
            "pub type TpdfLabelValue = TpdfValue;",
            "pub unsafe extern \"C\" fn tpdf_leaf_take(value: *const TpdfValue, place: u32, out: *mut *mut TpdfLeaf) -> TpdfStatus {",
            "pub unsafe extern \"C\" fn tpdf_binder_default(out: *mut *mut TpdfBinder) -> TpdfStatus {",
        ],
    ),
    (
        // What puts one by hand into a value, and takes it out.
        "crates/tinker-pdf-ffi/src/projected/carried.rs",
        &[
            "pub unsafe extern \"C\" fn tpdf_shelf_take(value: *const TpdfValue, place: u32, out: *mut *mut TpdfShelf) -> TpdfStatus {",
            "pub unsafe extern \"C\" fn tpdf_shelf_value(shelf: *const TpdfShelf, out: *mut *mut TpdfValue) -> TpdfStatus {",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/src/projected/mod.rs",
        &["mod carried;\n"],
    ),
    (
        "bindings/dotnet/Projected/Live.cs",
        &[
            "public sealed partial class Leaf : IDisposable\n",
            "public sealed partial class Document\n{\n",
            "    public uint GetOutline()\n",
            "    public Side Side()\n",
            "global::TinkerPdf.Leaf.Own(answer)",
            // An arm that has its own type's name, and one that hides another's.
            "    public sealed record KindArm(",
        ],
    ),
    (
        "bindings/dotnet/Projected/Errors.cs",
        &["=> Codec.ReadReadError(r),"],
    ),
    (
        "bindings/go/projected_live.go",
        &[
            "type Leaf struct {\n\tptr *C.TpdfLeaf\n}\n",
            "\truntime.SetFinalizer(v, (*Leaf).Close)\n",
            "func (v *Document) OutlineValue() (answer uint32, err error) {",
            "func (v *Binder) Add(leaf *Leaf, after *Leaf) (answer uint64, err error) {",
            "\tdefer runtime.KeepAlive(leaf)\n",
        ],
    ),
    (
        "bindings/go/projected_statuses.go",
        // One whose name a status written by hand has is told from it.
        &[
            "StatusReadErrorLocked",
            "StatusReadErrorTorn",
            "StatusMissError",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/DocumentCalls.java",
        &[
            "abstract class DocumentCalls extends Held {",
            "    public long outlineValue() {",
            "    public TinkerPdf.Side side() {",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Leaf.java",
        &["public final class Leaf extends Live {", "NativeLive.tpdf_leaf_free"],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Kind.java",
        &[
            "    record KindArm(Kind value) implements Kind {",
            "    default String nameValue() {",
        ],
    ),
    (
        "bindings/ruby/lib/tinker_pdf/projected/live.rb",
        &[
            "    def outline_value\n",
            "  Leaf = Values.object(6, free: :tpdf_leaf_free, take: :tpdf_leaf_take, value: :tpdf_leaf_value)\n",
            "  Values.carried(3, Document, ",
            "call.lend(self, 1, 'binder'), call.lend(leaf, 6, 'leaf')",
        ],
    ),
    (
        "bindings/python/src/projected/live.rs",
        &[
            "method(module, \"Document\", \"outline_value\",",
            "crossing::spent(&mut *this, \"binder\", \"Binder.finish\")?;",
            "cx.names_of(&this);",
        ],
    ),
    (
        "bindings/js/src/projected/live.rs",
        &["js_name = outlineValue", "crossing::changed(", "cx.names_of(&own);"],
    ),
    (
        "crates/tinker-pdf-ffi/parity/projected.c",
        &[
            "later(",
            "refused(tpdf_document_readable(the_doc));",
            "= went(tpdf_document_readable(the_doc));",
            "show_object(",
        ],
    ),
    (
        "bindings/dotnet/tests/Smoke/Projected.cs",
        &[
            "Shown.GivenOpen(Shown.File(\"a.pdf\"))",
            "shown.Fails(() => { @doc.Readable(); }, ",
            "shown.Tries(() => { @doc.Readable(); return \"none\"; }, ",
        ],
    ),
    (
        "bindings/go/cmd/parity/projected.go",
        &[
            "givenOpen(file(\"a.pdf\"))",
            "out.fails(func() error { return doc_.Readable() }, ",
            "out.tries(func() (string, error) { return \"none\", doc_.Readable() }, ",
        ],
    ),
    (
        "bindings/java/test/Projected.java",
        &[
            "shown.fails(() -> doc_.readable(), ",
            "shown.tries(() -> { doc_.readable(); return \"none\"; }, ",
        ],
    ),
    (
        "bindings/ruby/test/projected.rb",
        &["{ the_doc.readable }", "shown.tries('n', '#8;') { the_doc.readable }"],
    ),
    (
        "bindings/python/tests/projected.py",
        &[
            "shown.fails(lambda: the_doc.readable(), ",
            "shown.tries(lambda: the_doc.readable(), \"n\", \"#8;\")",
        ],
    ),
    (
        "bindings/js/tests/projected.mjs",
        &[
            "shown.fails(() => doc_.readable(), ",
            "shown.tries(() => doc_.readable(), \"n\", \"#8;\");",
        ],
    ),
];

/// That facade with what the surfaces have of it by hand.
fn live_tree() -> Tree {
    let mut tree = tree(LIVE, LIVE_SPEC, "");
    let by_hand = BY_HAND.iter();
    tree.extend(by_hand.map(|(path, text)| ((*path).to_string(), (*text).to_string())));
    let script = LIVE_SCRIPT.to_string();
    tree.insert("bindings/parity/live.parity".to_string(), script);
    tree
}

#[test]
fn a_note_for_who_reads_the_source_takes_no_comment_away() {
    let facade = "/// What is wrong.\n///\n/// More.\n// A note.\n// And its end.\n\
                  #[derive(Clone)]\npub enum Wrong {\n    /// It is late.\n    // A note.\n    \
                  Late,\n    // No comment at all.\n    Early,\n}\n";
    let path = "crates/tinker-pdf/src/lib.rs".to_string();
    let surface = read::read(&Tree::from([(path, facade.to_string())]));
    let wrong = &surface.types["Wrong"];
    assert_eq!(wrong.doc, ["What is wrong.", "", "More."]);
    let read::Kind::Enum(arms) = &wrong.kind else {
        panic!("{:?}", wrong.kind);
    };
    let docs: Vec<&[String]> = arms.iter().map(|arm| &arm.doc[..]).collect();
    assert_eq!(docs, [&["It is late.".to_string()][..], &[]]);
}

#[test]
fn live_objects_and_errors_cross_and_what_is_by_hand_stays() {
    let files = written(&live_tree()).expect("the facade is projected");
    for (path, wanted) in LIVE_WRITTEN {
        let text = files.get(*path).unwrap_or_else(|| panic!("no {path}"));
        for wanted in *wanted {
            assert!(text.contains(wanted), "{path} has no {wanted:?}:\n{text}");
        }
    }
    // An enum of the header's keeps the numbers it has there.
    let numbers = numbers(&files);
    assert!(numbers.contains("\n  arm Left\n  arm Right\n"), "{numbers}");
}

/// A facade of what the spec has a word for: an object several parts of it
/// have, one of any type with a trait, a value behind calls that is no number,
/// generic types and calls, structs no host can write out, an argument whose
/// names are another object's, functions a call calls, an enum whose arms hold
/// what its own calls and other arms are called, an iterator, a type's own
/// constant, a module named as what every language has, what reads out of the
/// bytes it has with an enum that holds one, bytes changed in place, an enum
/// each arm of which may grow, an alias, which is no item, types whose fields
/// C would call alike and one with a field every object of Ruby's has, a list
/// some of which is nothing, and a text that may be none.
const WORDS: &str = r#"//! A facade.
use std::sync::Arc;

/// A name.
#[derive(Clone, Copy)]
pub struct Name(u32);

/// Names, each with a number.
#[derive(Clone, Default)]
pub struct Entries(Vec<(Name, u32)>);

impl Entries {
    pub fn pairs(&self) -> impl Iterator<Item = (Name, u32)> + '_ { self.0.iter().copied() }
    pub fn of(pairs: impl IntoIterator<Item = (Name, u32)>) -> Entries { todo!() }
}

/// A folder, which more than one part of the facade has.
pub struct Folder(u32);

impl Folder {
    pub fn open(source: Arc<dyn Source>) -> Folder { Folder(0) }
    pub fn older(&self) -> Arc<Folder> { todo!() }
    pub fn entries(&self) -> Entries { todo!() }
    pub fn is_as(&self, ours: &Entries, other: &Folder, theirs: &Entries) -> bool { true }
    /// Each part to `work` on the threads there are, and what it answers to
    /// `each`.
    pub fn walk<T: Send>(&self, work: impl Fn(u32, Option<Slice>) -> T + Sync, mut each: impl FnMut(u32, T)) {}
    pub fn each_title(&self, run: impl FnMut(&str)) -> usize { 0 }
    pub fn since(&self, base: Option<&Folder>) -> u32 { 0 }
    pub fn pieces(&self) -> Pieces { Pieces(0) }
}

/// What a folder is made of, one after another.
pub struct Pieces(u32);

impl Iterator for Pieces {
    type Item = Piece;
    /// The one after, or none.
    fn next(&mut self) -> Option<Self::Item> { None }
}

/// What has to do with numbers.
pub mod math {
    pub fn half(one: f64) -> f64 { one / 2.0 }
    pub fn import(text: &str) -> f64 { 0.0 }
    pub type Pair = (f64, f64);
}

/// What it is made of.
#[derive(Clone)]
pub enum Piece {
    Folder { parts: u8 },
    Part { folder: String },
    Codec,
}

impl Piece {
    /// Every part of it.
    pub fn parts(&self) -> u64 { 0 }
    /// What it is itself, where that is a folder.
    pub fn whole(&self) -> Option<Folder> { None }
}

/// What has bytes.
pub trait Source: Send + Sync {
    fn len(&self) -> u64;
}

/// Bytes in hand.
#[derive(Clone)]
pub struct Slice(Vec<u8>);

impl Slice {
    pub fn new(bytes: Vec<u8>) -> Slice { Slice(bytes) }
}

/// What counts what is asked of another.
pub struct Counting<S>(S);

impl<S: Source> Counting<S> {
    pub fn new(inner: S) -> Counting<S> { Counting(inner) }
    pub fn reads(&self) -> usize { 0 }
}

/// One thing, on or off.
#[derive(Clone)]
pub struct Switch<T> {
    pub of: T,
    pub on: bool,
}

/// Every switch there is.
pub fn switches() -> (Vec<Switch<u32>>, Vec<Switch<Stamp>>) { todo!() }

pub fn longest<S: Source>(source: S) -> u64 { 0 }

/// What another crate cannot write out, made of its own fields.
#[derive(Clone)]
#[non_exhaustive]
pub struct Stamp {
    pub at: u32,
    pub title: Option<String>,
}

impl Stamp {
    /// The one before any.
    pub const FIRST: Self = todo!();
    pub fn new(at: u32) -> Stamp { todo!() }
}

/// The same, made of what is called something else.
#[derive(Clone)]
#[non_exhaustive]
pub struct Note {
    pub number: u32,
    pub words: String,
}

impl Note {
    pub fn at(index: u32, text: &str) -> Option<Note> { todo!() }
}

pub fn keep(stamp: &Stamp, note: Note) {}

/// How much of a roll is read.
#[derive(Clone, Copy, Default)]
pub struct Most {
    pub frames: u32,
}

impl Most {
    pub const DEFAULT: Self = Self { frames: 4 };
}

/// What reads frames out of the bytes it has.
pub struct Roll<'a>(std::borrow::Cow<'a, [u8]>);

impl<'a> Roll<'a> {
    pub fn open(bytes: impl Into<std::borrow::Cow<'a, [u8]>>, most: &Most) -> Roll<'a> { todo!() }
    pub fn frame(&mut self, index: u32) -> Vec<u8> { todo!() }
    pub fn count(&self) -> u32 { 0 }
}

/// What some bytes turned out to be.
pub enum Found<'a> {
    Roll(Roll<'a>),
    Nothing,
}

pub fn found(roll: Roll<'_>) -> Found<'_> { Found::Roll(roll) }
pub fn flip(bytes: &mut [u8]) {}
pub fn begins(with: impl AsRef<[u8]>) -> bool { false }

/// What a roll says.
#[derive(Clone)]
#[non_exhaustive]
pub enum Said {
    Nothing,
    #[non_exhaustive]
    Lines { count: u32, last: Option<String> },
}

/// What a roll may say.
#[derive(Clone, Copy)]
pub enum Sort {
    Nothing,
    Ruled,
}

impl Said {
    pub fn of(sort: &Sort) -> Said { Said::Nothing }
    pub fn is_long(&self) -> bool { false }
}

/// What was called something else.
#[derive(Clone)]
pub struct Renamed {
    pub old: String,
    pub new: String,
    pub kind_of: u32,
}

/// What kind of thing that is.
#[derive(Clone)]
pub struct RenamedKind {
    pub of: u32,
    pub class: u32,
}

pub fn renamed(kind: RenamedKind) -> Renamed { todo!() }
/// How many of them are nothing.
pub fn gaps(of: &[Option<f64>]) -> usize { 0 }
/// The longer of two texts.
pub fn longer(one: &str, other: Option<&str>) -> Option<String> { None }
"#;

const WORDS_SPEC: &str = "interns Folder\n\
     shared Folder\n\
     trait Source Slice Counting\n\
     shared Counting\n\
     generic Counting S=Source\n\
     generic Switch T=u32\n\
     generic Switch T=Stamp StampSwitch\n\
     generic longest S=Source\n\
     generic Folder::walk T=u64\n\
     table Folder::is_as theirs=other\n\
     made Note at number words\n\
     arms Said of Sort Lines=Ruled\n\
     area words\n\
     step SU-1\n\
     cross Entries Entries::of Folder::* Source Slice::* Counting::* Switch switches longest Stamp Stamp::FIRST Note keep Piece::* Pieces::* math::* \
     Most::* Roll::* Found found flip begins Said::* Sort Renamed RenamedKind renamed gaps longer\n\
     wraps Entries pairs of\n\
     script words\n";

const WORDS_SCRIPT: &str = r#"
let slice = Slice::new(b"some")
let counting = Counting::new(slice.as_source())
let folder = Folder::open(counting.as_source())
show counting.reads()
show longest(slice.as_source())
let older = folder.older()
show folder.is_as(older.entries(), older, Entries::of([(b"Ours", 1)]))
show switches()[1]
every Switch
every StampSwitch
do keep(Stamp { at: 1, title: "a" }, Note { number: 2, words: "b" })
do folder.walk(shown(7), shown)
show Piece::Part { folder: "a" }.parts()
rest but Folder::since
show folder.since(older)
show Stamp::FIRST
let pieces = folder.pieces()
show pieces.next()
show math::half(3)
show math::import("3\n")
let roll = Roll::open(b"frames", Most::DEFAULT)
show roll.frame(roll.count())
show found(roll)
show flip(b"on")
show begins(b"on")
show Said::Lines { count: 3, last: "a" }.is_long()
let kind = RenamedKind { of: 3, class: 1 }
show kind.of
show kind.class
show renamed(kind).new
show gaps([1, none])
show longer("a", none)
"#;

/// What is written for each of the spec's words.
const WORDS_WRITTEN: &[(&str, &[&str])] = &[
    (
        "crates/tinker-pdf-values/src/projected/words.rs",
        &[
            // A value behind calls is what they read and take.
            "let value = tinker_pdf::Entries::pairs(&self).collect::<Vec<_>>();",
            "let value: Vec<(tinker_pdf::Name, u32)> = field(fields, 0, \"value\", cx, None)?;\n\
             Ok(tinker_pdf::Entries::of(value))",
            // An instance is a type as any other.
            "impl Take for tinker_pdf::Switch<u32> {",
            "impl<'a> Make<'a> for tinker_pdf::Switch<tinker_pdf::Stamp> {",
            // A struct no host can write out is made by its call, of the
            // fields it has names for, and what is left is set after.
            "let mut own = tinker_pdf::Stamp::new(a0);",
            "set(fields, 1, \"title\", cx, &mut own.title)?;",
            "tinker_pdf::Note::at(a0, a1)",
            // What no crate but its own can write out is set in one it made.
            "tinker_pdf::Said::Lines { count: a0, last: a1, .. } => (1, vec![Take::take(a0, cx), Take::take(a1, cx)]),",
            "let mut own = tinker_pdf::Said::of(&tinker_pdf::Sort::Ruled);\n\
             if let tinker_pdf::Said::Lines { count: a0, last: a1, .. } = &mut own {\n\
             *a0 = field(fields, 0, \"count\", cx, None)?;\n*a1 = field(fields, 1, \"last\", cx, None)?;\n}\nown\n",
            // A handle has all it reads out of, and so has what holds one.
            "impl Take for tinker_pdf::Found<'static> {",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/src/projected/words.rs",
        &[
            "pub struct TpdfFolder { held: Held<std::sync::Arc<tinker_pdf::Folder>> }",
            "pub struct TpdfSource { held: Held<std::sync::Arc<dyn tinker_pdf::Source>> }",
            "pub struct TpdfCounting { held: Held<std::sync::Arc<tinker_pdf::Counting<std::sync::Arc<dyn tinker_pdf::Source>>>> }",
            // One of the facade's own answers is made a share, and one that is
            // a share stays that one.
            "std::sync::Arc::new(tinker_pdf::Folder::open(source))",
            "crossing::hand_object(out, Some(tinker_pdf::Folder::older(folder)));",
            // An object of a trait, by a share or by a clone.
            "std::sync::Arc::clone(counting) as std::sync::Arc<dyn tinker_pdf::Source>",
            "std::sync::Arc::new(Clone::clone(slice)) as std::sync::Arc<dyn tinker_pdf::Source>",
            "tinker_pdf::longest::<std::sync::Arc<dyn tinker_pdf::Source>>(source)",
            // The names of one argument are another object's.
            "cx.names_of(&folder);",
            "let cx_theirs = Cx::new();\ncx_theirs.names_of(&other);",
            "let theirs: tinker_pdf::Entries = crossing::made(crossing::given(theirs, \"theirs\")?, \"theirs\", &cx_theirs)?;",
            // A function of the host's is asked where the facade calls it, and
            // what went wrong in it is said once the call is over.
            "work_ctx: *mut c_void,",
            "let work = crossing::host(work, work_ctx, \"work\")?;",
            "tinker_pdf::Folder::walk::<u64>(folder, |p0, p1| work.ask(|all| vec![Take::take(p0, all), Take::take(p1, all)]), ",
            "work.done()?;\neach.done()?;\nOk(())",
            // A constant is written by its path, and an iterator is asked.
            "crossing::hand(out, tinker_pdf::Stamp::FIRST, cx);",
            "<tinker_pdf::Pieces as Iterator>::next(pieces)",
            // Bytes are handed over to be a reader's own, and those a call
            // changes are handed back.
            "let bytes: std::borrow::Cow<'_, [u8]> = crossing::there(crossing::bytes(bytes, bytes_len), \"bytes\")?.to_vec().into();",
            "tinker_pdf::flip(&mut bytes);\ncrossing::hand_bytes(out, Some(bytes.to_vec()));",
        ],
    ),
    (
        // What reads a field gives way to what makes a value, and to what
        // reads another's of a lower number.
        "crates/tinker-pdf-ffi/include/tinker_pdf_values.h",
        &[
            "static inline TpdfRenamed *tpdf_renamed_new(const char *old, const char *new_, uint32_t kind_of) {",
            "static inline const char *tpdf_renamed_new_value(const TpdfRenamed *of, size_t *len) {",
            "static inline uint32_t tpdf_renamed_kind_of(const TpdfRenamed *of) {",
            "static inline uint32_t tpdf_renamed_kind_of_value(const TpdfRenamedKind *of) {",
        ],
    ),
    (
        "bindings/dotnet/Projected/Words.cs",
        &[
            // An arm has the name of what the binding writes it with, and
            // another that of the type a call hands over.
            "    void IValue.Write(BlockWriter w) => global::TinkerPdf.Codec.Write(w, this);\n",
            "    public global::TinkerPdf.Folder? Whole()\n",
            "return answer == IntPtr.Zero ? null : global::TinkerPdf.Folder.Own(answer);",
            "public sealed partial record Entries(IReadOnlyList<(byte[], uint)> Value) : IValue\n",
            "public sealed partial record StampSwitch(",
            "    public Source AsSource()\n",
            "    public void Walk(Func<uint, Slice?, ulong> work, Action<uint, ulong> each)\n",
            // An arm has the other arms' records within reach, and its fields
            // are members beside the enum's calls.
            "    public sealed record Part(string FolderValue) : Piece;\n",
            "    public ulong GetParts()\n",
            "    public static Stamp First()\n",
            "public sealed partial class Pieces : IDisposable, IEnumerable<Piece>\n",
            "    public IEnumerator<Piece> GetEnumerator()\n    {\n        while (Next() is { } one)\n",
            // C# and Java have a `Math` in every file.
            "public static partial class MathModule\n",
            "        return Native.TakeText(answer, answerLength);\n",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Pieces.java",
        &[
            "public final class Pieces extends Live implements Iterable<Piece> {",
            "        return new Steps<>(this::next);\n",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/MathModule.java",
        &["    public static double half(double one) {"],
    ),
    (
        "bindings/go/projected_words.go",
        &[
            "func (v *Folder) Walk(work func(uint32, *Slice) uint64, each func(uint32, uint64)) (err error) {",
            "\t\tanswer := work(readUint[uint32](r), readNilable(r, readSlice))\n",
            "func (v *Folder) EachTitle(run func(string)) (answer uint64, err error) {",
            "\treturn takeText(out, outLen), nil\n",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Folder.java",
        &["    public void walk(java.util.function.BiFunction<Long, Slice, Long> work, java.util.function.BiConsumer<Long, Long> each) {"],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Piece.java",
        &["    record Folder(int parts) implements Piece {", "    default long partsValue() {"],
    ),
    (
        "bindings/ruby/lib/tinker_pdf/projected/words.rb",
        &[
            // What Ruby asks of every object is no field's.
            "'RenamedKind', of: 'u32', class_value: 'u32')",
            // A null byte may stand inside a text, whose length says so.
            "call.answer('?t') { |out, out_length| Native.tpdf_longer(",
            // The last function is the block as well.
            "    def walk(work, each = nil, &block)\n      each ||= block\n",
            "call.host(work, '(u32?#",
            "    def parts_value\n",
            "    include Enumerable\n",
            "      until (one = self.next).nil?\n        yield one\n",
            "  module MathModule\n    # The facade's math::half.\n    def self.half(one)\n",
        ],
    ),
    (
        "bindings/js/src/projected/words.rs",
        &[
            "unchecked_param_type = \"(arg0: number, arg1: PdfSlice | undefined) => bigint\")",
            // One of a type more than one part has is a share of it.
            "let base: Option<std::sync::Arc<tinker_pdf::Folder>> = crossing::share(&base, \"base\")?;",
            "tinker_pdf::Folder::since(own, base.as_deref())",
        ],
    ),
    (
        "bindings/python/src/projected/words.rs",
        &[
            // What is asked of an object is asked without the interpreter's
            // lock, and what is asked of a value alone is not.
            "py.detach(|| tinker_pdf::Folder::entries(this))",
            "py.detach(tinker_pdf::switches)",
            "let answer = py.detach(|| tinker_pdf::Folder::each_title(this, |p0| run.ask(|all| vec![Take::take(p0, all)])));\nrun.done()?;",
            "let base = base.map(|own| own.try_borrow()).transpose()?;",
            "tinker_pdf::Folder::since(this, base.map(|own| &**own))",
            "fn __next__(own: &Bound<'_, Self>) -> PyResult<Option<Py<PyAny>>> {\nlet one = pieces_next(own.py(), own)?;",
            "add(module, \"math\", \"half\"",
            // Python has no attribute called by a word it keeps for itself.
            "add(module, \"math\", \"import_\"",
        ],
    ),
    (
        "crates/tinker-pdf-values/examples/projected/scripts.rs",
        &[
            // A script's function writes down what it is called with, and
            // `rest` calls what nothing above it does with one.
            "let a0 = told(Node::Uint(7));",
            "let a0 = told(Node::Nothing);",
            "tinker_pdf::Folder::each_title(&on, |p0| a0.ask(|all| vec![Take::take(p0, all)]))",
            // What its argument asks an object, it asks before the call has it.
            "|cx| { let a0_of = answer(|cx| { let on = hold::<tinker_pdf::Roll<'static>>(the_roll); Ok(Take::take(tinker_pdf::Roll::count(&on), cx)) }); let mut on = hold::<tinker_pdf::Roll<'static>>(the_roll);",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/parity/projected.c",
        &[
            "show_all(args);",
            "tpdf_renamed_kind_of_value(",
            "\"3\\012\"",
        ],
    ),
    (
        // Java reads `\u000a` before it reads the line it stands in, and has
        // no null in a `List.of`.
        "bindings/java/test/Projected.java",
        &[
            "MathModule.import_(\"3\\012\")",
            "Facade.gaps(java.util.Arrays.<Double>asList(1.0, (Double) null))",
        ],
    ),
    (
        "bindings/dotnet/tests/Smoke/Projected.cs",
        &["MathModule.Import(\"3\\u000a\")"],
    ),
];

/// That facade, its spec and its script.
fn words_tree(spec: &str) -> Tree {
    let mut tree = tree(WORDS, &format!("{WORDS_SPEC}{spec}"), "");
    let script = WORDS_SCRIPT.to_string();
    tree.insert("bindings/parity/words.parity".to_string(), script);
    tree
}

#[test]
fn every_word_of_the_spec_is_written_for() {
    let files = written(&words_tree("")).expect("the facade is projected");
    for (path, wanted) in WORDS_WRITTEN {
        let text = files.get(*path).unwrap_or_else(|| panic!("no {path}"));
        for wanted in *wanted {
            assert!(text.contains(wanted), "{path} has no {wanted:?}:\n{text}");
        }
    }
}

/// A type's `DEFAULT` is what every surface makes with nothing said: the C
/// ABI has one call for the two, and the others none beside it.
#[test]
fn a_types_default_is_no_call_beside_its_default() {
    let files = written(&words_tree("")).expect("the facade is projected");
    let c = &files["crates/tinker-pdf-ffi/src/projected/words.rs"];
    assert_eq!(c.matches("fn tpdf_most_default(").count(), 1, "{c}");
    let ruby = &files["bindings/ruby/lib/tinker_pdf/projected/words.rb"];
    let made = "Native.tpdf_most_default(out)";
    assert_eq!(ruby.matches(made).count(), 1, "{ruby}");
    let script = &files["crates/tinker-pdf-values/examples/projected/scripts.rs"];
    assert!(
        script.contains("defaulted::<tinker_pdf::Most>(vec![])"),
        "{script}"
    );
}

#[test]
fn a_word_of_the_spec_that_names_nothing_is_refused() {
    for (line, why) in [
        (
            "generic Nowhere S=Source\n",
            "the facade has no `Nowhere` to be generic",
        ),
        (
            "generic Switch S=u32 Other\n",
            "`generic Switch`: it is generic over T",
        ),
        (
            "made Stamp new nowhere\n",
            "`Stamp`: it has no field `nowhere`",
        ),
        (
            "table Folder::open source=nowhere\n",
            "`Folder::open`: it has no argument `nowhere`",
        ),
        ("wraps Slice bytes new\n", "`Slice`: it has no `bytes`"),
        (
            "name Stamp Action\n",
            "`Stamp`: every file of C# has a `Action` of its own",
        ),
        (
            "name Stamp Integer\n",
            "`Stamp`: every file of Java has a `Integer` of its own",
        ),
    ] {
        let found = written(&words_tree(line)).expect_err(line);
        assert!(
            found.iter().any(|one| one.contains(why)),
            "{line}: {found:?}"
        );
    }
}

const COLOUR: &str = "pub const BLACK: [u8; 3] = [0, 0, 0];\n\
     /// Whether each door shows it.\n\
     pub fn shown(doors: &[crate::Door]) -> Vec<Result<bool, crate::Door>> { Vec::new() }\n";

const SPEC: &str = "area first\n\
     step SU-1\n\
     cross Area::* Door::* Mark Options Flags draw count rename LIMIT TITLE colour::*\n\
     leave Flags::raw SU-2\n\
     leave Flags::from_raw SU-2\n\
     number Flags raw from_raw\n\
     script all\n";

const SCRIPT: &str = r#"
let area = Area { x0: 1, x1: 2.5 }
show area.width()
let moved = area.move_by(-1)
show moved[1]
with both = area.both(moved[1]) {
    show both.halves()
}
show Door::Shut.describe()
let line = Mark::Line { from: (0, 1), to: area }
let marks = [line, Mark::Dot, Mark::Group([Mark::Named("a \"b\"", Door::Open)])]
let options = rename(Options { title: "t", flags: none, .. }, "é")
show options.seed
do draw(marks, options, none)
show draw(marks, Options::default(), b"\x01")
show count("abc", 'b', 1)
each one in colour::shown([Door::Open, Door::Shut]) {
    show one
}
show LIMIT
show TITLE
show colour::BLACK
# Asked for once, though it is of two parts.
show area.halves()
"#;

/// A tree of the facade, its spec and its ledger.
fn tree(facade: &str, spec: &str, ledger: &str) -> Tree {
    let files = [
        ("crates/tinker-pdf/src/lib.rs", facade),
        ("crates/tinker-pdf/src/colour.rs", COLOUR),
        (spec::SPEC, spec),
        (ledger::LEDGER, ledger),
        ("bindings/parity/all.parity", SCRIPT),
    ];
    let files = files.iter();
    files
        .map(|(path, text)| ((*path).to_string(), (*text).to_string()))
        .collect()
}

/// What each surface's files say of the facade: of every shape, what declares
/// it, what crosses with it, and the script's own line for it.
const WRITTEN: &[(&str, &[&str])] = &[
    (
        "crates/tinker-pdf-values/src/projected/first.rs",
        &[
            "Node::Record { of: 1, arm: 0, fields: vec![Take::take(self.x0, cx), Take::take(self.x1, cx)] }",
            // A struct with a default starts there, and keeps what is left out.
            "let mut own = <tinker_pdf::Options>::default();\nset(fields, 0, \"title\", cx, &mut own.title)?;",
            "tinker_pdf::Door::Shut => 1,",
            "tinker_pdf::Mark::Line { from: a0, to: a1 } => (1, vec![Take::take(a0, cx), Take::take(a1, cx)]),",
            "tinker_pdf::Mark::Named(a0, a1) => (3, vec![Take::take(a0, cx), Take::take(a1, cx)]),",
            "tinker_pdf::Mark::Group(field(fields, 0, \"value\", cx, None)?)",
            "other => return Err(no_arm(other, \"a Mark\")),",
            "let value = tinker_pdf::Flags::raw(self);",
            "let value: u32 = field(fields, 0, \"value\", cx, None)?;\nOk(tinker_pdf::Flags::from_raw(value))",
        ],
    ),
    (
        "crates/tinker-pdf-values/src/projected/table.rs",
        &[
            "Type::new(1, \"Area\", Shape::Struct(&[f(\"x0\", \"r\"), f(\"x1\", \"r\")])),",
            "Type::new(2, \"Door\", Shape::Plain(&[a(0, \"Open\"), a(1, \"Shut\")])),",
            "(a(3, \"Named\"), &[f(\"value_0\", \"t\"), f(\"value_1\", \"?#2;\")])",
            "f(\"pages\", \"?[u32\"), f(\"seed\", \"y\"), f(\"counts\", \"[(tu64)\"), f(\"flags\", \"?#3;\")",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/src/projected/first.rs",
        &[
            "pub type TpdfArea = TpdfValue;",
            "/// `Area`.\n///\n/// A box, by its corners.\npub",
            "pub unsafe extern \"C\" fn tpdf_options_default(out: *mut *mut TpdfOptions) -> TpdfStatus {",
            "/// How wide it is, as `Area::x1` has it.",
            "pub unsafe extern \"C\" fn tpdf_area_width(area: *const TpdfArea, out: *mut f64) -> TpdfStatus {",
            "crossing::hand(out, tinker_pdf::Area::both(&area, other), cx);",
            // What a call changes it hands back, beside what it answers.
            "let answer = tinker_pdf::Area::move_by(&mut area, dx);\ncrossing::hand(out, (answer, area), cx);",
            "tinker_pdf::rename(&mut options, title);\ncrossing::hand(out, options, cx);",
            "crossing::hand(out, tinker_pdf::Area::halves(area), cx);",
            "let door = crossing::arm(2, door);",
            "crossing::hand_text(out, out_len, Some(tinker_pdf::Door::describe(door).to_string()));",
            // An argument may be named as a helper is.
            "let text: &str = crossing::there(crossing::text(text, \"text\")?, \"text\")?.into();",
            "pub unsafe extern \"C\" fn tpdf_count(text: *const c_char, of: u32, has_limit: c_int, limit: u64, out: *mut u64) -> TpdfStatus {",
            "crossing::hand_bytes(out, Some(tinker_pdf::draw(&marks, &options, seed.as_deref()).to_vec()));",
            "pub unsafe extern \"C\" fn tpdf_limit() -> u64 {\ntinker_pdf::LIMIT as u64\n}",
            "crossing::lent(tinker_pdf::colour::BLACK.as_ref(), len).cast()",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/include/tinker_pdf_values.h",
        &[
            "  TPDF_TYPE_MARK = 4,\n",
            "static inline double tpdf_area_x0(const TpdfArea *of) { return (double)tpdf_value_real(tpdf_value_at(of, 0)); }",
            "  /* It stands open. */\n  TPDF_DOOR_OPEN = 0,\n",
            "static inline TpdfMarkKind tpdf_mark_kind(const TpdfMark *of)",
            "static inline const TpdfArea *tpdf_mark_line_to(const TpdfMark *of) { return (tpdf_value_arm(of) == TPDF_MARK_LINE ? tpdf_value_at(of, 1) : NULL); }",
            "static inline TpdfMark *tpdf_mark_new_named(const char *value_0, int has_value_1, int value_1) {",
            "static inline void tpdf_options_set_flags(TpdfOptions *of, TpdfFlags *flags)",
        ],
    ),
    (
        "bindings/dotnet/Projected/First.cs",
        &[
            "/// <param name=\"X0\">The left edge.</param>\n",
            "public sealed partial record Area(double X0, double X1) : IValue\n",
            "    public static Options Default\n",
            "    /// <summary>What it shares with <c>other</c>.</summary>\n    public Area? Both(Area other)\n",
            "    public (bool, Area) MoveBy(double dx)\n",
            "public enum Door\n{\n    /// <summary>It stands open.</summary>\n    Open = 0,\n",
            "    public static string Describe(this Door self)\n",
            "public abstract partial record Mark : IValue\n",
            "    public sealed record Named(string Value0, Door? Value1) : Mark;\n",
            "public sealed partial record Flags(uint Value) : IValue\n",
            "    public static ulong Limit => Native.tpdf_limit();\n",
            "public static partial class Colour\n",
            "            2 => r.Done<Mark>(fields - 1, new Mark.Group(r.List(Codec.ReadMark))),\n",
        ],
    ),
    (
        "bindings/go/projected_first.go",
        &[
            "// Area: A box, by its corners.\ntype Area struct {\n\t// X0: The left edge.\n\tX0 float64\n",
            "func DefaultOptions() (answer Options, err error) {",
            "func (v Area) MoveBy(dx float64) (answer Tuple2[bool, Area], err error) {",
            "func (v Area) Both(other Area) (answer *Area, err error) {",
            "\tDoorShut Door = 1\n",
            "type Mark interface {\n\tValue\n\tisMark()\n}\n",
            "type MarkNamed struct {",
            "func Draw(marks []Mark, options Options, seed []byte) (answer []byte, err error) {",
            "func ColourBlack() []byte {",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Options.java",
        &[
            " * @param title title\n",
            "java.util.List<Tuple2<String, Long>> counts, Flags flags) implements Value {",
            // A lambda inside a lambda has a name of its own.
            "r.option(x0 -> r.list(x1 -> r.unsigned()))",
            "    public static Options defaults() {",
            "    public Options withTitle(String title) {",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Mark.java",
        &[
            "public sealed interface Mark extends Value {",
            "    record Line(Tuple2<Double, Double> from, Area to) implements Mark {",
            "            default -> throw BlockReader.unknown(\"Mark\", arm);",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Door.java",
        &[
            "public enum Door {\n    /** It stands open. */\n    OPEN,\n",
            "    public String describe() {",
        ],
    ),
    (
        "bindings/ruby/lib/tinker_pdf/projected/first.rb",
        &[
            "  # x0:: The left edge.\n",
            "  Area = Values.struct(1, 'Area', x0: 'r', x1: 'r')\n",
            "  Door = Values.constants(\n    OPEN: 0,\n    SHUT: 1\n  )\n",
            "    Line: [1, { from: '(rr)', to: '#1;' }],\n",
            "    extern 'int tpdf_area_move_by(void *area, double dx, void **out)'\n",
            "  def self.draw(marks, options, seed = nil)\n",
            "        call.answer('(b#1;)') { |out| Native.tpdf_area_move_by(",
            "    def self.describe(arm)\n",
        ],
    ),
    (
        "bindings/python/src/projected/first.rs",
        &[
            "#[pyo3(name = \"draw\", signature = (marks, options, seed=None))]",
            "crossing::give(py, (answer, this), \"(b#1;)\", &cx)",
            "method(module, \"Area\", \"move_by\", wrap_pyfunction!(area_move_by, module)?.into_any())?;",
            "add(module, \"colour\", \"shown\", wrap_pyfunction!(colour_shown, module)?.into_any())?;",
        ],
    ),
    (
        "bindings/js/src/projected/first.rs",
        &[
            "export interface Options {\n  title: string;\n  pages?: number[];\n",
            "  | { kind: \"named\"; value0: string; value1?: Door };\n",
            "#[wasm_bindgen(js_name = areaMoveBy, unchecked_return_type = \"[boolean, Area]\")]",
            "unchecked_return_type = \"({ ok: boolean, error?: undefined } | { ok?: undefined, error: Door })[]\"",
        ],
    ),
    (
        "crates/tinker-pdf-values/examples/projected/scripts.rs",
        &["out.show(field(the_moved, 1));", "Take::take(tinker_pdf::Area::halves(on), cx)"],
    ),
    (
        "crates/tinker-pdf-ffi/parity/projected.c",
        &["  check(tpdf_area_width(the_area, &m3));\n"],
    ),
    (
        "bindings/dotnet/tests/Smoke/Projected.cs",
        &[
            "        if (@area.Both(@moved.Item2) is { } @both)\n",
            "            var once = @area.Halves();\n",
        ],
    ),
    (
        "bindings/go/cmd/parity/projected.go",
        &[
            "\tif v := got(area_.Both(moved_.V1)); v != nil {\n",
            "\t\tv := got(Draw(marks_, got(DefaultOptions()), []byte(\"\\x01\")))\n",
        ],
    ),
    (
        "bindings/java/test/Projected.java",
        &[
            "        Options options_ = Facade.rename(Options.defaults().withTitle(\"t\").withFlags(null), ",
            "            var once = area_.halves();\n",
        ],
    ),
    (
        "bindings/ruby/test/projected.rb",
        &["    unless (the_both = the_area.both(the_moved[1])).nil?\n"],
    ),
    (
        "bindings/python/tests/projected.py",
        &["    the_line = tinker_pdf.Mark(\"line\", **{\"from\": (0.0, 1.0)}, to=the_area)\n"],
    ),
    (
        "bindings/js/tests/projected.mjs",
        &["  shown.line(pdf.showValue(pdf.draw(marks_, {}, new Uint8Array([1])), \"y\"));\n"],
    ),
];

#[test]
fn every_surface_has_every_shape() {
    let files = written(&tree(FACADE, SPEC, "")).expect("the facade is projected");
    for (path, wanted) in WRITTEN {
        let text = files.get(*path).unwrap_or_else(|| panic!("no {path}"));
        for wanted in *wanted {
            assert!(text.contains(wanted), "{path} has no {wanted:?}:\n{text}");
        }
    }
}

/// What the generator says is wrong with `facade`, whose spec has `spec` after
/// its own.
fn refused(facade: &str, spec: &str) -> Vec<String> {
    let (spec, facade) = (format!("{SPEC}{spec}"), format!("{FACADE}{facade}"));
    written(&tree(&facade, &spec, "")).expect_err("something no rule carries")
}

#[test]
fn an_item_no_rule_carries_is_refused_by_name() {
    for (item, cross, why) in [
        (
            "pub fn each(run: Box<dyn Fn(u32)>) {}",
            "each",
            "`each`: its argument `run`: ",
        ),
        (
            "pub fn of<T>(one: T) {}",
            "of",
            "`of`: it is generic over `T`",
        ),
        (
            "pub fn other() -> Unsaid { Unsaid }\npub struct Unsaid;",
            "other",
            "`other`: its answer: no area has `Unsaid` cross",
        ),
        ("pub trait Reads {}", "Reads", "`Reads`: it is a trait"),
        ("", "nowhere", "first: the facade has no `nowhere`"),
        (
            "pub fn uncalled() {}",
            "uncalled",
            "no script of first calls `uncalled`",
        ),
        (
            "#[non_exhaustive]\npub struct Sealed { pub at: u32 }\n\
             impl Sealed { pub fn next(&self) -> u32 { 0 } }",
            "Sealed Sealed::next",
            "`Sealed::next`: a host cannot make the `Sealed` it is on",
        ),
        (
            "pub struct Holder<T> { pub held: T }",
            "Holder",
            "`Holder`: it is generic over T",
        ),
    ] {
        let found = refused(item, &format!("cross {cross}\n"));
        assert!(
            found.iter().any(|line| line.starts_with(why)),
            "{item}: {found:?}"
        );
    }
}

#[test]
fn an_item_in_two_areas_is_refused() {
    let found = refused("", "area second\ncross Door\n");
    assert!(
        found.contains(&"`Door` is in two areas, first and second".to_string()),
        "{found:?}"
    );
}

/// The lines of `text` that have a number of the ledger in them.
fn numbers(files: &BTreeMap<String, String>) -> &str {
    &files[ledger::LEDGER]
}

#[test]
fn a_facade_that_grows_moves_no_number() {
    let first = written(&tree(FACADE, SPEC, "")).expect("the facade is projected");
    // An arm in the middle, a field at the front, and a type named before all.
    let grown = FACADE
        .replace("    Open,\n", "    Open,\n    Ajar,\n")
        .replace(
            "    pub x0: f64,\n",
            "    pub left: f64,\n    pub x0: f64,\n",
        );
    let grown = format!("{grown}pub enum Aa {{ One }}\n");
    let script = SCRIPT.replace("{ x0: 1,", "{ left: 0, x0: 1,");
    let mut tree = tree(&grown, &format!("{SPEC}cross Aa\n"), numbers(&first));
    let script = format!("{script}show Aa::One\nshow Door::Ajar\n");
    tree.insert("bindings/parity/all.parity".to_string(), script);
    let second = written(&tree).expect("the grown facade is projected");
    let (before, after) = (numbers(&first), numbers(&second));
    assert!(
        after.contains("type 1 Area\n  field x0\n  field x1\n  field left\n"),
        "{after}"
    );
    assert!(
        after.contains("type 2 Door\n  arm Open\n  arm Shut\n  arm Ajar\n"),
        "{after}"
    );
    assert!(after.contains("type 6 Aa\n"), "{after}");
    for line in before.lines() {
        assert!(after.lines().any(|own| own == line), "{line} is gone");
    }
    // And what was written of a number that stood is as it was.
    let header = "crates/tinker-pdf-ffi/include/tinker_pdf_values.h";
    for line in first[header]
        .lines()
        .filter(|line| line.contains("_SHUT = "))
    {
        assert!(second[header].contains(line), "{line} moved");
    }
    assert!(second[header].contains("TPDF_DOOR_AJAR = 2,"));
}

#[test]
fn a_generated_file_somebody_changed_is_named() {
    let tree = tree(FACADE, SPEC, "");
    let files = written(&tree).expect("the facade is projected");
    let stands = |path: &str| files.get(path).cloned();
    assert_eq!(differences(&tree, &files, stands), Vec::<String>::new());
    let changed = "bindings/go/projected_first.go";
    let found = differences(&tree, &files, |path| {
        let own = stands(path)?;
        Some(if path == changed {
            format!("{own}// By hand.\n")
        } else {
            own
        })
    });
    assert_eq!(
        found,
        [format!(
            "{changed} is not what `cargo xtask bindings-project` writes"
        )]
    );
    // One beside files by hand is known by what it says of itself.
    let mut more = tree.clone();
    let old = "bindings/dotnet/Projected/Gone.cs";
    more.insert(old.to_string(), String::new());
    let beside = "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Gone.java";
    more.insert(beside.to_string(), format!("// {}\n", emit::GENERATED));
    let found = differences(&more, &files, |path| {
        stands(path).filter(|_| path != changed)
    });
    assert_eq!(
        found,
        [
            format!("{changed} is not there: `cargo xtask bindings-project`"),
            format!("{old} is none of the generator's files any more"),
            format!("{beside} is none of the generator's files any more"),
        ]
    );
}

/// What the facade's own leg makes of a script over that facade.
fn spoken(script: &str) -> Result<String, Vec<String>> {
    let mut tree = live_tree();
    let spec = format!("{LIVE_SPEC}script more\n");
    tree.insert(spec::SPEC.to_string(), spec);
    tree.insert(
        "bindings/parity/more.parity".to_string(),
        script.to_string(),
    );
    let mut files = written(&tree)?;
    let own = files.remove("crates/tinker-pdf-values/examples/projected/scripts.rs");
    let own = own.unwrap_or_default();
    Ok(own
        .split_once("fn more_script(")
        .map_or(String::new(), |(_, own)| own.to_string()))
}

#[test]
fn a_tour_makes_each_call_that_leaves_its_object_there() {
    let own = "let doc = open(@a.pdf)\nlet binder = Binder::default()\n";
    // `labelled` is made its argument, `leaves` is left out, and `finish`
    // would use the binder up.
    let tour = spoken(&format!("{own}tour doc but leaves\ntour binder\n")).expect("it reads");
    for (call, count) in [
        ("Document::first(", 1),
        ("Document::labelled(", 1),
        ("Document::leaf(", 1),
        ("Document::leaves(", 0),
        ("Document::outline(", 1),
        ("Document::readable(", 1),
        // It takes a leaf, and the script has none.
        ("Binder::add(", 0),
        ("Binder::finish(", 0),
    ] {
        assert_eq!(tour.matches(call).count(), count, "{call}: {tour}");
    }
    let leaf = format!("{own}let leaf = doc.first()\ntour binder\ntour leaf\n");
    let tour = spoken(&leaf).expect("it reads");
    for call in [
        "Binder::add(&mut on, &a0, a1.as_ref())",
        "Leaf::turned(on)",
        "on.at.clone()",
    ] {
        assert_eq!(tour.matches(call).count(), 1, "{call}: {tour}");
    }
}

#[test]
fn a_script_that_is_wrong_says_where() {
    for (script, why) in [
        (
            "show nowhere",
            "bindings/parity/more.parity:1: no `nowhere` is known",
        ),
        (
            "\nfails open(@a.pdf)",
            ":2: only a call with an error of its own fails",
        ),
        ("tour doc", ":1: no `doc` is known"),
        (
            "let doc = open(@a.pdf)\nshow every(Document)",
            ":2: `Document` is no value",
        ),
        ("show every(Label", "`)` belongs where End stands"),
        ("each one in Side::Left {\n}", "`each` takes no"),
        (
            "let side = Side::Left\nlet side = Side::Right",
            ":2: `side` is the name of something already",
        ),
    ] {
        let found = spoken(script).expect_err(script);
        assert!(
            found.iter().any(|line| line.contains(why)),
            "{script}: {found:?}"
        );
    }
}

/// What a host's functions are besides a call's own argument, what is made of
/// several things, and what is lent out of what a host hands in.
const KEPT: &str = r#"//! A facade.
use std::sync::Arc;

/// What answers for a file by its name.
pub trait Shelf: Send + Sync {
    /// Whether it may have the file, which one that does not say may.
    fn may_have(&self, name: &str) -> bool { let _ = name; true }
    /// The bytes of the file.
    fn file(&self, name: &str) -> Option<Vec<u8>>;
}

/// What opens what is locked.
pub trait Vault: Send + Sync {
    /// The way in, for a name.
    fn open(&self, name: &str) -> Option<String>;
    /// What stands at a place, which one that does not say has nothing of.
    fn read(&self, at: u32, data: &[u8]) -> Option<Vec<u8>> { let _ = (at, data); None }
}

/// What knows words.
pub trait Words {
    fn knows(&self, word: &str, language: Option<&str>) -> bool;
}

/// What takes in two ways, and is no function.
pub trait Take: Send + Sync {
    fn one(&self) -> u32;
    fn other(&self) -> u32;
}

/// Who reads by a shelf.
pub struct Reader(u32);

impl Reader {
    /// One that asks the shelf for as long as it is there.
    pub fn new(shelf: Arc<dyn Shelf>) -> Reader { Reader(0) }
    pub fn text(&self) -> String { String::new() }
}

/// What is made of a text besides.
pub trait FromText: Sized {
    fn from_text(text: &str, level: u32) -> Result<(Self, u32), Refusal>;
}

/// Why it is not.
#[derive(Clone, Debug)]
pub enum Refusal {
    Empty,
    Io(std::io::ErrorKind),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { Ok(()) }
}

/// How many of the words are none, counted.
pub fn unknown(text: &str, words: &dyn Words) -> usize { 0 }

/// A letter of a font.
#[derive(Clone, Copy)]
pub struct Letter<'a> {
    pub id: u16,
    pub text: &'a str,
}

/// Letters by their codes, or each by itself.
#[derive(Clone, Copy)]
pub enum Letters<'a> {
    Codes(&'a [u8]),
    Each { all: &'a [Letter<'a>], size: f64 },
}

/// Letters in a font.
#[derive(Clone)]
pub struct Run<'a> {
    pub font: &'a [u8],
    pub letters: Letters<'a>,
}

pub fn draw(runs: &[Run<'_>], last: Option<Letters<'_>>, one: &Run<'_>) -> usize { 0 }

/// What is laid out.
#[derive(Clone)]
pub struct Block(Vec<u8>);

impl Block {
    pub fn new() -> Block { Block(Vec::new()) }
    /// The same with `more` under it.
    pub fn add(self, more: impl Into<Block>) -> Block { self }
}

/// Part of a text.
#[derive(Clone)]
pub struct Span(Vec<u8>);

impl Span {
    pub fn new(text: &str) -> Span { Span(Vec::new()) }
}

/// Where a line ends.
#[derive(Clone, Copy)]
pub enum Break {
    Line,
    Page,
}

/// A note, which has more than it is made with.
#[derive(Clone)]
#[non_exhaustive]
pub struct Note {
    pub at: u32,
    pub text: Option<String>,
    pub author: Option<String>,
}

impl Note {
    pub fn new(at: u32) -> Note { todo!() }
    /// The same by somebody.
    pub fn with_author(self, author: &str) -> Note { self }
}

pub fn keep(note: &Note) {}

/// What a page shows, or a file of it.
#[derive(Clone)]
pub enum Shown {
    Text(String),
    Picture { text: String },
}

impl Shown {
    /// Its text.
    pub fn text(&self) -> &str { "" }
}

/// The first of them, and the weights it has.
pub fn weights(of: std::ops::RangeInclusive<u16>) -> std::ops::RangeInclusive<u16> { of }

/// The ones there are, each read as it is asked for.
impl Block {
    pub fn parts(&self) -> impl Iterator<Item = Shown> + '_ { std::iter::empty() }
}

/// How it is drawn by default.
#[derive(Clone, Default)]
pub enum Choice {
    #[default]
    First,
    At(u16),
    Default,
}

pub fn choose(choice: Choice) {}

/// Where of a line.
#[derive(Clone, Copy)]
pub enum Edge {
    Begin,
    End,
}

pub fn letters_codes() -> u32 { 0 }

/// A rule that is left out, which the facade has a list of.
#[derive(Clone, PartialEq)]
pub struct Gap {
    pub rule: &'static str,
    pub why: u8,
}

/// Where it is left out, and by which codec.
#[derive(Clone)]
pub struct Left {
    pub gap: &'static Gap,
    pub codec: u8,
}

pub fn left(left: &Left) -> u32 { 0 }

/// How much of a file something takes.
#[derive(Clone)]
pub struct Share {
    pub of: u32,
    pub size: u64,
}

pub fn shared(share: &Share) -> u64 { 0 }

/// A picture, with another behind it where there is one.
#[derive(Clone)]
pub struct Picture {
    pub behind: Option<Box<Picture>>,
    width: u32,
}

impl Picture {
    pub fn new(width: u32) -> Option<Picture> { None }
}

/// Marks the edge under a key.
pub fn stamp(out: &[u8], key: &[u8; 4], edge: Edge) -> u32 { 0 }
"#;

const KEPT_SPEC: &str = "trait Shelf fn\n\
     trait Vault fn\n\
     asks Vault::read\n\
     function Words\n\
     methods FromText Reader\n\
     from Block text Span Break\n\
     area kept\n\
     step SU-2\n\
     cross Shelf Vault Reader::* FromText::* Refusal unknown Letter Letters Run draw Block::* Span::* Break Note::* keep \
     Shown::* weights Choice choose Edge letters_codes stamp \
     Gap Left left Share shared Picture::*\n\
     script kept\n";

const KEPT_SCRIPT: &str = r#"
let shelf = Shelf::of(shown(b"a file"))
let vault = Vault::of(shown("a way"), shown(none))
let reader = Reader::new(shelf)
show reader.text()
show Reader::from_text("words", 2)[1]
show unknown("words", shown(true))
show draw([Run { font: b"F", letters: Letters::Codes(b"a") }], Letters::Each { all: [Letter { id: 1, text: "a" }], size: 2 }, Run { font: b"G", letters: Letters::Codes(b"") })
let span = Span::new("words")
let block = Block::of("a text").add(span.as_block()).add(Break::Page.as_block())
show block.parts()
let note = Note::new(1).with_author("Ada")
do keep(Note { text: "a", ..note })
show Shown::Text("a").text()
show weights((300, 500))
do choose(Choice::default())
show letters_codes()
show stamp(b"out", b"four", Edge::End)
show left(Left { gap: Gap { rule: "7.1", why: 3 }, codec: 2 })
show shared(Share { of: 1, size: 2 })
let picture = Picture::new(7)!
show picture.behind()
every Refusal Choice Edge
rest
"#;

/// What is written for them.
const KEPT_WRITTEN: &[(&str, &[&str])] = &[
    (
        "crates/tinker-pdf-values/src/projected/kept.rs",
        &[
            // What lends a list of what is lent itself is made as what owns the list.
            "pub enum Letters<'a> {",
            "Each { all: Vec<tinker_pdf::Letter<'a>>, size: f64 }",
            // And so is what has one of it.
            "letters: super::lend::Letters<'a>",
            // An entry of a list the facade has is kept as a text of its own is.
            "gap: lasting(fields, 0, \"gap\")?",
            "rule: lasting(fields, 0, \"rule\")?",
            "impl Take for tinker_pdf::Run<'_> {",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/src/projected/kept.rs",
        &[
            // What a function that is kept comes with is let go of whatever comes of the call.
            "file_ctx: *mut c_void, file_free: Option<extern \"C\" fn(ctx: *mut c_void)>, out:",
            "-> TpdfStatus {\nlet file = crossing::kept(file, file_ctx, file_free);\ncrossing::call(|_| {",
            "Arc::new(move |p0: &str| file.ask(|all| vec![Take::take(p0, all)]))",
            // A trait that a host is asked two things by is of a function for each.
            "Arc::new((move |p0: &str| open.ask(|all| vec![Take::take(p0, all)]), \
             move |p0: u32, p1: &[u8]| read.ask(|all| vec![Take::take(p0, all), Take::take(p1, all)]))) \
             as std::sync::Arc<dyn tinker_pdf::Vault>",
            // One of a trait that is asked while the call runs is a call's own.
            "let words = crossing::host(words, words_ctx, \"words\")?;",
            "|p0: &str, p1: Option<&str>| words.ask(|all| vec![Take::take(p0, all), Take::take(p1, all)])",
            "<tinker_pdf::Reader as tinker_pdf::FromText>::from_text(text, level)",
            "tinker_pdf::draw(&runs.iter().map(|one| one.lent()).collect::<Vec<_>>(), last.as_ref().map(|own| own.lent()), &one.lent())",
            "pub unsafe extern \"C\" fn tpdf_block_of(text: *const c_char, out: *mut *mut TpdfBlock)",
            "fn tpdf_break_as_block(break_: c_int, out: *mut *mut TpdfBlock)",
            "fn tpdf_span_as_block(span: *const TpdfSpan, out: *mut *mut TpdfBlock)",
            "tinker_pdf::Block::parts(block).collect::<Vec<_>>()",
            // What stands in a box is handed out of it.
            "crossing::hand_object(out, picture.behind.as_deref().cloned());",
        ],
    ),
    (
        // A field may be called what the header calls the value it is of.
        "crates/tinker-pdf-ffi/include/tinker_pdf_values.h",
        &[
            "static inline TpdfShare *tpdf_share_new(uint32_t of_, uint64_t size) {",
            "static inline void tpdf_share_set_of(TpdfShare *of, uint32_t of_) {",
        ],
    ),
    (
        "crates/tinker-pdf-ffi/parity/projected.c",
        &[
            "check(tpdf_shelf_of(shown_0, NULL, NULL, &m1));",
            // A value is changed by a copy of it.
            "= copy(the_note);",
            // One made with nothing said is its default, by a call.
            "check(tpdf_choice_default(",
        ],
    ),
    (
        "crates/tinker-pdf-values/examples/projected/scripts.rs",
        &[
            "moved(changed(copy(the_note), vec![(1, Node::Text(\"a\".to_owned()))]), cx)",
            "moved(defaulted::<tinker_pdf::Choice>(vec![]), cx)",
            // An object that is there is taken out of a call's answer.
            "let the_picture = &held_out(answer(",
        ],
    ),
    (
        "bindings/dotnet/Projected/Kept.cs",
        &[
            "public static Shelf Of(Func<string, byte[]?> file)",
            "tpdf_shelf_of(KeptCall.Pointer, KeptCall.Context(file, ",
            "public static (Reader, uint) FromText(string text, uint level)",
            "public static ulong Unknown(string text, Func<string, string?, bool> words)",
            "public static Block Of(string text)",
            "public static Block AsBlock(this Break self)",
            // A default beside an arm of the name, and a call beside an arm of its own.
            "public static Choice DefaultValue",
            "public string GetText()",
            "public static uint Stamp(byte[] @out, byte[] key, Edge edge)",
            // A field has the name of what the binding writes the record with.
            "public sealed partial record Left(Gap Gap, byte Codec) : IValue\n{\n    \
             void IValue.Write(BlockWriter w) => global::TinkerPdf.Codec.Write(w, this);\n",
            "tpdf_stamp(byte[]? given, nuint outLen, byte[]? key, nuint keyLen, int edge, out uint @out)",
        ],
    ),
    (
        "bindings/dotnet/tests/Smoke/Projected.cs",
        &[
            "Facade.Keep((@note with { Text = \"a\" }));",
            "Facade.Choose(Choice.DefaultValue);",
        ],
    ),
    (
        "bindings/go/projected_kept.go",
        &[
            "func ShelfOf(file func(string) []byte) (answer *Shelf, err error) {",
            "func ReaderFromText(text string, level uint32) (answer Tuple2[*Reader, uint32], err error) {",
            "func (v Break) AsBlock() (answer *Block, err error) {",
            // An arm has the name of the call.
            "type ShownText struct {",
            "func ShownTextValue(v Shown) (answer string, err error) {",
            // And a type that of the module's function.
            "type LettersCodes struct {",
            "func GetLettersCodes() (answer uint32, err error) {",
        ],
    ),
    (
        "bindings/go/cmd/parity/projected.go",
        &[
            "done(Keep(with(note_, func(v *Note) { v.Text = ptr(\"a\") })))",
            "done(Choose(got(DefaultChoice())))",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Shelf.java",
        &[
            "public static Shelf of(java.util.function.Function<String, byte[]> file) {",
            "NativeKept.tpdf_shelf_of, KeptCall.FUNCTION, KeptCall.context(file, ",
        ],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Note.java",
        &["public Note withText(String text) {"],
    ),
    (
        // One that no call and no default begins is changed by a copy too.
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Gap.java",
        &["public Gap withWhy(int why) {"],
    ),
    (
        "bindings/java/src/io/github/ravindu_rev/tinkerpdf/Choice.java",
        &["public static Choice defaults() {"],
    ),
    (
        "bindings/java/test/Projected.java",
        &["Facade.keep(note_.withText(\"a\"));", "Facade.choose(Choice.defaults());"],
    ),
    (
        "bindings/ruby/lib/tinker_pdf/projected/kept.rb",
        &[
            "def self.of(file = nil, &block)",
            "def self.of(open, read = nil, &block)",
            "Native.tpdf_shelf_of(KeptCall::FUNCTION, KeptCall.keep(file, '(t)', '?y', 'file'), KeptCall::FREE, out)",
            // Ruby has words of the names.
            "BEGIN_: 0",
            "END_: 1",
        ],
    ),
    (
        "bindings/ruby/test/projected.rb",
        &[
            "TinkerPdf.keep(the_note.dup.tap { |v| v.text = \"a\" })",
            "TinkerPdf.choose(TinkerPdf::Choice.default)",
        ],
    ),
    (
        "bindings/python/src/projected/kept.rs",
        &[
            "let file = crossing::kept(file, \"file\", \"(t)\", \"?y\")?;",
            "tinker_pdf::Block::parts(this).collect::<Vec<_>>()",
            "method(module, \"Break\", \"as_block\", ",
        ],
    ),
    (
        "bindings/python/tests/projected.py",
        &[
            "tinker_pdf.keep(the_note._replace(text=\"a\"))",
            "tinker_pdf.choose(tinker_pdf.Choice())",
        ],
    ),
    (
        "bindings/js/src/projected/kept.rs",
        &[
            "unchecked_param_type = \"(arg0: string) => Uint8Array | undefined\"",
            "let file = crossing::kept(file, \"file\", \"(t)\", \"?y\")?;",
            "js_name = breakAsBlock, unchecked_return_type = \"PdfBlock\"",
        ],
    ),
    (
        "bindings/js/tests/projected.mjs",
        &["pdf.keep({ ...note_, text: \"a\" });", "pdf.choose({});"],
    ),
];

/// That facade, its spec and its script.
fn kept_tree(spec: &str) -> Tree {
    let mut tree = tree(KEPT, &format!("{KEPT_SPEC}{spec}"), "");
    let script = KEPT_SCRIPT.to_string();
    tree.insert("bindings/parity/kept.parity".to_string(), script);
    tree
}

#[test]
fn a_function_is_kept_and_a_value_is_lent_out_of_its_parts() {
    let files = written(&kept_tree("")).expect("the facade is projected");
    for (path, wanted) in KEPT_WRITTEN {
        let text = files.get(*path).unwrap_or_else(|| panic!("no {path}"));
        for wanted in *wanted {
            assert!(text.contains(wanted), "{path} has no {wanted:?}:\n{text}");
        }
    }
}

#[test]
fn a_function_or_a_part_that_names_nothing_is_refused() {
    for (line, why) in [
        (
            "function Nowhere\n",
            "`function Nowhere`: the facade has no `Nowhere`",
        ),
        ("methods Nowhere Reader\n", "`methods Nowhere Reader`: "),
        (
            "from Span Nowhere\n",
            "`Span`: the facade has no `Nowhere` to be one",
        ),
        (
            "trait Nowhere fn\ncross Nowhere\n",
            "the facade has no `Nowhere`",
        ),
        (
            "asks Shelf::file\n",
            "`asks Shelf::file`: no trait that functions make answers that itself",
        ),
        // What has two calls is no function.
        (
            "trait Take fn\ncross Take\n",
            "`Take`: a trait that asks for one method is a function, and it asks for another number",
        ),
    ] {
        let found = written(&kept_tree(line)).expect_err(line);
        assert!(
            found.iter().any(|one| one.contains(why)),
            "{line}: {found:?}"
        );
    }
}

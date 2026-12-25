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
            "Node::Record { of: 1, arm: 0, fields: vec![self.x0.take(cx), self.x1.take(cx)] }",
            // A struct with a default starts there, and keeps what is left out.
            "let mut own = <tinker_pdf::Options>::default();\nset(fields, 0, \"title\", cx, &mut own.title)?;",
            "tinker_pdf::Door::Shut => 1,",
            "tinker_pdf::Mark::Line { from: a0, to: a1 } => (1, vec![a0.take(cx), a1.take(cx)]),",
            "tinker_pdf::Mark::Named(a0, a1) => (3, vec![a0.take(cx), a1.take(cx)]),",
            "tinker_pdf::Mark::Group(field(fields, 0, \"value\", cx, None)?)",
            "other => return Err(no_arm(other, \"a Mark\")),",
            "let value = tinker_pdf::Flags::raw(self);",
            "Ok(tinker_pdf::Flags::from_raw(field(fields, 0, \"value\", cx, None)?))",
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
            "crossing::hand_text(out, Some(tinker_pdf::Door::describe(door).to_string()))?;",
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
        &["out.show(field(the_moved, 1));", "tinker_pdf::Area::halves(on).take(cx)"],
    ),
    (
        "crates/tinker-pdf-ffi/parity/projected.c",
        &["  check(tpdf_area_width(the_area, &m3));\n"],
    ),
    (
        "bindings/dotnet/tests/Smoke/Projected.cs",
        &["        if (@area.Both(@moved.Item2) is { } @both)\n"],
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
        &["        Options options_ = Facade.rename(Options.defaults().withTitle(\"t\").withFlags(null), "],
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
            "pub fn each(run: impl Fn(u32)) {}",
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
    let mut more = tree.clone();
    let old = "bindings/dotnet/Projected/Gone.cs";
    more.insert(old.to_string(), String::new());
    let found = differences(&more, &files, |path| {
        stands(path).filter(|_| path != changed)
    });
    assert_eq!(
        found,
        [
            format!("{changed} is not there: `cargo xtask bindings-project`"),
            format!("{old} is none of the generator's files any more"),
        ]
    );
}

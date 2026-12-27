//! The C ABI: `crates/tinker-pdf-ffi/src/projected/`, from which cbindgen
//! writes `tinker_pdf.h`, and `tinker_pdf_values.h`, the typed readers and
//! builders over it.

use std::collections::{BTreeMap, BTreeSet};

use super::super::plan::{
    snake, Area, Arm, Call, Constant, Field, Hold, Is, Plan, Shape, Side, Taken, Type,
};
use super::super::read::Receiver;
use super::{
    answered, arranged, closure, lend_receiver, made_as, safe, said, settled, Out, GENERATED,
};

/// Where the Rust files are.
const DIR: &str = "crates/tinker-pdf-ffi/src/projected";
/// The typed readers.
pub const VALUES: &str = "crates/tinker-pdf-ffi/include/tinker_pdf_values.h";

/// Words C and C++ keep for themselves.
const RESERVED: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "explicit",
    "extern",
    "float",
    "for",
    "if",
    "inline",
    "int",
    "long",
    "namespace",
    "new",
    "operator",
    "out",
    "out_len",
    "private",
    "protected",
    "public",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "typedef",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "while",
    "out",
    "has_out",
    "cx",
    "answer",
];

/// What the functions of a type begin with after `tpdf_`.
pub fn prefix(ty: &Type) -> String {
    let own = ty.on(Side::C);
    snake(own.strip_prefix("Tpdf").unwrap_or(&own))
}

/// The C function a call crosses as.
pub fn function(call: &Call, plan: &Plan) -> String {
    let before = match call.owner.as_deref() {
        Some(owner) => prefix(plan.of(owner)),
        None => call.module.join("_"),
    };
    if before.is_empty() {
        format!("tpdf_{}", call.on(Side::C))
    } else {
        format!("tpdf_{before}_{}", call.on(Side::C))
    }
}

/// What a function of the values' header does with a type, for [`inline`].
#[derive(Clone, Copy, Debug)]
pub enum Inline<'a> {
    /// Says which arm a value is.
    Kind,
    /// Makes a value, of an arm where it has them.
    New(Option<&'a Arm>),
    /// Sets a field.
    Set(&'a Field),
    /// Reads a field, of an arm where it is one's.
    Read(Option<&'a Arm>, &'a Field),
    /// Reads what a type that wraps a value wraps.
    Whole,
}

impl Inline<'_> {
    /// The name it has where nothing else has it.
    fn name(self, ty: &Type) -> String {
        let of = prefix(ty);
        match self {
            Inline::Kind => format!("tpdf_{of}_kind"),
            Inline::New(None) => format!("tpdf_{of}_new"),
            Inline::New(Some(arm)) => format!("tpdf_{of}_new_{}", snake(&arm.name)),
            Inline::Set(field) => format!("tpdf_{of}_set_{}", field.name),
            Inline::Read(None, field) => format!("tpdf_{of}_{}", field.name),
            Inline::Read(Some(arm), field) => {
                format!("tpdf_{of}_{}_{}", snake(&arm.name), field.name)
            }
            Inline::Whole => format!("tpdf_{of}_value"),
        }
    }

    /// What it is, for no other function of the header.
    fn key(self, ty: &Type) -> String {
        let what = match self {
            Inline::Kind => "kind".to_string(),
            Inline::New(None) => "new".to_string(),
            Inline::New(Some(arm)) => format!("new {}", arm.name),
            Inline::Set(field) => format!("set {}", field.name),
            Inline::Read(None, field) => format!("read {}", field.name),
            Inline::Read(Some(arm), field) => format!("read {} {}", arm.name, field.name),
            Inline::Whole => "read".to_string(),
        };
        format!("{} {what}", ty.path)
    }
}

/// The name of a function of the values' header, which exports nothing.
pub fn inline(ty: &Type, what: Inline, plan: &Plan) -> String {
    let own = plan.inlines.get(&what.key(ty)).cloned();
    own.unwrap_or_else(|| what.name(ty))
}

/// The functions of the values' header whose names an export or another of them
/// has: such a one is `_value` after its own. What reads a field gives way to
/// what makes a value and what sets one, and a type to those of lower numbers.
pub fn inlines(
    types: &BTreeMap<String, Type>,
    exports: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut types: Vec<&Type> = types.values().filter(|ty| ty.is_record()).collect();
    types.sort_by_key(|ty| ty.number);
    let mut makes = Vec::new();
    let mut reads = Vec::new();
    for ty in types {
        match &ty.shape {
            Shape::Object | Shape::Plain(_) => {}
            Shape::Arms(arms) => {
                makes.push((ty, Inline::Kind));
                for arm in arms {
                    if ty.made {
                        makes.push((ty, Inline::New(Some(arm))));
                    }
                    let fields = arm.fields.iter();
                    reads.extend(fields.map(|field| (ty, Inline::Read(Some(arm), field))));
                }
            }
            Shape::Struct(_, fields) => {
                if ty.made && !ty.open {
                    makes.push((ty, Inline::New(None)));
                }
                if ty.made {
                    makes.extend(fields.iter().map(|field| (ty, Inline::Set(field))));
                }
                reads.extend(fields.iter().map(|field| (ty, Inline::Read(None, field))));
            }
            Shape::Wraps(_) => {
                makes.push((ty, Inline::New(None)));
                reads.push((ty, Inline::Whole));
            }
        }
    }
    let mut taken = exports.clone();
    let mut moved = BTreeMap::new();
    for (ty, what) in makes.into_iter().chain(reads) {
        let mut name = what.name(ty);
        if taken.contains(&name) {
            while taken.contains(&name) {
                name.push_str("_value");
            }
            moved.insert(what.key(ty), name.clone());
        }
        taken.insert(name);
    }
    moved
}

/// The C type a facade type crosses as. One the ABI has a struct of its own
/// for by hand is a value without a name where it crosses here.
pub fn c_type(ty: &Type) -> String {
    match ty.carried.get(&Side::C) {
        Some(name) if ty.is_object() => name.clone(),
        Some(_) => "TpdfValue".to_string(),
        None => format!("Tpdf{}", ty.on(Side::C)),
    }
}

/// How a value of a kind crosses as an argument and as an answer.
enum Carried {
    /// A number, a boolean or an arm, by its Rust type.
    Plain(&'static str),
    Text,
    Bytes,
    /// A tree of nodes, under the C type's name.
    Value(String),
    /// A live object, by its C type.
    Object(String),
}

fn carried(is: &Is, plan: &Plan) -> Carried {
    match is {
        Is::Bool => Carried::Plain("c_int"),
        Is::Int(8) => Carried::Plain("i8"),
        Is::Int(16) => Carried::Plain("i16"),
        Is::Int(32) => Carried::Plain("i32"),
        Is::Int(_) => Carried::Plain("i64"),
        Is::Uint(8) => Carried::Plain("u8"),
        Is::Uint(16) => Carried::Plain("u16"),
        Is::Uint(32) | Is::Char => Carried::Plain("u32"),
        Is::Uint(_) | Is::Size => Carried::Plain("u64"),
        Is::Real => Carried::Plain("f64"),
        Is::Text => Carried::Text,
        Is::Bytes => Carried::Bytes,
        Is::Type(path) => {
            let ty = plan.of(path);
            match ty.shape {
                Shape::Plain(_) => Carried::Plain("c_int"),
                Shape::Object => Carried::Object(c_type(ty)),
                _ => Carried::Value(c_type(ty)),
            }
        }
        _ => Carried::Value("TpdfValue".to_string()),
    }
}

/// How C reads a value of a kind out of a node, and makes a node of it.
pub enum Read {
    /// A number, by its C type, what reads it and what makes a node of it.
    Number {
        c: &'static str,
        read: &'static str,
        new: &'static str,
    },
    Text,
    Bytes,
    /// The node itself, which may be nothing.
    Value,
}

/// How C reads a value of the kind.
pub fn read_of(is: &Is, plan: &Plan) -> Read {
    match carried(is, plan) {
        Carried::Plain(number) => {
            let (c, read) = plain(number, is);
            let new = match is {
                Is::Bool => "tpdf_value_new_bool",
                Is::Int(_) => "tpdf_value_new_int",
                Is::Real => "tpdf_value_new_real",
                Is::Type(_) => "tpdf_value_new_arm",
                _ => "tpdf_value_new_uint",
            };
            Read::Number { c, read, new }
        }
        Carried::Text => Read::Text,
        Carried::Bytes => Read::Bytes,
        Carried::Value(_) | Carried::Object(_) => Read::Value,
    }
}

/// What a parameter or a result of a C function is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number, by its Rust type.
    Number(&'static str),
    Size,
    /// A null-terminated text, and bytes, whose length is the next parameter.
    Text,
    Bytes,
    /// A value or an object, by its C type.
    Handle(String),
    /// An object the call changes or uses up, by its C type.
    Changed(String),
    /// A function of the host's, what it is called with as its own, and the
    /// function that lets go of that.
    Function,
    Context,
    Free,
    /// Where a number is written.
    OutNumber(&'static str),
    OutSize,
    /// Where a pointer is, by the C type it points to.
    OutPointer(String),
    /// The call's status.
    Status,
    Nothing,
}

impl Kind {
    /// The Rust type of it.
    fn rust(&self) -> String {
        match self {
            Kind::Number(number) => (*number).to_string(),
            Kind::Size => "usize".to_string(),
            Kind::Text => "*const c_char".to_string(),
            Kind::Bytes => "*const u8".to_string(),
            Kind::Handle(of) => format!("*const {of}"),
            Kind::Changed(of) => format!("*mut {of}"),
            Kind::Function => {
                "Option<extern \"C\" fn(ctx: *mut c_void, args: *const TpdfValue) -> *mut TpdfValue>"
                    .to_string()
            }
            Kind::Context => "*mut c_void".to_string(),
            Kind::Free => "Option<extern \"C\" fn(ctx: *mut c_void)>".to_string(),
            Kind::OutNumber(number) => format!("*mut {number}"),
            Kind::OutSize => "*mut usize".to_string(),
            Kind::OutPointer(of) => format!("*mut *mut {of}"),
            Kind::Status => "TpdfStatus".to_string(),
            Kind::Nothing => String::new(),
        }
    }
}

/// A function of the C ABI, as the wrappers over it declare it.
#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<(String, Kind)>,
    pub result: Kind,
}

/// The parameters an argument crosses as.
fn taken(name: &str, is: &Is, how: Taken, plan: &Plan) -> Vec<(String, Kind)> {
    let (of, optional) = match is {
        Is::Option(of) => (&**of, true),
        is => (is, false),
    };
    let own = safe(name, RESERVED);
    if how == Taken::Called {
        let ctx = (format!("{name}_ctx"), Kind::Context);
        return vec![(own, Kind::Function), ctx];
    }
    if how == Taken::Kept {
        let ctx = (format!("{name}_ctx"), Kind::Context);
        let free = (format!("{name}_free"), Kind::Free);
        return vec![(own, Kind::Function), ctx, free];
    }
    match carried(of, plan) {
        Carried::Plain(number) => {
            let has = (format!("has_{name}"), Kind::Number("c_int"));
            let one = (own, Kind::Number(number));
            if optional {
                vec![has, one]
            } else {
                vec![one]
            }
        }
        Carried::Text => vec![(own, Kind::Text)],
        Carried::Bytes => vec![(own, Kind::Bytes), (format!("{name}_len"), Kind::Size)],
        Carried::Value(of) => vec![(own, Kind::Handle(of))],
        Carried::Object(of) => {
            // A clone is used up in place of one that has one.
            let kept = how == Taken::Lent || (how == Taken::Spent && has_clone(is, plan));
            vec![(
                own,
                if kept {
                    Kind::Handle(of)
                } else {
                    Kind::Changed(of)
                },
            )]
        }
    }
}

/// Whether the live object a kind is has a clone.
pub fn has_clone(is: &Is, plan: &Plan) -> bool {
    match is {
        Is::Option(of) => has_clone(of, plan),
        Is::Type(path) => plan.of(path).clone,
        _ => false,
    }
}

/// The parameters an answer is written to.
fn given(is: &Is, plan: &Plan) -> Vec<(String, Kind)> {
    let (of, optional) = match is {
        Is::Option(of) => (&**of, true),
        is => (is, false),
    };
    if *of == Is::Nothing {
        return Vec::new();
    }
    let out = |kind: Kind| ("out".to_string(), kind);
    match carried(of, plan) {
        Carried::Plain(number) => {
            let has = ("has_out".to_string(), Kind::OutNumber("c_int"));
            if optional {
                vec![has, out(Kind::OutNumber(number))]
            } else {
                vec![out(Kind::OutNumber(number))]
            }
        }
        Carried::Text => vec![
            out(Kind::OutPointer("c_char".to_string())),
            ("out_len".to_string(), Kind::OutSize),
        ],
        Carried::Bytes => vec![out(Kind::OutPointer("TpdfBuffer".to_string()))],
        Carried::Value(of) | Carried::Object(of) => vec![out(Kind::OutPointer(of))],
    }
}

/// What a call's owner is taken as: its name, what it is and how.
pub fn receiver(call: &Call, plan: &Plan) -> Option<(String, Is, Taken)> {
    let how = match call.receiver {
        Receiver::None => return None,
        Receiver::Read => Taken::Lent,
        Receiver::Change => Taken::Held,
        Receiver::Consume => Taken::Spent,
    };
    let path = call.owner.as_deref()?;
    let owner = plan.of(path);
    let how = match (owner.is_object(), call.changes) {
        (true, _) => how,
        (false, true) => Taken::Changed,
        (false, false) => Taken::Made,
    };
    let name = prefix(owner);
    let name = if call.args.iter().any(|arg| arg.name == name) {
        "own".to_string()
    } else {
        name
    };
    Some((name, Is::Type(path.to_string()), how))
}

/// The C function `call` crosses as.
fn declared_call(call: &Call, plan: &Plan) -> Function {
    let mut parameters = Vec::new();
    if let Some((name, is, how)) = receiver(call, plan) {
        parameters.extend(taken(&name, &is, how, plan));
    }
    for arg in &call.args {
        parameters.extend(taken(&arg.name, &arg.is, arg.taken, plan));
    }
    parameters.extend(given(&call.answer, plan));
    Function {
        name: function(call, plan),
        parameters,
        result: Kind::Status,
    }
}

/// The C functions of a live object beside its calls: what releases it, and
/// where a value may hold one, what takes one out of a value and puts one in.
fn declared_object(ty: &Type, plan: &Plan) -> Vec<Function> {
    if !ty.is_object() {
        return Vec::new();
    }
    let (own, of) = (prefix(ty), c_type(ty));
    let mut all = Vec::new();
    if !ty.is_carried(Side::C) {
        all.push(Function {
            name: format!("tpdf_{own}_free"),
            parameters: vec![(safe(&own, RESERVED), Kind::Changed(of.clone()))],
            result: Kind::Nothing,
        });
    }
    if plan.held.contains(&ty.path) {
        let value = || "TpdfValue".to_string();
        let kind = if ty.clone {
            Kind::Handle(of.clone())
        } else {
            Kind::Changed(of.clone())
        };
        all.push(Function {
            name: format!("tpdf_{own}_take"),
            parameters: vec![
                ("value".to_string(), Kind::Handle(value())),
                ("place".to_string(), Kind::Number("u32")),
                ("out".to_string(), Kind::OutPointer(of)),
            ],
            result: Kind::Status,
        });
        all.push(Function {
            name: format!("tpdf_{own}_value"),
            parameters: vec![
                (safe(&own, RESERVED), kind),
                ("out".to_string(), Kind::OutPointer(value())),
            ],
            result: Kind::Status,
        });
    }
    all
}

/// The C function that hands over the facade's default of `ty`, if it has one
/// a host may take.
fn declared_default(ty: &Type) -> Option<Function> {
    let has = ty.default && ty.made && !matches!(ty.shape, Shape::Plain(_) | Shape::Object);
    has.then(|| Function {
        name: format!("tpdf_{}_default", prefix(ty)),
        parameters: vec![("out".to_string(), Kind::OutPointer(c_type(ty)))],
        result: Kind::Status,
    })
}

/// The C function `constant` crosses as.
fn declared_constant(constant: &Constant, plan: &Plan) -> Function {
    let len = || vec![("len".to_string(), Kind::OutSize)];
    let (parameters, result) = match carried(&constant.is, plan) {
        Carried::Plain(number) => (Vec::new(), Kind::Number(number)),
        Carried::Text => (len(), Kind::Text),
        Carried::Bytes => (len(), Kind::Bytes),
        Carried::Value(of) | Carried::Object(of) => (
            vec![("out".to_string(), Kind::OutPointer(of))],
            Kind::Status,
        ),
    };
    Function {
        name: format!("tpdf_{}", constant.name),
        parameters,
        result,
    }
}

/// Every C function of an area, in the order the header has them.
pub fn declared(area: &Area, plan: &Plan) -> Vec<Function> {
    let mut all = Vec::new();
    for ty in area.types.iter().map(|path| plan.of(path)) {
        all.extend(declared_object(ty, plan));
        all.extend(declared_default(ty));
    }
    all.extend(area.calls.iter().map(|call| declared_call(call, plan)));
    let constants = area.constants.iter();
    all.extend(constants.map(|constant| declared_constant(constant, plan)));
    all
}

/// Every file of the C ABI the plan writes, by its path.
pub fn files(plan: &Plan) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut root = Out::new(&format!("//! {GENERATED}"));
    root.line("//!");
    root.line("//! What every call here asks of its caller: a pointer is null only where its");
    root.line("//! argument may be left out, and otherwise valid for the call; a value is one a");
    root.line("//! call handed over and nobody has freed; a text ends in a null byte; and the");
    root.line("//! pointer an answer is written to can be written to. What it hands over is the");
    root.line("//! caller's to free. A text it hands over ends in a null byte and may hold one:");
    root.line("//! `out_len` is written how many bytes it is, and may be null.");
    root.line("");
    let areas = plan.areas.iter();
    let areas: Vec<&Area> = areas.filter(|area| !area.is_bare(plan, Side::C)).collect();
    for area in &areas {
        root.line(&format!("mod {};", area.name));
        let mut out = Out::new(&format!("//! {GENERATED}"));
        out.line("");
        // One rule writes every number, whatever it is made of.
        out.line("#![allow(clippy::clone_on_copy, clippy::too_many_arguments, clippy::useless_asref, clippy::useless_conversion)]");
        out.line("");
        out.line("#[allow(unused_imports)]");
        out.line("use super::prelude::*;");
        for path in &area.types {
            let ty = plan.of(path);
            if !ty.is_carried(Side::C) {
                out.line("");
                doc(&format!("`{path}`"), &ty.doc, &mut out);
                if ty.is_object() {
                    let own = c_type(ty);
                    let rust = ty.held();
                    out.line("///");
                    out.line(
                        "/// Opaque. One a call hands over is its caller's, and is released by",
                    );
                    out.line(&format!("/// [`tpdf_{}_free`].", prefix(ty)));
                    out.line(&format!("pub struct {own} {{ held: Held<{rust}> }}"));
                    out.line("");
                    out.line(&format!("tinker_pdf_values::holds!({own}, {rust});"));
                    // It is read from any thread, and freed on whichever a
                    // host's collector runs.
                    out.line(&format!("crossing::shared!({own});"));
                } else {
                    out.line(&format!("pub type {} = TpdfValue;", c_type(ty)));
                }
            }
            objects(ty, plan, &mut out);
        }
        for path in &area.types {
            default(plan.of(path), &mut out);
        }
        for call in &area.calls {
            write_call(call, plan, &mut out);
        }
        for constant in &area.constants {
            write_constant(constant, plan, &mut out);
        }
        files.insert(format!("{DIR}/{}.rs", area.name), out.end());
    }
    root.line("");
    for area in &areas {
        root.line(&format!("pub use {}::*;", area.name));
    }
    root.line("");
    root.line("#[allow(unused_imports)]");
    root.line("mod prelude {");
    root.line("pub(super) use std::ffi::{c_char, c_int, c_void};");
    root.line("pub(super) use tinker_pdf_values::{Cx, Held, Node, Share, Take};");
    root.line("pub(super) use crate::crossing;");
    root.line("pub(super) use crate::{TpdfBuffer, TpdfStatus, TpdfValue};");
    let every = plan.types.values();
    let mut named: Vec<String> = every
        .filter(|ty| ty.is_carried(Side::C) && ty.is_object())
        .map(c_type)
        .collect();
    named.sort();
    if !named.is_empty() {
        root.line(&format!("pub(super) use crate::{{{}}};", named.join(", ")));
    }
    let every = plan.areas.iter().flat_map(|area| &area.types);
    let mut named: Vec<String> = every
        .filter(|path| !plan.of(path).is_carried(Side::C))
        .map(|path| c_type(plan.of(path)))
        .collect();
    named.sort();
    root.line(&format!(
        "pub(super) use crate::projected::{{{}}};",
        named.join(", ")
    ));
    root.line("}");
    statuses(plan, &mut root);
    files.insert(format!("{DIR}/mod.rs"), root.end());
    files.insert(VALUES.to_string(), header(plan));
    files
}

/// The function that gives an error's arm its status.
fn statuses(plan: &Plan, out: &mut Out) {
    out.line("");
    out.line("/// The status of the facade's error that is arm `arm` of the type numbered");
    out.line("/// `of`.");
    out.line("pub(crate) fn status_of(of: u16, arm: u16) -> crate::TpdfStatus {");
    out.line("#[allow(clippy::match_single_binding)]");
    out.line("match (of, arm) {");
    for status in &plan.statuses {
        out.line(&format!(
            "({}, {}) => crate::TpdfStatus::{},",
            status.of, status.arm, status.name
        ));
    }
    out.line("_ => crate::TpdfStatus::ValueRefused,");
    out.line("}");
    out.line("}");
}

/// The functions of a live object beside its calls.
fn objects(ty: &Type, plan: &Plan, out: &mut Out) {
    for function in declared_object(ty, plan) {
        out.line("");
        let name = safe(&prefix(ty), RESERVED);
        if function.result == Kind::Nothing {
            out.line(&format!("/// Releases a `{}`. Null is fine.", ty.path));
            signature(&function, out);
            out.line(&format!("crossing::free({name});"));
        } else if function.name.ends_with("_take") {
            out.line(&format!(
                "/// The `{}` that stands at `place` among the live objects of a",
                ty.path
            ));
            out.line("/// value, taken out of it: the caller's, once.");
            signature(&function, out);
            out.line("crossing::call(|_| {");
            out.line("crossing::ready(out)?;");
            out.line(&format!(
                "crossing::hand_object(out, Some(crossing::take_object::<{}>(value, place)?));",
                ty.held()
            ));
            out.line("Ok(())");
            out.line("})");
        } else {
            out.line(&format!(
                "/// A value that is a `{}`, for a value that holds one.",
                ty.path
            ));
            signature(&function, out);
            out.line("crossing::call(|cx| {");
            out.line("crossing::ready(out)?;");
            let taken = if ty.hold == Hold::Shared {
                let own = format!("crossing::held({name}, \"{name}\")?.clone()");
                format!("Share::<{}, _>({own})", ty.number)
            } else if ty.clone {
                format!("crossing::held({name}, \"{name}\")?.clone()")
            } else {
                format!(
                    "crossing::spent({name}, \"{name}\", \"{}\")?",
                    function.name
                )
            };
            out.line(&format!("crossing::hand(out, {taken}, cx);"));
            out.line("Ok(())");
            out.line("})");
        }
        out.line("}");
    }
}

fn doc(what: &str, doc: &[String], out: &mut Out) {
    out.line(&format!("/// {what}."));
    let said = said(doc);
    if !said.is_empty() {
        out.line("///");
        out.lines("/// ", &said);
    }
}

fn signature(function: &Function, out: &mut Out) {
    out.line("///");
    out.line("/// # Safety");
    out.line("///");
    out.line("/// As [`crate::projected`] says of every call in it.");
    out.line("#[no_mangle]");
    let parameters = function.parameters.iter();
    let parameters: Vec<String> = parameters
        .map(|(name, kind)| format!("{name}: {}", kind.rust()))
        .collect();
    let result = match function.result.rust() {
        none if none.is_empty() => none,
        some => format!(" -> {some}"),
    };
    out.line(&format!(
        "pub unsafe extern \"C\" fn {}({}){result} {{",
        function.name,
        parameters.join(", ")
    ));
}

/// The call that hands over the facade's default of a type.
fn default(ty: &Type, out: &mut Out) {
    let Some(function) = declared_default(ty) else {
        return;
    };
    out.line("");
    out.line(&format!(
        "/// The facade's default of `{}`, to set the fields of.",
        ty.path
    ));
    signature(&function, out);
    out.line("crossing::call(|cx| {");
    out.line("crossing::ready(out)?;");
    out.line(&format!(
        "crossing::hand(out, <{}>::default(), cx);",
        ty.rust()
    ));
    out.line("Ok(())");
    out.line("})");
    out.line("}");
}

/// The lines that make an argument what the facade takes, and what is
/// written for it in the call.
fn argument(
    name: &str,
    is: &Is,
    how: Taken,
    (make, lend): (&str, &str),
    by: &str,
    plan: &Plan,
) -> (String, String) {
    let own = safe(name, RESERVED);
    let (of, optional) = match is {
        Is::Option(of) => (&**of, true),
        is => (is, false),
    };
    if how == Taken::Called {
        let line = format!("let {own} = crossing::host({own}, {name}_ctx, \"{name}\")?;");
        return (line, closure(lend, &own, is));
    }
    if how == Taken::Kept {
        let line = format!("let {own} = {own}.there(\"{name}\")?;");
        return (line, closure(lend, &own, is));
    }
    let lent = lend.replace("{}", &own);
    let changes = if how == Taken::Changed { "mut " } else { "" };
    let line = match carried(of, plan) {
        Carried::Object(_) => {
            let door = match how {
                Taken::Held => "changed",
                Taken::Spent if !has_clone(of, plan) => "spent",
                _ => "held",
            };
            let door = if optional { format!("{door}_or_none") } else { door.to_string() };
            let by = if door.starts_with("spent") { format!(", \"{by}\"") } else { String::new() };
            let clone = match (how, has_clone(of, plan), optional) {
                (Taken::Spent, true, true) => ".cloned()",
                (Taken::Spent, true, false) => ".clone()",
                _ => "",
            };
            format!("let {own} = crossing::{door}({own}, \"{name}\"{by})?{clone};")
        }
        Carried::Plain(_) => {
            let node = match of {
                Is::Bool => format!("Node::Bool({own} != 0)"),
                Is::Int(64) => format!("Node::Int({own})"),
                Is::Int(_) => format!("Node::Int(i64::from({own}))"),
                Is::Real => format!("Node::Real({own})"),
                Is::Type(path) => format!("crossing::arm({}, {own})", plan.of(path).number),
                Is::Uint(64) | Is::Size => format!("Node::Uint({own})"),
                _ => format!("Node::Uint(u64::from({own}))"),
            };
            let node = if optional {
                format!("if has_{name} == 0 {{ Node::Nothing }} else {{ {node} }}")
            } else {
                node
            };
            format!(
                "let {own} = {node};\nlet {changes}{own}: {make} = crossing::made(&{own}, \"{name}\", cx)?;"
            )
        }
        Carried::Text => {
            let found = format!("crossing::text({own}, \"{name}\")?");
            if optional && make.contains("&str") {
                format!("let {own}: {make} = {found};")
            } else if optional {
                format!("let {own}: {make} = {found}.map(Into::into);")
            } else {
                format!("let {changes}{own}: {make} = crossing::there({found}, \"{name}\")?.into();")
            }
        }
        Carried::Bytes => {
            let found = format!("crossing::bytes({own}, {name}_len)");
            // A name (7.3.5) is a number of the table the call's names are in.
            let is_name = make.ends_with("tinker_pdf::Name") || make.ends_with("<tinker_pdf::Name>");
            if is_name && optional {
                format!("let {own}: {make} = {found}.map(|own| cx.named(own));")
            } else if is_name {
                format!("let {own}: {make} = cx.named(crossing::there({found}, \"{name}\")?);")
            } else if make.trim_start_matches("Option<").starts_with('[') {
                // So many of them and no other number, which the host may have wrong.
                let node = if optional {
                    format!("{found}.map_or(Node::Nothing, |own| Node::Bytes(own.to_vec()))")
                } else {
                    format!("Node::Bytes(crossing::there({found}, \"{name}\")?.to_vec())")
                };
                format!(
                    "let {own} = {node};\nlet {changes}{own}: {make} = crossing::made(&{own}, \"{name}\", cx)?;"
                )
            } else if optional {
                format!("let {own}: {make} = {found}.map(|own| own.to_vec().into());")
            } else {
                format!(
                    "let {changes}{own}: {make} = crossing::there({found}, \"{name}\")?.to_vec().into();"
                )
            }
        }
        Carried::Value(_) if optional => format!(
            "let {own}: {make} = match {own}.as_ref() {{ Some(own) => Some(crossing::made(&own.0, \"{name}\", cx)?), None => None }};"
        ),
        Carried::Value(_) => {
            format!(
                "let {changes}{own}: {make} = crossing::made(crossing::given({own}, \"{name}\")?, \"{name}\", cx)?;"
            )
        }
    };
    (line, lent)
}

/// What hands the answer `{}` over, a name (7.3.5) where the call `spells`
/// one.
fn handed(is: &Is, spells: bool, plan: &Plan) -> String {
    let (of, optional) = match is {
        Is::Option(of) => (&**of, true),
        is => (is, false),
    };
    if *of == Is::Nothing {
        return "{};".to_string();
    }
    match carried(of, plan) {
        Carried::Plain(_) => {
            let is_arm = matches!(of, Is::Type(_));
            match (is_arm, optional) {
                (true, true) => {
                    "crossing::hand_option(has_out, out, {}.map(|one| crossing::arm_of(one, cx)));"
                }
                (true, false) => "*out = crossing::arm_of({}, cx);",
                (false, true) => "crossing::hand_option(has_out, out, {}.map(crossing::plain));",
                (false, false) => "*out = crossing::plain({});",
            }
            .to_string()
        }
        Carried::Text if optional => {
            "crossing::hand_text(out, out_len, {}.map(|own| own.to_string()));".to_string()
        }
        Carried::Text => "crossing::hand_text(out, out_len, Some({}.to_string()));".to_string(),
        Carried::Bytes if spells && optional => {
            "crossing::hand_bytes(out, {}.map(|own| cx.spelled(own)));".to_string()
        }
        Carried::Bytes if spells => "crossing::hand_bytes(out, Some(cx.spelled({})));".to_string(),
        Carried::Bytes if optional => {
            "crossing::hand_bytes(out, {}.map(|own| own.to_vec()));".to_string()
        }
        Carried::Bytes => "crossing::hand_bytes(out, Some({}.to_vec()));".to_string(),
        Carried::Value(_) => "crossing::hand(out, {}, cx);".to_string(),
        Carried::Object(_) if optional => "crossing::hand_object(out, {});".to_string(),
        Carried::Object(_) => "crossing::hand_object(out, Some({}));".to_string(),
    }
}

fn write_call(call: &Call, plan: &Plan, out: &mut Out) {
    let function = declared_call(call, plan);
    let mut lines = Vec::new();
    let mut lent = Vec::new();
    let mut objects: Vec<(String, String, bool)> = Vec::new();
    let mut take = |name: &str, is: &Is, how: Taken, made: (&str, &str)| {
        let (line, own) = argument(name, is, how, made, &function.name, plan);
        lines.push((safe(name, RESERVED), vec![line]));
        lent.push(own);
        let of = match is {
            Is::Option(of) => of,
            is => is,
        };
        if let Carried::Object(kind) = carried(of, plan) {
            let kept = how == Taken::Lent || (how == Taken::Spent && has_clone(of, plan));
            objects.push((safe(name, RESERVED), kind, !kept));
        }
    };
    if let Some((name, is, how)) = receiver(call, plan) {
        let make = match &is {
            Is::Type(path) => made_as(plan.of(path)),
            _ => String::new(),
        };
        take(&name, &is, how, (&make, lend_receiver(call, how)));
    }
    for arg in &call.args {
        take(&arg.name, &arg.is, arg.taken, (&arg.make, &arg.lend));
    }
    out.line("");
    doc(&format!("`{}`", call.path), &call.doc, out);
    signature(&function, out);
    // One handle handed in twice where a call changes it would be two of what
    // may only be one.
    let mut twice = Vec::new();
    for (at, (name, kind, changes)) in objects.iter().enumerate() {
        for (other, other_kind, other_changes) in &objects[at + 1..] {
            if kind == other_kind && (*changes || *other_changes) {
                twice.push(format!(
                    "crossing::apart({name}, {other}, \"{name}\", \"{other}\")?;"
                ));
            }
        }
    }
    let changed: Vec<String> = changed(call, plan);
    let own = answered(call, &lent, &changed, "crossing::refused(error, cx)", "{}");
    let functions = call.args.iter().filter(|arg| arg.taken == Taken::Called);
    let functions: Vec<String> = functions.map(|arg| safe(&arg.name, RESERVED)).collect();
    let (before, answer) = settled(&functions, own);
    let hand = handed(&call.answer, call.spells, plan).replace("{}", &answer);
    let hand = if call.answer == Is::Nothing {
        Vec::new()
    } else {
        vec![hand]
    };
    let whole = [arranged(call, lines), before, hand].concat();
    let uses = |line: &String| line.contains("cx)") || line.contains("cx.");
    let uses = whole.iter().any(uses);
    // It is let go of whatever comes of the call.
    for arg in call.args.iter().filter(|arg| arg.taken == Taken::Kept) {
        let (own, name) = (safe(&arg.name, RESERVED), &arg.name);
        out.line(&format!(
            "let {own} = crossing::kept({own}, {name}_ctx, {name}_free);"
        ));
    }
    out.line(if uses {
        "crossing::call(|cx| {"
    } else {
        "crossing::call(|_| {"
    });
    for (name, kind) in &function.parameters {
        if matches!(kind, Kind::OutNumber(_) | Kind::OutPointer(_)) {
            out.line(&format!("crossing::ready({name})?;"));
        }
    }
    for line in twice.into_iter().chain(whole) {
        out.line(&line);
    }
    out.line("Ok(())");
    out.line("})");
    out.line("}");
}

/// The names of the values a call changes, which it hands back.
fn changed(call: &Call, plan: &Plan) -> Vec<String> {
    let own = receiver(call, plan).filter(|(_, _, how)| *how == Taken::Changed);
    let own = own.map(|(name, _, _)| safe(&name, RESERVED));
    let args = call.args.iter().filter(|arg| arg.taken == Taken::Changed);
    own.into_iter()
        .chain(args.map(|arg| safe(&arg.name, RESERVED)))
        .collect()
}

fn write_constant(constant: &Constant, plan: &Plan, out: &mut Out) {
    out.line("");
    doc(&format!("`{}`", constant.path), &constant.doc, out);
    let function = declared_constant(constant, plan);
    signature(&function, out);
    let path = format!("tinker_pdf::{}", constant.path);
    match carried(&constant.is, plan) {
        Carried::Plain(_) => {
            let one = match constant.is {
                Is::Size => format!("{path} as u64"),
                Is::Bool => format!("c_int::from({path})"),
                Is::Char => format!("u32::from({path})"),
                Is::Type(_) => format!("crossing::arm_of({path}, &Cx::new())"),
                _ => path,
            };
            out.line(&one);
        }
        Carried::Text | Carried::Bytes => {
            out.line(&format!("crossing::lent({path}.as_ref(), len).cast()"))
        }
        Carried::Value(_) | Carried::Object(_) => {
            out.line("crossing::call(|cx| {");
            out.line("crossing::ready(out)?;");
            out.line(&format!("crossing::hand(out, {path}, cx);"));
            out.line("Ok(())");
            out.line("})");
        }
    }
    out.line("}");
}

// ---- the typed readers --------------------------------------------------------

fn header(plan: &Plan) -> String {
    let mut out = Out::new(&format!("/* {GENERATED} */"));
    out.line("");
    out.line("/*");
    out.line(" * The facade's values by their fields: each of its types has a name of its own");
    out.line(" * for TpdfValue, and here a function a field to read it and one to make it.");
    out.line(" * They are over tinker_pdf.h's tpdf_value_* calls and export nothing.");
    out.line(" *");
    out.line(" * What is read out of a value is borrowed until the value is freed, and");
    out.line(" * nothing where the field is absent or another arm's: null, or 0. Text is not");
    out.line(" * null-terminated: its length is written beside it.");
    out.line(" *");
    out.line(" * What is handed to a function here that makes or sets is taken by it.");
    out.line(" */");
    out.line("");
    out.line("#ifndef TINKER_PDF_VALUES_H");
    out.line("#define TINKER_PDF_VALUES_H");
    out.line("");
    out.line("#include <string.h>");
    out.line("");
    out.line("#include \"tinker_pdf.h\"");
    out.line("");
    out.line("#ifdef __cplusplus");
    out.line("extern \"C\" {");
    out.line("#endif");
    let mut types: Vec<&Type> = plan.types.values().collect();
    types.sort_by_key(|ty| ty.number);
    out.line("");
    out.line("/* The number of each type, which tpdf_value_type answers. */");
    out.line("typedef enum TpdfTypeNumber {");
    for ty in &types {
        let name = prefix(ty).to_uppercase();
        out.line(&format!("  TPDF_TYPE_{name} = {},", ty.number));
    }
    out.line("} TpdfTypeNumber;");
    // cbindgen names a type where a call does.
    let functions = plan.areas.iter().flat_map(|area| declared(area, plan));
    let kinds = functions.flat_map(|function| function.parameters);
    let named: BTreeSet<String> = kinds
        .filter_map(|(_, kind)| match kind {
            Kind::Handle(of) | Kind::Changed(of) | Kind::OutPointer(of) => Some(of),
            _ => None,
        })
        .collect();
    let by_hand = |ty: &Type| ty.is_carried(Side::C);
    let others = types.iter().filter(|ty| ty.is_record() && !by_hand(ty));
    let others: Vec<String> = others.map(|ty| c_type(ty)).collect();
    let others = others.iter().filter(|own| !named.contains(*own));
    let others: Vec<&String> = others.collect();
    if !others.is_empty() {
        out.line("");
        out.line("/* The types that cross inside others alone. */");
        for own in others {
            out.line(&format!("typedef TpdfValue {own};"));
        }
    }
    let types = types.into_iter();
    for ty in types.filter(|ty| ty.is_record() || !by_hand(ty)) {
        read_type(ty, plan, &mut out);
    }
    out.line("");
    out.line("#ifdef __cplusplus");
    out.line("}  /* extern \"C\" */");
    out.line("#endif");
    out.line("");
    out.line("#endif  /* TINKER_PDF_VALUES_H */");
    out.end()
}

/// What stands in a comment, which must not end it.
fn comment(text: &str) -> String {
    text.replace("*/", "* /").replace("/*", "/ *")
}

fn read_type(ty: &Type, plan: &Plan, out: &mut Out) {
    let own = c_type(ty);
    let name = prefix(ty);
    let upper = name.to_uppercase();
    let title = |out: &mut Out| {
        out.line("");
        let mut lines = vec![format!("{}.", ty.path)];
        lines.extend(said(&ty.doc));
        out.line(&format!("/* ---- {} */", comment(&lines.join("\n * "))));
    };
    match &ty.shape {
        Shape::Object => {}
        Shape::Plain(arms) | Shape::Arms(arms) => {
            title(out);
            out.line("");
            let kind = format!("{own}{}", ty.arms);
            out.line(&format!("typedef enum {kind} {{"));
            for arm in arms {
                let what = said(&arm.doc).join(" ");
                if !what.is_empty() {
                    out.line(&format!("  /* {} */", comment(&what)));
                }
                out.line(&format!(
                    "  TPDF_{upper}_{} = {},",
                    snake(&arm.name).to_uppercase(),
                    arm.number
                ));
            }
            out.line(&format!("}} {kind};"));
            if matches!(ty.shape, Shape::Plain(_)) {
                return;
            }
            out.line("");
            out.line(&format!(
                "static inline {kind} {}(const {own} *of) {{ return ({kind})tpdf_value_arm(of); }}",
                inline(ty, Inline::Kind, plan)
            ));
            for arm in arms {
                let arm_name = snake(&arm.name);
                for field in &arm.fields {
                    let only = Some(format!("TPDF_{upper}_{}", arm_name.to_uppercase()));
                    let reader = inline(ty, Inline::Read(Some(arm), field), plan);
                    read_field(&reader, &own, field, only, plan, out);
                }
                if ty.made {
                    make(
                        &inline(ty, Inline::New(Some(arm)), plan),
                        &own,
                        (ty.number, arm.number),
                        &arm.fields,
                        plan,
                        out,
                    );
                }
            }
        }
        Shape::Struct(_, fields) => {
            title(out);
            for field in fields {
                let reader = inline(ty, Inline::Read(None, field), plan);
                read_field(&reader, &own, field, None, plan, out);
            }
            if ty.made && !ty.open {
                make(
                    &inline(ty, Inline::New(None), plan),
                    &own,
                    (ty.number, 0),
                    fields,
                    plan,
                    out,
                );
            }
            if ty.made {
                for field in fields {
                    let setter = inline(ty, Inline::Set(field), plan);
                    let (args, node) = maker(field, plan);
                    out.line(&format!(
                        "static inline void {setter}({own} *of, {args}) {{ tpdf_value_set(of, {}, {node}); }}",
                        field.place
                    ));
                }
            }
        }
        Shape::Wraps(whole) => {
            title(out);
            let field = whole.field();
            let reader = inline(ty, Inline::Whole, plan);
            read_field(&reader, &own, &field, None, plan, out);
            make(
                &inline(ty, Inline::New(None), plan),
                &own,
                (ty.number, 0),
                &[field],
                plan,
                out,
            );
        }
    }
}

/// A function that reads one field, of the arm `only` alone where it is one's.
fn read_field(
    name: &str,
    own: &str,
    field: &Field,
    only: Option<String>,
    plan: &Plan,
    out: &mut Out,
) {
    let node = match only {
        Some(arm) => format!(
            "(tpdf_value_arm(of) == {arm} ? tpdf_value_at(of, {}) : NULL)",
            field.place
        ),
        None => format!("tpdf_value_at(of, {})", field.place),
    };
    let what = said(&field.doc).join(" ");
    out.line("");
    if !what.is_empty() {
        out.line(&format!("/* {} */", comment(&what)));
    }
    let (of, optional) = match &field.is {
        Is::Option(of) => (&**of, true),
        is => (is, false),
    };
    let line = match carried(of, plan) {
        Carried::Text => format!(
            "static inline const char *{name}(const {own} *of, size_t *len) {{ return tpdf_value_text({node}, len); }}"
        ),
        Carried::Bytes => format!(
            "static inline const uint8_t *{name}(const {own} *of, size_t *len) {{ return tpdf_value_bytes({node}, len); }}"
        ),
        Carried::Value(kind) => {
            // Nothing is no value, as it is where a call hands one over.
            let found = if optional {
                format!("const TpdfValue *found = {node}; return tpdf_value_kind(found) == TPDF_VALUE_KIND_NOTHING ? NULL : found;")
            } else {
                format!("return {node};")
            };
            format!("static inline const {kind} *{name}(const {own} *of) {{ {found} }}")
        }
        // The node it stands in, whose object `tpdf_<type>_take` takes out.
        Carried::Object(_) => {
            format!("static inline const TpdfValue *{name}(const {own} *of) {{ return {node}; }}")
        }
        Carried::Plain(kind) => {
            let (c, read) = plain(kind, of);
            if optional {
                format!(
                    "static inline int {name}(const {own} *of, {c} *out) {{ const TpdfValue *found = {node}; if (tpdf_value_kind(found) == TPDF_VALUE_KIND_NOTHING) return 0; *out = ({c}){read}(found); return 1; }}"
                )
            } else {
                format!("static inline {c} {name}(const {own} *of) {{ return ({c}){read}({node}); }}")
            }
        }
    };
    out.line(&line);
}

/// A number's C type and the call that reads it.
fn plain(kind: &str, is: &Is) -> (&'static str, &'static str) {
    let c = match kind {
        "c_int" => "int",
        "i8" => "int8_t",
        "i16" => "int16_t",
        "i32" => "int32_t",
        "i64" => "int64_t",
        "u8" => "uint8_t",
        "u16" => "uint16_t",
        "u32" => "uint32_t",
        "u64" => "uint64_t",
        _ => "double",
    };
    let read = match is {
        Is::Bool => "tpdf_value_bool",
        Is::Int(_) => "tpdf_value_int",
        Is::Real => "tpdf_value_real",
        Is::Type(_) => "tpdf_value_arm",
        _ => "tpdf_value_uint",
    };
    (c, read)
}

/// The parameters that make a field, and the node made of them. What the
/// field is of is called `of` beside them.
fn maker(field: &Field, plan: &Plan) -> (String, String) {
    let name = safe(&safe(&field.name, RESERVED), &["of"]);
    let (of, optional) = match &field.is {
        Is::Option(of) => (&**of, true),
        is => (is, false),
    };
    match carried(of, plan) {
        Carried::Text => (
            format!("const char *{name}"),
            if optional {
                format!("({name} ? tpdf_value_new_text({name}, strlen({name})) : NULL)")
            } else {
                format!("tpdf_value_new_text({name}, strlen({name}))")
            },
        ),
        Carried::Bytes => (
            format!("const uint8_t *{name}, size_t {}_len", field.name),
            if optional {
                format!(
                    "({name} ? tpdf_value_new_bytes({name}, {}_len) : NULL)",
                    field.name
                )
            } else {
                format!("tpdf_value_new_bytes({name}, {}_len)", field.name)
            },
        ),
        Carried::Value(kind) => (format!("{kind} *{name}"), name),
        Carried::Object(_) => (format!("TpdfValue *{name}"), name),
        Carried::Plain(kind) => {
            let (c, _) = plain(kind, of);
            let node = match of {
                Is::Bool => format!("tpdf_value_new_bool({name})"),
                Is::Int(_) => format!("tpdf_value_new_int({name})"),
                Is::Real => format!("tpdf_value_new_real({name})"),
                Is::Type(path) => format!(
                    "tpdf_value_new_arm({}, (uint16_t){name})",
                    plan.of(path).number
                ),
                _ => format!("tpdf_value_new_uint({name})"),
            };
            if optional {
                (
                    format!("int has_{}, {c} {name}", field.name),
                    format!("(has_{} ? {node} : NULL)", field.name),
                )
            } else {
                (format!("{c} {name}"), node)
            }
        }
    }
}

fn make(
    name: &str,
    own: &str,
    (number, arm): (u16, u16),
    fields: &[Field],
    plan: &Plan,
    out: &mut Out,
) {
    let all: Vec<(String, String)> = fields.iter().map(|field| maker(field, plan)).collect();
    let args: Vec<&str> = all.iter().map(|(args, _)| args.as_str()).collect();
    let args = if args.is_empty() {
        "void".to_string()
    } else {
        args.join(", ")
    };
    out.line("");
    out.line(&format!("static inline {own} *{name}({args}) {{"));
    out.line(&format!(
        "  {own} *of = tpdf_value_new_record({number}, {arm});"
    ));
    for (_, node) in &all {
        out.line(&format!("  tpdf_value_push(of, {node});"));
    }
    out.line("  return of;");
    out.line("}");
}

//! The C ABI's leg: a C program over the two headers, which a C compiler has
//! the readers of `tinker_pdf_values.h` from too.

use std::collections::BTreeMap;

use super::{function, object, quoted, real, speak, Speaks};
use crate::projection::emit::c::{
    c_type, function as c_function, inline, prefix, read_of, receiver, Inline, Read,
};
use crate::projection::emit::{Out, GENERATED};
use crate::projection::plan::{snake, Is, Plan, Shape, Taken, Type};
use crate::projection::script::{Expr, Rest, Script, What};

pub const FILE: &str = "crates/tinker-pdf-ffi/parity/projected.c";

struct C<'a> {
    plan: &'a Plan,
    out: Out,
    depth: usize,
    /// How many names were made so far for what a call answers.
    made: usize,
    /// What the scripts need of each live object's type beside its calls, by
    /// its name: a function of the program's own.
    helpers: BTreeMap<String, String>,
}

pub fn write(plan: &Plan, scripts: &[Script<'_>]) -> String {
    let mut own = C {
        plan,
        out: Out::new(&format!("/* {GENERATED} */")),
        depth: 0,
        made: 0,
        helpers: BTreeMap::new(),
    };
    for script in scripts {
        speak(&mut own, script);
    }
    let scripts_out = std::mem::replace(&mut own.out, Out::new(&format!("/* {GENERATED} */")));
    own.out.line("");
    own.out.line("#include \"harness.h\"");
    for helper in own.helpers.values() {
        own.out.line("");
        own.out.line(helper);
    }
    let text = scripts_out.end();
    // Its first line is the one the file begins with.
    for line in text.lines().skip(1) {
        own.out.line(line);
    }
    own.out.line("");
    own.out.line("const Script SCRIPTS[] = {");
    for script in scripts {
        own.out.line(&format!(
            "  {{\"{}\", {}}},",
            script.name,
            function(&script.name)
        ));
    }
    own.out.line("  {NULL, NULL},");
    own.out.line("};");
    own.out.end()
}

/// The live object a kind is or may be.
fn live<'a>(is: &Is, plan: &'a Plan) -> Option<&'a Type> {
    let inner = match is {
        Is::Option(inner) => inner,
        is => is,
    };
    match inner {
        Is::Type(path) => Some(plan.of(path)).filter(|ty| ty.is_object()),
        _ => None,
    }
}

/// The C type of an expression. A live object is its handle, null for one that
/// is not there.
fn of(is: &Is, plan: &Plan) -> String {
    if let Some(ty) = live(is, plan) {
        return format!("{} *", c_type(ty));
    }
    match read_of(is, plan) {
        Read::Number { c, .. } => c.to_string(),
        Read::Text => "Text".to_string(),
        Read::Bytes => "Bytes".to_string(),
        Read::Value => "const TpdfValue *".to_string(),
    }
}

impl C<'_> {
    fn line(&mut self, line: &str) {
        let before = "  ".repeat(self.depth);
        self.out.line(&format!("{before}{line}"));
    }

    fn name(&mut self) -> String {
        self.made += 1;
        format!("m{}", self.made)
    }

    /// The function that frees a handle of the type to the end of the program.
    fn frees(&mut self, ty: &Type) -> String {
        let (own, of) = (prefix(ty), c_type(ty));
        let name = format!("free_{own}");
        let text = format!("static void {name}(void *of) {{ tpdf_{own}_free(({of} *)of); }}");
        self.helpers.insert(name.clone(), text);
        name
    }

    /// The function that takes a handle of the type out of a node, null where
    /// it is nothing.
    fn takes(&mut self, ty: &Type) -> String {
        let (own, of) = (prefix(ty), c_type(ty));
        let free = self.frees(ty);
        let name = format!("take_{own}");
        // A script's value stays whole, where what it has can be copied.
        let from = if ty.clone {
            "keep(copy(value))"
        } else {
            "value"
        };
        let text = format!(
            "static {of} *{name}(const TpdfValue *value) {{\n  {of} *own = NULL;\n  if (is_there(value)) {{\n    check(tpdf_{own}_take({from}, 0, &own));\n    later(own, {free});\n  }}\n  return own;\n}}"
        );
        self.helpers.insert(name.clone(), text);
        name
    }

    /// The function that makes a value of a handle of the type.
    fn gives(&mut self, ty: &Type) -> String {
        let (own, of) = (prefix(ty), c_type(ty));
        let name = format!("value_{own}");
        let text = format!(
            "static TpdfValue *{name}({of} *of) {{\n  TpdfValue *own = NULL;\n  if (of != NULL) {{\n    check(tpdf_{own}_value(of, &own));\n  }}\n  return own;\n}}"
        );
        self.helpers.insert(name.clone(), text);
        name
    }

    /// What reads the node `node` as what it is.
    fn read(&mut self, is: &Is, node: &str) -> String {
        if let Some(ty) = live(is, self.plan) {
            let take = self.takes(ty);
            return format!("{take}({node})");
        }
        match read_of(is, self.plan) {
            Read::Number { c, read, .. } => format!("({c}){read}({node})"),
            Read::Text => format!("text_of({node})"),
            Read::Bytes => format!("bytes_of({node})"),
            Read::Value => node.to_string(),
        }
    }

    /// The expression as a node of its own, which what it is handed to takes.
    fn own(&mut self, expr: &Expr<'_>) -> String {
        if let Some(ty) = live(&expr.is, self.plan) {
            let own = self.expr(expr);
            let give = self.gives(ty);
            return format!("{give}({own})");
        }
        match &expr.what {
            What::None => "NULL".to_string(),
            What::Some(of) => self.own(of),
            What::List(all) | What::Tuple(all) => {
                let name = self.name();
                self.line(&format!("TpdfValue *{name} = tpdf_value_new_list();"));
                for one in all {
                    let one = self.own(one);
                    self.line(&format!("tpdf_value_push({name}, {one});"));
                }
                name
            }
            What::Struct(ty, set, Rest::None) => {
                let set: Vec<String> = set.iter().map(|(_, one)| self.own(one)).collect();
                self.record(ty.number, 0, &set)
            }
            What::Struct(ty, set, rest) => {
                let set: Vec<(u16, String)> = set
                    .iter()
                    .map(|(field, one)| (field.place, self.own(one)))
                    .collect();
                let of = rest.of().map(|one| self.own(one));
                let name = self.name();
                match of {
                    Some(of) => self.line(&format!("TpdfValue *{name} = {of};")),
                    None => {
                        self.line(&format!("TpdfValue *{name} = NULL;"));
                        self.line(&format!("check(tpdf_{}_default(&{name}));", prefix(ty)));
                    }
                }
                for (place, one) in set {
                    self.line(&format!("tpdf_value_set({name}, {place}, {one});"));
                }
                name
            }
            What::Arm(ty, at, set) => match &ty.shape {
                Shape::Arms(arms) => {
                    let set: Vec<String> = set.iter().map(|(_, one)| self.own(one)).collect();
                    self.record(ty.number, arms[*at].number, &set)
                }
                _ => {
                    let arm = arm(ty, *at);
                    format!("tpdf_value_new_arm({}, {arm})", ty.number)
                }
            },
            _ => {
                let one = self.expr(expr);
                match read_of(&expr.is, self.plan) {
                    Read::Number { new, .. } => match &expr.is {
                        Is::Type(path) => {
                            format!("{new}({}, (uint16_t){one})", self.plan.of(path).number)
                        }
                        _ => format!("{new}({one})"),
                    },
                    Read::Text => format!("new_text({one})"),
                    Read::Bytes => format!("new_bytes({one})"),
                    // What was made for this alone is what it takes.
                    Read::Value => match one.strip_prefix("keep(") {
                        Some(own) => own.trim_end_matches(')').to_string(),
                        None => format!("copy({one})"),
                    },
                }
            }
        }
    }

    fn record(&mut self, of: u16, arm: u16, set: &[String]) -> String {
        let name = self.name();
        self.line(&format!(
            "TpdfValue *{name} = tpdf_value_new_record({of}, {arm});"
        ));
        for one in set {
            self.line(&format!("tpdf_value_push({name}, {one});"));
        }
        name
    }

    /// The expression as its C type has it, what it needs written before it.
    fn expr(&mut self, expr: &Expr<'_>) -> String {
        if live(&expr.is, self.plan).is_some() {
            match &expr.what {
                What::None => return "NULL".to_string(),
                What::Some(of) | What::Held(of) => return self.expr(of),
                What::Field(of, field) => {
                    let own = self.expr(of);
                    return self.read(&expr.is, &format!("tpdf_value_at({own}, {})", field.place));
                }
                _ => {}
            }
        }
        match &expr.what {
            What::Var(name) => word(name),
            What::Bool(one) => i32::from(*one).to_string(),
            What::Int(one) if *one > i128::from(i64::MAX) => format!("UINT64_C({one})"),
            What::Int(one) if *one > i128::from(i32::MAX) => format!("INT64_C({one})"),
            What::Int(one) => one.to_string(),
            What::Real(one) => real(*one, odd),
            What::Char(one) => u32::from(*one).to_string(),
            What::Text(text) => {
                format!("text_from({}, {})", quoted(text, escape), text.len())
            }
            What::Bytes(bytes) => {
                let all: String = bytes.iter().map(|byte| format!("\\{byte:03o}")).collect();
                format!("bytes_from(\"{all}\", {})", bytes.len())
            }
            What::File(path) => format!("file(\"{path}\")"),
            What::Arm(ty, at, _) if matches!(ty.shape, Shape::Plain(_)) => arm(ty, *at),
            What::None
            | What::Some(_)
            | What::List(_)
            | What::Tuple(_)
            | What::Struct(..)
            | What::Arm(..) => {
                let own = self.own(expr);
                let name = self.name();
                self.line(&format!("const TpdfValue *{name} = keep({own});"));
                name
            }
            What::Field(of, field) => {
                let ty = match &of.is {
                    Is::Type(path) => self.plan.of(path),
                    _ => return String::new(),
                };
                let own = self.expr(of);
                let reader = inline(ty, Inline::Read(None, field), self.plan);
                match read_of(&field.is, self.plan) {
                    Read::Number { .. } => format!("{reader}({own})"),
                    Read::Text | Read::Bytes => {
                        let node = format!("tpdf_value_at({own}, {})", field.place);
                        self.read(&field.is, &node)
                    }
                    Read::Value => match field.is {
                        // An absent one is null where the reader has it.
                        Is::Option(_) => format!("tpdf_value_at({own}, {})", field.place),
                        _ => format!("{reader}({own})"),
                    },
                }
            }
            What::Part(of, at) => {
                let own = self.expr(of);
                self.read(&expr.is, &format!("tpdf_value_at({own}, {at})"))
            }
            What::Held(of) => {
                let own = self.expr(of);
                self.read(&expr.is, &format!("held({own})"))
            }
            What::Constant(constant) => {
                let name = format!("tpdf_{}", constant.name);
                match read_of(&constant.is, self.plan) {
                    Read::Number { .. } => format!("{name}()"),
                    Read::Text => {
                        let own = self.name();
                        self.line(&format!("Text {own};"));
                        self.line(&format!("{own}.data = {name}(&{own}.len);"));
                        own
                    }
                    Read::Bytes => {
                        let own = self.name();
                        self.line(&format!("Bytes {own};"));
                        self.line(&format!("{own}.data = {name}(&{own}.len);"));
                        own
                    }
                    Read::Value => {
                        let own = self.name();
                        self.line(&format!("TpdfValue *{own} = NULL;"));
                        self.line(&format!("check({name}(&{own}));"));
                        format!("keep({own})")
                    }
                }
            }
            What::Given(name, args) => {
                let args: Vec<String> = args.iter().map(|one| self.expr(one)).collect();
                format!("given_{name}({})", args.join(", "))
            }
            What::Call(..) => self.call(expr, "check"),
            What::Function(_, answer) => self.function(answer.as_deref()),
        }
    }

    /// A function that shows what it is called with and answers with `answer`,
    /// by its name.
    fn function(&mut self, answer: Option<&Expr<'_>>) -> String {
        let whole = std::mem::replace(&mut self.out, Out::new(""));
        let (depth, made) = (self.depth, self.made);
        (self.depth, self.made) = (1, 0);
        let own = answer.map_or("NULL".to_string(), |one| self.own(one));
        self.line(&format!("return {own};"));
        let body = std::mem::replace(&mut self.out, whole).end();
        (self.depth, self.made) = (depth, made);
        let name = format!("shown_{}", self.helpers.len());
        let text = format!(
            "static TpdfValue *{name}(void *ctx, const TpdfValue *args) {{\n  (void)ctx;\n  show_all(args);\n{}}}",
            body.trim_start_matches('\n')
        );
        self.helpers.insert(name.clone(), text);
        name
    }

    /// A call, whose status goes to the harness's `judge`, and what stands for
    /// its answer.
    fn call(&mut self, expr: &Expr<'_>, judge: &str) -> String {
        match &expr.what {
            What::Call(call, on, args) => {
                let mut handed = Vec::new();
                let taken = receiver(call, self.plan).map(|(_, _, how)| how);
                let on = on.iter().map(|on| (&**on, taken.unwrap_or(Taken::Made)));
                let args = args.iter().zip(call.args.iter().map(|arg| arg.taken));
                for (one, how) in on.chain(args) {
                    handed.extend(self.hand(one, how));
                }
                let name = self.name();
                let (inner, optional) = match &call.answer {
                    Is::Option(of) => (&**of, true),
                    is => (is, false),
                };
                let mut after = name.clone();
                if let Some(ty) = live(inner, self.plan) {
                    self.line(&format!("{} *{name} = NULL;", c_type(ty)));
                    handed.push(format!("&{name}"));
                    let own = c_function(call, self.plan);
                    self.line(&format!("{judge}({own}({}));", handed.join(", ")));
                    let free = self.frees(ty);
                    self.line(&format!("later({name}, {free});"));
                    return name;
                }
                match read_of(inner, self.plan) {
                    _ if *inner == Is::Nothing => after = "NULL".to_string(),
                    Read::Number { c, new, .. } if optional => {
                        self.line(&format!("int has_{name} = 0;"));
                        self.line(&format!("{c} {name} = 0;"));
                        handed.push(format!("&has_{name}"));
                        handed.push(format!("&{name}"));
                        let node = match inner {
                            Is::Type(path) => {
                                format!("{new}({}, (uint16_t){name})", self.plan.of(path).number)
                            }
                            _ => format!("{new}({name})"),
                        };
                        after = format!("keep(has_{name} ? {node} : tpdf_value_new_nothing())");
                    }
                    Read::Number { c, .. } => {
                        self.line(&format!("{c} {name} = 0;"));
                        handed.push(format!("&{name}"));
                    }
                    Read::Text => {
                        self.line(&format!("char *{name} = NULL;"));
                        self.line(&format!("size_t {name}_len = 0;"));
                        handed.push(format!("&{name}"));
                        handed.push(format!("&{name}_len"));
                        after = if optional {
                            format!("keep(string({name}, {name}_len))")
                        } else {
                            format!("text_of(keep(string({name}, {name}_len)))")
                        };
                    }
                    Read::Bytes => {
                        self.line(&format!("struct TpdfBuffer *{name} = NULL;"));
                        handed.push(format!("&{name}"));
                        after = if optional {
                            format!("keep(buffer({name}))")
                        } else {
                            format!("bytes_of(keep(buffer({name})))")
                        };
                    }
                    Read::Value => {
                        self.line(&format!("TpdfValue *{name} = NULL;"));
                        handed.push(format!("&{name}"));
                        after = format!("keep({name})");
                    }
                }
                let own = c_function(call, self.plan);
                self.line(&format!("{judge}({own}({}));", handed.join(", ")));
                after
            }
            _ => String::new(),
        }
    }

    /// How an argument is handed over: a value, or what a number that may be
    /// left out is.
    fn hand(&mut self, expr: &Expr<'_>, how: Taken) -> Vec<String> {
        if let What::Function(..) = &expr.what {
            let mut own = vec![self.expr(expr), "NULL".to_string()];
            if how == Taken::Kept {
                own.push("NULL".to_string());
            }
            return own;
        }
        let (inner, optional) = match &expr.is {
            Is::Option(of) => (&**of, true),
            is => (is, false),
        };
        if live(inner, self.plan).is_some() {
            return vec![self.expr(expr)];
        }
        if !optional {
            let own = self.expr(expr);
            return match read_of(inner, self.plan) {
                Read::Bytes => {
                    let name = self.name();
                    self.line(&format!("Bytes {name} = {own};"));
                    vec![format!("{name}.data"), format!("{name}.len")]
                }
                Read::Text => vec![format!("c_text({own})")],
                _ => vec![own],
            };
        }
        // What is there is written as itself, and as nothing where not.
        let own = match &expr.what {
            What::None => "keep(tpdf_value_new_nothing())".to_string(),
            What::Some(of) => {
                let own = self.own(of);
                format!("keep({own})")
            }
            _ => self.expr(expr),
        };
        let name = self.name();
        self.line(&format!("const TpdfValue *{name} = {own};"));
        match read_of(inner, self.plan) {
            Read::Number { c, read, .. } => {
                vec![format!("is_there({name})"), format!("({c}){read}({name})")]
            }
            Read::Text => vec![format!(
                "(is_there({name}) ? c_text(text_of({name})) : NULL)"
            )],
            Read::Bytes => vec![
                format!("(is_there({name}) ? bytes_of({name}).data : NULL)"),
                format!("bytes_of({name}).len"),
            ],
            Read::Value => vec![format!("(is_there({name}) ? {name} : NULL)")],
        }
    }
}

/// An arm's name in the header.
fn arm(ty: &Type, at: usize) -> String {
    let (Shape::Plain(arms) | Shape::Arms(arms)) = &ty.shape else {
        return String::new();
    };
    format!(
        "TPDF_{}_{}",
        prefix(ty).to_uppercase(),
        snake(&arms[at].name).to_uppercase()
    )
}

fn odd(one: f64) -> String {
    if one.is_nan() {
        "NAN".to_string()
    } else if one > 0.0 {
        "INFINITY".to_string()
    } else {
        "-INFINITY".to_string()
    }
}

/// Each byte in octal, which ends after three digits where a hexadecimal one
/// goes on.
fn escape(letter: char) -> String {
    let mut bytes = [0; 4];
    let bytes = letter.encode_utf8(&mut bytes).as_bytes();
    bytes.iter().map(|byte| format!("\\{byte:03o}")).collect()
}

/// A variable's name, none of which is a word of C's or the harness's.
fn word(name: &str) -> String {
    format!("the_{name}")
}

impl Speaks for C<'_> {
    fn begin(&mut self, script: &Script<'_>) {
        self.out.line("");
        self.out
            .line(&format!("static void {}(void) {{", function(&script.name)));
        (self.depth, self.made) = (1, 0);
    }

    fn end(&mut self) {
        self.out.line("}");
    }

    fn bind(&mut self, name: &str, expr: &Expr<'_>) {
        let own = self.expr(expr);
        let kind = of(&expr.is, self.plan);
        let space = if kind.ends_with('*') { "" } else { " " };
        self.line(&format!("{kind}{space}{} = {own};", word(name)));
        self.line(&format!("(void){};", word(name)));
    }

    fn show(&mut self, expr: &Expr<'_>) {
        if let Some(number) = object(expr, self.plan) {
            self.run(expr);
            self.line(&format!("show_object({number});"));
            return;
        }
        if expr.is == Is::Nothing {
            self.run(expr);
            self.line("show_object(0);");
            return;
        }
        // One that may be left out is null where it is.
        if let Some(number) = live(&expr.is, self.plan).map(|ty| ty.number) {
            let own = self.expr(expr);
            self.line(&format!("show_object({own} == NULL ? 0 : {number});"));
            return;
        }
        let line = match read_of(&expr.is, self.plan) {
            Read::Value => format!("show({});", self.expr(expr)),
            _ => format!("show(keep({}));", self.own(expr)),
        };
        self.line(&line);
    }

    fn run(&mut self, expr: &Expr<'_>) {
        let own = self.expr(expr);
        self.line(&format!("(void){own};"));
    }

    fn fails(&mut self, expr: &Expr<'_>, _: &Is) {
        let own = self.call(expr, "refused");
        self.line(&format!("(void){own};"));
    }

    fn tries(&mut self, expr: &Expr<'_>, _: &Is) {
        self.made += 1;
        let went = format!("went{}", self.made);
        let own = self.call(expr, &format!("int {went} = went"));
        self.line(&format!("if ({went}) {{"));
        self.depth += 1;
        if expr.is == Is::Nothing {
            self.line("show_object(0);");
        } else {
            let made = format!("made{}", self.made);
            let kind = of(&expr.is, self.plan);
            let space = if kind.ends_with('*') { "" } else { " " };
            self.line(&format!("{kind}{space}{} = {own};", word(&made)));
            self.show(&Expr {
                is: expr.is.clone(),
                what: What::Var(made),
            });
        }
        self.close();
    }

    fn each(&mut self, name: &str, expr: &Expr<'_>) {
        let list = self.expr(expr);
        let own = self.name();
        self.line(&format!("const TpdfValue *{own} = {list};"));
        self.line(&format!(
            "for (size_t at_{own} = 0; at_{own} < tpdf_value_count({own}); at_{own}++) {{"
        ));
        self.depth += 1;
        let inner = match &expr.is {
            Is::List(of) => (**of).clone(),
            _ => return,
        };
        let one = self.read(&inner, &format!("tpdf_value_at({own}, at_{own})"));
        let kind = of(&inner, self.plan);
        let space = if kind.ends_with('*') { "" } else { " " };
        self.line(&format!("{kind}{space}{} = {one};", word(name)));
        self.line(&format!("(void){};", word(name)));
    }

    fn with(&mut self, name: &str, expr: &Expr<'_>) {
        let optional = self.expr(expr);
        let own = self.name();
        if live(&expr.is, self.plan).is_some() {
            let kind = of(&expr.is, self.plan);
            self.line(&format!("{kind}{own} = {optional};"));
            self.line(&format!("if ({own} != NULL) {{"));
            self.depth += 1;
            self.line(&format!("{kind}{} = {own};", word(name)));
            self.line(&format!("(void){};", word(name)));
            return;
        }
        self.line(&format!("const TpdfValue *{own} = {optional};"));
        self.line(&format!("if (is_there({own})) {{"));
        self.depth += 1;
        let inner = match &expr.is {
            Is::Option(of) => (**of).clone(),
            _ => return,
        };
        let one = self.read(&inner, &own);
        let kind = of(&inner, self.plan);
        let space = if kind.ends_with('*') { "" } else { " " };
        self.line(&format!("{kind}{space}{} = {one};", word(name)));
        self.line(&format!("(void){};", word(name)));
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }
}

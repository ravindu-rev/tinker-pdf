//! A document as JSON ([`tinker_pdf::json_form`]), read back by a reader of JSON that is written
//! here and held to the document, object by object and entry by entry: every committed document,
//! whole and damaged, and one that has every kind of value there is.

use std::collections::BTreeMap;
use std::fmt::Write;

use tinker_pdf::json_form::{to_json, JsonFormError, JSON_FORM_VERSION, MAX_JSON_MULTIPLE};
use tinker_pdf::{
    Dict, Document, DocumentError, Encryption, LadderLevel, ObjRef, Object, PdfString, StreamObj,
    WriteMode, WriteOptions, XrefEntry,
};

mod written_support;
use written_support::{rewritten, Handed, Key, Locked};

mod committed_support;
use committed_support::{committed, Source};

/// A value of a JSON text (RFC 8259), a number by its characters.
#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

struct Reader<'t> {
    text: &'t [u8],
    at: usize,
}

impl Reader<'_> {
    /// The value that `text` is, and nothing else.
    fn whole(text: &str) -> Json {
        let mut reader = Reader {
            text: text.as_bytes(),
            at: 0,
        };
        let value = reader.value();
        reader.blank();
        assert_eq!(reader.at, text.len(), "nothing comes after it");
        value
    }

    fn blank(&mut self) {
        while matches!(self.text.get(self.at), Some(b' ' | b'\n' | b'\t' | b'\r')) {
            self.at += 1;
        }
    }

    fn take(&mut self, wanted: u8) {
        self.blank();
        let next = self.text.get(self.at).copied();
        assert_eq!(next, Some(wanted), "at {}: {}", self.at, char::from(wanted));
        self.at += 1;
    }

    fn is_next(&mut self, wanted: u8) -> bool {
        self.blank();
        self.text.get(self.at) == Some(&wanted)
    }

    fn value(&mut self) -> Json {
        self.blank();
        for (word, value) in [
            ("null", Json::Null),
            ("true", Json::Bool(true)),
            ("false", Json::Bool(false)),
        ] {
            if self.text[self.at..].starts_with(word.as_bytes()) {
                self.at += word.len();
                return value;
            }
        }
        match self.text.get(self.at) {
            Some(b'"') => Json::Text(self.string()),
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                while !self.is_next(b']') {
                    if !items.is_empty() {
                        self.take(b',');
                    }
                    items.push(self.value());
                }
                self.at += 1;
                Json::List(items)
            }
            Some(b'{') => {
                self.at += 1;
                let mut members = Vec::new();
                while !self.is_next(b'}') {
                    if !members.is_empty() {
                        self.take(b',');
                        self.blank();
                    }
                    let name = self.string();
                    self.take(b':');
                    members.push((name, self.value()));
                }
                self.at += 1;
                Json::Object(members)
            }
            _ => {
                let number = self.text[self.at..].iter();
                let number = number.take_while(|byte| matches!(byte, b'-' | b'.' | b'0'..=b'9'));
                let number: String = number.map(|byte| char::from(*byte)).collect();
                self.at += number.len();
                let whole = number.trim_start_matches('-');
                let whole = whole.split('.').next().unwrap_or_default();
                assert!(!whole.is_empty(), "no value at {}", self.at);
                assert!(whole == "0" || !whole.starts_with('0'), "{number}");
                assert!(!number.ends_with('.'), "{number}");
                Json::Number(number)
            }
        }
    }

    fn string(&mut self) -> String {
        self.take(b'"');
        let mut out = Vec::new();
        loop {
            let byte = self.text[self.at];
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = self.text[self.at];
                    self.at += 1;
                    out.push(match escape {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'"' | b'\\' => escape,
                        b'u' => {
                            let digits = std::str::from_utf8(&self.text[self.at..self.at + 4]);
                            self.at += 4;
                            let code = u8::from_str_radix(digits.expect("digits"), 16);
                            code.expect("a control character")
                        }
                        other => panic!("{other} is no escape"),
                    });
                }
                byte => {
                    assert!(byte >= b' ', "{byte} is to be escaped");
                    out.push(byte);
                }
            }
        }
        String::from_utf8(out).expect("UTF-8")
    }
}

impl Json {
    fn member(&self, name: &str) -> &Json {
        let Json::Object(members) = self else {
            panic!("{self:?} has no {name}");
        };
        let mut found = members.iter().filter(|(own, _)| own == name);
        let member = found.next().unwrap_or_else(|| panic!("no {name}"));
        assert!(found.next().is_none(), "{name} once");
        &member.1
    }

    fn list(&self) -> &[Json] {
        let Json::List(items) = self else {
            panic!("{self:?} is no list");
        };
        items
    }

    fn text(&self) -> &str {
        let Json::Text(text) = self else {
            panic!("{self:?} is no text");
        };
        text
    }

    fn number(&self) -> u64 {
        let Json::Number(number) = self else {
            panic!("{self:?} is no number");
        };
        number.parse().expect("a whole number")
    }

    fn has(&self, name: &str) -> bool {
        matches!(self, Json::Object(members) if members.iter().any(|(own, _)| own == name))
    }
}

/// The bytes of a name that is spelled as 7.3.5 has it.
fn name(spelled: &str) -> Vec<u8> {
    let spelled = spelled
        .strip_prefix('/')
        .expect("a name begins with one")
        .as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(byte) = spelled.get(at) {
        assert!(byte.is_ascii_graphic(), "{spelled:?}");
        if *byte == b'#' {
            let digits = std::str::from_utf8(&spelled[at + 1..at + 3]).expect("digits");
            out.push(u8::from_str_radix(digits, 16).expect("two digits"));
            at += 3;
        } else {
            out.push(*byte);
            at += 1;
        }
    }
    out
}

fn reference(text: &str) -> ObjRef {
    let parts: Vec<&str> = text.split(' ').collect();
    let [num, gen, "R"] = parts[..] else {
        panic!("{text} is no reference");
    };
    ObjRef::new(
        num.parse().expect("a number"),
        gen.parse().expect("a generation"),
    )
}

/// The value of `doc` that `json` says.
fn value(doc: &Document, json: &Json) -> Object {
    match json {
        Json::Null => Object::Null,
        Json::Bool(is) => Object::Bool(*is),
        Json::Number(number) if number.contains('.') => {
            Object::Real(number.parse().expect("a real"))
        }
        Json::Number(number) => Object::Int(number.parse().expect("an integer")),
        Json::Text(text) => match text.as_bytes()[0] {
            b'/' => Object::Name(doc.cos().intern(&name(text))),
            b'(' => {
                let inner = &text[1..text.len() - 1];
                assert!(text.ends_with(')'), "{text}");
                let bytes = inner
                    .chars()
                    .map(|c| u8::try_from(u32::from(c)).expect("a byte"));
                Object::String(PdfString::literal(bytes.collect()))
            }
            b'<' => {
                let digits = &text[1..text.len() - 1];
                assert!(text.ends_with('>') && digits.len() % 2 == 0, "{text}");
                let pairs = (0..digits.len()).step_by(2);
                let bytes = pairs.map(|at| u8::from_str_radix(&digits[at..at + 2], 16));
                let bytes: Result<Vec<u8>, _> = bytes.collect();
                Object::String(PdfString::hex(bytes.expect("digits")))
            }
            _ => Object::Ref(reference(text)),
        },
        Json::List(items) => Object::Array(items.iter().map(|item| value(doc, item)).collect()),
        Json::Object(_) => Object::Dict(dict(doc, json)),
    }
}

fn dict(doc: &Document, json: &Json) -> Dict {
    let Json::Object(members) = json else {
        panic!("{json:?} is no dictionary");
    };
    let entries = members.iter().map(|(key, own)| {
        let key = doc.cos().intern(&name(key));
        (key, value(doc, own))
    });
    Dict::from_entries(entries)
}

/// RFC 4648's base64.
fn base64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    assert_eq!(text.len() % 4, 0, "whole groups");
    let mut place = [0u32; 256];
    for (at, byte) in ALPHABET.iter().enumerate() {
        place[usize::from(*byte)] = at as u32;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for group in text.as_bytes().chunks(4) {
        let of = group.iter().map(|byte| place[usize::from(*byte)]);
        let whole = of.fold(0u32, |whole, of| whole << 6 | of);
        let bytes = whole.to_be_bytes();
        let padding = group.iter().filter(|byte| **byte == b'=').count();
        out.extend(&bytes[1..4 - padding]);
    }
    out
}

/// Holds the JSON of `doc` to it: each object, its data, its trailer, and each section of its
/// cross-reference to the table that they make together.
fn held(label: &str, doc: &Document) -> Json {
    let text = to_json(doc).unwrap_or_else(|why| panic!("{label}: {why}"));
    let json = Reader::whole(&text);
    let cos = doc.cos();
    // What the ledger of bounds states of the documents here.
    let length = cos.bytes().len();
    assert!(
        text.len() <= 4 * length,
        "{label}: {} of {length}",
        text.len()
    );
    assert_eq!(json.member("form").text(), "tinker-pdf");
    assert_eq!(
        json.member("version").number(),
        u64::from(JSON_FORM_VERSION)
    );
    assert_eq!(
        json.member("length").number(),
        cos.bytes().len() as u64,
        "{label}"
    );
    assert_eq!(
        json.member("encrypted"),
        &Json::Bool(doc.is_encrypted()),
        "{label}"
    );
    let is_repaired = doc.ladder_level() != LadderLevel::Trust;
    assert_eq!(json.member("repaired"), &Json::Bool(is_repaired), "{label}");
    match (json.member("pdf"), cos.header_version()) {
        (Json::Null, None) => {}
        (stated, version) => assert_eq!(Some(stated.text()), version.as_deref(), "{label}"),
    }
    assert!(
        dict(doc, json.member("trailer")) == *cos.trailer(),
        "{label}: the trailer"
    );

    let entries = cos.xref().iter();
    let entries: Vec<(u32, XrefEntry)> = entries
        .filter(|(_, entry)| !matches!(entry, XrefEntry::Free { .. }))
        .collect();
    let objects = json.member("objects").list();
    assert_eq!(objects.len(), entries.len(), "{label}");
    for ((num, entry), said) in entries.iter().zip(objects) {
        let object = reference(said.member("object").text());
        assert_eq!(object.num, *num, "{label}");
        match entry {
            XrefEntry::Offset { offset, gen } => {
                assert_eq!(
                    (said.member("offset").number(), object.gen),
                    (*offset, *gen)
                );
            }
            XrefEntry::InStream { stream_num, idx } => {
                let place = (
                    said.member("stream").number(),
                    said.member("index").number(),
                );
                assert_eq!(place, (u64::from(*stream_num), u64::from(*idx)), "{label}");
            }
            XrefEntry::Free { .. } => unreachable!(),
        }
        let is = cos
            .get(object)
            .map_or(Object::Null, |object| (*object).clone());
        let read = value(doc, said.member("value"));
        match is {
            Object::Stream(StreamObj { dict, .. }) => {
                assert!(read == Object::Dict(dict), "{label}: {object}");
                match cos.stream_raw(object) {
                    Ok(data) => {
                        assert!(
                            base64(said.member("data").text()) == data,
                            "{label}: {object}"
                        );
                    }
                    Err(_) => assert_eq!(said.member("data"), &Json::Null),
                }
            }
            is => {
                assert!(read == is, "{label}: {object}: {read:?} and {is:?}");
                assert!(!said.has("data"), "{label}: {object}");
            }
        }
    }

    // The newest section that has a number says where the object of it is (7.5.6).
    if !is_repaired {
        let mut merged: BTreeMap<u64, XrefEntry> = BTreeMap::new();
        for section in json.member("sections").list() {
            let at = section.member("offset").number() as usize;
            let is_a_table = cos.bytes()[at..].starts_with(b"xref");
            let kind = if is_a_table { "table" } else { "stream" };
            assert_eq!(section.member("kind").text(), kind, "{label}");
            for entry in section.member("entries").list() {
                let of = |name: &str| entry.member(name).number();
                let gen = || u16::try_from(of("generation")).expect("a generation");
                let said = match entry {
                    entry if entry.has("offset") => XrefEntry::Offset {
                        offset: of("offset"),
                        gen: gen(),
                    },
                    entry if entry.has("stream") => XrefEntry::InStream {
                        stream_num: u32::try_from(of("stream")).expect("a number"),
                        idx: u32::try_from(of("index")).expect("an index"),
                    },
                    _ => XrefEntry::Free {
                        next: u32::try_from(of("next")).expect("a number"),
                        gen: gen(),
                    },
                };
                merged.entry(of("number")).or_insert(said);
            }
        }
        for (num, entry) in cos.xref().iter() {
            assert_eq!(merged.get(&u64::from(num)), Some(&entry), "{label}: {num}");
        }
    }
    json
}

/// **Every committed document is all in its JSON**, and so is what each layout makes of it, what
/// an update adds to it, and what is left of it when it is damaged.
#[test]
fn every_committed_document_is_all_in_its_json() {
    for name in committed() {
        let source = Source::open(&name);
        held(&name, &source.doc);
        let mut editor = source.doc.editor();
        assert!(editor.rotate_page(0, 90), "{name}");
        for (how, options) in [
            (
                "in object streams",
                WriteOptions {
                    object_streams: true,
                    ..WriteOptions::default()
                },
            ),
            (
                "linearized",
                WriteOptions {
                    linearize: true,
                    ..WriteOptions::default()
                },
            ),
            (
                "updated",
                WriteOptions {
                    mode: WriteMode::Incremental,
                    ..WriteOptions::default()
                },
            ),
        ] {
            let label = format!("{name}, {how}");
            let bytes = editor.save(&options);
            // An update is sealed as the file is that it is of.
            let password = source.password.filter(|_| how == "updated");
            let handed: Handed<'_> = match password.map(Key::Password) {
                Some(key) => Locked { bytes, key }.into(),
                None => bytes.into(),
            };
            let saved = source.written(&label, handed);
            let json = held(&label, &saved);
            assert_eq!(json.member("repaired"), &Json::Bool(false), "{label}");
        }
        let bytes = source.doc.cos().bytes();
        if let Ok(cut) = Document::open(bytes[..bytes.len() / 3 * 2].to_vec()) {
            if cut.readable().is_ok() {
                held(&format!("{name}, cut"), &cut);
            }
        }
    }
}

/// **A file whose objects are far longer than it is has no JSON**, and is refused for that and
/// not written until there is no memory left: a string of a hundred million bytes, one and the
/// same, in an object stream of a hundred thousand.
#[test]
fn a_file_that_holds_far_more_than_it_is_long_is_refused() {
    let doc = Document::open(
        b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
        2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
        trailer\n<< /Root 1 0 R /Size 3 >>\n%%EOF\n"
            .to_vec(),
    );
    let doc = doc.expect("it opens");
    let mut editor = doc.editor();
    let long = 1024 * 1024 * usize::try_from(MAX_JSON_MULTIPLE).expect("it is small") / 6;
    for _ in 0..4 {
        // A control character is six in JSON, and there are a few more than there is room for.
        let string = PdfString::literal(vec![1; long / 4 + 1]);
        let own = editor.allocate();
        editor.put(own, Object::String(string));
    }
    let bytes = editor.save(&WriteOptions {
        object_streams: true,
        compress: true,
        ..WriteOptions::default()
    });
    rewritten("four long strings", doc.cos().bytes(), &bytes[..]);
    let doc = Document::open(bytes).expect("it opens");
    assert_eq!(to_json(&doc), Err(JsonFormError::TooLarge));
}

/// **Each kind of value has its own form**, and no two kinds one: what a document says is told by
/// the characters of it alone.
#[test]
fn each_kind_of_value_has_its_own_form() {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [] /Count 0 >>",
        "[null true false]",
        "[0 -7 9223372036854775807 -9223372036854775808]",
        "[0.0 -.5 12. 0.1 595.2755905511812 -0.0 100000000000000000000.0]",
        "[/Name / /A#20B /#2F /Caf#C3#A9 /#FF#00]",
        "[(Hello) (a \\(b\\) \\\\ \\\"q\\\") (\\000\\n\\377) () (12 0 R) (/Name)]",
        "[<48656C6C6F> <FEff00> <>]",
        "<< /Nested << /Empty << >> /List [[] [1 [2]]] >> /To 3 0 R >>",
        "<< /Length 5 /Filter /ASCIIHexDecode >>\nstream\n0a00>\nendstream",
        "12 0 R",
        "(at the end of it)",
    ];
    let mut out = String::from("%PDF-1.7\n");
    let mut entries = String::new();
    for (at, object) in objects.iter().enumerate() {
        writeln!(entries, "{:010} 00000 n ", out.len()).expect("a string takes it");
        write!(out, "{} 0 obj\n{object}\nendobj\n", at + 1).expect("it does");
    }
    let table = out.len();
    let size = objects.len() + 1;
    write!(
        out,
        "xref\n0 {size}\n0000000000 65535 f \n{entries}trailer\n<< /Size {size} /Root 1 0 R >>\n\
         startxref\n{table}\n%%EOF\n"
    )
    .expect("it does");
    let doc = Document::open(out.into_bytes()).expect("it opens");
    let text = to_json(&doc).expect("it is not encrypted");
    held("every kind", &doc);
    for (num, form) in [
        (3, r#"[null, true, false]"#),
        (4, r#"[0, -7, 9223372036854775807, -9223372036854775808]"#),
        (
            5,
            r#"[0.0, -0.5, 12.0, 0.1, 595.2755905511812, -0.0, 100000000000000000000.0]"#,
        ),
        (
            6,
            r##"["/Name", "/", "/A#20B", "/#2F", "/Caf#C3#A9", "/#FF#00"]"##,
        ),
        (
            7,
            "[\"(Hello)\", \"(a (b) \\\\ \\\"q\\\")\", \"(\\u0000\\n\u{FF})\", \"()\", \"(12 0 R)\", \"(/Name)\"]",
        ),
        (8, r#"["<48656C6C6F>", "<FEFF00>", "<>"]"#),
        (
            9,
            r#"{"/Nested": {"/Empty": {}, "/List": [[], [1, [2]]]}, "/To": "3 0 R"}"#,
        ),
        (
            10,
            r#"{"/Length": 5, "/Filter": "/ASCIIHexDecode"}, "data": "MGEwMD4=""#,
        ),
        (11, r#""12 0 R""#),
        (12, r#""(at the end of it)""#),
    ] {
        let line = text.lines().find(|line| line.starts_with(&format!("{{\"object\": \"{num} 0 R\"")));
        let line = line.unwrap_or_else(|| panic!("no object {num}"));
        let (_, said) = line.split_once("\"value\": ").expect("a value");
        assert_eq!(said.trim_end_matches(','), format!("{form}}}"), "{num}");
    }
}

/// One that a password seals says nothing until it is opened with it, and then what it says of
/// itself: its strings and its data are no more what the file has.
#[test]
fn a_sealed_document_is_said_once_it_is_open() {
    let source = Source::open("testdata/form-fields.pdf");
    let sealed = WriteOptions {
        encryption: Some(Encryption {
            user_password: "user".to_string(),
            owner_password: "owner".to_string(),
            permissions: -4,
            entropy: [3; 48],
        }),
        ..WriteOptions::default()
    };
    let bytes = source.doc.editor().save(&sealed);
    let locked = Locked {
        bytes: bytes.clone(),
        key: Key::Password("user"),
    };
    rewritten("sealed", source.doc.cos().bytes(), locked);
    let doc = Document::open(bytes).expect("it opens");
    let locked = JsonFormError::Unreadable(DocumentError::PasswordRequired);
    assert_eq!(to_json(&doc), Err(locked));
    doc.authenticate("user").expect("its password");
    let json = held("sealed", &doc);
    assert_eq!(json.member("encrypted"), &Json::Bool(true));
}

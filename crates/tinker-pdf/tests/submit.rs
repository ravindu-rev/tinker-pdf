//! What the actions on a form send, take back and take in (12.7.5), held to what the rules of
//! that clause make of the form that the test builds: the submissions
//! (`tinker_pdf::form_actions::submission`) byte for byte, and what a reset and an import
//! leave in it (`import_data` there, and `DocumentEditor::perform`) field by field.

use tinker_pdf::form_actions::{
    import_data, submission, submission_by, ActionTarget, Applied, FilePath, NamedFile, Performed,
    Sender, Submission, SubmitError, SubmitForm, SubmitFormat, SubmitMethod,
};
use tinker_pdf::form_data::{
    import_annotations, read_fdf, read_fdf_annotations, AnnotationImport, FormDataError,
    ImportOutcome,
};
use tinker_pdf::{
    annotate, Action, Document, DocumentEditor, Encryption, Field, FieldValue, FillError, ObjRef,
    Object, PdfString, WriteMode, WriteOptions,
};

mod render_support;
use render_support::{raw_pdf, raw_stream};
mod written_support;
use written_support::{rewritten, Key, Locked};

/// What a field of the form has for a value.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Has {
    /// Nothing: no `/V`.
    Nothing,
    Text(&'static str),
    /// The state that a button is in, and what `/Opt` calls it.
    State(&'static str, &'static str),
    /// What is selected of a list, as it is exported.
    Selected(&'static [&'static str]),
    /// The path of a file, as its user entered it.
    File(&'static str),
    /// The look of a push button.
    Look,
}

/// The fields of [`form`] that may be exported and have a name, in its order.
const FIELDS: [(&str, Has); 12] = [
    ("person.name", Has::Text("Ada (Countess) & Co. *-._ 100%")),
    ("person.notes", Has::Text("\u{e9}t\u{e9}\r\nb\nc")),
    ("person.blank", Has::Text("")),
    ("person.none", Has::Nothing),
    ("agree", Has::State("Yes", "Yes")),
    ("later", Has::State("Off", "Off")),
    ("never", Has::Nothing),
    ("size", Has::State("1", "Gr\u{f6}\u{df}e M")),
    ("town", Has::Selected(&["PAR"])),
    ("days", Has::Selected(&["mon", "fri & sat"])),
    ("file", Has::Nothing),
    ("send", Has::Look),
];

/// The file that a user chooses for `file`, and what it holds.
const CHOSEN: (&str, &[u8]) = ("C:\\docs\\my \"cv\".txt", b"--\r\n\0a file\xff");

/// A form with a field of every kind, and after its objects those of `more`, from number 40.
fn form(more: &[String]) -> Vec<u8> {
    form_on(&[String::new()], more)
}

/// [`form`] on as many pages as `annotations` has lists of what else is on each. Any but the first
/// are the last objects.
fn form_on(annotations: &[String], more: &[String]) -> Vec<u8> {
    let look = |state: &str| format!("/AP << /N << /Off 30 0 R /{state} 30 0 R >> >>");
    let mut objects: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /DA (/Helv 0 Tf 0 g) /Fields \
         [5 0 R 10 0 R 11 0 R 12 0 R 13 0 R 16 0 R 17 0 R 18 0 R 19 0 R 20 0 R 21 0 R 22 0 R] >> >>",
        // The pages, and the first of them.
        "null",
        "null",
        "null",
        // The group, and what is in it.
        "<< /T (person) /FT /Tx /Kids [6 0 R 7 0 R 8 0 R 9 0 R] >>",
        "<< /Parent 5 0 R /T (name) /V (Ada \\(Countess\\) & Co. *-._ 100%) /Subtype /Widget /Rect [0 0 9 9] >>",
        "<< /Parent 5 0 R /T (notes) /Ff 4096 /V <E974E90D0A620A63> >>",
        "<< /Parent 5 0 R /T (blank) /V () >>",
        "<< /Parent 5 0 R /T (none) /DV (default) >>",
        // Boxes that are ticked, not ticked, and never were either.
        "<< /T (agree) /FT /Btn /V /Yes /AS /Yes LOOK(Yes) >>",
        "<< /T (later) /FT /Btn /V /Off /AS /Off LOOK(Yes) >>",
        "<< /T (never) /FT /Btn LOOK(Yes) >>",
        // Buttons whose states are their places (12.7.4.2.3).
        "<< /T (size) /FT /Btn /Ff 32768 /V /1 /Opt [<4772F6DF65204C> <4772F6DF65204D>] /Kids [14 0 R 15 0 R] >>",
        "<< /Parent 13 0 R /Subtype /Widget /Rect [0 0 9 9] /AS /Off LOOK(0) >>",
        "<< /Parent 13 0 R /Subtype /Widget /Rect [9 0 18 9] /AS /1 LOOK(1) >>",
        "<< /T (town) /FT /Ch /Ff 131072 /V (Paris) /Opt [(London) [(PAR) (Paris)]] >>",
        "<< /T (days) /FT /Ch /Ff 2097152 /V [(Monday) (Friday)] /Opt [[(mon) (Monday)] [(fri & sat) (Friday)]] >>",
        "<< /T (file) /FT /Tx /Ff 1048576 >>",
        // What is never sent: a field that is not to be exported, and one without a name.
        "<< /T (secret) /FT /Tx /Ff 4 /V (hush) >>",
        "<< /T (send) /FT /Btn /Ff 65536 /Subtype /Widget /Rect [100 100 150 120] /AS /Hot \
         /AP << /N 31 0 R /R << /Cold 32 0 R /Hot 33 0 R >> /D 31 0 R >> >>",
        "<< /T (signed) /FT /Sig /V << /Type /Sig /Filter /None /Contents <00> >> >>",
        "<< /FT /Tx /V (nameless) >>",
    ]
    .iter()
    .map(|object| {
        let object = match object.split_once("LOOK(") {
            Some((before, after)) => {
                let (state, after) = after.split_once(')').expect("a state");
                format!("{before}{}{after}", look(state))
            }
            None => (*object).to_owned(),
        };
        object.into_bytes()
    })
    .collect();
    objects.resize(29, b"null".to_vec());
    objects.push(raw_stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
        b"",
    ));
    objects.push(raw_stream(LOOK, b"/F 9 Tf"));
    objects.push(raw_stream(LOOK, b"% cold"));
    objects.push(raw_stream("/Subtype /Form /BBox [0 0 50 20]", b"% hot"));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Of 3 0 R >>".to_vec());
    objects.resize(39, b"null".to_vec());
    objects.extend(more.iter().map(|object| object.clone().into_bytes()));
    let page = |list: String| {
        let page = "/Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]";
        format!("<< {page} /Annots [{list}] >>").into_bytes()
    };
    let mut kids = "3 0 R".to_owned();
    for (at, list) in annotations.iter().enumerate() {
        if at == 0 {
            objects[2] = page(format!("6 0 R 20 0 R{list}"));
        } else {
            objects.push(page(list.clone()));
            kids += &format!(" {} 0 R", objects.len());
        }
    }
    let count = annotations.len();
    objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").into_bytes();
    identified(&raw_pdf(&objects))
}

/// `file` with an identifier in its trailer (14.4).
fn identified(file: &[u8]) -> Vec<u8> {
    let trailer = b"/Root 1 0 R >>";
    let at = file.windows(trailer.len()).rposition(|it| it == trailer);
    let (before, after) = file.split_at(at.expect("a trailer"));
    let after = &after[trailer.len()..];
    [before, b"/Root 1 0 R /ID [(one) <00FF>] >>", after].concat()
}

/// The entries of a look that has a font.
const LOOK: &str = "/Subtype /Form /BBox [0 0 50 20] /Resources << /Font << /F 34 0 R >> >>";

/// An action as the document has it (Table 236): what it lists, where it has a list, and its
/// flags (Table 237).
struct Asked {
    list: Option<&'static [&'static str]>,
    flags: u32,
}

impl Asked {
    fn has(&self, position: u32) -> bool {
        self.flags >> (position - 1) & 1 == 1
    }

    /// The fields that are sent, and what each has: those that the list has, and what is
    /// beneath any of them, or all the others; and those without a value where flag 2 is set.
    /// A push button is sent where there is a list, and has a value in FDF alone.
    fn sent(&self, chosen: Option<&'static str>) -> Vec<(&'static str, Has)> {
        let is_fdf = [3, 6, 9].iter().all(|flag| !self.has(*flag));
        let fields = FIELDS.iter().filter_map(|(name, has)| {
            let is_in = |list: &&[&str]| {
                let is_of = |it: &&str| {
                    let beneath = name.strip_prefix(it);
                    beneath.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                };
                list.iter().any(is_of) != self.has(1)
            };
            let is_sent = match has {
                Has::Look => self.list.as_ref().is_some_and(is_in),
                _ => self.list.as_ref().is_none_or(is_in),
            };
            let has = match has {
                Has::Look if !is_fdf => Has::Nothing,
                Has::Nothing if *name == "file" => chosen.map_or(Has::Nothing, Has::File),
                has => *has,
            };
            (is_sent && (has != Has::Nothing || self.has(2))).then_some((*name, has))
        });
        let mut fields: Vec<_> = fields.collect();
        // The signature's own is no value that a form's data have.
        let is_listed = self.list.is_none_or(|_| self.has(1));
        if is_listed && self.has(2) {
            fields.push(("signed", Has::Nothing));
        }
        fields
    }
}

// ---- the writers of the test ---------------------------------------------

/// What HTML 4.01 17.13.4.1 makes of `text`, whose characters are those of UTF-8.
fn escaped(text: &str) -> String {
    let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let bytes = lines.bytes().map(|byte| match byte {
        b' ' => "+".to_owned(),
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(byte).to_string(),
        b'*' | b'-' | b'.' | b'_' => char::from(byte).to_string(),
        byte => format!("%{byte:02X}"),
    });
    bytes.collect()
}

/// The data of an HTML form: a name and a text for each that there is of it.
fn pairs(sent: &[(&'static str, Has)]) -> Vec<(&'static str, Option<&'static str>)> {
    let mut pairs = Vec::new();
    for (name, has) in sent {
        match has {
            Has::Text(text) | Has::State(_, text) => pairs.push((*name, Some(*text))),
            Has::Selected(texts) => pairs.extend(texts.iter().map(|text| (*name, Some(*text)))),
            Has::Nothing | Has::Look | Has::File(_) => pairs.push((*name, None)),
        }
    }
    pairs
}

fn url_encoded(sent: &[(&'static str, Has)]) -> String {
    let pairs = pairs(sent).into_iter().map(|(name, text)| match text {
        Some(text) => format!("{}={}", escaped(name), escaped(text)),
        None => escaped(name),
    });
    pairs.collect::<Vec<_>>().join("&")
}

/// The parts that RFC 7578 makes of the data, with the file that is in them.
fn multipart(sent: &[(&'static str, Has)], boundary: &str, contents: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, text) in pairs(sent) {
        body.extend(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"").bytes(),
        );
        if name == "file" {
            body.extend(
                b"; filename=\"my %22cv%22.txt\"\r\nContent-Type: application/octet-stream\r\n\r\n",
            );
            body.extend(contents);
        } else {
            let text = text
                .unwrap_or_default()
                .replace("\r\n", "\n")
                .replace('\n', "\r\n");
            body.extend(format!("\r\n\r\n{text}").bytes());
        }
        body.extend(b"\r\n");
    }
    body.extend(format!("--{boundary}--\r\n").bytes());
    body
}

/// The fields as a tree of their partial names (12.7.3.2): `leaf` writes what one has, and
/// `group` a name with what is beneath it.
fn tree(
    fields: &[(&str, String)],
    leaf: &dyn Fn(&str, &str) -> String,
    group: &dyn Fn(&str, &str) -> String,
) -> String {
    let mut out = String::new();
    let mut fields = fields;
    while let Some((name, has)) = fields.first() {
        let Some((first, _)) = name.split_once('.') else {
            out += &leaf(name, has);
            fields = &fields[1..];
            continue;
        };
        let within = |name: &str| {
            name.strip_prefix(first)
                .and_then(|name| name.strip_prefix('.'))
                .is_some()
        };
        let count = fields.iter().take_while(|(name, _)| within(name)).count();
        let (kids, rest) = fields.split_at(count);
        let kids: Vec<(&str, String)> = kids
            .iter()
            .map(|(name, has)| (&name[first.len() + 1..], has.clone()))
            .collect();
        out += &group(first, &tree(&kids, leaf, group));
        fields = rest;
    }
    out
}

/// An XFDF file of the fields `sent`, and of the document at `path`.
fn xfdf(sent: &[(&'static str, Has)], path: Option<&str>) -> Vec<u8> {
    let value = |text: &str| {
        let text = text.replace('&', "&amp;").replace('\r', "&#13;");
        format!("<value>{text}</value>")
    };
    let fields: Vec<(&str, String)> = sent
        .iter()
        .map(|(name, has)| {
            let values = match has {
                Has::Text(text) | Has::State(text, _) => value(text),
                Has::Selected(texts) => texts.iter().map(|text| value(text)).collect(),
                Has::Nothing | Has::Look | Has::File(_) => String::new(),
            };
            (*name, values)
        })
        .collect();
    let leaf = |name: &str, has: &str| format!("<field name=\"{name}\">{has}</field>\n");
    let fields = tree(&fields, &leaf, &leaf);
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                <xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">\n";
    let of = path.map_or(String::new(), |path| format!("<f href=\"{path}\"/>\n"));
    format!("{head}{of}<fields>\n{fields}</fields>\n</xfdf>\n").into_bytes()
}

/// A text string (7.9.2.2) of characters that PDFDocEncoding has where Latin 1 has them.
fn string(text: &str) -> String {
    if text.bytes().all(|byte| (0x20..0x7F).contains(&byte)) {
        let text = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        return format!("({text})");
    }
    let bytes = text.chars().map(|c| format!("{:02X}", u32::from(c)));
    format!("<{}>", bytes.collect::<String>())
}

/// An FDF file (12.7.7) of the fields `sent`, with the objects that they name after its
/// catalogue: `contents` are those of the file that is chosen, where they are sent, `whole`
/// the document's, where that is sent with them (flag 14), and `update` what has changed in it
/// (flag 7).
fn fdf(
    sent: &[(&'static str, Has)],
    contents: Option<&[u8]>,
    file: &str,
    whole: Option<&[u8]>,
    update: Option<&[u8]>,
) -> Vec<u8> {
    fdf_with(&[], sent, contents, file, whole, update)
}

/// [`fdf`] with annotations (flags 8 and 11), which are the first of its objects, and what they
/// are drawn with after them.
fn fdf_with(
    marks: &[String],
    sent: &[(&'static str, Has)],
    contents: Option<&[u8]>,
    file: &str,
    whole: Option<&[u8]>,
    update: Option<&[u8]>,
) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = marks.iter().map(|it| it.clone().into_bytes()).collect();
    let mut is_newer = !marks.is_empty();
    let annotations = marks
        .iter()
        .zip(2..)
        .filter(|(it, _)| it.contains("/Annot/"));
    let annotations = annotations.map(|(_, number)| format!(" {number} 0 R"));
    let annotations = match annotations.collect::<String>() {
        none if none.is_empty() => none,
        list => format!(" /Annots [{list} ]"),
    };
    let stream = |entries: &str, data: &[u8]| {
        let head = format!("<< {entries} /Length {} >>\nstream\n", data.len());
        [head.as_bytes(), data, b"\nendstream"].concat()
    };
    // The specification of a file that is with it (7.11.4), and the stream before it.
    let embedded = |objects: &mut Vec<Vec<u8>>, path: &str, media: &str, data: &[u8]| {
        let entries = format!(
            "/Type /EmbeddedFile /Subtype /application#2F{media} /Params << /Size {} >>",
            data.len()
        );
        objects.push(stream(&entries, data));
        let at = objects.len() + 1;
        let path = string(path);
        let names =
            format!("/Type /Filespec /F {path} /UF {path} /EF << /F {at} 0 R /UF {at} 0 R >>");
        objects.push(format!("<< {names} >>").into_bytes());
        at + 1
    };
    let fields: Vec<(&str, String)> = sent
        .iter()
        .map(|(name, has)| {
            let value = match has {
                Has::Nothing => String::new(),
                Has::Text(text) => format!(" /V {}", string(text)),
                Has::State(state, _) => format!(" /V /{state}"),
                Has::Selected([text]) => format!(" /V {}", string(text)),
                Has::Selected(texts) => {
                    let texts = texts.iter().map(|text| format!(" {}", string(text)));
                    format!(" /V [{} ]", texts.collect::<String>())
                }
                Has::File(_) => {
                    is_newer = true;
                    let path = "/C/docs/my \"cv\".txt";
                    match contents {
                        Some(data) => {
                            let at = embedded(&mut objects, path, "octet-stream", data);
                            format!(" /V {at} 0 R")
                        }
                        None => {
                            let path = string(path);
                            format!(" /V << /Type /Filespec /F {path} /UF {path} >>")
                        }
                    }
                }
                // Each look once, whatever it is of, and what it is drawn with after it; a
                // page that this names is not of the form's data.
                Has::Look => {
                    is_newer = true;
                    let first = objects.len() + 2;
                    let (font, page, hot) = (first + 1, first + 2, first + 3);
                    let copies = [
                        format!(
                            "<</Subtype /Form/BBox [0 0 50 20]/Resources <</Font <</F {font} 0 R>>>>\
                             /Length 7>>\nstream\n/F 9 Tf\nendstream"
                        ),
                        format!("<</Type /Font/Subtype /Type1/BaseFont /Helvetica/Of {page} 0 R>>"),
                        "null".to_owned(),
                        "<</Subtype /Form/BBox [0 0 50 20]/Length 5>>\nstream\n% hot\nendstream".to_owned(),
                    ];
                    objects.extend(copies.map(String::into_bytes));
                    format!(" /AP << /N {first} 0 R /R {hot} 0 R /D {first} 0 R >>")
                }
            };
            (*name, value)
        })
        .collect();
    let leaf = |name: &str, has: &str| format!(" << /T ({name}){has} >>");
    let group = |name: &str, kids: &str| format!(" << /T ({name}) /Kids [{kids} ] >>");
    let fields = tree(&fields, &leaf, &group);
    let file = match whole {
        Some(data) => {
            is_newer = true;
            let at = embedded(&mut objects, "order.pdf", "pdf", data);
            format!(" /F {at} 0 R")
        }
        None => file.to_owned(),
    };
    let update = update.map_or(String::new(), |update| {
        let head = format!("<< /Length {} >>\nstream\n", update.len());
        objects.push([head.as_bytes(), update, b"\nendstream"].concat());
        format!(" /Differences {} 0 R", objects.len() + 1)
    });
    let version = match is_newer {
        true => "/Version /1.7 ",
        false if !update.is_empty() => "/Version /1.4 ",
        false => "",
    };
    let catalogue =
        format!("<< {version}/FDF << /Fields [{fields} ]{annotations}{file}{update} /ID [(one) <00FF>] >> >>");
    objects.insert(0, catalogue.into_bytes());

    let mut out = b"%FDF-1.2\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut table = "0000000000 65535 f \n".to_owned();
    for (at, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out.extend(format!("{} 0 obj\n", at + 1).bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let (xref, size) = (out.len(), objects.len() + 1);
    out.extend(format!("xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root 1 0 R >>\n").bytes());
    out.extend(format!("startxref\n{xref}\n%%EOF\n").bytes());
    out
}

/// The first action that the object `number` is.
fn action(document: &Document, number: u32) -> SubmitForm {
    let object = Object::Ref(ObjRef::new(number, 0));
    match document.action_chain(&object).first() {
        Some(Action::SubmitForm(action)) => action.clone(),
        other => panic!("{number} is {other:?}"),
    }
}

/// Every combination of the lists that an action has, or has not, with the flags that choose
/// the format, the method, the fields and the file that is named: what is sent, where to and
/// how is what the rules of 12.7.5.2 make of the form, whether a file is chosen in it or not.
#[test]
fn payloads_equal_their_computation() {
    // By reference and by name, a group among them; one that there is none of either way.
    let listed: [(&str, Option<&'static [&'static str]>); 4] = [
        ("", None),
        (
            "/Fields [5 0 R (later) 13 0 R (nobody) (days) 99 0 R 20 0 R]",
            Some(&["person", "later", "size", "days", "send"]),
        ),
        (
            "/Fields [(person.notes) (secret) 18 0 R]",
            Some(&["person.notes", "file"]),
        ),
        ("/Fields []", Some(&[])),
    ];
    let positions = [1, 2, 3, 4, 6, 9, 12, 14];
    let mut asked = Vec::new();
    let mut objects = Vec::new();
    for (entry, list) in listed {
        for bits in 0u32..1 << positions.len() {
            let set = positions
                .iter()
                .enumerate()
                .filter(|(at, _)| bits >> at & 1 == 1);
            let flags = set.fold(0, |flags, (_, position)| flags | 1 << (position - 1));
            // One that has a query, and is at a place of what it gets.
            let url = match list {
                None => "https://example.org/form",
                Some(_) => "https://example.org/form?of=1#top",
            };
            objects.push(format!(
                "<< /S /SubmitForm /F << /FS /URL /F ({url}) >> {entry} /Flags {flags} >>"
            ));
            asked.push((Asked { list, flags }, url));
        }
    }
    let file = form(&objects);
    let document = Document::open(file.clone()).expect("the form opens");
    let blank = document.editor();
    let mut filled = document.editor();
    filled
        .fill_field("file", CHOSEN.0)
        .expect("a file is chosen");
    let update = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let whole = filled.save(&update);
    assert!(whole.starts_with(&file) && whole.len() > file.len());
    rewritten("a form where a file is chosen", &file, &whole);

    let read = |path: &str| {
        assert_eq!(path, CHOSEN.0);
        Some(CHOSEN.1.to_vec())
    };
    let sender = Sender {
        file: Some("C:\\forms\\order.pdf"),
        read: Some(&read),
        ..Sender::default()
    };
    let mut seen = [0; 6];
    for (at, (asked, url)) in asked.iter().enumerate() {
        let action = action(&document, 40 + at as u32);
        for (editor, chosen, now) in [(&blank, None, &file), (&filled, Some(CHOSEN.0), &whole)] {
            let said = submission(editor, &action, &sender)
                .unwrap_or_else(|error| panic!("{action:?}: {error}"));
            let parts = submission_by(editor, &action, sender.file, None, None, read);
            assert_eq!(parts.as_ref(), Ok(&said));
            let sent = asked.sent(chosen);
            let has_file = sent.iter().any(|(_, has)| matches!(has, Has::File(_)));
            let is_get = asked.has(4);

            let mut to = (*url).to_owned();
            let (kind, is_got, content_type, body) = if asked.has(9) {
                (0, is_get, Some("application/pdf".to_owned()), now.clone())
            } else if asked.has(6) {
                let media = Some("application/vnd.adobe.xfdf".to_owned());
                // No value is sent of a file (12.7.4.3).
                let sent = sent
                    .iter()
                    .filter(|(_, has)| !matches!(has, Has::File(_)) || asked.has(2));
                let sent: Vec<_> = sent.copied().collect();
                (1, false, media, xfdf(&sent, Some("/C/forms/order.pdf")))
            } else if asked.has(3) && has_file {
                let media = said.content_type.clone().unwrap_or_default();
                let boundary = media.strip_prefix("multipart/form-data; boundary=");
                let boundary = boundary.expect("a body of parts");
                assert!((1..=70).contains(&boundary.len()), "RFC 2046, 5.1.1");
                (
                    2,
                    false,
                    Some(media.clone()),
                    multipart(&sent, boundary, CHOSEN.1),
                )
            } else if asked.has(3) && is_get {
                let data = url_encoded(&sent);
                to = match url.split_once('#') {
                    None => format!("{url}?{data}"),
                    Some((before, place)) if data.is_empty() => format!("{before}#{place}"),
                    Some((before, place)) => format!("{before}&{data}#{place}"),
                };
                (3, true, None, Vec::new())
            } else if asked.has(3) {
                let media = Some("application/x-www-form-urlencoded".to_owned());
                (4, false, media, url_encoded(&sent).into_bytes())
            } else {
                let whole = (asked.has(14) && !asked.has(12)).then_some(&file[..]);
                let named = if asked.has(12) {
                    ""
                } else {
                    " /F (/C/forms/order.pdf)"
                };
                let media = Some("application/vnd.fdf".to_owned());
                (
                    5,
                    false,
                    media,
                    fdf(&sent, Some(CHOSEN.1), named, whole, None),
                )
            };
            let method = if is_got {
                SubmitMethod::Get
            } else {
                SubmitMethod::Post
            };
            let context = format!("flags {:#b} of {:?}", asked.flags, asked.list);
            assert_eq!((&said.url, said.method), (&to, method), "{context}");
            assert_eq!(said.content_type, content_type, "{context}");
            assert!(
                said.body == body,
                "{context}\n{}\n---\n{}",
                String::from_utf8_lossy(&said.body),
                String::from_utf8_lossy(&body)
            );
            // All of a document is sent whatever is listed.
            let missing = match asked.list {
                Some(list) if list.len() == 5 && !asked.has(9) => vec![
                    ActionTarget::Field("nobody".to_owned()),
                    ActionTarget::Object(ObjRef::new(99, 0)),
                ],
                _ => Vec::new(),
            };
            assert_eq!(said.missing, missing, "{context}");
            seen[kind] += 1;
        }
    }
    // Each kind of payload is among them, a file's in the half where one is chosen.
    assert_eq!(seen, [1024, 512, 80, 88, 88, 256]);
}

/// An annotation that the pages of a form have.
struct Mark {
    /// Its page, from 0.
    page: usize,
    kind: &'static str,
    /// Who made it, and what it is called, where it says so.
    by: &'static str,
    name: &'static str,
    /// Which of them it answers, and whether it is in the group of that.
    to: Option<(usize, bool)>,
    /// Which of them is its window, or has it for one.
    window: Option<usize>,
}

const GRACE: &str = "Grace H\u{f6}pper";

/// The annotations that two users and somebody else have put on the pages of a form.
const MARKS: [Mark; 14] = [
    mark(0, "Text", "Ada", "note").with_window(1),
    mark(0, "Popup", GRACE, "").with_window(0),
    mark(0, "Text", GRACE, "reply").answering(0, false),
    // What a subordinate says of its user "shall be ignored" (12.5.6.2).
    mark(0, "Highlight", GRACE, "mark"),
    mark(0, "Ink", "Ada", "").answering(3, true),
    mark(0, "Caret", GRACE, "caret").answering(0, true),
    mark(0, "Square", "", "").answering(5, true),
    mark(0, "Text", "Ada", "").answering(2, false),
    // No markup annotations, whoever made them (Table 169), and a window of nothing.
    mark(0, "Link", "Ada", ""),
    mark(1, "Watermark", "Ada", ""),
    mark(1, "Popup", "Ada", ""),
    mark(1, "Stamp", "Ada", ""),
    mark(1, "Circle", "", ""),
    mark(1, "FreeText", "ada", ""),
];

const fn mark(page: usize, kind: &'static str, by: &'static str, name: &'static str) -> Mark {
    Mark {
        page,
        kind,
        by,
        name,
        to: None,
        window: None,
    }
}

impl Mark {
    const fn answering(self, to: usize, in_group: bool) -> Mark {
        Mark {
            to: Some((to, in_group)),
            ..self
        }
    }

    const fn with_window(self, window: usize) -> Mark {
        Mark {
            window: Some(window),
            ..self
        }
    }

    /// Whether it goes along where the annotations of `user` are asked for, or all of them.
    fn is_sent(&self, user: Option<&str>) -> bool {
        if self.kind == "Popup" {
            return self.window.is_some_and(|of| MARKS[of].is_sent(user));
        }
        let mut primary = self;
        while let Some((above, true)) = primary.to {
            primary = &MARKS[above];
        }
        let is_markup = !["Link", "Watermark"].contains(&self.kind);
        is_markup && user.is_none_or(|user| primary.by == user)
    }

    /// Its dictionary, but for what a file says in another way than a document. `at` has the
    /// number of the object that each of them is, and of the look of a stamp.
    fn says(&self, at: &dyn Fn(usize) -> usize) -> String {
        let mut says = format!("/Type /Annot/Subtype /{}/Rect [0 0 9 9]", self.kind);
        for (key, text) in [("T", self.by), ("NM", self.name)] {
            if !text.is_empty() {
                says += &format!("/{key} {}", string(text));
            }
        }
        if let Some(window) = self.window {
            let key = if self.kind == "Popup" {
                "Parent"
            } else {
                "Popup"
            };
            says += &format!("/{key} {} 0 R", at(window));
        }
        if self.to.is_some_and(|(_, in_group)| in_group) {
            says += "/RT /Group";
        }
        if self.kind == "Stamp" {
            says += &format!("/AP <</N {} 0 R>>", at(MARKS.len()));
        }
        says
    }
}

/// [`MARKS`] as the objects of a document from the number `first` on, and what lists those of each
/// of its pages.
fn marks_from(first: usize) -> (Vec<String>, [String; 2]) {
    let at = |mark: usize| {
        if mark == MARKS.len() {
            30
        } else {
            first + mark
        }
    };
    let mut lists = [const { String::new() }; 2];
    let marks = MARKS.iter().enumerate().map(|(place, mark)| {
        lists[mark.page] += &format!(" {} 0 R", first + place);
        let answers = mark
            .to
            .map_or(String::new(), |(to, _)| format!("/IRT {} 0 R", first + to));
        format!("<<{}{answers}>>", mark.says(&at))
    });
    (marks.collect(), lists)
}

/// The objects that a file has of [`MARKS`], which are its first: those that go along of `user`,
/// or of all, with the numbers of their pages and the names of what they answer.
fn marks_of(user: Option<&str>) -> Vec<String> {
    let sent: Vec<usize> = (0..MARKS.len())
        .filter(|at| MARKS[*at].is_sent(user))
        .collect();
    // The look comes after them all.
    let at = |mark: usize| 2 + sent.iter().position(|it| *it == mark).unwrap_or(sent.len());
    let mut objects = Vec::new();
    for mark in sent.iter().map(|at| &MARKS[*at]) {
        let answers = mark.to.map_or(String::new(), |(to, _)| {
            format!("/IRT {}", string(MARKS[to].name))
        });
        objects.push(format!(
            "<<{}/Page {}{answers}>>",
            mark.says(&at),
            mark.page
        ));
    }
    if sent.iter().any(|at| MARKS[*at].kind == "Stamp") {
        let look = "<</Type /XObject/Subtype /Form/BBox [0 0 9 9]/Length 0>>\nstream\n\nendstream";
        objects.push(look.to_owned());
    }
    objects
}

/// An action that has these flags and lists these fields.
fn asked(flags: u32, list: &str) -> String {
    format!("<< /S /SubmitForm /F (https://example.org/form) {list} /Flags {flags} >>")
}

/// The flags of Table 237 that are neither of the format, the fields nor the file: what each
/// adds to a payload, or changes in it, is what its row there says, and a payload that has no
/// place for it is as it is without the flag.
#[test]
fn every_flag_shapes_the_payload() {
    const HTML: u32 = 1 << 2;
    const GET: u32 = 1 << 3;
    const COORDINATES: u32 = 1 << 4;
    const XFDF: u32 = 1 << 5;
    const UPDATES: u32 = 1 << 6;
    const ALL: u32 = 1 << 7;
    const PDF: u32 = 1 << 8;
    const DATES: u32 = 1 << 9;
    const OWN: u32 = 1 << 10;
    const ANNOTATIONS: u32 = ALL | OWN;

    // 5: where the button was pressed, from the upper left corner of its rectangle, which is
    // [100 100 150 120], under the mapping name of its field.
    let list = "/Fields [(agree)]";
    let actions = [
        asked(HTML | COORDINATES, list),
        asked(HTML | COORDINATES | GET, list),
        asked(HTML | COORDINATES, "/Fields []"),
        asked(HTML, list),
        asked(COORDINATES, list),
        asked(XFDF | COORDINATES, list),
    ];
    let document = Document::open(form(&actions)).expect("the form opens");
    let button = ObjRef::new(20, 0);
    let pressed = Sender {
        pressed: Some((button, 112.75, 115.5)),
        ..Sender::default()
    };
    for (mapped, name) in [(None, "send."), (Some("go to"), "go+to."), (Some(" "), "")] {
        let mut editor = document.editor();
        if let Some(mapped) = mapped {
            let object = editor.get(button).expect("the button");
            let mut dict = object.as_dict().expect("a dictionary").clone();
            let mapped = PdfString::literal(mapped.as_bytes().to_vec());
            dict.insert(editor.intern(b"TM"), Object::String(mapped));
            editor.put(button, Object::Dict(dict));
        }
        let sent = |at: u32, sender: &Sender<'_>| {
            let said = submission(&editor, &action(&document, 40 + at), sender);
            said.expect("a payload")
        };
        let place = format!("{name}x=12&{name}y=4");
        let text = |sent: &Submission| String::from_utf8_lossy(&sent.body).into_owned();
        assert_eq!(text(&sent(0, &pressed)), format!("agree=Yes&{place}"));
        let got = format!("https://example.org/form?agree=Yes&{place}");
        assert_eq!(sent(1, &pressed).url, got);
        assert_eq!(text(&sent(2, &pressed)), place);
        // Not asked for, and not of a click on a field.
        assert_eq!(text(&sent(3, &pressed)), "agree=Yes");
        for pressed in [None, Some((ObjRef::new(3, 0), 1.0, 1.0))] {
            let sender = Sender {
                pressed,
                ..Sender::default()
            };
            assert_eq!(text(&sent(0, &sender)), "agree=Yes");
        }
        // Neither FDF nor XFDF has a place for it.
        for at in [4, 5] {
            assert_eq!(sent(at, &pressed), sent(at, &Sender::default()));
            assert!(!text(&sent(at, &pressed)).contains("x="));
        }
    }

    // 7: the update that has what has changed since the document was opened, which makes the
    // form of it that is filled in. 8 and 11 ask for nothing of a document that has none.
    let actions = [
        asked(UPDATES | ANNOTATIONS, list),
        asked(0, list),
        asked(HTML | UPDATES, list),
    ];
    let file = form(&actions);
    let document = Document::open(file.clone()).expect("the form opens");
    let blank = document.editor();
    let mut filled = document.editor();
    filled.fill_field("person.none", "now").expect("filled");
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let update = filled.save(&options).split_off(file.len());
    let ticked = [("agree", Has::State("Yes", "Yes"))];
    for (editor, update) in [(&blank, None), (&filled, Some(&update[..]))] {
        for (at, expected) in [
            (0, fdf(&ticked, None, "", None, update)),
            (1, fdf(&ticked, None, "", None, None)),
            (2, b"agree=Yes".to_vec()),
        ] {
            let said = submission(editor, &action(&document, 40 + at), &Sender::default());
            let said = said.expect("a payload").body;
            assert!(said == expected, "{at}: {}", String::from_utf8_lossy(&said));
        }
    }
    let whole = Document::open([file, update].concat()).expect("the document with its update");
    let fields = whole.form_fields();
    let now = fields.iter().find(|field| field.name == "person.none");
    let now = now.map(|field| &field.value);
    assert_eq!(now, Some(&FieldValue::Text("now".to_owned())));

    // 8: the markup annotations of the document, each with its window, and by itself or with 11
    // those that the user made who sends them. 11 says nothing without 8, nor either of them
    // where the data are not in FDF.
    let actions = [
        asked(ALL, list),
        asked(ANNOTATIONS, list),
        asked(OWN, list),
        asked(HTML | ANNOTATIONS, list),
        asked(XFDF | ANNOTATIONS, list),
        asked(PDF | ANNOTATIONS, list),
    ];
    let (marks, lists) = marks_from(40 + actions.len());
    let objects = [&actions[..], &marks].concat();
    let file = form_on(&lists, &objects);
    let document = Document::open(file.clone()).expect("the form opens");
    let editor = document.editor();
    for user in [None, Some("Ada"), Some(GRACE), Some("Eve")] {
        let sender = Sender {
            user,
            ..Sender::default()
        };
        let with = |marks: &[String]| fdf_with(marks, &ticked, None, "", None, None);
        for (at, expected) in [
            (0, Ok(with(&marks_of(None)))),
            (
                1,
                user.map(|user| with(&marks_of(Some(user))))
                    .ok_or(SubmitError::Flag(11)),
            ),
            (2, Ok(with(&[]))),
            (3, Ok(b"agree=Yes".to_vec())),
            (4, Ok(xfdf(&ticked, None))),
            (5, Ok(file.clone())),
        ] {
            let said = submission(&editor, &action(&document, 40 + at), &sender);
            let said = said.map(|said| said.body);
            let text = |it: &Result<Vec<u8>, SubmitError>| match it {
                Ok(body) => String::from_utf8_lossy(body).into_owned(),
                Err(error) => error.to_string(),
            };
            let (said_text, expected_text) = (text(&said), text(&expected));
            assert!(
                said == expected,
                "{at} by {user:?}:\n{said_text}\n---\n{expected_text}"
            );

            // Whoever gets them has the annotations then, on a copy without any.
            let Some(body) = said.ok().filter(|_| at < 2) else {
                continue;
            };
            let data = read_fdf_annotations(&body).expect("the annotations are read");
            let blank = form_on(&[String::new(), String::new()], &[]);
            let mut copy = Document::open(blank).expect("the form opens").editor();
            let told = import_annotations(&mut copy, &data, &AnnotationImport::default());
            let told = told.expect("they are imported");
            assert!(told.iter().all(|it| it.outcome == ImportOutcome::Added));
            let user = user.filter(|_| at == 1);
            for page in 0..2 {
                let has = annotate::on_page(&copy, page)
                    .expect("the page")
                    .annotations;
                let has = has.into_iter().filter(|it| it.kind.as_name() != "Widget");
                let has: Vec<_> = has
                    .map(|it| (it.kind.as_name().to_owned(), it.title.unwrap_or_default()))
                    .collect();
                let on_page = MARKS.iter().filter(|it| it.page == page as usize);
                let sent = on_page.filter(|it| it.is_sent(user));
                // A window has no text of its own but what its parent has.
                let by = |it: &Mark| match (it.kind, it.window) {
                    ("Popup", Some(of)) => MARKS[of].by,
                    _ => it.by,
                };
                let sent = sent.map(|it| (it.kind.to_owned(), by(it).to_owned()));
                assert_eq!(has, sent.collect::<Vec<_>>(), "{at} by {user:?}");
            }
        }
    }

    // 10: what a script of the field takes for a date, as 7.9.4 has it.
    let dates = [
        (
            "born",
            r#"/F << /S /JavaScript /JS (AFDate_FormatEx("dd/mm/yyyy");) >>"#,
            "1/2/2024",
            "D:20240201",
        ),
        (
            "due",
            r#"/K << /S /JavaScript /JS (AFDate_KeystrokeEx("mm/dd/yyyy");) >>"#,
            "1/2/2024",
            "D:20240102",
        ),
        (
            "at",
            r#"/F << /S /JavaScript /JS (AFDate_FormatEx("m/d/yy h:MM tt");) >>"#,
            "1/2/24 3:05 pm",
            "D:202401021505",
        ),
        (
            "when",
            r#"/F << /S /JavaScript /JS (AFDate_FormatEx("dd/mm/yyyy");) >>"#,
            "soon",
            "soon",
        ),
        (
            "price",
            r#"/F << /S /JavaScript /JS (AFNumber_Format(2, 0, 0, 0, "", true);) >>"#,
            "1/2/2024",
            "1/2/2024",
        ),
        ("note", "", "1/2/2024", "1/2/2024"),
    ];
    let mut objects: Vec<String> = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R 6 0 R 7 0 R 8 0 R 9 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>",
    ]
    .map(str::to_owned)
    .to_vec();
    let field = |(name, event, value, _): &(&str, &str, &str, &str)| {
        format!("<< /T ({name}) /FT /Tx /V ({value}) /AA << {event} >> >>")
    };
    objects.extend(dates.iter().map(field));
    objects.resize(39, "null".to_owned());
    for format in [0, HTML, XFDF] {
        objects.push(asked(format, ""));
        objects.push(asked(format | DATES, ""));
    }
    let objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    let document = Document::open(identified(&raw_pdf(&objects))).expect("the dates open");
    let editor = document.editor();
    for at in 0..6 {
        let said = submission(&editor, &action(&document, 40 + at), &Sender::default());
        let said = said.expect("a payload").body;
        let sent = dates.map(|(name, _, value, date)| {
            let is_canonical = at % 2 == 1;
            (name, Has::Text(if is_canonical { date } else { value }))
        });
        let expected = match at / 2 {
            0 => fdf(&sent, None, "", None, None),
            1 => url_encoded(&sent).into_bytes(),
            _ => xfdf(&sent, None),
        };
        assert!(said == expected, "{at}: {}", String::from_utf8_lossy(&said));
    }
}

/// The look of a button and an annotation may reach one object. It is in the file once, and says
/// there what it does of a page by its number, as the annotation's is to (Table 251).
#[test]
fn what_an_annotation_shares_with_a_button_is_said_in_words_of_the_file() {
    let widget = "/T (send) /FT /Btn /Ff 65536 /Subtype /Widget /Rect [0 0 9 9]";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [5 0 R 6 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".to_owned(),
        format!("<< {widget} /AP << /N 7 0 R >> >>"),
        "<< /Type /Annot /Subtype /Stamp /Rect [0 0 9 9] /A 8 0 R >>".to_owned(),
        String::new(),
        "<< /S /GoTo /D [4 0 R /Fit] >>".to_owned(),
        asked(1 << 7, "/Fields [(send)]"),
    ];
    let mut objects = objects.map(String::into_bytes);
    objects[6] = raw_stream("/Subtype /Form /BBox [0 0 9 9] /Also 8 0 R", b"");
    let document = Document::open(identified(&raw_pdf(&objects))).expect("the form opens");
    let said = submission(
        &document.editor(),
        &action(&document, 9),
        &Sender::default(),
    );
    let body = said.expect("a payload").body;
    let body = String::from_utf8_lossy(&body);
    assert!(
        body.contains("/Subtype /Stamp/Rect [0 0 9 9]/A 3 0 R/Page 0>>"),
        "{body}"
    );
    assert!(
        body.contains("3 0 obj\n<</S /GoTo/D [1 /Fit]>>\n"),
        "{body}"
    );
    assert!(
        body.contains("/BBox [0 0 9 9]/Also 3 0 R/Length 0>>"),
        "{body}"
    );
}

/// What is asked for is made whole or not at all: an action that says no URL, a file that is
/// not to be had, and a character that XML has not.
#[test]
fn what_cannot_be_sent_is_refused() {
    let no_url = "<< /S /SubmitForm /Flags 4 >>".to_owned();
    let document = Document::open(form(&[no_url])).expect("the form opens");
    let mut editor = document.editor();
    let nothing = Sender::default();
    let mut asked = action(&document, 40);
    assert_eq!(
        submission(&editor, &asked, &nothing),
        Err(SubmitError::NoUrl)
    );

    asked.url = Some("https://example.org/".to_owned());
    editor
        .fill_field("file", CHOSEN.0)
        .expect("a file is chosen");
    let unread = SubmitError::FileUnread {
        field: "file".to_owned(),
        path: CHOSEN.0.to_owned(),
    };
    assert_eq!(submission(&editor, &asked, &nothing).as_ref(), Err(&unread));
    assert_eq!(
        unread.to_string(),
        r#"file: the file "C:\\docs\\my \"cv\".txt" cannot be read"#
    );
    // An FDF file names it all the same, and says nothing of one that it is of.
    asked.format = SubmitFormat::default();
    let said = submission(&editor, &asked, &nothing).expect("a payload");
    let sent = Asked {
        list: None,
        flags: 0,
    }
    .sent(Some(CHOSEN.0));
    let expected = fdf(&sent, None, "", None, None);
    assert!(
        said.body == expected,
        "{}",
        String::from_utf8_lossy(&said.body)
    );

    editor.fill_field("person.name", "a\u{1}b").expect("filled");
    asked.format = SubmitFormat::Xfdf;
    let error = FormDataError::NotRepresentable("person.name".to_owned());
    assert_eq!(
        submission(&editor, &asked, &nothing),
        Err(SubmitError::Data(error))
    );
}

/// The names and values of a form that no password has opened are encrypted, and are not sent. The
/// document itself is, as it stands.
#[test]
fn a_locked_form_is_sent_as_a_document_alone() {
    // An FDF file, an HTML form, XFDF and the document.
    let actions = [0, 1 << 2, 1 << 5, 1 << 8].map(|flags| asked(flags, ""));
    let file = form(&actions);
    let plain = Document::open(file.clone()).expect("the form opens");
    let bytes = plain.editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: "one".to_owned(),
            owner_password: "two".to_owned(),
            permissions: -4,
            entropy: [0x31; 48],
        }),
        ..WriteOptions::default()
    });
    let written = Locked {
        bytes: bytes.clone(),
        key: Key::Password("one"),
    };
    rewritten("a form with a password", &file, written);
    let locked = Document::open(bytes.clone()).expect("it opens");
    let sent = |document: &Document, at: u32| {
        let action = action(&plain, 40 + at);
        let sent = submission(&document.editor(), &action, &Sender::default());
        sent.map(|sent| sent.body)
    };
    for at in 0..3 {
        let refused = SubmitError::Data(FormDataError::Locked);
        assert_eq!(sent(&locked, at), Err(refused), "{at}");
    }
    assert_eq!(sent(&locked, 3), Ok(bytes));

    locked.authenticate("one").expect("its password");
    let fields = |document: &Document| {
        let data = read_fdf(&sent(document, 0).expect("a payload"));
        data.expect("an FDF file").fields
    };
    assert_eq!(fields(&locked), fields(&plain));
    for at in 1..3 {
        assert_eq!(sent(&locked, at), sent(&plain, at), "{at}");
        assert!(sent(&locked, at).is_ok(), "{at}");
    }
}

/// The characters of an HTML form are in the encoding that the action names, and one that this
/// has not is written as a page would refer to it.
#[test]
fn a_form_is_sent_in_the_characters_that_its_action_names() {
    let sets = [
        ("", "%E2%82%AC+%E4%BD%A0"),
        ("/CharSet (utf-8)", "%E2%82%AC+%E4%BD%A0"),
        ("/CharSet (GBK)", "%80+%C4%E3"),
        ("/CharSet (BigFive)", "%A3%E1+%A7A"),
        ("/CharSet (Shift-JIS)", "%26%238364%3B+%26%2320320%3B"),
        ("/CharSet (UHC)", "%A2%E6+%26%2320320%3B"),
        // An HTML form is sent in neither.
        ("/CharSet (utf-16)", "%E2%82%AC+%E4%BD%A0"),
        ("/CharSet (none)", "%E2%82%AC+%E4%BD%A0"),
    ];
    let action_of = |(set, _): &(&str, &str)| {
        format!("<< /S /SubmitForm /F (https://example.org/) /Fields [9 0 R] {set} /Flags 4 >>")
    };
    let actions: Vec<String> = sets.iter().map(action_of).collect();
    let document = Document::open(form(&actions)).expect("the form opens");
    let mut editor = document.editor();
    let text = "\u{20AC} \u{4F60}";
    editor.fill_field("person.none", text).expect("filled");
    for (at, (set, expected)) in sets.iter().enumerate() {
        let action = action(&document, 40 + at as u32);
        let said = submission(&editor, &action, &Sender::default()).expect("a payload");
        let expected = format!("person.none={expected}");
        assert_eq!(String::from_utf8_lossy(&said.body), expected, "{set}");
    }
}

/// The fields of [`answered`], in its order: what each has, and what a reset leaves it with.
fn answers() -> [(&'static str, FieldValue, FieldValue); 10] {
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let state = |state: &str| FieldValue::State(state.to_owned());
    let many = |texts: &[&str]| FieldValue::Many(texts.iter().map(|it| (*it).to_owned()).collect());
    [
        // The group's default is that of each field in it that has none (Table 220).
        ("person.name", text("Ada"), text("nobody")),
        ("person.born", text("1815"), text("1800")),
        // Without one a field goes back to no value.
        ("note", text("later"), FieldValue::None),
        ("agree", state("Yes"), state("Off")),
        ("size", state("1"), state("0")),
        ("town", text("Paris"), text("London")),
        ("days", many(&["Monday", "Friday"]), many(&["Sunday"])),
        // One that is read-only is so to its user (Table 221), and not to a reset.
        ("fixed", text("12"), text("0")),
        ("same", text("as it was"), text("as it was")),
        // A push button has no value to go back to.
        ("go", FieldValue::None, FieldValue::None),
    ]
}

/// A form of [`answers`], and after its objects those of `more`, from number 40.
fn answered(more: &[String]) -> Vec<u8> {
    let look =
        |state: &str| format!("/Subtype /Widget /AP << /N << /Off 30 0 R /{state} 30 0 R >> >>");
    let place = |at: u32| {
        let (low, high) = (10 * at, 10 * at + 9);
        format!("/Subtype /Widget /Rect [10 {low} 90 {high}]")
    };
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /DR << /Font << /Helv 31 0 R >> >> \
         /DA (/Helv 0 Tf 0 g) /Fields [5 0 R 8 0 R 9 0 R 10 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R] >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots \
         [6 0 R 7 0 R 8 0 R 9 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R] >>"
            .to_owned(),
        "null".to_owned(),
        "<< /T (person) /FT /Tx /DV (nobody) /Kids [6 0 R 7 0 R] >>".to_owned(),
        format!("<< /Parent 5 0 R /T (name) /V (Ada) {} >>", place(1)),
        format!("<< /Parent 5 0 R /T (born) /V (1815) /DV (1800) {} >>", place(2)),
        format!("<< /T (note) /FT /Tx /V (later) {} >>", place(3)),
        format!("<< /T (agree) /FT /Btn /V /Yes /DV /Off /AS /Yes /Rect [10 40 19 49] {} >>", look("Yes")),
        "<< /T (size) /FT /Btn /Ff 32768 /V /1 /DV /0 /Kids [11 0 R 12 0 R] >>".to_owned(),
        format!("<< /Parent 10 0 R /AS /Off /Rect [10 50 19 59] {} >>", look("0")),
        format!("<< /Parent 10 0 R /AS /1 /Rect [20 50 29 59] {} >>", look("1")),
        format!(
            "<< /T (town) /FT /Ch /Ff 131072 /V (Paris) /DV (London) /Opt [(London) [(PAR) (Paris)]] {} >>",
            place(6)
        ),
        format!(
            "<< /T (days) /FT /Ch /Ff 2097152 /V [(Monday) (Friday)] /DV [(Sunday)] \
             /Opt [[(mon) (Monday)] [(fri) (Friday)] (Sunday)] {} >>",
            place(7)
        ),
        format!("<< /T (fixed) /FT /Tx /Ff 1 /V (12) /DV (0) /MaxLen 3 {} >>", place(8)),
        format!("<< /T (same) /FT /Tx /V (as it was) /DV (as it was) {} >>", place(9)),
        format!("<< /T (go) /FT /Btn /Ff 65536 {} >>", place(10)),
    ];
    objects.resize(29, "null".to_owned());
    let mut objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    objects.push(raw_stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 9 9]",
        b"",
    ));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objects.resize(39, b"null".to_vec());
    objects.extend(more.iter().map(|object| object.clone().into_bytes()));
    identified(&raw_pdf(&objects))
}

/// A reset leaves each field that its action lists, or each that it does not, with its default
/// value or with none (12.7.5.3), and an import gives each field that the file names the value
/// that it has there (12.7.5.4), in the form that is saved as in the one that is edited.
#[test]
fn reset_and_import() {
    let lists: [(&str, Option<&[&str]>); 5] = [
        ("", None),
        ("/Fields []", Some(&[])),
        ("/Fields [(person)]", Some(&["person"])),
        (
            "/Fields [7 0 R (nobody) 10 0 R (days) 3 0 R 99 0 R (go)]",
            Some(&["person.born", "size", "days", "go"]),
        ),
        (
            "/Fields [5 0 R (person.name) (fixed) (same) (note)]",
            Some(&["person", "fixed", "same", "note"]),
        ),
    ];
    let of = |entry: &str, flags: u32| format!("<< /S /ResetForm {entry} /Flags {flags} >>");
    let mut actions: Vec<String> = Vec::new();
    for (entry, _) in lists {
        actions.extend([of(entry, 0), of(entry, 1)]);
    }
    actions.push("<< /S /ImportData /F (answers.fdf) >>".to_owned());
    let file = answered(&actions);
    let document = Document::open(file.clone()).expect("the form opens");
    let values = |fields: &[Field]| {
        let values = fields
            .iter()
            .map(|field| (field.name.clone(), field.value.clone()));
        values.collect::<Vec<_>>()
    };
    let named = |values: &[(&'static str, FieldValue)]| {
        let values = values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()));
        values.collect::<Vec<_>>()
    };
    let before = answers().map(|(name, value, _)| (name, value));
    assert_eq!(values(&document.form_fields()), named(&before));
    let place = |name: &str| {
        let fields = document.form_fields();
        fields
            .iter()
            .find(|field| field.name == name)
            .expect("a field")
            .reference
    };
    let performed = |editor: &mut DocumentEditor, number: usize| {
        let object = Object::Ref(ObjRef::new(40 + number as u32, 0));
        let action = document.action_chain(&object).remove(0);
        editor.perform(action)
    };

    for (at, (entry, list)) in lists.iter().enumerate() {
        for exclude in [false, true] {
            let is_reset = |name: &str| {
                let is_of = |it: &&str| name == *it || name.starts_with(&format!("{it}."));
                list.is_none_or(|list| list.iter().any(is_of) != exclude)
            };
            let after = answers()
                .map(|(name, value, default)| (name, if is_reset(name) { default } else { value }));
            let changed = before
                .iter()
                .zip(&after)
                .filter(|(before, after)| before != after);
            let changed: Vec<ObjRef> = changed.map(|((name, _), _)| place(name)).collect();
            // A page is no field, and a reference to no object says nothing (7.3.10).
            let missing = if entry.contains("nobody") {
                let page = ActionTarget::Object(ObjRef::new(3, 0));
                vec![ActionTarget::Field("nobody".to_owned()), page]
            } else {
                Vec::new()
            };

            let mut editor = document.editor();
            let applied = Applied {
                changed,
                missing,
                skipped: Vec::new(),
            };
            let said = performed(&mut editor, 2 * at + usize::from(exclude));
            assert_eq!(said, Performed::Applied(applied), "{entry}, {exclude}");
            assert_eq!(
                values(&editor.fields()),
                named(&after),
                "{entry}, {exclude}"
            );
            let saved = editor.save(&WriteOptions::default());
            let saved = rewritten("reset", &file, &saved);
            assert_eq!(
                values(&saved.form_fields()),
                named(&after),
                "{entry}, {exclude}"
            );
        }
    }

    // The host reads the file that the action names, and what is in it goes into the form that
    // was reset: what the form has no field for, and what a field does not take, stays out.
    let given = [
        ("person.name", Has::Text("Grace")),
        ("person.born", Has::Nothing),
        ("person.home", Has::Text("New York")),
        ("agree", Has::State("Yes", "")),
        ("size", Has::State("2", "")),
        ("town", Has::Selected(&["PAR"])),
        ("days", Has::Selected(&["mon", "Sunday"])),
        ("fixed", Has::Text("7")),
        ("same", Has::Text("first")),
        ("go", Has::Text("on")),
        ("same", Has::Text("last")),
    ];
    let answers_file = fdf(&given, None, "", None, None);
    let mut editor = document.editor();
    performed(&mut editor, 0);
    let wanted = Action::ImportData {
        file: Some(NamedFile::Path(FilePath::parse("answers.fdf"))),
    };
    assert_eq!(performed(&mut editor, 10), Performed::Request(wanted));
    let done = import_data(&mut editor, &answers_file).expect("the file is read");
    let filled = ["person.name", "agree", "town", "days", "fixed", "same"];
    assert_eq!(done.filled, filled.map(place));
    assert_eq!(done.missing, ["person.home"]);
    let refused = done.refused.iter().map(|it| (it.field.as_str(), it.reason));
    assert_eq!(
        refused.collect::<Vec<_>>(),
        [
            ("size", FillError::ValueRefused),
            ("go", FillError::ValueRefused)
        ]
    );
    assert_eq!(done.skipped, []);
    // The file says which document it is of, and nothing in it is not read.
    assert_eq!(done.warnings, []);
    let identifier = done.file.id.as_ref().expect("its identifier");
    assert_eq!(identifier[0], b"one");
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let after = answers().map(|(name, _, default)| {
        let value = match name {
            "person.name" => text("Grace"),
            "agree" => FieldValue::State("Yes".to_owned()),
            "town" => text("Paris"),
            "days" => FieldValue::Many(vec!["Monday".to_owned(), "Sunday".to_owned()]),
            "fixed" => text("7"),
            "same" => text("last"),
            _ => default,
        };
        (name, value)
    });
    assert_eq!(values(&editor.fields()), named(&after));
    let saved = editor.save(&WriteOptions::default());
    let saved = rewritten("import", &file, &saved);
    assert_eq!(values(&saved.form_fields()), named(&after));

    // The user is barred from what is read-only after an import as before it, and what the
    // data of a form are sent as is what they are taken in as.
    assert!(editor.fill_field("fixed", "8").is_err());
    let sent = SubmitForm {
        url: Some("https://example.org/".to_owned()),
        ..SubmitForm::default()
    };
    let sent = submission(&editor, &sent, &Sender::default()).expect("a payload");
    let mut other = document.editor();
    performed(&mut other, 0);
    let done = import_data(&mut other, &sent.body).expect("the payload is read");
    assert_eq!((done.missing.len(), done.refused.len()), (0, 0));
    assert_eq!(values(&other.fields()), named(&after));

    assert_eq!(
        import_data(&mut other, b"%PDF-1.7"),
        Err(FormDataError::NotFdf)
    );
}

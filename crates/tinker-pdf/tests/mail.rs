//! A mail opened as a document, `Document::open_mail`: every part of a message on its
//! pages or attached, in the build that carries faces and in the one that carries none.
//!
//! The messages are written here, their parts in the codings and the characters that
//! mail is sent in, by this test's own hand. What is held is what a reader has of one:
//! the text of the pages, the pictures on them, and each file byte for byte.

#![cfg(feature = "mail")]

mod written_support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tinker_pdf::epub::xhtml::MarkupDefect;
use tinker_pdf::standalone::TranslationDefect::{self, EncodingGuessed, TransferCodingDamaged};
use tinker_pdf::{
    ArchiveRefusal, ArchiveWarning, Document, OpenError, OpenOptions, Page, RenderOptions,
    ResourceName, MAX_TEXT_CHARACTERS,
};
use tinker_pdf_cos::pages::{collect, content_bytes};
use tinker_pdf_filters::{crc32, deflate};
use written_support::synthesised;

/// A picture of one pixel, all red.
const RED: &[u8] =
    b"GIF89a\x01\0\x01\0\x80\0\0\xFF\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";

#[track_caller]
fn opened(message: &[u8]) -> Document {
    let document = Document::open_mail(message, &OpenOptions::default()).expect("a mail opens");
    synthesised("a mail", document)
}

/// The lines of a page, blank ones aside.
fn lines(page: &Page) -> Vec<String> {
    let text = page.text().plain_text();
    let lines = text.lines().map(|line| line.trim().to_owned());
    lines.filter(|line| !line.is_empty()).collect()
}

fn pages(document: &Document) -> Vec<Vec<String>> {
    let pages = (0..document.page_count()).map(|at| document.page(at).expect("a page"));
    pages.map(|page| lines(&page)).collect()
}

/// What the document says did not arrive as itself.
fn defects(document: &Document) -> Vec<(TranslationDefect, usize)> {
    let warnings = document.archive().expect("a report").warnings();
    let defect = |warning: &ArchiveWarning| match warning {
        ArchiveWarning::Translation { defect, count, .. } => Some((*defect, *count)),
        _ => None,
    };
    warnings.iter().filter_map(defect).collect()
}

/// How much of a page is red, in square points.
fn red(page: &Page) -> f64 {
    let options = RenderOptions {
        scale: 4.0,
        ..RenderOptions::default()
    };
    let image = page.render(&options);
    let pixels = image.data.chunks_exact(image.components());
    pixels
        .filter(|p| p[0] > 200 && p[1] < 50 && p[2] < 50)
        .count() as f64
        / 16.0
}

/// The files that the document has: the name each is filed under, the one it is saved
/// by, its type, and its bytes.
fn files(document: &Document) -> Vec<(String, String, String, Vec<u8>)> {
    let attached = document.attachments().into_iter();
    attached
        .map(|file| {
            let stream = file.stream.expect("its bytes are in the document");
            let info = document
                .embedded_file_info(stream)
                .expect("it is described");
            let data = document.embedded_file_data(stream).expect("it reads").data;
            let mime = info.mime_type.expect("it has a type");
            (file.name, file.filename, mime, data)
        })
        .collect()
}

/// Bytes in base64, in lines of 76 characters.
fn base64(bytes: &[u8]) -> Vec<u8> {
    let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    for group in bytes.chunks(3) {
        let held = group.iter().fold(0u32, |held, &b| held << 8 | u32::from(b));
        let held = held << (8 * (3 - group.len()));
        for place in 0..4 {
            let digit = digits[(held >> (18 - 6 * place) & 63) as usize];
            out.push(if place <= group.len() { digit } else { b'=' });
        }
        if out.len() % 78 == 76 {
            out.extend_from_slice(b"\r\n");
        }
    }
    out
}

/// Bytes in quoted-printable, all but letters escaped, in lines of 72 characters.
fn quoted_printable(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut column = 0;
    for &byte in bytes {
        let written = match byte.is_ascii_alphanumeric() {
            true => vec![byte],
            false => format!("={byte:02X}").into_bytes(),
        };
        column += written.len();
        out.extend(written);
        if column > 68 {
            out.extend_from_slice(b"=\r\n");
            column = 0;
        }
    }
    out
}

/// An entity: its fields, a line each, and its body.
fn entity(fields: &str, body: &[u8]) -> Vec<u8> {
    let fields = fields.trim_start().replace('\n', "\r\n");
    [fields.as_bytes(), b"\r\n\r\n", body].concat()
}

/// One that has parts, of which `kind` is the subtype.
fn multipart(fields: &str, kind: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    let boundary = format!("=_{kind}_{}", parts.len());
    let mut body = b"Parts, for a reader that knows of none.\r\n".to_vec();
    for part in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(part);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let kind = format!("Content-Type: multipart/{kind};\n boundary=\"{boundary}\"");
    let fields = match fields.trim() {
        "" => kind,
        fields => format!("{fields}\n{kind}"),
    };
    entity(&fields, &body)
}

/// All the bytes there are, a few times over: what a file is of.
fn any_bytes(count: usize) -> Vec<u8> {
    (0..count).map(|at| (at * 7 % 256) as u8).collect()
}

/// **Every part of a message is on its pages or attached to it**: the fields at its
/// head, of its two ways to say the same the one with markup, the picture that this asks
/// for, a text behind it, a message that was forwarded, on a page of its own with a file
/// of its own; and each file byte for byte, by its name.
#[test]
fn every_part_of_a_message_opens() {
    let markup = "<html><head><title>not this</title><style>p { color: blue }</style></head>\
                  <body><p>The figures are <b>below</b>.</p>\
                  <img src=\"cid:figure%201@example.org\" style=\"width:100px;height:50px\">\
                  <p>Größe: 3 €</p></body></html>";
    let related = multipart(
        "",
        "related",
        &[
            entity(
                "Content-Type: text/html; charset=utf-8\nContent-Transfer-Encoding: \
                 quoted-printable",
                &quoted_printable(markup.as_bytes()),
            ),
            entity(
                "Content-Type: image/gif; name=\"figure.gif\"\nContent-ID: <figure 1@example.org>\n\
                 Content-Disposition: inline\nContent-Transfer-Encoding: base64",
                &base64(RED),
            ),
        ],
    );
    let plain = entity(
        "Content-Type: text/plain",
        b"The figures are in the other one.",
    );
    let report = any_bytes(5_000);
    let forwarded = multipart(
        "From: Bob <bob@example.org>\nTo: alice@example.org\nSubject: Fwd: the draft",
        "mixed",
        &[
            entity(
                "Content-Type: text/plain",
                b"See what I have.\r\n\r\n-- \r\nBob",
            ),
            entity(
                "Content-Type: text/csv; charset=utf-8\n\
                 Content-Disposition: attachment; filename*0*=utf-8''Ma%C3%9F;\n \
                 filename*1=e.csv; modification-date=\"Fri, 21 Nov 1997 09:55:06 -0600\"\n\
                 Content-Description: what was measured\n\
                 Content-Transfer-Encoding: quoted-printable",
                &quoted_printable("a;b\r\nGröße;3\r\n".as_bytes()),
            ),
        ],
    );
    let message = multipart(
        "Return-Path: <alice@example.org>\n\
         Received: from a.example by b.example; Mon, 22 Nov 1997 09:55:06 -0600\n\
         From: =?utf-8?Q?Alice_M=C3=BCller?= <alice@example.org>\n\
         To: \"Roe, Carol\" <carol@example.org>,\n\tdan@example.org\n\
         Cc: eve@example.org\n\
         Date: Mon, 22 Nov 1997 09:55:06 -0600\n\
         Subject: =?iso-8859-1?B?RGllIEdy9t9l?=\n\
         MIME-Version: 1.0",
        "mixed",
        &[
            multipart("", "alternative", &[plain, related]),
            entity(
                "Content-Type: application/pdf; name=\"report.pdf\"\n\
                 Content-Disposition: attachment; filename=\"report.pdf\"\n\
                 Content-Transfer-Encoding: base64",
                &base64(&report),
            ),
            entity("Content-Type: message/rfc822", &forwarded),
            entity(
                "Content-Type: text/plain; charset=us-ascii",
                b"Sent by a list.",
            ),
            entity(
                "Content-Type: application/x-thing\nContent-Transfer-Encoding: 8bit",
                b"\xFF\0",
            ),
        ],
    );
    let document = opened(&message);

    let read = pages(&document);
    let [first, second, last] = &read[..] else {
        panic!("{} pages: {read:?}", read.len());
    };
    assert_eq!(
        first[..7],
        [
            "From: Alice Müller <alice@example.org>",
            "To: Roe, Carol <carol@example.org>, dan@example.org",
            "Cc: eve@example.org",
            "Date: Mon, 22 Nov 1997 09:55:06 -0600",
            "Subject: Die Größe",
            "Attachments: report.pdf, part-5.bin",
            "The figures are below.",
        ]
    );
    assert_eq!(first[7..], ["Größe: 3 €"]);
    assert_eq!(
        second[..],
        [
            "From: Bob <bob@example.org>",
            "To: alice@example.org",
            "Subject: Fwd: the draft",
            "Attachments: Maße.csv",
            "See what I have.",
            "--",
            "Bob",
        ]
    );
    assert_eq!(last[..], ["Sent by a list."]);

    // The picture, as large as the markup has it: 100 by 50 pixels of three quarters.
    let area = red(&document.page(0).expect("a page"));
    assert!((area - 75.0 * 37.5).abs() < 60.0, "{area}");
    assert_eq!(red(&document.page(1).expect("a page")), 0.0);

    let expected = |name: &str, mime: &str, data: &[u8]| {
        (
            name.to_owned(),
            name.to_owned(),
            mime.to_owned(),
            data.to_vec(),
        )
    };
    assert_eq!(
        files(&document),
        [
            expected("Maße.csv", "text/csv", "a;b\r\nGröße;3\r\n".as_bytes()),
            expected("part-5.bin", "application/x-thing", b"\xFF\0"),
            expected("report.pdf", "application/pdf", &report),
        ]
    );
    let table = &document.attachments()[0];
    assert_eq!(table.description.as_deref(), Some("what was measured"));
    let info = document.embedded_file_info(table.stream.expect("a stream"));
    let modified = info.expect("it is described").modified.expect("a date");
    assert_eq!(
        (modified.year, modified.hour, modified.utc_offset_minutes),
        (1997, 9, Some(-360))
    );

    let about = document.metadata();
    assert_eq!(about.title.as_deref(), Some("Die Größe"));
    assert_eq!(
        about.author.as_deref(),
        Some("Alice Müller <alice@example.org>")
    );
    // Its markup is no XML, which every page of markup says of itself.
    let warnings = document.archive().expect("a report").warnings();
    let not_xml = ArchiveWarning::Markup {
        item: String::new(),
        defect: MarkupDefect::NotXml,
    };
    assert_eq!(warnings, [not_xml]);
}

/// **A body is the same in every coding that it may be sent in**, and in every
/// character set that has it: the same document, but for what each says of itself.
#[test]
fn a_body_is_the_same_however_it_is_sent() {
    let of = |charset: &str, coding: &str, body: &[u8]| {
        let fields = format!(
            "Subject: a\nContent-Type: text/plain; charset={charset}\n\
             Content-Transfer-Encoding: {coding}"
        );
        opened(&entity(&fields, body))
    };
    let german = "Größe: „3“ — naïve façade\r\n\r\n  und so\r\n";
    let first = of("utf-8", "8bit", german.as_bytes());
    let subject = "Subject: a";
    assert_eq!(
        pages(&first),
        [[subject, "Größe: „3“ — naïve façade", "und so"]]
    );
    for (coding, body) in [
        ("binary", german.as_bytes().to_vec()),
        ("quoted-printable", quoted_printable(german.as_bytes())),
        ("BASE64", base64(german.as_bytes())),
    ] {
        let sent = of("UTF-8", coding, &body);
        assert!(sent.cos().bytes() == first.cos().bytes(), "{coding}");
    }
    // Each letter's place in the chart of its encoding.
    for (charset, bytes, expected) in [
        ("iso-8859-1", &b"Gr\xF6\xDFe"[..], "Größe"),
        ("windows-1251", b"\xCF\xF0\xE8\xE2\xE5\xF2", "Привет"),
        ("koi8-r", b"\xF0\xD2\xC9\xD7\xC5\xD4", "Привет"),
        ("iso-8859-7", b"\xC3\xE5\xE9\xDC", "Γειά"),
        ("shift_jis", b"\x93\xFA\x96\x7B\x8C\xEA", "日本語"),
        ("gb18030", b"\xD6\xD0\xCE\xC4", "中文"),
        ("big5", b"\xA4\xA4\xA4\xE5", "中文"),
        ("euc-kr", b"\xC7\xD1\xB1\xDB", "한글"),
        ("utf-16", b"\xFE\xFF\0a\0b", "ab"),
    ] {
        let sent = of(charset, "base64", &base64(bytes));
        assert_eq!(pages(&sent), [[subject, expected]], "{charset}");
        assert_eq!(defects(&sent), [], "{charset}");
        // Markup is in what the message says it is, whatever it says itself.
        if charset != "utf-16" {
            let markup = [b"<meta charset=iso-8859-5><p>", bytes].concat();
            let fields = format!("Subject: a\nContent-Type: text/html; charset=\"{charset}\"");
            let sent = opened(&entity(&fields, &markup));
            assert_eq!(pages(&sent), [[subject, expected]], "markup in {charset}");
        }
    }
}

/// What is damaged or not named of a body is said, and the rest of it is read.
#[test]
fn what_is_damaged_is_said() {
    let guessed = opened(&entity("Subject: a", b"Gr\xF6\xDFe"));
    assert_eq!(pages(&guessed), [["Subject: a", "Größe"]]);
    assert_eq!(defects(&guessed), [(EncodingGuessed, 2)]);
    let fields = "Subject: a\nContent-Transfer-Encoding: base64";
    let torn = opened(&entity(fields, b"aGVs*bG8="));
    assert_eq!(pages(&torn), [["Subject: a", "hello"]]);
    assert_eq!(defects(&torn), [(TransferCodingDamaged, 1)]);
}

/// **Nothing is fetched**: not a picture, a sheet or a face from a server or from beside
/// the message, by the host's provider either, which is asked for none; and what is
/// missing is said.
#[test]
fn nothing_is_fetched() {
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let host = move |_: &ResourceName| -> Option<Vec<u8>> {
        counted.fetch_add(1, Ordering::Relaxed);
        Some(RED.to_vec())
    };
    let markup = "<link rel=stylesheet href='https://example.org/a.css'>\
                  <base href='https://example.org/'>\
                  <style>@import 'b.css'; p { background: url(c.gif) }</style>\
                  <img src='https://example.org/seen?by=carol' width=1 height=1>\
                  <img src=figure.gif><img src='cid:nobody@example.org'><p>text";
    let mail = entity(
        "Subject: a\nContent-Type: text/html; charset=utf-8",
        markup.as_bytes(),
    );
    let options = OpenOptions::default().with_resources(Arc::new(host));
    let document = Document::open_mail(mail, &options).expect("it opens");
    let document = synthesised("a mail that asks", document);
    assert_eq!(asked.load(Ordering::Relaxed), 0);
    assert_eq!(pages(&document), [["Subject: a", "text"]]);
    let warnings = document.archive().expect("a report").warnings();
    let named = |what: &str| warnings.iter().any(|w| format!("{w:?}").contains(what));
    assert!(
        named("ImageNotDrawn") && named("StylesheetUnresolved"),
        "{warnings:?}"
    );
}

/// **A file's name is a name**: the last of a path, however it is written, and one of
/// its own in the document where two files have the same.
#[test]
fn an_attachment_has_a_name_and_no_path() {
    let part = |name: &str, body: &[u8]| {
        let fields =
            format!("Content-Type: text/x-a\nContent-Disposition: attachment; filename=\"{name}\"");
        entity(&fields, body)
    };
    let nameless = "Content-Type: application/pdf\nContent-Disposition: attachment";
    let mail = multipart(
        "Subject: a",
        "mixed",
        &[
            part("../../etc/passwd", b"1"),
            part("C:\\Users\\me\\a.b.txt", b"2"),
            part("/x/a.b.txt", b"3"),
            part("a.b (2).txt", b"4"),
            part("a.b.txt", b"5"),
            part(".hidden", b"6"),
            part(".hidden", b"7"),
            part("..", b"8"),
            entity(nameless, b"9"),
        ],
    );
    let document = opened(&mail);
    let mut read: Vec<_> = files(&document)
        .into_iter()
        .map(|f| (f.3, f.0, f.1))
        .collect();
    read.sort();
    let expected = [
        ("1", "passwd", "passwd"),
        ("2", "a.b.txt", "a.b.txt"),
        ("3", "a.b (2).txt", "a.b.txt"),
        ("4", "a.b (2) (2).txt", "a.b (2).txt"),
        ("5", "a.b (3).txt", "a.b.txt"),
        ("6", ".hidden", ".hidden"),
        ("7", ".hidden (2)", ".hidden"),
        ("8", "part-8.bin", "part-8.bin"),
        ("9", "part-9.pdf", "part-9.pdf"),
    ]
    .map(|(data, name, filename)| {
        (
            data.as_bytes().to_vec(),
            name.to_owned(),
            filename.to_owned(),
        )
    });
    assert_eq!(read, expected);
}

/// What is a picture and asked for by nothing is on the page where it stands, and is a
/// file too where it has a name; what the markup shows is no file, unless it says that it
/// is; and a link to a part leaves it one.
#[test]
fn a_picture_is_on_the_page_or_attached() {
    let picture = |fields: &str| {
        let fields = format!("Content-Type: image/gif{fields}");
        entity(
            &format!("{fields}\nContent-Transfer-Encoding: base64"),
            &base64(RED),
        )
    };
    let markup = |markup: &str| entity("Content-Type: text/html", markup.as_bytes());
    let shows = markup("<img src=\"cid:a@b\" style=\"width:40px;height:40px\">");
    let styles = markup("<style>p{background:url('CID:a%40b')}</style><p>&nbsp;<br>&nbsp;");
    let links = markup("<a href=\"cid:a@b\">a file</a>");
    let of = |disposition: &str| {
        let named = "\nContent-ID: <a@b>\nContent-Disposition: inline; filename=x.gif";
        picture(&named.replace("inline", disposition))
    };
    let tiff = entity("Content-Type: image/tiff", b"II*\0\x08\0\0\0\0\0\0\0\0\0");
    // What a message has, the files that it comes to, and whether the picture is seen.
    for (parts, files, is_seen) in [
        (vec![picture("")], vec![], true),
        (vec![of("inline")], vec!["x.gif"], true),
        (vec![shows.clone(), of("inline")], vec![], true),
        (vec![shows, of("attachment")], vec!["x.gif"], true),
        (vec![styles, picture("\nContent-ID: <a@b>")], vec![], true),
        (vec![links, of("attachment")], vec!["x.gif"], false),
        // One that no page of markup draws is a file.
        (vec![tiff], vec!["part-1.bin"], false),
    ] {
        let document = opened(&multipart("Subject: a", "mixed", &parts));
        let names = self::files(&document).into_iter().map(|file| file.0);
        assert!(names.eq(files.iter().copied()), "not {files:?}");
        let area = red(&document.page(0).expect("a page"));
        assert_eq!(area > 0.0, is_seen, "{files:?}: {area}");
    }
}

/// **What is put into a message's markup is set as itself**, whatever sheet the markup
/// has: the head of the message and the lines of its texts each where they stand, in
/// their face and their size, and in black.
#[test]
fn a_sheet_sets_only_its_own_markup() {
    let hostile = "<style>* { font-size: 3px !important; color: white !important; \
                   letter-spacing: 9px !important } div, p, b { display: none !important; \
                   text-indent: 500px !important } body div p { visibility: hidden !important; \
                   text-transform: uppercase; float: right !important }</style>\
                   <section>the markup</section>";
    let of = |markup: &str| {
        opened(&multipart(
            "From: a@example.org\nSubject: a letter",
            "mixed",
            &[
                entity("Content-Type: text/plain", b"one\r\n  two"),
                entity("Content-Type: text/html", markup.as_bytes()),
                entity("Content-Type: text/plain", b"three"),
            ],
        ))
    };
    let plain = of("<style></style><section>the markup</section>");
    let hostile = of(hostile);
    let ours = |document: &Document| {
        let page = document.page(0).expect("a page").text();
        let lines = page.lines();
        let chars = lines.iter().flat_map(|line| &line.chars);
        let chars = chars.map(|c| (c.text.clone(), c.origin, c.size, c.font.clone()));
        let chars: Vec<_> = chars.collect();
        // What stands before the markup, which may be anywhere.
        let end = chars
            .windows(3)
            .position(|c| c[0].0 == "t" && c[1].0 == "h" && c[2].0 == "e");
        chars[..end.expect("the markup is there")].to_vec()
    };
    let (expected, set) = (ours(&plain), ours(&hostile));
    let text: String = expected.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(
        text.split_whitespace().collect::<String>(),
        "From:a@example.orgSubject:aletteronetwo"
    );
    assert_eq!(set, expected);
    assert_eq!(pages(&hostile)[0].last().map(String::as_str), Some("three"));
    let page = &collect(hostile.cos())[0];
    let content = content_bytes(hostile.cos(), page);
    let content = String::from_utf8_lossy(&content);
    let (ours, markup) = content.split_once("two").expect("our text is before it");
    let (black, white) = ("0 0 0 rg", "1 1 1 rg");
    assert!(ours.contains(black) && !ours.contains(white), "{ours}");
    assert!(markup.contains(white), "{markup}");
}

/// A text is set as a plain text opened by itself is: its columns, its boxes, a page to
/// a form feed, and as small as has its lines fit; and one whose lines are the reader's
/// goes on over the page, with a bar beside what is quoted.
#[test]
fn a_text_is_set_as_plain_text_is() {
    let columns = "0123456789".repeat(8);
    let body = format!("{columns}\r\n┌─┐\r\n│\ta\r\n\u{C}next\0");
    let fields = "Subject: a\nContent-Type: text/plain; charset=utf-8";
    let document = opened(&entity(fields, body.as_bytes()));
    assert_eq!(
        pages(&document)[0],
        ["Subject: a", &columns, "┌─┐", "│       a"]
    );
    assert_eq!(pages(&document)[1], ["next"]);
    assert_eq!(defects(&document), [(TranslationDefect::ControlDropped, 1)]);
    let page = document.page(0).expect("a page").text();
    let sizes: Vec<_> = page.lines().iter().map(|line| line.chars[0].size).collect();
    assert_eq!(sizes[0], 12.0);
    assert!(sizes[1..].iter().all(|size| *size == 7.5), "{sizes:?}");

    // Twelve words, of which ten go on a line of the page, and nine beside a bar.
    let words = "word ".repeat(12);
    let body = format!("{words}\r\nend\r\n\r\n> {words}\r\n> end\r\n>> deeper\r\n\r\n-- \r\nme");
    let fields = "Subject: a\nContent-Type: text/plain; format=flowed";
    let document = opened(&entity(fields, body.as_bytes()));
    let page = document.page(0).expect("a page");
    let (ten, nine) = ("word ".repeat(10), "word ".repeat(9));
    let expected = [
        ten.trim_end(),
        "word word end",
        nine.trim_end(),
        "word word word end",
        "deeper",
        "--",
        "me",
    ];
    assert_eq!(lines(&page)[1..], expected);
    let text = page.text();
    let begins = text.lines().into_iter().skip(1).map(|l| l.chars[0].origin);
    let begins: Vec<(f64, f64)> = begins.collect();
    let bars: Vec<f64> = begins.iter().map(|at| (at.0 - 36.0) / 7.5).collect();
    assert_eq!(bars, [0.0, 0.0, 1.0, 1.0, 2.0, 0.0, 0.0]);
    // Two lines apart where a blank one is between them, on either side of a quotation.
    let apart = begins.windows(2).map(|at| (at[0].1 - at[1].1) / 14.4);
    let apart: Vec<f64> = apart.map(f64::round).collect();
    assert_eq!(apart, [1.0, 2.0, 1.0, 1.0, 2.0, 1.0]);
}

/// Two documents of markup are each set by their own sheet, on pages of their own.
#[test]
fn each_document_of_markup_has_its_own_pages() {
    let page = |size: u32, text: &str| {
        let markup = format!("<style>p {{ font-size: {size}px }}</style><p id=a>{text}");
        entity("Content-Type: text/html", markup.as_bytes())
    };
    let note = entity("Content-Type: text/plain", b"between");
    let parts = [page(20, "one"), note, page(40, "two")];
    let document = opened(&multipart("Subject: a", "mixed", &parts));
    assert_eq!(
        pages(&document),
        [vec!["Subject: a", "one", "between"], vec!["two"]]
    );
    let size = |page: u32, line: usize| {
        let text = document.page(page).expect("a page").text();
        text.lines()[line].chars[0].size
    };
    assert_eq!((size(0, 1), size(1, 0)), (15.0, 30.0));
}

/// What is asked of the bytes by other doors: a gzip file is the mail it wraps; no bytes
/// are no mail, nor are bytes that begin with no field; and a mail is no document to an
/// open that is not told it is one.
#[test]
fn a_mail_opens_by_name_and_no_other_way() {
    let mail = b"Subject: a\n\nb";
    let mut gzip = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    gzip.extend_from_slice(&deflate(mail));
    gzip.extend_from_slice(&crc32(mail).to_le_bytes());
    gzip.extend_from_slice(&(mail.len() as u32).to_le_bytes());
    let wrapped = opened(&gzip);
    assert!(wrapped.cos().bytes() == opened(mail).cos().bytes());
    assert_eq!(wrapped.gzip_layers(), 1);

    let refusal = |bytes: &[u8]| Document::open_mail(bytes, &OpenOptions::default()).err();
    assert_eq!(refusal(b""), Some(OpenError::Empty));
    assert!(matches!(refusal(&gzip[..20]), Some(OpenError::Gzip(_))));
    let none = Some(OpenError::UnsupportedArchive(ArchiveRefusal::NotAMail));
    for bytes in [
        &b"no mail"[..],
        b"\n\n",
        RED,
        b"%PDF-1.7\n1 0 obj",
        b"\0\0:",
    ] {
        assert_eq!(refusal(bytes), none, "{bytes:?}");
    }
    assert_eq!(
        Document::open(mail.as_slice()).err(),
        Some(OpenError::NotAPdf)
    );
    let long = [b"Subject: a\n\n".to_vec(), vec![b'x'; MAX_TEXT_CHARACTERS]].concat();
    let too_large = OpenError::UnsupportedArchive(ArchiveRefusal::TooLarge);
    assert_eq!(refusal(&long), Some(too_large));
}

/// A message cut off at any of its bytes is one, with as much of it as there is.
#[test]
fn a_message_that_was_cut_off_opens() {
    let mail = multipart(
        "Subject: a =?utf-8?Q?b=C3=A9?=",
        "mixed",
        &[
            multipart(
                "",
                "alternative",
                &[
                    entity("Content-Type: text/plain", b"one"),
                    entity("Content-Type: text/html", b"<p>two<img src=cid:a@b>"),
                ],
            ),
            entity(
                "Content-Type: image/gif\nContent-ID: <a@b>\nContent-Transfer-Encoding: base64",
                &base64(RED),
            ),
            entity(
                "Content-Disposition: attachment; filename*=utf-8''%C3%A9",
                b"three",
            ),
        ],
    );
    for end in (0..mail.len()).step_by(11) {
        let options = OpenOptions::default();
        match Document::open_mail(&mail[..end], &options) {
            Ok(document) => {
                synthesised(&format!("cut at {end}"), document);
            }
            Err(refused) => assert!(end < 9, "{end}: {refused:?}"),
        }
    }
}

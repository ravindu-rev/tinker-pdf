//! The reader of messages held to the examples that the RFCs have, and to what each of
//! them says of a message that is not as they would have it.

use tinker_pdf_cos::Date;

use super::coding::{self, characters, Defects};
use super::message::{self, date, File, Mail, Message, Shown, Text};
use crate::standalone::TranslationDefect::{
    self, CharsetNotDecoded, EncodingGuessed, MalformedText, NestingTooDeep, PartsLeftOut,
    PartsNotFound, TransferCodingDamaged, TransferCodingUnknown, UnmappedByte,
};
use crate::DocumentLimits;

/// A message whose lines end as a server has them end.
fn lines(text: &str) -> Vec<u8> {
    text.replace('\n', "\r\n").into_bytes()
}

/// `bytes`, read under the engine's own limits.
fn read(bytes: &[u8]) -> Option<Message> {
    message::read(bytes, &DocumentLimits::DEFAULT)
}

#[track_caller]
fn message(text: &str) -> Message {
    read(&lines(text)).expect("a message")
}

fn defects(message: Message) -> Vec<(TranslationDefect, usize)> {
    message.defects.into_iter().collect()
}

fn text(text: &str) -> Shown {
    Shown::Text(Text::typed(text.to_owned()))
}

/// `body` undone, and how much of it was damaged.
fn undone(body: &str, coding: &str) -> (String, Vec<(TranslationDefect, usize)>) {
    let mut defects = Defects::default();
    let bytes = coding::decoded(body.as_bytes(), Some(coding), &mut defects);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (text, defects.into_iter().collect())
}

/// RFC 2045 6.7's example and its rules, and what is none.
#[test]
fn quoted_printable_is_undone() {
    let example = "Now's the time =\r\nfor all folk to come=\r\n to the aid of their country.";
    let whole = "Now's the time for all folk to come to the aid of their country.";
    for (body, expected) in [
        (example, whole),
        ("a=3Db=3d=C3=A9\n", "a=b=é\n"),
        // White space at the end of a line was put there on the way, and a soft end
        // has it before it or behind it.
        (
            "one  \t\r\ntwo=20\r\nthree = \t\r\nfour\t",
            "one\r\ntwo \r\nthree four",
        ),
        ("=\r\n=\r\nx=", "x"),
        ("", ""),
        ("\n\r\n", "\n\r\n"),
    ] {
        assert_eq!(
            undone(body, "Quoted-Printable"),
            (expected.to_owned(), vec![]),
            "{body:?}"
        );
    }
    let (left, said) = undone("50=% =G1 =4 =", "quoted-printable");
    assert_eq!(
        (left.as_str(), said),
        ("50=% =G1 =4 ", vec![(TransferCodingDamaged, 3)])
    );
}

/// RFC 2045 6.8: what is not in the alphabet is passed over, and the end of a group
/// that a pad says is not that of what follows.
#[test]
fn base64_is_undone() {
    for (body, expected, damaged) in [
        ("aGVsbG8=", "hello", 0),
        ("aGVs\r\nbG8", "hello", 0),
        ("aGk=aGk=", "hihi", 0),
        ("a!G-k_=", "hi", 3),
        ("aGkx=", "hi1", 0),
        // Six bits are no byte.
        ("aGkxa", "hi1", 1),
        ("====", "", 0),
        ("", "", 0),
    ] {
        let said: &[_] = if damaged == 0 {
            &[]
        } else {
            &[(TransferCodingDamaged, damaged)]
        };
        assert_eq!(
            undone(body, "BASE64"),
            (expected.to_owned(), said.to_vec()),
            "{body}"
        );
    }
    // Those that are the bytes themselves, and one that nobody defines (6.4).
    for coding in ["7bit", "8bit", " Binary ", ""] {
        assert_eq!(undone("a=3D\0", coding), ("a=3D\0".to_owned(), vec![]));
    }
    let unknown = (TransferCodingUnknown, 1);
    assert_eq!(
        undone("a=3D", "x-token"),
        ("a=3D".to_owned(), vec![unknown])
    );
}

/// A text in each kind of encoding that a message may name, by whichever of its names,
/// and in none.
#[test]
fn a_text_is_read_in_what_it_says_it_is_in() {
    for (bytes, charset, expected, said) in [
        (&b"plain"[..], None, "plain", None),
        (b"plain", Some("US-ASCII"), "plain", None),
        ("größer".as_bytes(), Some("us-ascii"), "größer", None),
        (b"gr\xF6\xDFer", None, "größer", Some((EncodingGuessed, 2))),
        (b"gr\xF6\xDFer", Some("iso-8859-1"), "größer", None),
        ("größer".as_bytes(), Some("UTF-8"), "größer", None),
        (
            b"gr\xF6er",
            Some("utf8"),
            "gr\u{FFFD}er",
            Some((MalformedText, 1)),
        ),
        (b"\xCF\xF0\xE8", Some(" windows-1251 "), "При", None),
        (
            b"\xAAx",
            Some("windows-1253"),
            "\u{FFFD}x",
            Some((UnmappedByte, 1)),
        ),
        (b"\xC4\xE3\xBA\xC3", Some("GB2312"), "你好", None),
        (b"\x82\xB1\x82\xF1", Some("shift_jis"), "こん", None),
        (b"\xBE\xC8\xB3\xE7", Some("ks_c_5601-1987"), "안녕", None),
        (b"\xA7\x41\xA6\x6E", Some("big5"), "你好", None),
        (b"a\0b\0", Some("utf-16le"), "ab", None),
        (b"\0a\0b", Some("utf-16be"), "ab", None),
        // The mark says which of the two it is, whatever the name.
        (b"\xFE\xFF\0a\0b", Some("utf-16"), "ab", None),
        (b"\xFF\xFEa\0b\0", Some("utf-16"), "ab", None),
        (b"\xEF\xBB\xBFx", Some("utf-8"), "x", None),
        // One that is known and not read, and one that is none.
        (
            b"\x1B$B",
            Some("iso-2022-jp"),
            "\u{1B}$B",
            Some((CharsetNotDecoded, 1)),
        ),
        (b"x", Some("klingon"), "x", Some((CharsetNotDecoded, 1))),
        (b"x", Some(""), "x", None),
    ] {
        let mut defects = Defects::default();
        let read = characters(bytes, charset, &mut defects);
        assert_eq!(read, expected, "{charset:?}");
        assert!(defects.into_iter().eq(said), "{charset:?}");
    }
}

/// What the subject of a message whose field is written `field` says.
fn subject(field: &str) -> String {
    let message = message(&format!("Subject:{field}\n\n"));
    message.mail.field("Subject").unwrap_or_default().to_owned()
}

/// RFC 2047's examples (8): the table of what is shown of each, and its headers.
#[test]
fn encoded_words_are_shown_as_their_examples() {
    for (written, shown) in [
        ("(=?ISO-8859-1?Q?a?=)", "(a)"),
        ("(=?ISO-8859-1?Q?a?= b)", "(a b)"),
        ("(=?ISO-8859-1?Q?a?= =?ISO-8859-1?Q?b?=)", "(ab)"),
        ("(=?ISO-8859-1?Q?a?=  =?ISO-8859-1?Q?b?=)", "(ab)"),
        ("(=?ISO-8859-1?Q?a?=\n    =?ISO-8859-1?Q?b?=)", "(ab)"),
        ("(=?ISO-8859-1?Q?a_b?=)", "(a b)"),
        ("(=?ISO-8859-1?Q?a?= =?ISO-8859-2?Q?_b?=)", "(a b)"),
        (
            " =?ISO-8859-1?B?SWYgeW91IGNhbiByZWFkIHRoaXMgeW8=?=\n    \
             =?ISO-8859-2?B?dSB1bmRlcnN0YW5kIHRoZSBleGFtcGxlLg==?=",
            "If you can read this you understand the example.",
        ),
        // A character that is cut in two between two words of one encoding.
        (" =?utf-8?Q?gr=C3?= =?UTF-8?Q?=B6=C3=9F?=er", "größer"),
        // A language behind the encoding (RFC 2231 5).
        ("=?US-ASCII*EN?Q?Keith_Moore?=", "Keith Moore"),
        // None of these is a word, and stands as it is written.
        ("=?utf-8?X?a?=", "=?utf-8?X?a?="),
        ("=?utf-8?Q?a", "=?utf-8?Q?a"),
        ("=??Q?a?= =?a b?Q?c?=", "=??Q?a?= =?a b?Q?c?="),
        ("=?=?=?utf-8?q?ok?=", "=?=?ok"),
        // White space, folded or not, is a space; a control character is nothing.
        ("  a\t b\n  c\u{1}d ", "a b cd"),
    ] {
        assert_eq!(subject(written), shown, "{written}");
    }
    let message = message(
        "From: =?US-ASCII?Q?Keith_Moore?= <moore@cs.utk.edu>\n\
         To: =?ISO-8859-1?Q?Keld_J=F8rn_Simonsen?= <keld@dkuug.dk>\n\
         CC: =?ISO-8859-1?Q?Andr=E9?= Pirard <PIRARD@vm1.ulg.ac.be>\n\
         CC: \"Doe, \\\"J\\\"\" <j@example.org>\n\
         Reply-To:\n\
         X-Other: not shown\n\
         Date: Fri, 21 Nov 1997 09:55:06 -0600\n\n",
    );
    assert_eq!(
        message.mail.fields,
        [
            ("From", "Keith Moore <moore@cs.utk.edu>".to_owned()),
            ("To", "Keld Jørn Simonsen <keld@dkuug.dk>".to_owned()),
            (
                "Cc",
                "André Pirard <PIRARD@vm1.ulg.ac.be>, Doe, \"J\" <j@example.org>".to_owned()
            ),
            ("Date", "Fri, 21 Nov 1997 09:55:06 -0600".to_owned()),
        ]
    );
}

/// One file, of a message whose only part has these fields.
#[track_caller]
fn file(fields: &str) -> File {
    let message = message(&format!("{fields}\n\nx"));
    let [file] = &message.files[..] else {
        panic!("{} files: {fields}", message.files.len());
    };
    file.clone()
}

/// The name that a file has by its parameters: RFC 2231's examples (3, 4, 4.1), the
/// words that are not to be there and are, and quotes, comments and paths.
#[test]
fn a_file_has_the_last_of_its_names() {
    let name = |parameters: &str| {
        file(&format!(
            "Content-Type: application/x-stuff\nContent-Disposition: attachment; {parameters}"
        ))
        .name
    };
    for (parameters, expected) in [
        ("filename=genome.jpeg", Some("genome.jpeg")),
        (
            "filename = \"a \\\"b\\\"; c.txt\" ; size=3",
            Some("a \"b\"; c.txt"),
        ),
        ("filename=\"C:\\\\dir\\\\one.txt\"", Some("one.txt")),
        ("filename=\"C:\\dir\\two.txt\"", Some("two.txt")),
        ("filename=\"/etc/passwd\"", Some("passwd")),
        ("filename=\"..\\..\\..\\x.exe\"", Some("x.exe")),
        ("filename=\"../a/..\"", None),
        ("filename=\"a/\"", None),
        ("filename=\" . \"", None),
        ("filename=\"\"", None),
        ("filename=My Report (1).pdf", Some("My Report (1).pdf")),
        // Read backwards it would seem to end in `.txt`.
        ("filename=\"a\u{202E}txt.exe\u{7}\"", Some("atxt.exe")),
        (
            "filename*=us-ascii'en-us'This%20is%20%2A%2A%2Afun%2A%2A%2A",
            Some("This is ***fun***"),
        ),
        (
            "filename*0*=us-ascii'en'This%20is%20even%20more%20;\n \
             filename*1*=%2A%2A%2Afun%2A%2A%2A%20;\n filename*2=\"isn't it!\"",
            Some("This is even more ***fun*** isn't it!"),
        ),
        (
            "filename*1=b; filename*0=a; filename*3=d; filename=z",
            Some("ab"),
        ),
        ("filename*0*=utf-8''%C3; filename*1*=%A9", Some("é")),
        (
            "filename=plain; filename*=UTF-8''%e2%82%ac.txt",
            Some("€.txt"),
        ),
        ("filename*=UTF-8''..%2F..%2Fup.txt", Some("up.txt")),
        ("filename=\"=?utf-8?B?w6kudHh0?=\"", Some("é.txt")),
        ("filename", None),
    ] {
        assert_eq!(name(parameters).as_deref(), expected, "{parameters}");
    }
    // The type's own name is the file's where the disposition has none, and has a file
    // be one that says nothing more of itself.
    let named = file("Content-Type: application/pdf; name=\"a.pdf\"");
    assert_eq!(named.name.as_deref(), Some("a.pdf"));
    let both =
        file("Content-Type: image/x; name=a.gif\nContent-Disposition: attachment; filename=b.gif");
    assert_eq!(both.name.as_deref(), Some("b.gif"));
}

/// What else is said of a file, comments and all, and its bytes.
#[test]
fn a_file_is_described_by_its_fields() {
    let read = file(
        "Content-Type: Image/JPEG (a picture (of one)) ; name=x\n\
         Content-Disposition: attachment; filename=genome.jpeg;\n \
         modification-date=\"Wed, 12 Feb 1997 16:29:51 -0500\";\n \
         creation-date=\"no date\"\n\
         Content-Description: a =?utf-8?Q?complete?= map\n of the human genome\n\
         Content-ID: <foo4%25foo1@bar.net>\n\
         Content-Transfer-Encoding: base64 (as it should be)",
    );
    assert_eq!(read.mime, "image/jpeg");
    assert_eq!(
        read.description.as_deref(),
        Some("a complete map of the human genome")
    );
    assert_eq!(read.id.as_deref(), Some("foo4%25foo1@bar.net"));
    assert_eq!((read.created, read.is_attached), (None, true));
    let modified = read.modified.expect("a date");
    assert_eq!(
        modified,
        Date {
            year: 1997,
            month: 2,
            day: 12,
            hour: 16,
            minute: 29,
            second: 51,
            utc_offset_minutes: Some(-300),
        }
    );
}

/// RFC 5322's dates (3.3, 4.3, A.1.1, A.5, A.6.2), and what is none.
#[test]
fn a_date_is_read() {
    let at = |year, month, day, hour, minute, second, utc_offset_minutes| {
        Some(Date {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_minutes,
        })
    };
    for (text, expected) in [
        (
            "Fri, 21 Nov 1997 09:55:06 -0600",
            at(1997, 11, 21, 9, 55, 6, Some(-360)),
        ),
        (
            "Thu,\r\n 13\r\n Feb\r\n 1969\r\n 23:32\r\n -0330 (Newfoundland)",
            at(1969, 2, 13, 23, 32, 0, Some(-210)),
        ),
        (
            "21 Nov 97 09:55:06 GMT",
            at(1997, 11, 21, 9, 55, 6, Some(0)),
        ),
        (
            "1 JANUARY 04 00:00 PDT",
            at(2004, 1, 1, 0, 0, 0, Some(-420)),
        ),
        ("1 Jan 104 00:00 A", at(2004, 1, 1, 0, 0, 0, None)),
        (
            "31 Dec 2016 23:59:60 +0000",
            at(2016, 12, 31, 23, 59, 59, Some(0)),
        ),
        (
            "1 Jul 2003 10:52:37 -0000",
            at(2003, 7, 1, 10, 52, 37, None),
        ),
        (
            "1 Jul 2003 10:52:37 +05x0",
            at(2003, 7, 1, 10, 52, 37, None),
        ),
        ("", None),
        ("32 Jul 2003 10:52", None),
        ("1 Jux 2003 10:52", None),
        ("1 Jul 2003 24:00", None),
        ("1 Jul 2003 10", None),
        ("1 Jul 12003 10:00", None),
        ("1 Jul -3 10:00", None),
        ("+1 Jul 2003 10:00", None),
        ("1 Jul 2003 10:-1", None),
    ] {
        assert_eq!(date(text), expected, "{text}");
    }
}

/// RFC 2046 5.1.1's example: what stands before the first boundary and behind the last
/// is nobody's, a part without a header is plain text, and the end of a line before a
/// boundary is the boundary's.
#[test]
fn a_message_in_parts_is_read_as_the_example() {
    let message = message(
        "From: Nathaniel Borenstein <nsb@bellcore.com>\n\
         To: Ned Freed <ned@innosoft.com>\n\
         Date: Sun, 21 Mar 1993 23:56:48 -0800 (PST)\n\
         Subject: Sample message\n\
         MIME-Version: 1.0\n\
         Content-type: multipart/mixed; boundary=\"simple boundary\"\n\
         \n\
         This is the preamble.  It is to be ignored, though it\n\
         is a handy place for composition agents to include an\n\
         explanatory note to non-MIME conformant readers.\n\
         \n\
         --simple boundary\n\
         \n\
         This is implicitly typed plain US-ASCII text.\n\
         It does NOT end with a linebreak.\n\
         --simple boundary  \n\
         Content-type: text/plain; charset=us-ascii\n\
         \n\
         This is explicitly typed plain US-ASCII text.\n\
         It DOES end with a linebreak.\n\
         \n\
         --simple boundary--\n\
         \n\
         This is the epilogue.  It is also to be ignored.\n",
    );
    assert_eq!(
        message.mail.shown,
        [
            text(
                "This is implicitly typed plain US-ASCII text.\r\n\
                 It does NOT end with a linebreak."
            ),
            text(
                "This is explicitly typed plain US-ASCII text.\r\n\
                 It DOES end with a linebreak.\r\n"
            ),
        ]
    );
    assert_eq!((message.files.len(), defects(message)), (0, vec![]));
}

/// RFC 2049's complex message (A): five parts, one of them two in parallel, one text
/// that is enriched and one that is a message in another encoding.
#[test]
fn a_message_of_many_kinds_is_read_as_the_example() {
    let message = message(
        "MIME-Version: 1.0\n\
         From: Nathaniel Borenstein <nsb@nsb.fv.com>\n\
         Subject: A multipart example\n\
         Content-Type: multipart/mixed;\n              boundary=unique-boundary-1\n\
         \n\
         --unique-boundary-1\n\
         \n\
         ... Some text appears here ...\n\
         --unique-boundary-1\n\
         Content-type: text/plain; charset=US-ASCII\n\
         \n\
         This could have been part of the previous part.\n\
         --unique-boundary-1\n\
         Content-Type: multipart/parallel; boundary=unique-boundary-2\n\
         \n\
         --unique-boundary-2\n\
         Content-Type: audio/basic\n\
         Content-Transfer-Encoding: base64\n\
         \n\
         c291bmQ=\n\
         --unique-boundary-2\n\
         Content-Type: image/jpeg\n\
         Content-Transfer-Encoding: base64\n\
         \n\
         /9j/4A==\n\
         --unique-boundary-2--\n\
         --unique-boundary-1\n\
         Content-type: text/enriched\n\
         \n\
         This is <bold>enriched.</bold>\n\
         --unique-boundary-1\n\
         Content-Type: message/rfc822\n\
         \n\
         From: (mailbox in US-ASCII)\n\
         Subject: (subject in US-ASCII)\n\
         Content-Type: Text/plain; charset=ISO-8859-1\n\
         Content-Transfer-Encoding: Quoted-printable\n\
         \n\
         ... Additional text in ISO-8859-1 goes here =E9 ...\n\
         --unique-boundary-1--\n",
    );
    let inner = Mail {
        section: "5".to_owned(),
        fields: vec![
            ("From", "(mailbox in US-ASCII)".to_owned()),
            ("Subject", "(subject in US-ASCII)".to_owned()),
        ],
        shown: vec![text("... Additional text in ISO-8859-1 goes here é ...")],
        files: vec![],
    };
    assert_eq!(
        message.mail.shown,
        [
            text("... Some text appears here ..."),
            text("This could have been part of the previous part."),
            Shown::Picture(1),
            text("This is <bold>enriched.</bold>"),
            Shown::Message(inner),
        ]
    );
    let files = message.files.iter();
    let files: Vec<_> = files
        .map(|file| {
            (
                file.section.as_str(),
                file.mime.as_str(),
                file.data.as_slice(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [
            ("3.1", "audio/basic", &b"sound"[..]),
            ("3.2", "image/jpeg", b"\xFF\xD8\xFF\xE0"),
        ]
    );
    assert_eq!(message.mail.files, [0, 1]);
}

/// Of alternatives the last that can be shown is (RFC 2046 5.1.4), and one that cannot
/// is a file; the parts of a digest are messages where they do not say (5.1.5).
#[test]
fn the_last_alternative_that_can_be_shown_is() {
    let of = |parts: &str| {
        message(&format!(
            "Content-Type: multipart/alternative; boundary=b\n\n--b\n{parts}\n--b--"
        ))
    };
    let html = [Shown::Markup(b"<p>x".to_vec())];
    let plain = "\nx\n--b\nContent-Type: text/html\n\n<p>x";
    assert_eq!(of(plain).mail.shown, html);
    let invited = of(&format!(
        "{plain}\n--b\nContent-Type: text/calendar; method=REQUEST\n\nBEGIN:VCALENDAR"
    ));
    assert_eq!(invited.mail.shown, html);
    assert_eq!(invited.files.len(), 1);
    // The parts of one of them are all of it.
    let related = of(
        "\nx\n--b\nContent-Type: multipart/related; boundary=c\n\n--c\n\
         Content-Type: text/html; charset=iso-8859-1\n\n<p>\u{E9}\n--c\n\
         Content-Type: image/gif\nContent-ID: <a@b>\n\nGIF89a\n--c--",
    );
    let shown = Shown::Markup("\u{FEFF}<p>Ã©".as_bytes().to_vec());
    assert_eq!(related.mail.shown, [shown, Shown::Picture(0)]);
    assert_eq!(related.files[0].id.as_deref(), Some("a@b"));
    assert_eq!(of("Content-Type: x/y\n\n").mail.shown, []);

    let digest = message(
        "Content-Type: multipart/digest; boundary=b\n\n--b\n\nSubject: one\n\nfirst\n--b\n\
         Content-Type: text/plain\n\nnote\n--b--",
    );
    let first = Mail {
        section: "1".to_owned(),
        fields: vec![("Subject", "one".to_owned())],
        shown: vec![text("first")],
        files: vec![],
    };
    assert_eq!(digest.mail.shown, [Shown::Message(first), text("note")]);
}

/// Text whose lines are to be laid out anew (RFC 3676 4.1 to 4.5): what goes on, what
/// was stuffed, how deep a line is quoted, and a signature.
#[test]
fn flowed_text_is_unwrapped() {
    let flowed = |parameters: &str, body: &str| {
        let message = message(&format!(
            "Content-Type: text/plain; Format=Flowed{parameters}\n\n{body}"
        ));
        let [Shown::Text(text)] = &message.mail.shown[..] else {
            panic!("a text is shown");
        };
        assert_eq!(text.is_flowed, body.len() < 1_000, "{body}");
        text.stretches.clone()
    };
    let stretch = |depth: usize, text: &str| (depth, text.to_owned());
    // 4.7's example of two paragraphs, and one line that is stuffed.
    let example = "`Take some more tea,' the March Hare said to Alice, very \nearnestly.\n\n\
                   `I've had nothing yet,' Alice replied in an offended \ntone, `so I can't \
                   take more.'\n  indented\n  > no quote";
    assert_eq!(
        flowed("", example),
        [stretch(
            0,
            "`Take some more tea,' the March Hare said to Alice, very earnestly.\n\n\
             `I've had nothing yet,' Alice replied in an offended tone, `so I can't take \
             more.'\n indented\n > no quote"
        )]
    );
    assert_eq!(
        flowed("; DelSp=yes", "\u{65E5}\u{672C} \n\u{8A9E}\ntwo  \nwords"),
        [stretch(0, "\u{65E5}\u{672C}\u{8A9E}\ntwo words")]
    );
    // A paragraph ends where the depth is another, and a signature is a line.
    assert_eq!(
        flowed("", "> a \n> b\n>> c \n> d \n\ne \n-- \nme"),
        [
            stretch(1, "a b"),
            stretch(2, "c "),
            stretch(1, "d "),
            stretch(0, "\ne \n-- \nme"),
        ]
    );
    // One that goes from depth to depth more often than a page is worth is as it came.
    let torn = ">a\nb\n".repeat(5_001);
    assert_eq!(flowed("", &torn), [stretch(0, &lines_of(&torn))]);
}

fn lines_of(text: &str) -> String {
    String::from_utf8(lines(text)).expect("UTF-8")
}

/// What is out of order in a message is read as it can be, and said.
#[test]
fn a_message_that_is_out_of_order_is_read_all_the_same() {
    // The line that a mailbox has in front of each of its messages, and blank ones.
    for before in [
        "",
        "\n\n",
        "From nsb@x Sun Mar 21 23:56:48 1993\n",
        "\nFrom a\n",
    ] {
        assert_eq!(
            message(&format!("{before}Subject: a\n\nb")).mail.shown,
            [text("b")]
        );
    }
    // Header without a body, body without the line in front of it, a field cut short.
    assert_eq!(message("Subject: a").mail.shown, [text("")]);
    let lost = message("Subject: a\nno field here\nTo: b");
    assert_eq!(lost.mail.shown, [text("no field here\r\nTo: b")]);
    assert_eq!(
        message("Subject : a\n folded\n\n").mail.field("Subject"),
        Some("a folded")
    );

    // No boundary said, and another one: the first line that looks like one is asked.
    for parameters in ["", "; boundary=other", "; boundary=\"\""] {
        let found = message(&format!(
            "Content-Type: multipart/mixed{parameters}\n\nbefore\n--b\n\none\n--b\n\ntwo\n--b--\n"
        ));
        assert_eq!(found.mail.shown, [text("one"), text("two")], "{parameters}");
        assert_eq!(defects(found), [(PartsNotFound, 1)], "{parameters}");
    }
    let none = message("Content-Type: multipart/mixed; boundary=b\n\nonly a text\n--");
    assert_eq!(none.mail.shown, [text("only a text\r\n--")]);
    assert_eq!(defects(none), [(PartsNotFound, 1)]);
    // The last part of a message that was cut off, and one whose boundary begins the
    // other's.
    let cut = message(
        "Content-Type: multipart/mixed; boundary=b\n\n--b\n\none\n--b\n\
         Content-Type: multipart/mixed; boundary=bb\n\n--bb\n\ntwo\n--bb\n\nthr",
    );
    assert_eq!(cut.mail.shown, [text("one"), text("two"), text("thr")]);
    // A type that is none is a text (RFC 2045 5.2).
    for mime in ["text", "text/", "/", "a/b/c", "te xt/html"] {
        let read = message(&format!("Content-Type: {mime}\n\nx"));
        assert_eq!(read.mail.shown, [text("x")], "{mime}");
    }
    // What is no message begins with no field.
    for bytes in [
        &b""[..],
        b"\n\n",
        b"no message",
        b": x",
        b" Subject: x",
        b"\xFF\xD8:",
        b"a b: c",
    ] {
        assert_eq!(read(bytes), None, "{bytes:?}");
    }
}

/// A part that is attached is not shown, whatever it is; one that is inline and has a
/// name is both; and one that is a body is shown, whatever it says.
#[test]
fn what_is_attached_is_not_shown() {
    let of = |fields: &str| {
        let read = message(&format!(
            "Content-Type: multipart/mixed; boundary=b\n\n--b\n{fields}\n\nSubject: x\n\ny\n--b--"
        ));
        (read.mail.shown.len(), read.files.len())
    };
    for (fields, expected) in [
        ("Content-Type: text/plain", (1, 0)),
        ("Content-Disposition: inline", (1, 0)),
        ("Content-Disposition: attachment", (0, 1)),
        ("Content-Disposition: x-unknown", (0, 1)),
        ("Content-Type: text/plain; name=a.txt", (0, 1)),
        (
            "Content-Type: text/plain; name=a.txt\nContent-Disposition: inline",
            (1, 1),
        ),
        ("Content-Type: text/csv", (0, 1)),
        ("Content-Type: message/rfc822", (1, 0)),
        (
            "Content-Type: message/rfc822\nContent-Disposition: attachment",
            (0, 1),
        ),
        (
            "Content-Type: message/rfc822; name=a.eml\nContent-Disposition: inline",
            (1, 1),
        ),
        ("Content-Type: message/delivery-status", (0, 1)),
        (
            "Content-Type: multipart/mixed; boundary=c\nContent-Disposition: attachment",
            (0, 1),
        ),
    ] {
        assert_eq!(of(fields), expected, "{fields}");
    }
    let body =
        message("Content-Type: text/plain; name=a.txt\nContent-Disposition: attachment\n\nx");
    assert_eq!((body.mail.shown.len(), body.files.len()), (1, 1));
    // Parts that are attached together are a message of their own, by their header.
    let together = message(
        "Content-Type: multipart/mixed; boundary=b\n\n--b\nContent-Type: multipart/mixed; \
         boundary=c\nContent-Disposition: attachment\n\n--c\n\none\n--c--\n--b--",
    );
    assert_eq!(together.files[0].mime, "message/rfc822");
    let again = read(&together.files[0].data).expect("a message");
    assert_eq!(again.mail.shown, [text("one")]);
}

/// A part in another, `levels` deep, the last of them a text.
fn nested(levels: usize) -> String {
    let mut out = String::new();
    for level in 0..levels {
        out += &format!("Content-Type: multipart/mixed; boundary=b{level}-\n\n--b{level}-\n");
    }
    out + "\ndeep"
}

/// Parts are read to the depth that is stated, and what is deeper is the file it is,
/// which is read on by itself.
#[test]
fn a_part_that_is_too_deep_is_a_file() {
    let deepest = message(&nested(super::MAX_MAIL_NESTING));
    assert_eq!(deepest.mail.shown, [text("deep")]);
    assert_eq!(defects(deepest), []);
    let deeper = message(&nested(super::MAX_MAIL_NESTING + 1));
    assert_eq!(deeper.mail.shown, []);
    let rest = read(&deeper.files[0].data).expect("a message");
    assert_eq!(rest.mail.shown, [text("deep")]);
    assert_eq!(defects(deeper), [(NestingTooDeep, 1)]);
    // And so are messages.
    let mut forwarded = "Subject: last\n\nx".to_owned();
    for _ in 0..40 {
        forwarded = format!("Content-Type: message/rfc822\n\n{forwarded}");
    }
    let forwarded = message(&forwarded);
    assert_eq!(
        (forwarded.files.len(), defects(forwarded)),
        (1, vec![(NestingTooDeep, 1)])
    );
}

/// No more parts are read than is stated, whether they are of one or of many, and how
/// many are left out is told.
#[test]
fn parts_past_the_cap_are_counted() {
    let most = super::MAX_MAIL_PARTS;
    let part = "\nx\n--b\n";
    // The one that they are in is one of them.
    let of = |count: usize| {
        message(&format!(
            "Content-Type: multipart/mixed; boundary=b\n\n--b\n{}",
            part.repeat(count - 1) + "\nx\n--b--"
        ))
    };
    let all = of(most - 1);
    assert_eq!((all.mail.shown.len(), defects(all)), (most - 1, vec![]));
    let more = of(most + 2);
    assert_eq!(more.mail.shown.len(), most - 1);
    assert_eq!(defects(more), [(PartsLeftOut, 3)]);
}
